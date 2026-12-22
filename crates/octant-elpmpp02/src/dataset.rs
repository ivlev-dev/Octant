//! Validated ELP/MPP02 dataset and its public evaluation API.
//!
//! A container is a `format_version = 6` file with `term_schema = 9` and
//! `OCTBANK5` (`bank_version = 5`) multi-argument sections: `theory_id = 11`,
//! `frame = 4` (geocentric ecliptic J2000), `coordinate_system = 2` (LBR),
//! `units = 4` (arcsec + km), `time_scale = 1` (TDB), `time_unit = 2` (Julian
//! century), `arg_set = 2` (ELP/MPP02), and `param_set = 2` (LLR) or `3`
//! (DE405). All sections of one container share one calibration variant.
//!
//! Per coordinate (1 longitude, 2 latitude, 3 distance):
//!
//! * `series_id = 1`, `alpha = 0`: the main problem as a 4-argument
//!   (`arg_ids = [D, lp, l, F]`) bank with calibrated amplitudes; the distance
//!   bank is the cosine section (`kind = 3`);
//! * `series_id = 2..=5`, `alpha = 0..=3`: the perturbations grouped by time
//!   power as 13-argument (`arg_ids = 0..=12`) sine banks storing
//!   `A = sqrt(S² + C²)` and `B = atan2(C, S)`.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use octant_core::{Frame, JD_J2000, JulianDate, Tdb};
use octant_data::ids::{
    BankMode, CoordinateSystem, SeriesKind, TermSchema, TimeScale, TimeUnit, Units, arg_set,
    body_id, theory_id,
};
use octant_data::{
    Container, DataError, DataStore, FORMAT_VERSION_V6, SCHEMA6_BANK_VERSION, Schema6View, Verify,
};
use octant_series::{KernelSet, LIMIT};

use crate::EvalError;
use crate::eval::{self, Evaluation};
use crate::kernel::KernelKind;
use crate::model::{ARG_COUNT, DAYS_PER_JULIAN_CENTURY, Model, Variant};
use crate::series::{Plane, Series};

/// `theory_id` of ELP/MPP02.
pub const THEORY_ID: u16 = theory_id::ELP_MPP02;
/// `body_id` of the Moon.
pub const BODY_ID: u16 = body_id::MOON;
/// Reference frame of the theory: geocentric ecliptic J2000.
pub const FRAME: Frame = Frame::GeocentricEclipticJ2000;
/// Default bundled container file name (LLR variant).
pub const FILE_NAME: &str = "elpmpp02.octant";
/// File names produced by `cargo xtask elpmpp02 convert`.
pub const FILE_NAMES: [&str; 2] = ["elpmpp02-llr.octant", "elpmpp02-de405.octant"];
/// Environment variable that points at an explicit container file.
pub const FILE_ENV: &str = "OCTANT_ELPMPP02_FILE";

/// Minimum batch length for the `parallel` feature to spread work over a pool.
pub const PARALLEL_MIN_DATES: usize = 128;

/// Number of series ids (1 main + 4 perturbation time powers).
const SERIES_COUNT: u16 = 5;

/// Maximum number of sections for three coordinates and five series ids.
const MAX_SECTIONS: usize = 3 * 5;

/// A validated ELP/MPP02 dataset borrowing its container bytes.
pub struct Elpmpp02<'a> {
    container: Container<'a>,
    series: [Option<Series<'a>>; MAX_SECTIONS],
    /// Pre-expanded phase polynomials for every section, stored back to back.
    poly: Cow<'a, [f64]>,
    model: Model,
    variant: Variant,
    kernels: KernelKind,
    kernel: KernelSet,
    bound: ArgumentBound,
    validity: (f64, f64),
}

/// Conservative bound on `|phase|` over every term of a dataset.
///
/// Each plane holds the largest absolute `t^k` coefficient seen across all
/// terms; the bound at `t` is `sum_k plane[k] * |t|^k`, which dominates every
/// term phase by the triangle inequality.
#[derive(Clone, Copy, Debug)]
struct ArgumentBound {
    coefficients: [f64; 5],
}

