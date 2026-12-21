//! Validated ELP2000-82B dataset and its public evaluation API.
//!
//! The container is a `format_version = 5` file whose 36 sections use
//! `term_schema = 8` and `OCTBANK4` (`bank_version = 4`): `theory_id = 10`,
//! `frame = 4` (geocentric
//! ecliptic J2000), `coordinate_system = 2` (LBR), `units = 4` (arcsec,
//! arcsec, km), `time_scale = 1` (TDB), `time_unit = 2` (Julian century),
//! `arg_set = 1` (ELP82B), `param_set = 1` (DE200/LE200), and one section per
//! ELP file (`series_id = 1..36`).
//!
//! ELP1–3 are multi-argument banks (`bank_mode = 3`): raw `A`, phase `B`
//! (stored as `BANK_FLAG_ZERO_B`), `i16` multipliers, `B1..B6`, `cal.b`
//! (stored as `BANK_FLAG_ZERO_CAL_B`; the five calibration partials remain
//! present and are still applied) and five calibration partials. ELP4–36 are
//! linear per-term banks (`bank_mode = 2`): `S*sin(phi0 + phi1*t) +
//! C*cos(phi0 + phi1*t)` with `S = A`, `C = 0` (stored as `BANK_FLAG_ZERO_C`).

use alloc::vec::Vec;

use octant_core::{Frame, JD_J2000, JulianDate, Tdb};
use octant_data::ids::{
    BankMode, CoordinateSystem, SeriesKind, TermSchema, TimeScale, TimeUnit, Units, arg_set,
    body_id, param_set, theory_id,
};
use octant_data::{
    Container, DataError, DataStore, FORMAT_VERSION_V5, SCHEMA6_BANK_VERSION, Schema6View, Verify,
};
use octant_series::{KernelSet, LIMIT};

use crate::EvalError;
use crate::eval::{self, Evaluation};
use crate::kernel::KernelKind;
use crate::model::{ARG_COUNT, ARG_POLY, DAYS_PER_JULIAN_CENTURY};
use crate::series::{LinearSeries, MainSeries, SeriesAudit, SeriesMeta, SeriesRef};

/// `theory_id` of ELP2000-82B.
pub const THEORY_ID: u16 = theory_id::ELP2000_82B;
/// `body_id` of the Moon.
pub const BODY_ID: u16 = body_id::MOON;
/// Reference frame of the theory: geocentric ecliptic J2000.
pub const FRAME: Frame = Frame::GeocentricEclipticJ2000;
/// Bundled container file name.
pub const FILE_NAME: &str = "elp82b.octant";
/// Environment variable that points at an explicit `elp82b.octant`.
pub const FILE_ENV: &str = "OCTANT_ELP82B_FILE";

/// Number of ELP series in the official theory.
const SERIES_COUNT: u16 = 36;
/// Last main-problem series (ELP1–3).
const LAST_MAIN_SERIES: u16 = 3;

/// A validated ELP2000-82B dataset borrowing its container bytes.
///
/// Construction validates the container and decodes the 36 sections: the main
/// problem keeps borrowed multi-argument banks plus one calibrated amplitude
/// per term, the perturbations keep their amplitude/phase planes. The dataset
/// is immutable and can be shared across threads; evaluation itself allocates
/// nothing and uses no mutable scratch buffers. See the crate-level
/// documentation for units, frame, validity, errors and the kernel selection
/// rules.
///
/// # Examples
///
/// ```no_run
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # #[cfg(all(feature = "std", feature = "mmap"))]
/// # {
/// use octant_core::JulianDate;
/// use octant_elp2000::File;
///
/// let file = File::open_from_env()?;
/// let moon = file.dataset()?;
///
/// assert_eq!(moon.term_count(), 37_872);
/// let state = moon.state_cartesian(JulianDate::J2000)?;
/// let _ = (state.x_km, state.vx_km_per_day);
/// # }
/// # Ok(())
/// # }
/// # #[cfg(not(all(feature = "std", feature = "mmap")))]
/// # fn main() {}
/// ```
pub struct Elp82b<'a> {
    container: Container<'a>,
    main: Vec<MainSeries<'a>>,
    linear: Vec<LinearSeries<'a>>,
    /// Which loop shape to use (`scalar`, portable lanes, AVX2 lanes).
    kernels: KernelKind,
    /// The resolved `sin`/`cos` kernel, chosen once at load.
    ///
    /// The 256-bit AVX2+FMA kernel is the primary path; resolving it here keeps
    /// the run-time CPU probe and the strategy match out of the per-series hot
    /// path, and guarantees that the main problem and the perturbations
    /// evaluate with the same kernel.
    kernel: KernelSet,
    /// Coefficients that bound the largest phase any term can produce.
    bound: ArgumentBound,
    validity: (f64, f64),
}