impl ArgumentBound {
    fn update(&mut self, polynomials: &[f64], count: usize) {
        // The container parser already rejected non-finite amplitude and phase
        // planes, so every expanded coefficient is finite; a branchless
        // maximum lets the baseline compiler auto-vectorise the scan.
        for power in 0..5 {
            let plane = &polynomials[power * count..(power + 1) * count];
            let mut worst = 0.0_f64;
            let mut chunks = plane.chunks_exact(4);
            for chunk in chunks.by_ref() {
                let local = chunk[0]
                    .abs()
                    .max(chunk[1].abs())
                    .max(chunk[2].abs())
                    .max(chunk[3].abs());
                worst = worst.max(local);
            }
            for &value in chunks.remainder() {
                worst = worst.max(value.abs());
            }
            self.coefficients[power] = self.coefficients[power].max(worst);
        }
    }

    fn at(&self, t: f64) -> f64 {
        let t = t.abs();
        if t.is_nan() || self.coefficients.iter().any(|value| value.is_nan()) {
            return f64::NAN;
        }
        let mut bound = self.coefficients[4];
        bound = bound * t + self.coefficients[3];
        bound = bound * t + self.coefficients[2];
        bound = bound * t + self.coefficients[1];
        bound * t + self.coefficients[0]
    }
}

fn max_abs_centuries((start, end): (f64, f64)) -> f64 {
    let start = (start - JD_J2000) / DAYS_PER_JULIAN_CENTURY;
    let end = (end - JD_J2000) / DAYS_PER_JULIAN_CENTURY;
    start.abs().max(end.abs())
}

impl<'a> Elpmpp02<'a> {
    /// Parses and validates a complete ELP/MPP02 container payload.
    ///
    /// The chunked payload SHA-256 is verified (`Verify::Payload`).
    ///
    /// # Errors
    ///
    /// Returns [`DataError`] for a malformed container, checksum mismatch, a
    /// wrong theory/body/frame/units/time unit/argument set/parameter set, or a
    /// missing/invalid section layout.
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, DataError> {
        Self::from_bytes_with_verify(bytes, Verify::Payload)
    }

    /// Parses a container with an explicit verification mode.
    ///
    /// `Verify::HeaderOnly` performs structural and theory-level validation
    /// only; the payload digest is left to the caller (for example
    /// [`octant_data::Container::verify_payload`]).
    ///
    /// # Errors
    ///
    /// See [`Elpmpp02::from_bytes`].
    pub fn from_bytes_with_verify(bytes: &'a [u8], verify: Verify) -> Result<Self, DataError> {
        Self::build(Container::parse(bytes, verify)?)
    }

    /// Parses and validates a container from any [`DataStore`].
    ///
    /// # Errors
    ///
    /// See [`Elpmpp02::from_bytes`].
    pub fn from_store<S>(store: &'a S) -> Result<Self, DataError>
    where
        S: DataStore + ?Sized,
    {
        Self::from_bytes(store.as_bytes())
    }

    #[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
    pub(crate) fn from_container_with_cache(
        container: Container<'a>,
        cached: &'a CachedPolynomials,
    ) -> Result<Self, DataError> {
        let layout = Layout::parse(container)?;
        let kernels = KernelKind::select(cached.bound.at(max_abs_centuries(layout.validity)));
        Ok(Self {
            container: layout.container,
            series: layout.series,
            poly: Cow::Borrowed(&cached.poly),
            model: layout.model,
            variant: layout.variant,
            kernels,
            kernel: kernels.kernel(),
            bound: cached.bound,
            validity: layout.validity,
        })
    }

    fn build(container: Container<'a>) -> Result<Self, DataError> {
        let layout = Layout::parse(container)?;
        let cached = layout.expand()?;
        let kernels = KernelKind::select(cached.bound.at(max_abs_centuries(layout.validity)));
        Ok(Self {
            container: layout.container,
            series: layout.series,
            poly: Cow::Owned(cached.poly),
            model: layout.model,
            variant: layout.variant,
            kernels,
            kernel: kernels.kernel(),
            bound: cached.bound,
            validity: layout.validity,
        })
    }

    /// Returns the underlying container.
    #[must_use]
    pub fn container(&self) -> &Container<'a> {
        &self.container
    }

    /// Returns the calibration variant stored in the container.
    #[must_use]
    pub const fn variant(&self) -> Variant {
        self.variant
    }

    /// Returns the calibration variant name (`"llr"` or `"de405"`).
    #[must_use]
    pub const fn variant_name(&self) -> &'static str {
        self.variant.name()
    }

    /// Returns the validity interval stored in the container, TDB Julian dates.
    ///
    /// The converter publishes a conservative project window of
    /// `J2000 ± 4000` Julian years (`990545` … `3912545` JD); the official
    /// notice publishes no explicit validity interval.
    #[must_use]
    pub fn validity(&self) -> Option<(f64, f64)> {
        Some(self.validity)
    }

    /// Returns the number of sections (series) in the dataset.
    #[must_use]
    pub fn series_count(&self) -> usize {
        self.series.iter().flatten().count()
    }

    /// Returns the total number of terms.
    #[must_use]
    pub fn term_count(&self) -> usize {
        self.series.iter().flatten().map(Series::len).sum()
    }

    /// Returns the number of main-problem terms.
    #[must_use]
    pub fn main_terms(&self) -> usize {
        self.series
            .iter()
            .flatten()
            .filter(|series| series.series_id == 1)
            .map(Series::len)
            .sum()
    }

    /// Returns the number of perturbation terms.
    #[must_use]
    pub fn perturbation_terms(&self) -> usize {
        self.series
            .iter()
            .flatten()
            .filter(|series| series.series_id != 1)
            .map(Series::len)
            .sum()
    }

    /// Returns the name of the `sin`/`cos` kernel selected at load time.
    #[must_use]
    pub fn kernel_name(&self) -> &'static str {
        self.kernel.strategy().name()
    }

    /// Returns the width of the load-time selected kernel.
    #[must_use]
    pub fn kernel_width(&self) -> usize {
        self.kernel.strategy().width()
    }

    /// Evaluates the geocentric spherical state in the J2000 ecliptic frame.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::OutOfRange`] when `time` is outside the validity
    /// interval; use [`Elpmpp02::extrapolate`] for an explicit opt-out.
    pub fn state(&self, time: JulianDate<Tdb>) -> Result<crate::LunarState, EvalError> {
        self.check(time)?;
        Ok(self.state_unchecked(time))
    }

    /// Evaluates the geocentric Cartesian state in the J2000 ecliptic frame.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::OutOfRange`] when `time` is outside the validity
    /// interval; use [`Elpmpp02::extrapolate`] for an explicit opt-out.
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
    /// before any output is written.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::LengthMismatch`] when the slices differ in length,
    /// or [`EvalError::OutOfRange`] for the first date outside the validity
    /// interval.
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
    #[must_use]
    pub fn extrapolate(&self) -> Extrapolating<'_> {
        Extrapolating { dataset: self }
    }

    /// Evaluates the Cartesian state with an explicit kernel.
    ///
    /// Only available with the `bench-kernels` measurement feature.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::OutOfRange`] like [`Elpmpp02::state_cartesian`].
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
    pub(crate) fn series_internal(&self) -> impl Iterator<Item = &Series<'a>> {
        self.series.iter().flatten()
    }

    #[inline]
    pub(crate) fn polynomials(&self, series: &Series<'a>) -> &[f64] {
        let start = series.poly_offset;
        &self.poly[start..start + 5 * series.len()]
    }

    #[inline]
    pub(crate) fn model(&self) -> &Model {
        &self.model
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

/// Pre-expanded phase coefficients and their argument bound.
///
/// Owned by [`Elpmpp02::from_bytes`] (via `Cow::Owned`) and cached inside
/// [`crate::File`] so repeated `File::dataset` calls borrow the same block
/// without allocating.
pub(crate) struct CachedPolynomials {
    poly: Vec<f64>,
    bound: ArgumentBound,
}

/// Validates a container and expands its phase polynomials.
///
/// Used by the file loader to populate its coefficient cache; the returned
/// block is then borrowed by repeated `File::dataset` calls.
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub(crate) fn prepare_cached(container: Container<'_>) -> Result<CachedPolynomials, DataError> {
    let layout = Layout::parse(container)?;
    layout.expand()
}

/// Validated section metadata with pre-expanded phase offsets, before the
/// coefficient buffer itself is filled.
struct Layout<'a> {
    container: Container<'a>,
    series: [Option<Series<'a>>; MAX_SECTIONS],
    variant: Variant,
    model: Model,
    validity: (f64, f64),
    total_coefficients: usize,
}

impl<'a> Layout<'a> {
    fn parse(container: Container<'a>) -> Result<Self, DataError> {
        let header = container.header();
        if header.format_version != FORMAT_VERSION_V6 {
            return Err(DataError::UnsupportedVersion {
                found: header.format_version,
                supported: FORMAT_VERSION_V6,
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

        // First pass: validate every section and count the terms so the
        // coefficient block and series table can be allocated exactly once.
        let mut variant: Option<Variant> = None;
        let mut main_seen = [false; 4];
        let mut seen = [[false; 6]; 4];
        let mut total_terms = 0_usize;

        for section in container.sections_for_body(BODY_ID) {
            validate_section(&section)?;
            let variant_here = Variant::from_param_set(section.param_set).ok_or(
                DataError::UnsupportedParamSet {
                    found: section.param_set,
                },
            )?;
            match variant {
                None => variant = Some(variant_here),
                Some(existing) if existing != variant_here => {
                    return Err(DataError::InvalidSection);
                }
                Some(_) => {}
            }
            let series_id =
                u16::try_from(section.series_id).map_err(|_| DataError::InvalidSection)?;
            if !(1..=SERIES_COUNT).contains(&series_id) {
                return Err(DataError::InvalidSection);
            }
            let coordinate = usize::from(section.coordinate);
            if coordinate == 0 || coordinate > 3 {
                return Err(DataError::BadCoordinate {
                    found: section.coordinate,
                });
            }
            if seen[coordinate][usize::from(series_id)] {
                return Err(DataError::InvalidSection);
            }
            seen[coordinate][usize::from(series_id)] = true;

            let bank = section.schema6_bank()?;
            if bank.revision() != SCHEMA6_BANK_VERSION {
                return Err(DataError::UnsupportedBankVersion {
                    found: bank.revision(),
                });
            }
            let Schema6View::MultiArg(view) = bank.view() else {
                return Err(DataError::InvalidSection);
            };
            let arg_count = usize::from(section.arg_count);
            let arg_ids = argument_ids(&section, arg_count)?;
            if series_id == 1 {
                validate_main(&section, &view, arg_count, &arg_ids)?;
                main_seen[coordinate] = true;
            } else {
                validate_perturbation(&section, &view, arg_count, series_id, &arg_ids)?;
            }
            total_terms = total_terms
                .checked_add(view.len())
                .ok_or(DataError::InvalidSection)?;
        }

        if !main_seen[1..].iter().all(|seen| *seen) {
            return Err(DataError::InvalidSection);
        }
        let variant = variant.ok_or(DataError::MissingBody { body_id: BODY_ID })?;
        let model = Model::new(variant);
        let total_coefficients = total_terms
            .checked_mul(5)
            .ok_or(DataError::InvalidSection)?;

        // Second pass: record each section's amplitude plane and the offset
        // of its five coefficient planes in the flat coefficient block.
        let mut series: [Option<Series<'a>>; MAX_SECTIONS] = core::array::from_fn(|_| None);
        let mut offset = 0_usize;
        for (slot_index, section) in container.sections_for_body(BODY_ID).enumerate() {
            let bank = section.schema6_bank()?;
            let Schema6View::MultiArg(view) = bank.view() else {
                return Err(DataError::InvalidSection);
            };
            let series_id =
                u16::try_from(section.series_id).map_err(|_| DataError::InvalidSection)?;
            let count = view.len();
            let Some(slot) = series.get_mut(slot_index) else {
                return Err(DataError::InvalidSection);
            };
            *slot = Some(Series::new(
                series_id,
                section.coordinate,
                section.alpha,
                section.kind == SeriesKind::MultiArgCosine.id(),
                count,
                offset,
                Plane::from_array(view.amplitude_plane()),
            ));
            offset = offset
                .checked_add(5 * count)
                .ok_or(DataError::InvalidSection)?;
        }
        debug_assert_eq!(offset, total_coefficients);
        Ok(Self {
            container,
            series,
            variant,
            model,
            validity,
            total_coefficients,
        })
    }

    fn expand(&self) -> Result<CachedPolynomials, DataError> {
        let mut poly = alloc::vec![0.0_f64; self.total_coefficients];
        let mut bound = ArgumentBound {
            coefficients: [0.0; 5],
        };
        let mut offset = 0_usize;
        for section in self.container.sections_for_body(BODY_ID) {
            let bank = section.schema6_bank()?;
            let Schema6View::MultiArg(view) = bank.view() else {
                return Err(DataError::InvalidSection);
            };
            let arg_count = usize::from(section.arg_count);
            let arg_ids = argument_ids(&section, arg_count)?;
            let count = view.len();
            let end = offset + 5 * count;
            expand_phase_polynomials(
                &mut poly[offset..end],
                &view,
                &arg_ids,
                arg_count,
                count,
                &self.model,
            );
            bound.update(&poly[offset..end], count);
            offset = end;
        }
        Ok(CachedPolynomials { poly, bound })
    }
}

impl Clone for Elpmpp02<'_> {
    fn clone(&self) -> Self {
        Self {
            container: self.container,
            series: self.series.clone(),
            poly: self.poly.clone(),
            model: self.model,
            variant: self.variant,
            kernels: self.kernels,
            kernel: self.kernel,
            bound: self.bound,
            validity: self.validity,
        }
    }
}

impl core::fmt::Debug for Elpmpp02<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Elpmpp02")
            .field("variant", &self.variant)
            .field("series", &self.series.iter().flatten().count())
            .field("terms", &self.term_count())
            .field("kernel", &self.kernels.name())
            .field("validity", &self.validity)
            .finish_non_exhaustive()
    }
}

/// Extrapolating evaluator: skips the validity check.
///
/// Obtained from [`Elpmpp02::extrapolate`]. It borrows the dataset and
/// evaluates any finite date; the per-state argument bound check still
/// protects the polynomial kernel by switching to the reference path when
/// needed.
#[derive(Clone, Copy)]
pub struct Extrapolating<'a> {
    dataset: &'a Elpmpp02<'a>,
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

/// Fortran `READFILE` argument-addition order in the canonical basis.
///
/// `ELPMPP02.for` accumulates the Delaunay multipliers in `(D, F, l, l')`
/// order and then the planets and `zeta`; canonical `arg_ids` order is
/// `(D, l', l, F)` for the first four, so the same rounding order is
/// `[0, 3, 2, 1, 4, ...]`.
const FORTRAN_ARG_ORDER: [u8; ARG_COUNT] = [0, 3, 2, 1, 4, 5, 6, 7, 8, 9, 10, 11, 12];

/// Expands one section's `B + sum_j m_j * arg_j(t)` phase into five `f64`
/// coefficient planes (`t^0..=t^4`), in the Fortran accumulation order.
fn expand_phase_polynomials(
    out: &mut [f64],
    view: &octant_data::MultiArgView<'_>,
    arg_ids: &[u8; ARG_COUNT],
    arg_count: usize,
    count: usize,
    model: &Model,
) {
    if count == 0 {
        return;
    }
    let phases = view.phase_plane();
    if !phases.is_zero() {
        match phases.as_slice() {
            Some(slice) => out[..count].copy_from_slice(slice),
            None => {
                for (slot, value) in out[..count].iter_mut().zip(phases.iter()) {
                    *slot = value;
                }
            }
        }
    }
    let multipliers = view.multiplier_plane();
    let fast = multipliers.as_slice();
    for &canonical in &FORTRAN_ARG_ORDER {
        let Some(position) = arg_ids[..arg_count].iter().position(|&id| id == canonical) else {
            continue;
        };
        let coeffs = &model.argument_poly[usize::from(canonical)];
        if let Some(row) = fast.map(|all| &all[position * count..(position + 1) * count]) {
            for power in 0..5 {
                let coefficient = coeffs[power];
                if coefficient == 0.0 {
                    continue;
                }
                let plane = &mut out[power * count..(power + 1) * count];
                for (slot, &multiplier) in plane.iter_mut().zip(row) {
                    *slot += f64::from(multiplier) * coefficient;
                }
            }
        } else {
            let row_start = position * count;
            for index in 0..count {
                let multiplier = f64::from(multipliers.get(row_start + index).unwrap_or(0));
                if multiplier == 0.0 {
                    continue;
                }
                for power in 0..5 {
                    let coefficient = coeffs[power];
                    if coefficient != 0.0 {
                        out[power * count + index] += multiplier * coefficient;
                    }
                }
            }
        }
    }
}

/// Common theory-level checks for every section.
fn validate_section(section: &octant_data::Section<'_>) -> Result<(), DataError> {
    if section.frame != FRAME.id() || section.frame_scheme != 0 {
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
    if section.arg_set != arg_set::ELP_MPP02 {
        return Err(DataError::UnsupportedArgSet {
            found: section.arg_set,
        });
    }
    if Variant::from_param_set(section.param_set).is_none() {
        return Err(DataError::UnsupportedParamSet {
            found: section.param_set,
        });
    }
    if section.term_schema != TermSchema::UniversalV6.id() {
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
    if section.bank_mode() != Some(BankMode::MultiArg) {
        return Err(DataError::BadBankMode {
            found: u8::try_from(section.bank_mode_id()).unwrap_or(u8::MAX),
        });
    }
    if section.alpha > 3 {
        return Err(DataError::InvalidSection);
    }
    if section.coef_count != 0
        || section.cal.count != 0
        || section.cal.kind != 0
        || section.has_period
        || section.arg_max_power != 4
    {
        return Err(DataError::InvalidSection);
    }
    Ok(())
}

fn argument_ids(
    section: &octant_data::Section<'_>,
    arg_count: usize,
) -> Result<[u8; ARG_COUNT], DataError> {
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

fn validate_main(
    section: &octant_data::Section<'_>,
    view: &octant_data::MultiArgView<'_>,
    arg_count: usize,
    arg_ids: &[u8; ARG_COUNT],
) -> Result<(), DataError> {
    if arg_count != 4 || arg_ids[..4] != [0, 1, 2, 3] {
        return Err(DataError::InvalidSection);
    }
    if section.alpha != 0 {
        return Err(DataError::InvalidSection);
    }
    let cosine = section.kind == SeriesKind::MultiArgCosine.id();
    if cosine != (section.coordinate == 3) {
        return Err(DataError::InvalidSection);
    }
    if usize::from(view.arg_count()) != arg_count
        || view.phase_plane().len() != view.len()
        || view.amplitude_plane().len() != view.len()
        || view.is_empty()
        || view.len()
            != usize::try_from(section.term_count).map_err(|_| DataError::InvalidSection)?
    {
        return Err(DataError::InvalidSection);
    }
    Ok(())
}

fn validate_perturbation(
    section: &octant_data::Section<'_>,
    view: &octant_data::MultiArgView<'_>,
    arg_count: usize,
    series_id: u16,
    arg_ids: &[u8; ARG_COUNT],
) -> Result<(), DataError> {
    if arg_count != 13
        || !arg_ids
            .iter()
            .enumerate()
            .all(|(i, &id)| usize::from(id) == i)
    {
        return Err(DataError::InvalidSection);
    }
    if section.alpha != u8::try_from(series_id - 2).unwrap_or(u8::MAX) {
        return Err(DataError::InvalidSection);
    }
    if section.kind != SeriesKind::Sine.id() {
        return Err(DataError::UnsupportedSeriesKind {
            found: section.kind,
        });
    }
    if view.phase_plane().is_zero() {
        return Err(DataError::InvalidSection);
    }
    if usize::from(view.arg_count()) != arg_count
        || view.phase_plane().len() != view.len()
        || view.amplitude_plane().len() != view.len()
        || view.is_empty()
        || view.len()
            != usize::try_from(section.term_count).map_err(|_| DataError::InvalidSection)?
    {
        return Err(DataError::InvalidSection);
    }
    Ok(())
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    #[test]
    fn variant_ids_round_trip() {
        for variant in Variant::ALL {
            assert_eq!(Variant::from_param_set(variant.param_set()), Some(variant));
        }
        assert_eq!(Variant::from_param_set(4), None);
    }
}