/// Conservative bound on `|phase|` over every term of a dataset.
///
/// For the main problem the bound is
/// `max|B| + Σ_j max|m_ij| · bound(arg_j(t))`; for the perturbations it is
/// `max|phi0| + max|phi1| · |t|`. `bound(arg_j)` uses the triangle inequality
/// over the stored argument polynomial, so the result is an upper bound for
/// every term at once and costs two passes at load and a few operations per
/// evaluation.
#[derive(Clone, Copy, Debug)]
struct ArgumentBound {
    /// Largest `|B|` of any multi-argument term.
    main_phase: f64,
    /// Largest `|m_ij|` of any multi-argument term, per argument.
    multipliers: [f64; ARG_COUNT],
    /// Largest `|phi0|` of any linear term.
    phase0: f64,
    /// Largest `|phi1|` of any linear term.
    phase1: f64,
}

impl ArgumentBound {
    fn from_series(main: &[MainSeries<'_>], linear: &[LinearSeries<'_>]) -> Self {
        let mut bound = Self {
            main_phase: 0.0,
            multipliers: [0.0; ARG_COUNT],
            phase0: 0.0,
            phase1: 0.0,
        };

        for series in main {
            let view = series.view();
            let ids = &series.arg_ids[..series.arg_count];
            let zero_phase = view.phase_plane().is_zero();
            for index in 0..series.len() {
                if !zero_phase {
                    bound.main_phase =
                        max_magnitude(bound.main_phase, view.phase(index).unwrap_or(f64::NAN));
                }
                for (position, &argument) in ids.iter().enumerate() {
                    let multiplier = f64::from(view.multiplier(index, position).unwrap_or(0)).abs();
                    let slot = &mut bound.multipliers[usize::from(argument)];
                    *slot = slot.max(multiplier);
                }
            }
        }

        for series in linear {
            for &value in series.phase0() {
                bound.phase0 = max_magnitude(bound.phase0, value);
            }
            for &value in series.phase1() {
                bound.phase1 = max_magnitude(bound.phase1, value);
            }
        }

        bound
    }

    /// Returns the bound for `|t| <= |t|` (the argument is absolute-valued).
    fn at(&self, t: f64) -> f64 {
        let t = t.abs();
        if t.is_nan() || self.main_phase.is_nan() || self.phase0.is_nan() || self.phase1.is_nan() {
            return f64::NAN;
        }

        let mut main = self.main_phase;
        for (argument, &multiplier) in self.multipliers.iter().enumerate() {
            if multiplier == 0.0 {
                continue;
            }
            let [c0, c1, c2, c3, c4] = ARG_POLY[argument];
            let argument_bound =
                c0.abs() + t * (c1.abs() + t * (c2.abs() + t * (c3.abs() + t * c4.abs())));
            main += multiplier * argument_bound;
        }

        main.max(self.phase0 + self.phase1 * t)
    }
}

/// `max(|a|, |b|)`, propagating an unknown (NaN) input instead of hiding it.
fn max_magnitude(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b.abs())
    }
}

/// Largest `|t|` of a validity window, in Julian centuries.
fn max_abs_centuries((start, end): (f64, f64)) -> f64 {
    let start = (start - JD_J2000) / DAYS_PER_JULIAN_CENTURY;
    let end = (end - JD_J2000) / DAYS_PER_JULIAN_CENTURY;
    start.abs().max(end.abs())
}

impl<'a> Elp82b<'a> {
    /// Parses and validates a complete `elp82b.octant` payload.
    ///
    /// The payload SHA-256 (`bytes[128..]`) is verified; the `std`-only file
    /// loader verifies the file once per handle and then parses the header.
    ///
    /// # Errors
    ///
    /// Returns [`DataError`] for a malformed container, checksum mismatch, a
    /// wrong theory/body/frame/coordinate system/units/time scale/time
    /// unit/argument set/parameter set, a missing Moon body, a term layout other
    /// than the universal v4 analytical bank (including `UnsupportedTermSchema`
    /// and `UnsupportedBankVersion`), or a missing/duplicated/invalid ELP series or
    /// calibration block.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(all(feature = "std", feature = "mmap"))]
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # {
    /// use octant_core::JulianDate;
    /// use octant_elp2000::Elp82b;
    ///
    /// let bytes = std::fs::read("path/to/elp82b.octant")?;
    /// let dataset = Elp82b::from_bytes(&bytes)?;
    /// let state = dataset.state(JulianDate::J2000)?;
    /// assert!(state.distance_km > 300_000.0);
    /// # }
    /// # Ok(())
    /// # }
    /// # #[cfg(not(all(feature = "std", feature = "mmap")))]
    /// # fn main() {}
    /// ```
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, DataError> {
        Self::build(Container::parse(bytes, Verify::Payload)?)
    }

    /// Parses and validates a container from any [`DataStore`].
    ///
    /// # Errors
    ///
    /// See [`Elp82b::from_bytes`].
    pub fn from_store<S>(store: &'a S) -> Result<Self, DataError>
    where
        S: DataStore + ?Sized,
    {
        Self::from_bytes(store.as_bytes())
    }

    /// Parses a container with structural validation only.
    ///
    /// Used by the file loader once it has applied its verification mode
    /// (`Verify::Payload` or the explicit `Verify::HeaderOnly` opt-in).
    /// Structural and theory-level validation still run.
    #[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
    pub(crate) fn from_verified_bytes(bytes: &'a [u8]) -> Result<Self, DataError> {
        Self::build(Container::parse(bytes, Verify::HeaderOnly)?)
    }

    /// Builds a dataset from an already parsed container.
    ///
    /// Used by the file loader so a `Verify::Payload` open parses the
    /// container once instead of parsing the bytes a second time after the
    /// checksum pass.
    #[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
    pub(crate) fn from_container(container: Container<'a>) -> Result<Self, DataError> {
        Self::build(container)
    }

    fn build(container: Container<'a>) -> Result<Self, DataError> {
        let header = container.header();
        if header.format_version != FORMAT_VERSION_V5 {
            return Err(DataError::UnsupportedVersion {
                found: header.format_version,
                supported: FORMAT_VERSION_V5,
            });
        }
        if header.theory_id != THEORY_ID {
            return Err(DataError::MissingTheory {
                expected: THEORY_ID,
                found: header.theory_id,
            });
        }
        if !container.has_body(BODY_ID) {
            return Err(DataError::MissingBody { body_id: BODY_ID });
        }
        let validity = container
            .body_validity(BODY_ID)
            .ok_or(DataError::MissingBody { body_id: BODY_ID })?;

        let mut main = Vec::with_capacity(usize::from(LAST_MAIN_SERIES));
        let mut linear = Vec::with_capacity(usize::from(SERIES_COUNT - LAST_MAIN_SERIES));
        let mut seen = [false; SERIES_COUNT as usize + 1];

        for section in container.sections_for_body(BODY_ID) {
            validate_section(&section)?;
            let raw_series_id = section.series_id;
            if !(1..=u32::from(SERIES_COUNT)).contains(&raw_series_id) {
                return Err(DataError::InvalidSection);
            }
            let series_id = u16::try_from(raw_series_id).map_err(|_| DataError::InvalidSection)?;
            if seen[usize::from(series_id)] {
                return Err(DataError::InvalidSection);
            }
            seen[usize::from(series_id)] = true;

            let bank = section.schema6_bank()?;
            if bank.revision() != SCHEMA6_BANK_VERSION {
                return Err(DataError::UnsupportedBankVersion {
                    found: bank.revision(),
                });
            }
            let arg_ids = argument_ids(&section)?;
            let arg_count = usize::from(section.arg_count);

            match bank.view() {
                Schema6View::MultiArg(view) if series_id <= LAST_MAIN_SERIES => {
                    validate_main(&section, &view)?;
                    main.push(MainSeries::new(meta(&section, arg_ids, arg_count), view));
                }
                Schema6View::Linear(view) if series_id > LAST_MAIN_SERIES => {
                    validate_linear(&section, &view)?;
                    linear.push(LinearSeries::new(meta(&section, arg_ids, arg_count), view));
                }
                _ => return Err(DataError::InvalidSection),
            }
        }

        if main.len() + linear.len() != usize::from(SERIES_COUNT) || seen[1..].iter().any(|v| !v) {
            return Err(DataError::InvalidSection);
        }
        if main.len() != usize::from(LAST_MAIN_SERIES)
            || linear.len() != usize::from(SERIES_COUNT - LAST_MAIN_SERIES)
        {
            return Err(DataError::InvalidSection);
        }

        let bound = ArgumentBound::from_series(&main, &linear);
        let kernels = KernelKind::select(bound.at(max_abs_centuries(validity)));
        Ok(Self {
            container,
            main,
            linear,
            kernels,
            kernel: kernels.kernel(),
            bound,
            validity,
        })
    }

    /// Returns the underlying container.
    #[must_use]
    pub fn container(&self) -> &Container<'a> {
        &self.container
    }

    /// Returns the validity interval stored in the container, TDB Julian dates.
    ///
    /// For the official container this is `Some((990545.0, 3912545.0))`
    /// (`J2000 ± 4000` Julian years). The dataset has a single body (the Moon)
    /// and the container parser guarantees all sections agree on its window, so
    /// this accessor always returns `Some((start_jd, end_jd))`; the `Option`
    /// spelling matches the cross-crate `validity()` contract of
    /// `octant-vsop87::Dataset` and the per-body `octant-planetary::Planetary`.
    #[must_use]
    pub fn validity(&self) -> Option<(f64, f64)> {
        Some(self.validity)
    }

    /// Returns the number of series (36 for the official data).
    #[must_use]
    pub fn series_count(&self) -> usize {
        self.main.len() + self.linear.len()
    }

    /// Returns the total number of terms (37 872 for the official data).
    #[must_use]
    pub fn term_count(&self) -> usize {
        self.main.iter().map(MainSeries::len).sum::<usize>()
            + self.linear.iter().map(LinearSeries::len).sum::<usize>()
    }

    /// Returns the number of terms in the linear perturbation banks
    /// (35 227 for the official data).
    #[must_use]
    pub fn linear_terms(&self) -> usize {
        self.linear.iter().map(LinearSeries::len).sum()
    }

    /// Returns the name of the `sin`/`cos` kernel selected at load time.
    ///
    /// Possible values are `"avx2"` (256-bit AVX2+FMA), `"scalar"` (the
    /// portable kernel used by the `Lanes4`/`Scalar` loops) and `"reference"`
    /// (platform/`libm` `sin`/`cos`, selected when the bound is `NaN` or exceeds
    /// `octant_series::LIMIT`). This crate never selects an SSE4.1 tier, so
    /// `"sse4.1"` is not returned.
    ///
    /// The value reflects the kernel chosen for the **validity window** at
    /// load time. Evaluation on an [`Elp82b::extrapolate`] view re-checks the
    /// argument bound per state and may switch to the reference kernel at run
    /// time; this method does not change when that happens.
    #[must_use]
    pub fn kernel_name(&self) -> &'static str {
        self.kernel.strategy().name()
    }

    /// Returns how many arguments the load-time selected kernel evaluates per
    /// call: `4` for AVX2 and `1` for the portable/reference kernels.
    ///
    /// Like [`Elp82b::kernel_name`], this reports the load-time choice; a
    /// per-state runtime switch to the reference kernel during extrapolation
    /// uses width `1` without updating this value.
    #[must_use]
    pub fn kernel_width(&self) -> usize {
        self.kernel.strategy().width()
    }

    /// Evaluates the geocentric spherical state in the J2000 ecliptic frame.
    ///
    /// Returns [`LunarState`](crate::LunarState): longitude and latitude in
    /// arcseconds (longitude normalised to `[0, 1_296_000)`), distance in
    /// kilometres, and the corresponding per-day rates. Time is
    /// [`JulianDate<Tdb>`](octant_core::JulianDate). Evaluation allocates
    /// nothing and is safe to call concurrently on a shared `&Elp82b`.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::OutOfRange`] when `time` is outside the validity
    /// interval; use [`Elp82b::extrapolate`] for an explicit opt-out.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # #[cfg(all(feature = "std", feature = "mmap"))]
    /// # {
    /// use octant_core::JulianDate;
    /// use octant_elp2000::File;
    ///
    /// let file = File::open_from_env()?;
    /// let moon = file.dataset()?;
    ///
    /// let state = moon.state(JulianDate::J2000)?;
    /// println!("λ = {:.3}\", β = {:.3}\"", state.longitude_arcsec, state.latitude_arcsec);
    /// # }
    /// # Ok(())
    /// # }
    /// # #[cfg(not(all(feature = "std", feature = "mmap")))]
    /// # fn main() {}
    /// ```
    pub fn state(&self, time: JulianDate<Tdb>) -> Result<crate::LunarState, EvalError> {
        self.check(time)?;
        Ok(self.state_unchecked(time))
    }

    /// Evaluates the geocentric Cartesian state in the J2000 ecliptic frame.
    ///
    /// Returns [`LunarCartesianState`](crate::LunarCartesianState): `x, y, z`
    /// in kilometres and `vx, vy, vz` in kilometres per day, same frame and
    /// epoch as [`Elp82b::state`]. Evaluation allocates nothing.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::OutOfRange`] when `time` is outside the validity
    /// interval; use [`Elp82b::extrapolate`] for an explicit opt-out.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # #[cfg(all(feature = "std", feature = "mmap"))]
    /// # {
    /// use octant_core::JulianDate;
    /// use octant_elp2000::File;
    ///
    /// let file = File::open_from_env()?;
    /// let moon = file.dataset()?;
    ///
    /// let state = moon.state_cartesian(JulianDate::J2000)?;
    /// println!("X = {:.1} km", state.x_km);
    /// # }
    /// # Ok(())
    /// # }
    /// # #[cfg(not(all(feature = "std", feature = "mmap")))]
    /// # fn main() {}
    /// ```
    pub fn state_cartesian(
        &self,
        time: JulianDate<Tdb>,
    ) -> Result<crate::LunarCartesianState, EvalError> {
        self.check(time)?;
        Ok(self.state_cartesian_unchecked(time))
    }

    /// Evaluates a batch of geocentric spherical states.
    ///
    /// `out` must have the same length as `times`. Every date is range-checked
    /// before any output is written, so a failed call leaves `out` untouched.
    /// The call allocates nothing and produces the same values as calling
    /// [`Elp82b::state`] per date. With the `parallel` feature and at least
    /// [`PARALLEL_MIN_DATES`] (128) dates the work is spread over rayon's
    /// global pool (this crate does not resize it).
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::LengthMismatch`] when the slices differ in length,
    /// or [`EvalError::OutOfRange`] for the first date outside the validity
    /// interval.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # #[cfg(all(feature = "std", feature = "mmap"))]
    /// # {
    /// use octant_core::JulianDate;
    /// use octant_elp2000::File;
    ///
    /// let file = File::open_from_env()?;
    /// let moon = file.dataset()?;
    ///
    /// let times = [JulianDate::J2000];
    /// let zero = moon.state(times[0])?;
    /// let mut out = [zero; 1];
    /// moon.state_batch(&times, &mut out)?;
    /// # let _ = &mut out;
    /// # }
    /// # Ok(())
    /// # }
    /// # #[cfg(not(all(feature = "std", feature = "mmap")))]
    /// # fn main() {}
    /// ```
    pub fn state_batch(
        &self,
        times: &[JulianDate<Tdb>],
        out: &mut [crate::LunarState],
    ) -> Result<(), EvalError> {
        self.state_batch_impl(times, out, true)
    }

    fn state_batch_impl(
        &self,
        times: &[JulianDate<Tdb>],
        out: &mut [crate::LunarState],
        check_range: bool,
    ) -> Result<(), EvalError> {
        if times.len() != out.len() {
            return Err(EvalError::LengthMismatch {
                expected: times.len(),
                found: out.len(),
            });
        }
        if check_range {
            for &time in times {
                self.check(time)?;
            }
        }
        self.state_batch_validated(times, out);
        Ok(())
    }

    /// Returns the explicit extrapolating view.
    ///
    /// Methods on [`Extrapolating`] skip the validity check: `state` and
    /// `state_cartesian` return
    /// [`LunarState`](crate::LunarState) /
    /// [`LunarCartesianState`](crate::LunarCartesianState) directly, while
    /// `state_batch` still returns `Result<(), EvalError>` for a slice-length
    /// mismatch. The bound over the stored coefficients is re-evaluated per
    /// state, so the kernel switches to the slower reference path automatically
    /// if `t` moves far enough for `|phase|` to approach `octant_series::LIMIT`.
    ///
    /// This is a borrowed view returned by `extrapolate()`, the same contract
    /// as `Dataset::extrapolate()` in `octant-vsop87` and
    /// `Planetary::extrapolate()` in `octant-planetary`.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # #[cfg(all(feature = "std", feature = "mmap"))]
    /// # {
    /// use octant_core::JulianDate;
    /// use octant_elp2000::File;
    ///
    /// let file = File::open_from_env()?;
    /// let moon = file.dataset()?;
    ///
    /// let (start, _end) = moon.validity().expect("the Moon window");
    /// let outside = JulianDate::from_jd(start - 1.0)?;
    /// let state = moon.extrapolate().state(outside);
    /// # let _ = state;
    /// # }
    /// # Ok(())
    /// # }
    /// # #[cfg(not(all(feature = "std", feature = "mmap")))]
    /// # fn main() {}
    /// ```
    #[must_use]
    pub fn extrapolate(&self) -> Extrapolating<'_> {
        Extrapolating { dataset: self }
    }

    /// Returns the audit view of one ELP series, if present.
    ///
    /// `series_id` is the official ELP file number `1..=36` (main problem
    /// `1..=3`, perturbations `4..=36`); `None` when the id is outside that
    /// range or absent from the dataset. The returned [`SeriesAudit`] exposes
    /// the raw/calibrated amplitudes, phases, multipliers and source
    /// coefficients without copying the term banks.
    #[must_use]
    pub fn series(&self, series_id: u16) -> Option<SeriesAudit<'_>> {
        if let Some(series) = self
            .main
            .iter()
            .find(|series| series.series_id == series_id)
        {
            return Some(SeriesAudit {
                series: SeriesRef::Main(series),
            });
        }
        self.linear
            .iter()
            .find(|series| series.series_id == series_id)
            .map(|series| SeriesAudit {
                series: SeriesRef::Linear(series),
            })
    }

    /// Evaluates the Cartesian state with an explicit kernel.
    ///
    /// Only available with the `bench-kernels` measurement feature.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::OutOfRange`] like [`Elp82b::state_cartesian`].
    #[cfg(feature = "bench-kernels")]
    pub fn state_cartesian_with(
        &self,
        time: JulianDate<Tdb>,
        kernel: crate::bench::Kernel,
    ) -> Result<crate::LunarCartesianState, EvalError> {
        self.check(time)?;
        let t = time.julian_centuries();
        let evaluation = if kernel == crate::bench::Kernel::Auto {
            self.evaluation(t)
        } else {
            let kind = KernelKind::from_bench(kernel).unwrap_or(self.kernels);
            Evaluation {
                dataset: self,
                kind,
                kernel: kind.kernel(),
            }
        };
        let century = eval::state_at_century(&evaluation, t);
        Ok(eval::cartesian_from_century(&century))
    }

    #[inline]
    pub(crate) fn main_series(&self) -> &[MainSeries<'a>] {
        &self.main
    }

    #[inline]
    pub(crate) fn linear_series(&self) -> &[LinearSeries<'a>] {
        &self.linear
    }

    #[inline]
    fn check(&self, time: JulianDate<Tdb>) -> Result<(), EvalError> {
        let jd = time.to_jd();
        let (start_jd, end_jd) = self.validity;
        if jd < start_jd || jd > end_jd {
            return Err(EvalError::OutOfRange {
                body_id: BODY_ID,
                start_jd,
                end_jd,
                jd,
            });
        }
        Ok(())
    }

    /// The evaluation context for the selected kernel at `t`.
    ///
    /// The dataset picks a kernel from the validity window once, but
    /// [`Elp82b::extrapolate`] can move `t` outside that window. Re-evaluating
    /// the stored bound here is a few operations per state and switches to the
    /// platform `sin`/`cos` before the polynomial reduction saturates.
    #[inline]
    fn evaluation(&self, t: f64) -> Evaluation<'_, 'a> {
        let max_argument = self.bound.at(t);
        let (kind, kernel) = if self.kernels == KernelKind::Reference
            || max_argument.is_nan()
            || max_argument > LIMIT
        {
            (KernelKind::Reference, KernelKind::Reference.kernel())
        } else {
            (self.kernels, self.kernel)
        };
        Evaluation {
            dataset: self,
            kind,
            kernel,
        }
    }

    #[inline]
    fn state_unchecked(&self, time: JulianDate<Tdb>) -> crate::LunarState {
        let t = time.julian_centuries();
        eval::spherical_from_cartesian(&eval::state_at_century(&self.evaluation(t), t))
    }

    #[inline]
    fn state_cartesian_unchecked(&self, time: JulianDate<Tdb>) -> crate::LunarCartesianState {
        let t = time.julian_centuries();
        eval::cartesian_from_century(&eval::state_at_century(&self.evaluation(t), t))
    }

    fn state_batch_validated(&self, times: &[JulianDate<Tdb>], out: &mut [crate::LunarState]) {
        #[cfg(feature = "parallel")]
        if times.len() >= PARALLEL_MIN_DATES {
            use rayon::prelude::*;
            times
                .par_iter()
                .zip(out.par_iter_mut())
                .for_each(|(&time, slot)| {
                    *slot = self.state_unchecked(time);
                });
            return;
        }

        for (&time, slot) in times.iter().zip(out.iter_mut()) {
            *slot = self.state_unchecked(time);
        }
    }
}

/// Minimum batch length for the `parallel` feature to spread work over a pool.
pub const PARALLEL_MIN_DATES: usize = 128;

impl Clone for Elp82b<'_> {
    fn clone(&self) -> Self {
        Self {
            container: self.container,
            main: self.main.clone(),
            linear: self.linear.clone(),
            kernels: self.kernels,
            kernel: self.kernel,
            bound: self.bound,
            validity: self.validity,
        }
    }
}

impl core::fmt::Debug for Elp82b<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Elp82b")
            .field("series", &self.series_count())
            .field("terms", &self.term_count())
            .field("kernel", &self.kernels.name())
            .field("validity", &self.validity)
            .finish_non_exhaustive()
    }
}

/// Extrapolating evaluator: skips the validity check.
///
/// Obtained from [`Elp82b::extrapolate`]. It borrows the dataset (no owned copy
/// is created) and evaluates any finite date; the per-state argument bound check
/// still protects the polynomial kernel by switching to the reference path when
/// needed. There is no `validity` accessor here; the underlying dataset's
/// [`Elp82b::validity`] remains unchanged.
#[derive(Clone, Copy)]
pub struct Extrapolating<'a> {
    dataset: &'a Elp82b<'a>,
}

impl core::fmt::Debug for Extrapolating<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Extrapolating").finish_non_exhaustive()
    }
}

impl Extrapolating<'_> {
    /// Evaluates the spherical state without a validity check.
    #[must_use]
    pub fn state(&self, time: JulianDate<Tdb>) -> crate::LunarState {
        self.dataset.state_unchecked(time)
    }

    /// Evaluates the Cartesian state without a validity check.
    #[must_use]
    pub fn state_cartesian(&self, time: JulianDate<Tdb>) -> crate::LunarCartesianState {
        self.dataset.state_cartesian_unchecked(time)
    }

    /// Evaluates a batch of spherical states without a validity check.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::LengthMismatch`] when `times` and `out` differ in
    /// length; range errors are never returned.
    pub fn state_batch(
        &self,
        times: &[JulianDate<Tdb>],
        out: &mut [crate::LunarState],
    ) -> Result<(), EvalError> {
        self.dataset.state_batch_impl(times, out, false)
    }
}

/// Builds the metadata shared by both bank shapes.
fn meta(
    section: &octant_data::Section<'_>,
    arg_ids: [u8; ARG_COUNT],
    arg_count: usize,
) -> SeriesMeta {
    SeriesMeta {
        series_id: u16::try_from(section.series_id).unwrap_or(u16::MAX),
        coordinate: section.coordinate,
        t_power: section.alpha,
        cosine: section.kind == SeriesKind::MultiArgCosine.id(),
        arg_max_power: section.arg_max_power,
        arg_ids,
        arg_count,
    }
}

/// Common theory-level checks for every section.
fn validate_section(section: &octant_data::Section<'_>) -> Result<(), DataError> {
    if section.frame != FRAME.id() {
        return Err(DataError::UnsupportedFrame {
            found: section.frame,
        });
    }
    if section.coordinate_system != CoordinateSystem::Lbr.id() {
        return Err(DataError::UnsupportedCoordinateSystem {
            found: section.coordinate_system,
        });
    }
    if section.units != Units::ArcsecKm.id() {
        return Err(DataError::UnsupportedUnits {
            found: section.units,
        });
    }
    if section.time_scale != TimeScale::Tdb.id() {
        return Err(DataError::UnsupportedTimeScale {
            found: section.time_scale,
        });
    }
    if section.arg_set != arg_set::ELP2000_82B {
        return Err(DataError::UnsupportedArgSet {
            found: section.arg_set,
        });
    }
    if section.param_set != param_set::ELP82B_DE200 {
        return Err(DataError::UnsupportedParamSet {
            found: section.param_set,
        });
    }
    if section.term_schema != TermSchema::Universal.id() {
        return Err(DataError::UnsupportedTermSchema {
            found: section.term_schema,
        });
    }
    if section.time_unit() != Some(TimeUnit::Century) {
        return Err(DataError::BadTimeUnit {
            found: section.time_unit_id(),
        });
    }
    if !(1..=3).contains(&section.coordinate) {
        return Err(DataError::BadCoordinate {
            found: section.coordinate,
        });
    }
    if section.kind != SeriesKind::Sine.id() && section.kind != SeriesKind::MultiArgCosine.id() {
        return Err(DataError::UnsupportedSeriesKind {
            found: section.kind,
        });
    }
    if section.alpha > 2 {
        return Err(DataError::InvalidSection);
    }
    Ok(())
}

/// Validates the argument identifiers and returns them in the canonical array.
fn argument_ids(section: &octant_data::Section<'_>) -> Result<[u8; ARG_COUNT], DataError> {
    let arg_count = usize::from(section.arg_count);
    if !(1..=ARG_COUNT).contains(&arg_count) {
        return Err(DataError::BadArgumentCount {
            found: section.arg_count,
        });
    }
    let mut arg_ids = [0_u8; ARG_COUNT];
    arg_ids.copy_from_slice(&section.arg_ids[..ARG_COUNT]);
    for (position, &id) in arg_ids[..arg_count].iter().enumerate() {
        if usize::from(id) >= ARG_COUNT {
            return Err(DataError::BadArgumentId { found: id });
        }
        if arg_ids[..position].contains(&id) {
            return Err(DataError::DuplicateArgument { id });
        }
    }
    Ok(arg_ids)
}

/// Main problem: multi-argument bank with calibration and source coefficients.
fn validate_main(
    section: &octant_data::Section<'_>,
    view: &octant_data::MultiArgView<'_>,
) -> Result<(), DataError> {
    if section.bank_mode() != Some(BankMode::MultiArg) {
        return Err(DataError::BadBankMode {
            found: u8::try_from(section.bank_mode_id()).unwrap_or(u8::MAX),
        });
    }
    if section.arg_max_power != 4 {
        return Err(DataError::BadArgumentPower {
            found: section.arg_max_power,
        });
    }
    let cosine = section.kind == SeriesKind::MultiArgCosine.id();
    if (section.series_id == u32::from(LAST_MAIN_SERIES)) != cosine {
        return Err(DataError::InvalidSection);
    }
    if usize::from(view.arg_count()) != usize::from(section.arg_count) {
        return Err(DataError::InvalidSection);
    }
    if view.len() != usize::try_from(section.term_count).map_err(|_| DataError::InvalidSection)? {
        return Err(DataError::InvalidSection);
    }
    if view.is_empty() {
        return Err(DataError::InvalidSection);
    }
    if view.coefficient_count() != 6 || section.coef_count != 6 {
        return Err(DataError::BadCoefficientCount {
            found: section.coef_count,
        });
    }
    if view.calibration_count() != 5
        || section.cal.count != 5
        || section.cal.kind != 1
        || view.calibration_bias_plane().is_none()
        || view.calibration_partial_plane().is_none()
        || view.coefficient_plane().is_none()
    {
        return Err(DataError::BadCalibrationCount {
            found: section.cal.count,
        });
    }
    if section.has_period || view.has_period() {
        return Err(DataError::InvalidSection);
    }
    Ok(())
}

/// Perturbations: per-term linear bank, no coefficients, calibration or period.
fn validate_linear(
    section: &octant_data::Section<'_>,
    view: &octant_data::LinearView<'_>,
) -> Result<(), DataError> {
    if section.bank_mode() != Some(BankMode::LinearPerTerm) {
        return Err(DataError::BadBankMode {
            found: u8::try_from(section.bank_mode_id()).unwrap_or(u8::MAX),
        });
    }
    if section.arg_max_power != 1 {
        return Err(DataError::BadArgumentPower {
            found: section.arg_max_power,
        });
    }
    if section.kind != SeriesKind::Sine.id() {
        return Err(DataError::UnsupportedSeriesKind {
            found: section.kind,
        });
    }
    if !view.has_per_term_phases() || view.has_shared_table() {
        return Err(DataError::InvalidSection);
    }
    if section.coef_count != 0 || section.cal.count != 0 || section.has_period {
        return Err(DataError::InvalidSection);
    }
    let count = usize::try_from(section.term_count).map_err(|_| DataError::InvalidSection)?;
    if view.len() != count || count == 0 {
        return Err(DataError::InvalidSection);
    }
    if view.sine_plane().len() != count
        || view.cosine_plane().len() != count
        || view.phase0_plane().len() != count
        || view.phase1_plane().len() != count
    {
        return Err(DataError::InvalidSection);
    }
    Ok(())
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    fn data_path() -> std::path::PathBuf {
        if let Some(path) = std::env::var_os("OCTANT_ELP82B_FILE") {
            return path.into();
        }
        if let Some(dir) = std::env::var_os("OCTANT_DATA_DIR") {
            return std::path::PathBuf::from(dir).join("elp82b.octant");
        }
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/elp82b/octant/elp82b.octant")
    }

    fn bytes() -> Option<Vec<u8>> {
        std::fs::read(data_path()).ok()
    }

    #[test]
    fn official_container_decodes() {
        let Some(bytes) = bytes() else {
            return;
        };
        let dataset = Elp82b::from_bytes(&bytes).expect("container");
        assert_eq!(dataset.series_count(), 36);
        assert_eq!(dataset.term_count(), 37_872);
        assert_eq!(dataset.linear_terms(), 35_227);
        assert_eq!(dataset.validity(), Some((990_545.0, 3_912_545.0)));
        let elp1 = dataset.series(1).expect("ELP1");
        assert_eq!(elp1.arg_names(), vec!["D", "lp", "l", "F"]);
        assert_eq!(elp1.arg_max_power(), 4);
        assert!(elp1.find_term(&[0, 0, 1, 0]).is_some());
        let elp10 = dataset.series(10).expect("ELP10");
        assert_eq!(elp10.len(), 14_328);
        assert_eq!(elp10.arg_ids().len(), 11);
        assert!(elp10.is_linear());
        assert!(elp10.find_term(&[0, 0, 0, 0]).is_none());
        // The shipped window keeps every phase far below `octant_series::LIMIT`,
        // so the platform fallback must not be selected for the official data.
        assert_ne!(dataset.kernel_name(), "reference");
    }

    #[test]
    fn rejects_a_foreign_theory() {
        let Some(bytes) = bytes() else {
            return;
        };
        let mut tampered = bytes.clone();
        // `theory_id` lives at offset 20 and is *not* covered by the payload
        // checksum (the header is validated structurally), so a foreign theory
        // is reported by the theory-level check.
        tampered[20] = 1;
        tampered[21] = 0;
        match Elp82b::from_bytes(&tampered) {
            Err(DataError::MissingTheory { expected, found }) => {
                assert_eq!((expected, found), (THEORY_ID, 1));
            }
            other => panic!("expected MissingTheory, got {other:?}"),
        }
    }
}
