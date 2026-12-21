//! The validated planetary dataset and its evaluation API.
//!
//! A container is a format-version-5 file with one `term_schema = 8`
//! universal analytical (`OCTBANK4`, `bank_version = 4`) section per
//! `(body, coordinate, alpha)`: `theory_id` 6..9, `frame = 1` (heliocentric
//! ecliptic J2000), `coordinate_system = 3` (elliptic elements),
//! `units = 2` (au, rad, dimensionless), `time_scale = 1` (TDB),
//! `time_unit = 1` (Julian millennium), `bank_mode = 1` (linear terms with a
//! shared argument table), `arg_set`/`param_set` matching the theory and
//! `series_id = 0`. Every section of a body must reference the same body-level
//! `(φ0, φ1)` table. Revision-3 banks may store interleaved `[S, C]` pair
//! planes, logical zero `S`/`C` planes or separate planes, always with `u16`
//! term indices.
//!
//! Construction decodes the sections, reads the body argument table and the
//! per-term `u16` indices zero-copy and takes the validity window **from the
//! sections**; [`crate::Theory`] keeps the documented calendar-year window and
//! is used as a cross-check.

use alloc::vec::Vec;

use octant_core::{Cartesian, JulianDate, State, Tdb};
use octant_data::ids::{
    BankMode, CoordinateSystem, TermSchema, TimeScale, TimeUnit, Units, arg_set, param_set,
};
use octant_data::{
    Container, DataError, DataStore, F64Array, FORMAT_VERSION_V5, MAX_SHARED_ARGUMENTS,
    SCHEMA6_BANK_VERSION, Schema6View, Verify,
};
use octant_series::{FourDateTrig, KernelSet};

use crate::error::EvalError;
use crate::eval::{self, Elements};
use crate::kernel::KernelKind;
use crate::series::{ArgumentTable, BodyData, LANES, SectionData};
use crate::theory::{Body, Theory};

/// Container file names, one per theory.
pub const FILE_NAMES: [&str; 4] = [
    "vsop2013.octant",
    "vsop2010.octant",
    "top2013.octant",
    "top2010.octant",
];

/// Environment variable that points at an explicit container.
pub const FILE_ENV: &str = "OCTANT_PLANETARY_FILE";

/// Minimum batch length for the `parallel` feature to use a rayon pool.
pub const PARALLEL_MIN_DATES: usize = 128;

/// Sizes the global rayon pool to physical cores on the first library use.
///
/// Respects `RAYON_NUM_THREADS` and an already-initialized application pool.
#[cfg(feature = "parallel")]
fn ensure_parallel_pool() {
    use std::sync::Once;

    static INIT: Once = Once::new();
    INIT.call_once(|| {
        if let Some(threads) = octant_data::parallel::rayon_thread_limit() {
            let _ = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build_global();
        }
    });
}

/// Largest `|t|` of any documented validity window, in Julian millennia.
///
/// VSOP2013/TOP2013 are documented for the calendar years -4000..+8000, i.e.
/// `|t| <= 6.0`; the bound is used to prove that the polynomial reduction never
/// sees an argument beyond its documented range.
const MAX_ABS_T: f64 = 6.0;
/// Arguments per task in the default parallel four-date table fill.
#[cfg(feature = "parallel")]
const DEFAULT_FILL_CHUNK: usize = 4096;
/// Finer argument chunk used when a caller forces the parallel shared batch on
/// a shorter series ([`Planetary::state_batch_parallel`]); balances small
/// bodies across the pool and shortens each task.
#[cfg(feature = "parallel")]
const FORCED_FILL_CHUNK: usize = 512;
/// Tolerance when comparing the stored window with the documented interval,
/// allowing for published theory window rounding/mismatch.
const WINDOW_TOLERANCE_DAYS: f64 = 400.0;

/// How a dataset evaluates its series.
///
/// Both strategies return bit-identical elements and states because
/// [`KernelKind::sin_cos`] is lane 0 of [`KernelKind::sin_cos4`] for every
/// kernel; `Dense` exists as the independent reference path used by the tests
/// and diagnostics.
///
/// The enum is `#[non_exhaustive]`: future strategies can be added without a
/// breaking release. Match with a wildcard arm.
///
/// # Examples
///
/// ```
/// use octant_planetary::Strategy;
///
/// assert_eq!(Strategy::Shared, Strategy::Shared);
/// assert_ne!(Strategy::Shared, Strategy::Dense);
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strategy {
    /// Evaluate `sin`/`cos` once per distinct argument and gather the value for
    /// every term. This is the default and the faster path.
    Shared,
    /// Evaluate four consecutive terms per call, reading the phase planes
    /// sequentially. Slower; used as the reference implementation in tests.
    Dense,
}

/// Scratch buffers reused across evaluations.
///
/// The shared strategy writes the distinct-argument `sin`/`cos` table into
/// these buffers; the batch entry points also keep the four-date blocked
/// phase and `sin`/`cos` tables here. One workspace belongs to one thread at a
/// time (`&mut Workspace` serialises access; it is not internally
/// synchronised). The parallel shared path keeps one argument table in the
/// calling thread's workspace and shares it read-only with the pool's section
/// workers. With `std`, [`Planetary::state`], [`Planetary::elements`] and the
/// batch entry points use a thread-local workspace internally and allocate
/// nothing after the first call on that thread. Without `std`, pass a
/// caller-owned workspace to [`Planetary::state_with`],
/// [`Planetary::elements_with`] or [`Planetary::states_for_bodies_at_with`] to
/// avoid allocating per call.
///
/// # Examples
///
/// ```
/// use octant_planetary::Workspace;
///
/// let workspace = Workspace::new();
/// assert_eq!(workspace.capacity(), 0);
/// ```
#[derive(Clone, Debug, Default)]
pub struct Workspace {
    sin: Vec<f64>,
    cos: Vec<f64>,
    /// Interleaved `(sin, cos)` pairs of the shared argument table, so the
    /// gather in the term loop touches one plane and one bounds check.
    trig: Vec<[f64; 2]>,
    /// Phase buffer fed to the batch `sin`/`cos` kernel.
    phases: Vec<f64>,
    /// Four-date phase buffer laid out as `[argument][date]`.
    phases4: Vec<f64>,
    /// Four-date interleaved `[sin(d0..d3), cos(d0..d3)]` rows, one per
    /// distinct argument, so the blocked term pass reads each argument once.
    trig4: Vec<FourDateTrig>,
    /// Per-section four-date sums for the parallel blocked path.
    #[cfg(feature = "parallel")]
    section_sums: Vec<[f64; 4]>,
}

impl Workspace {
    /// Creates an empty workspace.
    ///
    /// Allocation-free; the buffer is sized on the first evaluation.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            sin: Vec::new(),
            cos: Vec::new(),
            trig: Vec::new(),
            phases: Vec::new(),
            phases4: Vec::new(),
            trig4: Vec::new(),
            #[cfg(feature = "parallel")]
            section_sums: Vec::new(),
        }
    }

    /// Creates a workspace with room for `arguments` distinct arguments.
    #[must_use]
    pub fn with_capacity(arguments: usize) -> Self {
        let mut workspace = Self {
            sin: Vec::with_capacity(arguments),
            cos: Vec::with_capacity(arguments),
            trig: Vec::with_capacity(arguments),
            phases: Vec::with_capacity(arguments),
            phases4: Vec::with_capacity(arguments.saturating_mul(4)),
            trig4: Vec::with_capacity(arguments),
            #[cfg(feature = "parallel")]
            section_sums: Vec::new(),
        };
        workspace.ensure(arguments);
        workspace.ensure_4dates(arguments);
        workspace
    }

    /// Number of argument slots currently allocated.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.sin.len().max(self.cos.len())
    }

    fn ensure(&mut self, arguments: usize) {
        if self.sin.len() < arguments {
            self.sin.resize(arguments, 0.0);
            self.cos.resize(arguments, 0.0);
            self.trig.resize(arguments, [0.0; 2]);
            self.phases.resize(arguments, 0.0);
        }
    }

    fn ensure_4dates(&mut self, arguments: usize) {
        let phases = arguments.saturating_mul(4);
        if self.trig4.len() < arguments {
            self.trig4.resize(arguments, FourDateTrig::zero());
        }
        if self.phases4.len() < phases {
            self.phases4.resize(phases, 0.0);
        }
    }

    #[cfg(feature = "parallel")]
    fn ensure_section_sums(&mut self, sections: usize) {
        if self.section_sums.len() < sections {
            self.section_sums.resize(sections, [0.0; 4]);
        }
    }
}

// Per-thread scratch buffer for the allocation-free calls.
//
// `state()`, `elements()` and the batch methods reuse it, so a call allocates
// nothing after the first call on that thread. Dense or date-block rayon tasks
// each get their own thread-local workspace, likewise reused across calls; the
// shared parallel path keeps the four-date table on the calling thread and
// lends it to section workers read-only.
#[cfg(feature = "std")]
std::thread_local! {
    static SCRATCH: core::cell::RefCell<Workspace> =
        const { core::cell::RefCell::new(Workspace::new()) };
}

/// A validated planetary dataset borrowing its container bytes.
///
/// Construction parses and checks the container (including the checksum for
/// [`Planetary::from_bytes`]), validates every section against the theory
/// universal v4 analytical layout, checks that each body's stored validity window
/// agrees with [`Theory::validity_jd`] within 400 days, and selects the
/// `sin`/`cos` kernel once. The dataset is immutable after construction, so a
/// shared reference can be evaluated from multiple threads; per-call scratch
/// buffers are thread-local with `std` or supplied by the caller via
/// [`Workspace`]. See the crate-level documentation for units, errors, batch
/// and extrapolation contracts.
///
/// # Examples
///
/// ```no_run
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # #[cfg(all(feature = "std", feature = "mmap"))]
/// # {
/// use octant_core::{JulianDate, Tdb};
/// use octant_planetary::{Body, File, Theory};
///
/// let file = File::open_from_env(Theory::Vsop2013)?;
/// let dataset = file.dataset()?;
/// assert_eq!(dataset.theory(), Theory::Vsop2013);
/// let _state = dataset.state(Body::Jupiter, JulianDate::<Tdb>::J2000)?;
/// # }
/// # Ok(())
/// # }
/// ```
pub struct Planetary<'a> {
    container: Container<'a>,
    theory: Theory,
    bodies: Vec<BodyData<'a>>,
    kernel: KernelKind,
    /// The resolved kernel: dispatching once per dataset instead of per call is
    /// what keeps the hot loop free of `is_x86_feature_detected!` checks.
    kernels: KernelSet,
    /// Independent variable of the term banks, read from the sections.
    time_unit: TimeUnit,
    strategy: Strategy,
}

impl<'a> Planetary<'a> {
    /// Parses and validates a complete container payload.
    ///
    /// The payload SHA-256 (`bytes[128..]`) is verified as part of the parse.
    /// The stored validity window is checked at runtime against the documented
    /// [`Theory::validity_jd`] window with a tolerance of 400 days; a mismatch
    /// is reported as [`DataError::TheoryWindowMismatch`]. The container parser
    /// itself rejects a non-finite or inverted section window as
    /// [`DataError::InvalidSection`]; the builder repeats that check
    /// defensively with [`DataError::InvalidValidity`].
    ///
    /// # Errors
    ///
    /// Returns [`DataError`] for:
    ///
    /// * a malformed container, bad header/section/bank layout or
    ///   [`DataError::ChecksumMismatch`];
    /// * a theory outside VSOP2013/VSOP2010/TOP2013/TOP2010
    ///   ([`DataError::UnsupportedTheory`]);
    /// * a section whose frame, coordinate system, units, time scale, time
    ///   unit, term schema, bank mode, argument set or parameter set does not
    ///   match the theory universal v4 linear-shared layout;
    /// * a missing or unknown body ([`DataError::UnsupportedBody`]), a body
    ///   absent from a TOP container, or inconsistent/duplicated sections;
    /// * a stored validity window that is outside the 400-day tolerance of the
    ///   documented theory window ([`DataError::TheoryWindowMismatch`]) or a
    ///   non-finite/inverted window.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(all(feature = "std", feature = "mmap"))]
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # {
    /// use octant_core::{JulianDate, Tdb};
    /// use octant_planetary::{Body, File, Theory};
    ///
    /// let file = File::open_from_env(Theory::Vsop2013)?;
    /// let dataset = file.dataset()?;
    /// let state = dataset.state(Body::Mars, JulianDate::<Tdb>::J2000)?;
    /// assert!(state.position.x.is_finite());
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
    /// See [`Planetary::from_bytes`].
    pub fn from_store<S>(store: &'a S) -> Result<Self, DataError>
    where
        S: DataStore + ?Sized,
    {
        Self::from_bytes(store.as_bytes())
    }

    /// Parses a container whose payload checksum is already verified.
    ///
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
        let format_version = container.header().format_version;
        if format_version != FORMAT_VERSION_V5 {
            return Err(DataError::UnsupportedVersion {
                found: format_version,
                supported: FORMAT_VERSION_V5,
            });
        }
        let theory =
            Theory::from_id(container.header().theory_id).ok_or(DataError::UnsupportedTheory {
                found: container.header().theory_id,
            })?;

        let mut bodies: Vec<BodyData<'a>> = Vec::with_capacity(theory.bodies().len());
        let mut max_argument = 0.0_f64;
        // True once the current body took its argument table from its first
        // bank; every later section of the body must reference the same table.
        let mut shared_table = false;
        let mut time_unit: Option<TimeUnit> = None;

        for section in container.sections() {
            validate_section(&section, theory)?;
            let unit = section.time_unit().ok_or(DataError::BadTimeUnit {
                found: section.time_unit_id(),
            })?;
            match time_unit {
                None => time_unit = Some(unit),
                Some(previous) if previous != unit => {
                    return Err(DataError::BadTimeUnit {
                        found: section.time_unit_id(),
                    });
                }
                Some(_) => {}
            }
            let body = Body::from_id(section.body_id).ok_or(DataError::UnsupportedBody {
                found: section.body_id,
            })?;
            if !theory.bodies().contains(&body) {
                return Err(DataError::UnsupportedBody {
                    found: section.body_id,
                });
            }
            if bodies.last().map(|data: &BodyData<'_>| data.body) != Some(body) {
                bodies.push(BodyData {
                    body,
                    rgm: body.rgm(theory),
                    arguments: ArgumentTable {
                        phase0: F64Array::new(&[]),
                        phase1: F64Array::new(&[]),
                    },
                    sections: Vec::with_capacity(
                        container.sections_for_body(section.body_id).count(),
                    ),
                    validity: (section.validity_start, section.validity_end),
                });
                shared_table = false;
            }
            let data = bodies.last_mut().ok_or(DataError::InvalidSection)?;
            if data.validity != (section.validity_start, section.validity_end) {
                return Err(DataError::InconsistentValidity {
                    body_id: section.body_id,
                });
            }

            let bank = section.schema6_bank()?;
            if bank.revision() != SCHEMA6_BANK_VERSION {
                return Err(DataError::UnsupportedBankVersion {
                    found: bank.revision(),
                });
            }
            let Schema6View::Linear(view) = bank.view() else {
                return Err(DataError::UnsupportedTermSchema {
                    found: section.term_schema,
                });
            };
            if !view.has_shared_table() {
                return Err(DataError::BadBankMode {
                    found: u8::try_from(section.bank_mode_id()).unwrap_or(u8::MAX),
                });
            }
            let phase0 = view.phase0_plane();
            let phase1 = view.phase1_plane();
            let arguments = view.argument_count();
            if arguments == 0
                || arguments > MAX_SHARED_ARGUMENTS
                || phase0.len() != arguments
                || phase1.len() != arguments
            {
                return Err(DataError::InvalidSection);
            }
            if shared_table {
                if arguments != data.arguments.len() {
                    return Err(DataError::InvalidSection);
                }
            } else {
                if let (Some(p0), Some(p1)) = (phase0.as_slice(), phase1.as_slice()) {
                    for (&p0, &p1) in p0.iter().take(arguments).zip(p1.iter().take(arguments)) {
                        max_argument = max_argument.max(p0.abs() + p1.abs() * MAX_ABS_T);
                    }
                } else {
                    for index in 0..arguments {
                        let p0 = phase0.get(index).unwrap_or(0.0);
                        let p1 = phase1.get(index).unwrap_or(0.0);
                        max_argument = max_argument.max(p0.abs() + p1.abs() * MAX_ABS_T);
                    }
                }
                data.arguments = ArgumentTable { phase0, phase1 };
                shared_table = true;
            }
            let index = view.index_plane().ok_or(DataError::InvalidSection)?;
            let pair = if view.is_interleaved_sc() {
                Some(view.pair_plane().ok_or(DataError::InvalidSection)?)
            } else {
                None
            };
            let terms = view.len();
            if index.len() != terms {
                return Err(DataError::InvalidSection);
            }
            data.sections.push(SectionData::new(
                section.coordinate,
                section.alpha,
                index,
                view.sine_plane(),
                view.cosine_plane(),
                pair,
                arguments,
            )?);
        }
        let time_unit = time_unit.ok_or(DataError::InvalidSection)?;

        for data in &bodies {
            let (stored_start, stored_end) = data.validity;
            if !stored_start.is_finite() || !stored_end.is_finite() || stored_start > stored_end {
                return Err(DataError::InvalidValidity {
                    body_id: data.body.id(),
                });
            }
            let (start, end) = theory.validity_jd(data.body);
            // Tolerance for published theory window rounding/mismatch.
            if (stored_start - start).abs() > WINDOW_TOLERANCE_DAYS
                || (stored_end - end).abs() > WINDOW_TOLERANCE_DAYS
            {
                return Err(DataError::TheoryWindowMismatch {
                    body_id: data.body.id(),
                });
            }
        }

        let kernel = KernelKind::select(max_argument);
        let kernels = kernel.kernels();
        Ok(Self {
            container,
            theory,
            bodies,
            kernel,
            kernels,
            time_unit,
            strategy: Strategy::Shared,
        })
    }

    /// The theory of this dataset.
    #[must_use]
    pub const fn theory(&self) -> Theory {
        self.theory
    }

    /// The independent variable of the term banks.
    ///
    /// Planetary containers store Julian millennia (`T = (JD - 2451545) /
    /// 365250`); a section in any other unit is rejected at load time.
    #[must_use]
    pub const fn time_unit(&self) -> TimeUnit {
        self.time_unit
    }

    /// The underlying container view.
    #[must_use]
    pub const fn container(&self) -> &Container<'a> {
        &self.container
    }

    /// Bodies present in the container, in canonical order.
    #[must_use]
    pub fn bodies(&self) -> Vec<Body> {
        self.bodies.iter().map(|data| data.body).collect()
    }

    /// True when the theory in this container has `body`.
    #[must_use]
    pub fn has(&self, body: Body) -> bool {
        self.bodies.iter().any(|data| data.body == body)
    }

    /// Validity window of `body` in JD (TDB), as stored in the sections.
    ///
    /// Returns `None` when the theory in this container does not carry `body`
    /// (for example Mercury in a TOP container). The window is the one stored
    /// in the container; [`Theory::validity_jd`] is the documented cross-check.
    /// This matches the `validity() -> Option<(f64, f64)>` contract of the other
    /// theories, except that the planetary dataset has several bodies and
    /// therefore takes `body` as an argument.
    #[must_use]
    pub fn validity(&self, body: Body) -> Option<(f64, f64)> {
        self.body(body).map(|data| data.validity)
    }

    /// Returns a borrowed view that evaluates outside the validity window on
    /// purpose.
    ///
    /// The returned [`Extrapolating`] borrows the dataset (no owned copy is
    /// created), keeps the selected kernel and strategy, and mirrors the
    /// evaluation API (`elements`, `state`, `state_with`, `state_xyz`,
    /// `state_icrf`, the batch/matrix methods) while skipping only
    /// [`EvalError::OutOfRange`]; `UnsupportedBody`, `LengthMismatch` and
    /// `Degenerate` are still reported. The caller owns the accuracy risk.
    /// This is the same borrowed-view contract as `Dataset::extrapolate()` in
    /// `octant-vsop87` and `Elp82b::extrapolate()` in `octant-elp2000`.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(all(feature = "std", feature = "mmap"))]
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # {
    /// use octant_core::{JulianDate, Tdb};
    /// use octant_planetary::{Body, File, Theory};
    ///
    /// let file = File::open_from_env(Theory::Vsop2013)?;
    /// let dataset = file.dataset()?;
    /// let (start, _) = dataset.validity(Body::Mercury).expect("Mercury");
    /// let outside = JulianDate::<Tdb>::from_jd(start - 10.0)?;
    /// assert!(dataset.state(Body::Mercury, outside).is_err());
    ///
    /// let extrapolating = dataset.extrapolate();
    /// assert!(extrapolating.state(Body::Mercury, outside).is_ok());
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

    /// The evaluation strategy.
    #[must_use]
    pub const fn strategy(&self) -> Strategy {
        self.strategy
    }

    /// Selects the evaluation strategy.
    pub fn set_strategy(&mut self, strategy: Strategy) {
        self.strategy = strategy;
    }

    /// The sine/cosine kernel tier in use.
    #[must_use]
    pub const fn kernel(&self) -> KernelKind {
        self.kernel
    }

    /// Name of the **resolved** kernel (`avx2`, `sse4.1`, `scalar`, `reference`).
    ///
    /// Unlike [`Planetary::kernel`], which names the tier, this reports what the
    /// CPU actually runs, so a diagnostic cannot claim 256-bit code on a machine
    /// that only has SSE4.1: both AVX2 and SSE4.1 tiers resolve to the
    /// [`KernelKind::Avx2`] tier, and this method distinguishes them.
    #[must_use]
    pub fn kernel_name(&self) -> &'static str {
        self.kernels.name()
    }

    /// Number of arguments one `sin_cos4` call evaluates for the resolved
    /// kernel: `4` for AVX2, `2` for SSE4.1, `1` for scalar/reference.
    #[must_use]
    pub fn kernel_width(&self) -> usize {
        self.kernels.strategy().width()
    }

    /// Total number of stored terms.
    #[must_use]
    pub fn term_count(&self) -> usize {
        self.bodies.iter().map(BodyData::term_count).sum()
    }

    /// Number of terms of one body.
    #[must_use]
    pub fn term_count_of(&self, body: Body) -> Option<usize> {
        self.body(body).map(BodyData::term_count)
    }

    /// Number of distinct arguments over all bodies (the sharing denominator).
    #[must_use]
    pub fn argument_count(&self) -> usize {
        self.bodies.iter().map(|data| data.arguments.len()).sum()
    }

    /// Elliptic elements of `body` at `time`.
    ///
    /// Returns `[a, l, k, h, q, p]`: `a` in au, `l` in radians, and `k, h, q,
    /// p` dimensionless (`k = e·cos ϖ`, `h = e·sin ϖ`, `q = sin(i/2)·cos Ω`,
    /// `p = sin(i/2)·sin Ω`). `l` is normalised by the evaluator's
    /// [`crate::normalise`] convention in the returned array.
    ///
    /// With `std`, allocation-free after the first call on the calling thread:
    /// the scratch buffer is cached per thread, so concurrent callers never
    /// share it. Without `std`, a temporary workspace is allocated per call
    /// unless [`Planetary::elements_with`] is used.
    ///
    /// # Errors
    ///
    /// [`EvalError::UnsupportedBody`] for a body absent from this theory,
    /// [`EvalError::OutOfRange`] when `time` lies outside the body's validity
    /// window (unless this is an extrapolating view), or
    /// [`EvalError::Degenerate`] if the elements are degenerate.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(all(feature = "std", feature = "mmap"))]
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # {
    /// use octant_core::{JulianDate, Tdb};
    /// use octant_planetary::{Body, File, Theory};
    ///
    /// let file = File::open_from_env(Theory::Vsop2013)?;
    /// let dataset = file.dataset()?;
    /// let [a_au, l_rad, ..] = dataset.elements(Body::Mars, JulianDate::<Tdb>::J2000)?;
    /// println!("a = {a_au} au, l = {l_rad} rad");
    /// # }
    /// # Ok(())
    /// # }
    /// # #[cfg(not(all(feature = "std", feature = "mmap")))]
    /// # fn main() {}
    /// ```
    pub fn elements(&self, body: Body, time: JulianDate<Tdb>) -> Result<Elements, EvalError> {
        self.with_scratch(|workspace| self.elements_with(body, time, workspace))
    }

    /// Elliptic elements using a caller-owned workspace.
    ///
    /// # Errors
    ///
    /// See [`Planetary::elements`].
    pub fn elements_with(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
        workspace: &mut Workspace,
    ) -> Result<Elements, EvalError> {
        self.elements_with_mode(body, time, workspace, false)
    }

    fn elements_with_mode(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
        workspace: &mut Workspace,
        extrapolate: bool,
    ) -> Result<Elements, EvalError> {
        let data = self.checked(body, time.to_jd(), extrapolate)?;
        Ok(self.elements_at(data, time.julian_millennia(), workspace))
    }

    /// Heliocentric ecliptic-J2000 state in au and au/day.
    ///
    /// Position and velocity are in the frame and units of the theory: au and
    /// au/day, heliocentric ecliptic J2000. With `std`, allocation-free after
    /// the first call on the calling thread (see [`Planetary::elements`]); use
    /// [`Planetary::state_with`] to supply the buffer explicitly (and on
    /// `no_std` to avoid per-call allocation).
    ///
    /// # Errors
    ///
    /// See [`Planetary::elements`] (`UnsupportedBody`, `OutOfRange`,
    /// `Degenerate`).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(all(feature = "std", feature = "mmap"))]
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # {
    /// use octant_core::{JulianDate, Tdb};
    /// use octant_planetary::{Body, File, Theory};
    ///
    /// let file = File::open_from_env(Theory::Vsop2013)?;
    /// let dataset = file.dataset()?;
    /// let state = dataset.state(Body::Mars, JulianDate::<Tdb>::J2000)?;
    /// let _ = (state.position.x, state.velocity.x);
    /// # }
    /// # Ok(())
    /// # }
    /// # #[cfg(not(all(feature = "std", feature = "mmap")))]
    /// # fn main() {}
    /// ```
    pub fn state(&self, body: Body, time: JulianDate<Tdb>) -> Result<State<Cartesian>, EvalError> {
        self.with_scratch(|workspace| self.state_with(body, time, workspace))
    }

    fn state_mode(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
        extrapolate: bool,
    ) -> Result<State<Cartesian>, EvalError> {
        self.with_scratch(|workspace| self.state_with_mode(body, time, workspace, extrapolate))
    }

    /// Runs `f` with the calling thread's scratch workspace.
    ///
    /// With `std` the buffer is thread-local and reused across calls; without
    /// `std` there is no thread-local storage, so the call allocates (use
    /// [`Planetary::state_with`] on such targets).
    fn with_scratch<R>(&self, f: impl FnOnce(&mut Workspace) -> R) -> R {
        #[cfg(feature = "std")]
        {
            SCRATCH.with(|cell| f(&mut cell.borrow_mut()))
        }
        #[cfg(not(feature = "std"))]
        {
            let mut workspace = Workspace::new();
            f(&mut workspace)
        }
    }

    /// State using a caller-owned workspace.
    ///
    /// The workspace is reused across calls, so a loop that keeps one
    /// [`Workspace`] per worker allocates nothing after the first call; this is
    /// also the allocation-free path for `no_std` targets.
    ///
    /// # Errors
    ///
    /// See [`Planetary::elements`].
    pub fn state_with(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
        workspace: &mut Workspace,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_with_mode(body, time, workspace, false)
    }

    fn state_with_mode(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
        workspace: &mut Workspace,
        extrapolate: bool,
    ) -> Result<State<Cartesian>, EvalError> {
        let data = self.checked(body, time.to_jd(), extrapolate)?;
        self.state_unchecked(data, time, workspace)
    }

    /// State as `[x, y, z, vx, vy, vz]` in au and au/day.
    ///
    /// Heliocentric ecliptic J2000, the same values as [`Planetary::state`].
    ///
    /// # Errors
    ///
    /// See [`Planetary::elements`].
    pub fn state_xyz(&self, body: Body, time: JulianDate<Tdb>) -> Result<[f64; 6], EvalError> {
        self.state_xyz_mode(body, time, false)
    }

    fn state_xyz_mode(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
        extrapolate: bool,
    ) -> Result<[f64; 6], EvalError> {
        let state = self.state_mode(body, time, extrapolate)?;
        Ok([
            state.position.x,
            state.position.y,
            state.position.z,
            state.velocity.x,
            state.velocity.y,
            state.velocity.z,
        ])
    }

    /// State rotated into the ICRF frame of the reference code.
    ///
    /// Applies the `R3(-φ)·R1(ε)` rotation with the obliquity and pole offset
    /// of the theory (`ε = 23°26′21.41136″`, `φ = −0.05188″` for VSOP2013,
    /// VSOP2010 and TOP2013; `21.40960″`/`−0.05028″` for TOP2010). Position and
    /// velocity remain in au and au/day.
    ///
    /// # Errors
    ///
    /// See [`Planetary::elements`].
    pub fn state_icrf(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_icrf_mode(body, time, false)
    }

    fn state_icrf_mode(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
        extrapolate: bool,
    ) -> Result<State<Cartesian>, EvalError> {
        let state = self.state_mode(body, time, extrapolate)?;
        let position = eval::to_icrf(
            [state.position.x, state.position.y, state.position.z],
            self.theory,
        );
        let velocity = eval::to_icrf(
            [state.velocity.x, state.velocity.y, state.velocity.z],
            self.theory,
        );
        Ok(State::new(
            Cartesian::new(position[0], position[1], position[2]),
            Cartesian::new(velocity[0], velocity[1], velocity[2]),
        ))
    }

    /// States of one body at many dates.
    ///
    /// `out` must have the same length as `times`. Every date is validated
    /// before anything is written, so a length, unsupported-body or range
    /// error leaves `out` untouched; an evaluation-time
    /// [`EvalError::Degenerate`] can only occur after earlier slots were
    /// written. Results are bit-identical to calling [`Planetary::state`] for
    /// each date. Consecutive groups of four dates are evaluated together: the
    /// shared term planes are swept once per group for the four dates as four
    /// lanes, while a trailing group of fewer than four dates uses the
    /// single-date path. With the `parallel` feature and at least
    /// [`PARALLEL_MIN_DATES`] (128) dates the shared strategy fans the section
    /// sums of each four-date block out over a rayon pool around one shared
    /// argument table, and the library sizes the global pool to physical cores
    /// if it initializes it first.
    ///
    /// # Errors
    ///
    /// [`EvalError::UnsupportedBody`] if the theory does not carry `body`,
    /// [`EvalError::LengthMismatch`] when the slices differ in length, or the
    /// first [`EvalError::OutOfRange`] / [`EvalError::Degenerate`].
    pub fn state_batch(
        &self,
        body: Body,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.state_batch_impl(body, times, out, false, false)
    }

    /// States of one body at many dates with the parallel shared dispatch
    /// enabled for any series length.
    ///
    /// This is [`Planetary::state_batch`] with the [`PARALLEL_MIN_DATES`]
    /// cutoff bypassed: with the `parallel` feature and [`Strategy::Shared`],
    /// the sections of every one-to-four-date block are fanned out over the
    /// global rayon pool around one shared four-date table (the same scheme
    /// `state_batch` uses from [`PARALLEL_MIN_DATES`] dates), even when the
    /// slice is shorter than that threshold. [`Strategy::Dense`] spreads its
    /// date blocks over the pool instead. Length, body support and every
    /// date's range are validated before the first write exactly like
    /// [`Planetary::state_batch`], the result is bit-identical to it, and
    /// without the `parallel` feature this is the same sequential call as
    /// [`Planetary::state_batch`].
    ///
    /// # Errors
    ///
    /// See [`Planetary::state_batch`].
    pub fn state_batch_parallel(
        &self,
        body: Body,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.state_batch_impl(body, times, out, true, false)
    }

    /// [`Planetary::state_batch_parallel`] with a caller-owned [`Workspace`].
    ///
    /// The caller workspace replaces the internal thread-local buffer, so a
    /// loop that keeps one workspace per thread allocates nothing after warm-up
    /// on `std` and `no_std` alike. Validation, errors, parallelism and results
    /// are identical to [`Planetary::state_batch_parallel`]; with
    /// [`Strategy::Dense`] and the `parallel` feature the date-block workers
    /// still use their own thread-local workspaces because one workspace
    /// serialises access.
    ///
    /// # Errors
    ///
    /// See [`Planetary::state_batch`].
    pub fn state_batch_parallel_with(
        &self,
        body: Body,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
        workspace: &mut Workspace,
    ) -> Result<(), EvalError> {
        self.state_batch_dispatch(body, times, out, true, Some(workspace), false)
    }

    fn state_batch_impl(
        &self,
        body: Body,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
        force_parallel: bool,
        extrapolate: bool,
    ) -> Result<(), EvalError> {
        self.state_batch_dispatch(body, times, out, force_parallel, None, extrapolate)
    }

    fn state_batch_dispatch(
        &self,
        body: Body,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
        force_parallel: bool,
        caller: Option<&mut Workspace>,
        extrapolate: bool,
    ) -> Result<(), EvalError> {
        if times.len() != out.len() {
            return Err(EvalError::LengthMismatch {
                expected: times.len(),
                found: out.len(),
            });
        }
        let data = self
            .body(body)
            .ok_or(EvalError::UnsupportedBody { body_id: body.id() })?;
        for time in times {
            self.check_range(body, data, time.to_jd(), extrapolate)?;
        }

        #[cfg(not(feature = "parallel"))]
        let _ = force_parallel;

        #[cfg(feature = "parallel")]
        if force_parallel || times.len() >= PARALLEL_MIN_DATES {
            use rayon::prelude::*;
            ensure_parallel_pool();
            if matches!(self.strategy, Strategy::Shared) {
                let fill_chunk = if force_parallel {
                    FORCED_FILL_CHUNK
                } else {
                    DEFAULT_FILL_CHUNK
                };
                match caller {
                    Some(workspace) => {
                        self.eval_shared_chunks_parallel(data, times, out, workspace, fill_chunk)?
                    }
                    None => self.with_scratch(|workspace| {
                        self.eval_shared_chunks_parallel(data, times, out, workspace, fill_chunk)
                    })?,
                }
            } else {
                out.par_chunks_mut(4)
                    .zip(times.par_chunks(4))
                    .try_for_each(|(slots, times_chunk)| {
                        self.with_scratch(|workspace| {
                            self.eval_state_chunk(data, times_chunk, slots, workspace)
                        })
                    })?;
            }
            return Ok(());
        }

        match caller {
            Some(workspace) => self.eval_plain_chunks(data, times, out, workspace),
            None => {
                self.with_scratch(|workspace| self.eval_plain_chunks(data, times, out, workspace))
            }
        }
    }

    /// Evaluates the four-date blocks of a shared batch through the section
    /// pool using `workspace` for the shared `trig4` table.
    #[cfg(feature = "parallel")]
    fn eval_shared_chunks_parallel(
        &self,
        data: &BodyData<'a>,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
        workspace: &mut Workspace,
        fill_chunk: usize,
    ) -> Result<(), EvalError> {
        for (slots, times_chunk) in out.chunks_mut(4).zip(times.chunks(4)) {
            self.eval_state_chunk_parallel(data, times_chunk, slots, workspace, fill_chunk)?;
        }
        Ok(())
    }

    /// Evaluates the four-date blocks of a sequential batch.
    fn eval_plain_chunks(
        &self,
        data: &BodyData<'a>,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
        workspace: &mut Workspace,
    ) -> Result<(), EvalError> {
        for (slots, times_chunk) in out.chunks_mut(4).zip(times.chunks(4)) {
            self.eval_state_chunk(data, times_chunk, slots, workspace)?;
        }
        Ok(())
    }

    /// Evaluates one chunk of at most four dates for a single body.
    fn eval_state_chunk(
        &self,
        data: &BodyData<'a>,
        times: &[JulianDate<Tdb>],
        slots: &mut [State<Cartesian>],
        workspace: &mut Workspace,
    ) -> Result<(), EvalError> {
        if slots.len() == 4 && matches!(self.strategy, Strategy::Shared) {
            let mut t = [0.0_f64; 4];
            for (date, &time) in times.iter().enumerate() {
                t[date] = self.time_variable(time);
            }
            let elements = self.elements_4dates(data, t, workspace);
            for (date, (slot, &time)) in slots.iter_mut().zip(times).enumerate() {
                *slot = eval::ellxyz(&elements[date], data.rgm).ok_or(EvalError::Degenerate {
                    body_id: data.body.id(),
                    jd: time.to_jd(),
                })?;
            }
            return Ok(());
        }
        for (slot, &time) in slots.iter_mut().zip(times) {
            *slot = self.state_unchecked(data, time, workspace)?;
        }
        Ok(())
    }

    /// Evaluates one shared-strategy chunk of four dates with section-level
    /// parallelism around a single shared `trig4` table.
    #[cfg(feature = "parallel")]
    fn eval_state_chunk_parallel(
        &self,
        data: &BodyData<'a>,
        times: &[JulianDate<Tdb>],
        slots: &mut [State<Cartesian>],
        workspace: &mut Workspace,
        fill_chunk: usize,
    ) -> Result<(), EvalError> {
        if slots.len() == 4 {
            let mut t = [0.0_f64; 4];
            for (date, &time) in times.iter().enumerate() {
                t[date] = self.time_variable(time);
            }
            let elements = self.elements_4dates_parallel_chunked(data, t, workspace, fill_chunk);
            for (date, (slot, &time)) in slots.iter_mut().zip(times).enumerate() {
                *slot = eval::ellxyz(&elements[date], data.rgm).ok_or(EvalError::Degenerate {
                    body_id: data.body.id(),
                    jd: time.to_jd(),
                })?;
            }
            return Ok(());
        }
        for (slot, &time) in slots.iter_mut().zip(times) {
            *slot = self.state_unchecked(data, time, workspace)?;
        }
        Ok(())
    }

    /// States of a chosen set of bodies at one date.
    ///
    /// `out[i]` receives `bodies[i]` in heliocentric ecliptic J2000 au and
    /// au/day, so the two slices must have the same length; the order of
    /// `bodies` is the order of the output (repeated bodies occupy repeated
    /// slots). Every body is resolved and the date validated **before** the
    /// first write, so a length, unsupported-body or range error leaves `out`
    /// untouched; [`EvalError::Degenerate`] is only detected during evaluation
    /// and may follow earlier writes. The call shares one [`Workspace`] across
    /// the bodies and evaluates each body's shared argument table once.
    ///
    /// This method is sequential even with the `parallel` feature; use
    /// [`Planetary::states_batch`] or [`Planetary::states_for_bodies_batch`]
    /// for a parallel date loop.
    ///
    /// # Errors
    ///
    /// [`EvalError::LengthMismatch`] when the slices differ in length,
    /// [`EvalError::UnsupportedBody`] for a body the theory does not carry
    /// (reported before any range error), or the first
    /// [`EvalError::OutOfRange`] / [`EvalError::Degenerate`].
    pub fn states_for_bodies_at(
        &self,
        bodies: &[Body],
        time: JulianDate<Tdb>,
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.with_scratch(|workspace| self.states_for_bodies_at_with(bodies, time, out, workspace))
    }

    /// [`Planetary::states_for_bodies_at`] with a caller-owned workspace.
    ///
    /// The workspace is reused across calls, so a date loop that keeps one
    /// [`Workspace`] per worker allocates nothing after the first date. Length
    /// and body/date validation order are identical to
    /// [`Planetary::states_for_bodies_at`]; the workspace only replaces the
    /// internal allocation.
    ///
    /// # Errors
    ///
    /// See [`Planetary::states_for_bodies_at`].
    pub fn states_for_bodies_at_with(
        &self,
        bodies: &[Body],
        time: JulianDate<Tdb>,
        out: &mut [State<Cartesian>],
        workspace: &mut Workspace,
    ) -> Result<(), EvalError> {
        self.states_for_bodies_at_with_mode(bodies, time, out, workspace, false)
    }

    fn states_for_bodies_at_with_mode(
        &self,
        bodies: &[Body],
        time: JulianDate<Tdb>,
        out: &mut [State<Cartesian>],
        workspace: &mut Workspace,
        extrapolate: bool,
    ) -> Result<(), EvalError> {
        if bodies.len() != out.len() {
            return Err(EvalError::LengthMismatch {
                expected: bodies.len(),
                found: out.len(),
            });
        }
        let jd = time.to_jd();
        for &body in bodies {
            self.checked(body, jd, extrapolate)?;
        }

        self.eval_matrix_block(
            &|index| bodies[index],
            bodies.len(),
            &[time],
            out,
            workspace,
        )
    }

    /// States of a chosen set of bodies at many dates, date-major.
    ///
    /// `out` must hold `times.len() * bodies.len()` states; the block for date
    /// `i` starts at `i * bodies.len()` and `out[i * bodies.len() + j]` receives
    /// `bodies[j]`. Length, body support and every date's validity window are
    /// checked before the first write, so those errors leave `out` untouched
    /// (a later [`EvalError::Degenerate`] can follow partial writes). With the
    /// `parallel` feature and at least [`PARALLEL_MIN_DATES`] dates the
    /// [`Strategy::Shared`] path parallelises the section sums of each
    /// four-date block around one shared argument table; [`Strategy::Dense`]
    /// spreads the date blocks themselves over the pool. Otherwise one
    /// workspace serves the whole loop. Groups of four dates are evaluated
    /// together per body so the shared term planes are read once per group
    /// instead of once per date. When the library initializes the global rayon
    /// pool first it sizes it to physical cores (honouring
    /// `RAYON_NUM_THREADS`/`RAYON_RS_NUM_CPUS` and an already-initialized
    /// application pool).
    ///
    /// # Errors
    ///
    /// [`EvalError::LengthMismatch`], [`EvalError::UnsupportedBody`] for a body
    /// the theory does not carry (reported before any range error), or the
    /// first [`EvalError::OutOfRange`] / [`EvalError::Degenerate`].
    pub fn states_for_bodies_batch(
        &self,
        bodies: &[Body],
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.states_for_bodies_batch_mode(bodies, times, out, false)
    }

    fn states_for_bodies_batch_mode(
        &self,
        bodies: &[Body],
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
        extrapolate: bool,
    ) -> Result<(), EvalError> {
        self.states_matrix(bodies.len(), times, out, extrapolate, |index| bodies[index])
    }

    /// States of every body at every date, date-major.
    ///
    /// `out` must hold `times.len() * bodies().len()` states; the block for
    /// date `i` starts at `i * bodies().len()` and follows [`Planetary::bodies`]
    /// order. This is [`Planetary::states_for_bodies_batch`] over
    /// [`Planetary::bodies`]: the same validation order, the same date-major
    /// layout and the same pooled four-date blocking for long time series. The
    /// matrix width is the number of bodies present in the container (`9` for
    /// VSOP, `5` for TOP); verify
    /// `out.len() == times.len() * dataset.bodies().len()`.
    ///
    /// # Errors
    ///
    /// [`EvalError::LengthMismatch`], or the first
    /// [`EvalError::OutOfRange`] / [`EvalError::Degenerate`].
    pub fn states_batch(
        &self,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.states_batch_mode(times, out, false)
    }

    fn states_batch_mode(
        &self,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
        extrapolate: bool,
    ) -> Result<(), EvalError> {
        self.states_matrix(self.bodies.len(), times, out, extrapolate, |index| {
            self.bodies[index].body
        })
    }

    /// Shared body of the matrix APIs: `width` states per date, `body_at` names
    /// the body of each slot.
    fn states_matrix(
        &self,
        width: usize,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
        extrapolate: bool,
        body_at: impl Fn(usize) -> Body + Sync,
    ) -> Result<(), EvalError> {
        let expected = times.len().saturating_mul(width);
        if out.len() != expected {
            return Err(EvalError::LengthMismatch {
                expected,
                found: out.len(),
            });
        }
        // Body support is settled for the whole call first, then every
        // (date, body) window: both run before the first write.
        for index in 0..width {
            let body = body_at(index);
            if self.body(body).is_none() {
                return Err(EvalError::UnsupportedBody { body_id: body.id() });
            }
        }
        for &time in times {
            let jd = time.to_jd();
            for index in 0..width {
                self.checked(body_at(index), jd, extrapolate)?;
            }
        }
        if expected == 0 {
            return Ok(());
        }

        let stride = width.saturating_mul(4);

        #[cfg(feature = "parallel")]
        if times.len() >= PARALLEL_MIN_DATES {
            use rayon::prelude::*;
            ensure_parallel_pool();
            if matches!(self.strategy, Strategy::Shared) {
                self.with_scratch(|workspace| {
                    for (chunk, times_chunk) in out.chunks_mut(stride).zip(times.chunks(4)) {
                        self.eval_matrix_block_parallel(
                            &body_at,
                            width,
                            times_chunk,
                            chunk,
                            workspace,
                        )?;
                    }
                    Ok::<(), EvalError>(())
                })?;
            } else {
                // Four consecutive date blocks are contiguous, so the chunks
                // are disjoint and the workers never contend.
                out.par_chunks_mut(stride)
                    .zip(times.par_chunks(4))
                    .try_for_each(|(chunk, times_chunk)| {
                        self.with_scratch(|workspace| {
                            self.eval_matrix_block(&body_at, width, times_chunk, chunk, workspace)
                        })
                    })?;
            }
            return Ok(());
        }

        self.with_scratch(|workspace| {
            for (chunk, times_chunk) in out.chunks_mut(stride).zip(times.chunks(4)) {
                self.eval_matrix_block(&body_at, width, times_chunk, chunk, workspace)?;
            }
            Ok(())
        })
    }

    /// Evaluates a block of one to four dates for every body slot.
    ///
    /// `chunk` is date-major with `width` slots per date. Four-date blocks of
    /// the shared strategy are evaluated body-major so each body sweeps its
    /// term planes once for the four dates; any other shape uses the
    /// single-date path.
    fn eval_matrix_block<F: Fn(usize) -> Body + ?Sized>(
        &self,
        body_at: &F,
        width: usize,
        times: &[JulianDate<Tdb>],
        chunk: &mut [State<Cartesian>],
        workspace: &mut Workspace,
    ) -> Result<(), EvalError> {
        if times.len() == 4 && matches!(self.strategy, Strategy::Shared) {
            let mut t = [0.0_f64; 4];
            for (date, &time) in times.iter().enumerate() {
                t[date] = self.time_variable(time);
            }
            for index in 0..width {
                let body = body_at(index);
                // `states_matrix` proved the body is present; the check keeps
                // the helper total without an unwrap.
                let data = self
                    .body(body)
                    .ok_or(EvalError::UnsupportedBody { body_id: body.id() })?;
                let elements = self.elements_4dates(data, t, workspace);
                for (date, &time) in times.iter().enumerate() {
                    let state =
                        eval::ellxyz(&elements[date], data.rgm).ok_or(EvalError::Degenerate {
                            body_id: data.body.id(),
                            jd: time.to_jd(),
                        })?;
                    chunk[date * width + index] = state;
                }
            }
            return Ok(());
        }
        for (date, &time) in times.iter().enumerate() {
            let base = date * width;
            for index in 0..width {
                let body = body_at(index);
                let data = self
                    .body(body)
                    .ok_or(EvalError::UnsupportedBody { body_id: body.id() })?;
                chunk[base + index] = self.state_unchecked(data, time, workspace)?;
            }
        }
        Ok(())
    }

    /// Evaluates a four-date matrix block with section-level parallelism per
    /// body around one shared `trig4` table.
    #[cfg(feature = "parallel")]
    fn eval_matrix_block_parallel<F: Fn(usize) -> Body + ?Sized>(
        &self,
        body_at: &F,
        width: usize,
        times: &[JulianDate<Tdb>],
        chunk: &mut [State<Cartesian>],
        workspace: &mut Workspace,
    ) -> Result<(), EvalError> {
        if times.len() == 4 {
            let mut t = [0.0_f64; 4];
            for (date, &time) in times.iter().enumerate() {
                t[date] = self.time_variable(time);
            }
            for index in 0..width {
                let body = body_at(index);
                let data = self
                    .body(body)
                    .ok_or(EvalError::UnsupportedBody { body_id: body.id() })?;
                let elements = self.elements_4dates_parallel(data, t, workspace);
                for (date, &time) in times.iter().enumerate() {
                    let state =
                        eval::ellxyz(&elements[date], data.rgm).ok_or(EvalError::Degenerate {
                            body_id: data.body.id(),
                            jd: time.to_jd(),
                        })?;
                    chunk[date * width + index] = state;
                }
            }
            return Ok(());
        }
        for (date, &time) in times.iter().enumerate() {
            let base = date * width;
            for index in 0..width {
                let body = body_at(index);
                let data = self
                    .body(body)
                    .ok_or(EvalError::UnsupportedBody { body_id: body.id() })?;
                chunk[base + index] = self.state_unchecked(data, time, workspace)?;
            }
        }
        Ok(())
    }

    fn body(&self, body: Body) -> Option<&BodyData<'a>> {
        self.bodies.iter().find(|data| data.body == body)
    }

    fn checked(&self, body: Body, jd: f64, extrapolate: bool) -> Result<&BodyData<'a>, EvalError> {
        let data = self
            .body(body)
            .ok_or(EvalError::UnsupportedBody { body_id: body.id() })?;
        self.check_range(body, data, jd, extrapolate)?;
        Ok(data)
    }

    fn check_range(
        &self,
        body: Body,
        data: &BodyData<'a>,
        jd: f64,
        extrapolate: bool,
    ) -> Result<(), EvalError> {
        if extrapolate {
            return Ok(());
        }
        let (start_jd, end_jd) = data.validity;
        if jd < start_jd || jd > end_jd {
            return Err(EvalError::OutOfRange {
                body_id: body.id(),
                start_jd,
                end_jd,
                jd,
            });
        }
        Ok(())
    }

    fn elements_at(&self, data: &BodyData<'a>, t: f64, workspace: &mut Workspace) -> Elements {
        match self.strategy {
            Strategy::Dense => data.elements_dense(t, self.kernels),
            Strategy::Shared => {
                let count = data.arguments.len();
                workspace.ensure(count);
                fill_trig_planes(
                    self.kernels,
                    data.arguments.phase0,
                    data.arguments.phase1,
                    t,
                    count,
                    workspace,
                );
                data.elements_shared(t, &workspace.trig, self.kernels)
            }
        }
    }

    /// Elements of one body at four dates in one blocked shared pass.
    fn elements_4dates(
        &self,
        data: &BodyData<'a>,
        times: [f64; 4],
        workspace: &mut Workspace,
    ) -> [Elements; 4] {
        match self.strategy {
            Strategy::Dense => {
                let mut out = [[0.0_f64; 6]; 4];
                for date in 0..4 {
                    out[date] = data.elements_dense(times[date], self.kernels);
                }
                out
            }
            Strategy::Shared => {
                let count = data.arguments.len();
                workspace.ensure_4dates(count);
                fill_trig_4dates(
                    self.kernels,
                    data.arguments.phase0,
                    data.arguments.phase1,
                    times,
                    count,
                    workspace,
                );
                data.elements_shared_4dates(times, &workspace.trig4, self.kernels)
            }
        }
    }

    /// Four-date elements for the parallel shared path: one trig table per
    /// four-date block is shared by all section workers in the pool.
    #[cfg(feature = "parallel")]
    fn elements_4dates_parallel(
        &self,
        data: &BodyData<'a>,
        times: [f64; 4],
        workspace: &mut Workspace,
    ) -> [Elements; 4] {
        self.elements_4dates_parallel_chunked(data, times, workspace, DEFAULT_FILL_CHUNK)
    }

    /// Four-date elements for the parallel shared path with an explicit
    /// argument chunk size for the parallel table fill.
    #[cfg(feature = "parallel")]
    fn elements_4dates_parallel_chunked(
        &self,
        data: &BodyData<'a>,
        times: [f64; 4],
        workspace: &mut Workspace,
        fill_chunk: usize,
    ) -> [Elements; 4] {
        let count = data.arguments.len();
        workspace.ensure_4dates(count);
        let sections = data.sections.len();
        workspace.ensure_section_sums(sections);
        fill_trig_4dates_parallel(
            self.kernels,
            data.arguments.phase0,
            data.arguments.phase1,
            times,
            count,
            workspace,
            fill_chunk,
        );
        data.section_sums_4dates_parallel(
            &workspace.trig4,
            self.kernels,
            &mut workspace.section_sums[..sections],
        );
        data.elements_4dates_from_sums(times, &workspace.section_sums[..sections])
    }

    /// The independent variable of `time` in the container's time unit.
    ///
    /// The loader accepts Julian millennia only, but reading the field here
    /// keeps the conversion tied to the section metadata instead of a
    /// hard-coded constant.
    fn time_variable(&self, time: JulianDate<Tdb>) -> f64 {
        match self.time_unit {
            TimeUnit::Millennium => time.julian_millennia(),
            TimeUnit::Century => time.julian_centuries(),
            _ => time.julian_millennia(),
        }
    }

    /// Evaluates one body without range checks; the caller validated the date.
    fn state_unchecked(
        &self,
        data: &BodyData<'a>,
        time: JulianDate<Tdb>,
        workspace: &mut Workspace,
    ) -> Result<State<Cartesian>, EvalError> {
        let elements = self.elements_at(data, self.time_variable(time), workspace);
        eval::ellxyz(&elements, data.rgm).ok_or(EvalError::Degenerate {
            body_id: data.body.id(),
            jd: time.to_jd(),
        })
    }
}

/// Explicitly extrapolating view over a [`Planetary`] dataset.
///
/// Obtained from [`Planetary::extrapolate`]. The view borrows the dataset (no
/// owned copy is created) and exposes the evaluation API — `elements`, `state`,
/// `state_with`, `state_xyz`, `state_icrf`, the single-body batch methods and
/// the multi-body matrix methods — without the range check: dates outside a
/// body's validity window evaluate instead of returning [`EvalError::OutOfRange`].
/// The dataset's own evaluation still rejects those dates, and
/// [`Planetary::validity`] is unchanged. Other errors (`UnsupportedBody`,
/// `LengthMismatch`, `Degenerate`) keep their usual meaning; note that the
/// methods return `Result` because those errors can still occur, unlike the
/// single-date methods of the VSOP87/ELP views which have no other error to
/// report.
#[derive(Clone, Copy, Debug)]
pub struct Extrapolating<'a> {
    dataset: &'a Planetary<'a>,
}

impl Extrapolating<'_> {
    /// Elliptic elements `[a, l, k, h, q, p]` without a range check.
    ///
    /// # Errors
    ///
    /// [`EvalError::UnsupportedBody`] for a body absent from this theory, or
    /// [`EvalError::Degenerate`] for degenerate elements; range errors are
    /// never returned.
    pub fn elements(&self, body: Body, time: JulianDate<Tdb>) -> Result<Elements, EvalError> {
        self.dataset
            .with_scratch(|workspace| self.dataset.elements_with_mode(body, time, workspace, true))
    }

    /// Elliptic elements using a caller-owned workspace, without a range check.
    ///
    /// # Errors
    ///
    /// See [`Extrapolating::elements`].
    pub fn elements_with(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
        workspace: &mut Workspace,
    ) -> Result<Elements, EvalError> {
        self.dataset.elements_with_mode(body, time, workspace, true)
    }

    /// Heliocentric ecliptic-J2000 state without a range check.
    ///
    /// # Errors
    ///
    /// [`EvalError::UnsupportedBody`] or [`EvalError::Degenerate`]; range
    /// errors are never returned.
    pub fn state(&self, body: Body, time: JulianDate<Tdb>) -> Result<State<Cartesian>, EvalError> {
        self.dataset.state_mode(body, time, true)
    }

    /// State using a caller-owned workspace, without a range check.
    ///
    /// # Errors
    ///
    /// See [`Extrapolating::state`].
    pub fn state_with(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
        workspace: &mut Workspace,
    ) -> Result<State<Cartesian>, EvalError> {
        self.dataset.state_with_mode(body, time, workspace, true)
    }

    /// State as `[x, y, z, vx, vy, vz]` in au and au/day, without a range check.
    ///
    /// # Errors
    ///
    /// See [`Extrapolating::state`].
    pub fn state_xyz(&self, body: Body, time: JulianDate<Tdb>) -> Result<[f64; 6], EvalError> {
        self.dataset.state_xyz_mode(body, time, true)
    }

    /// State rotated into the ICRF frame, without a range check.
    ///
    /// # Errors
    ///
    /// See [`Extrapolating::state`].
    pub fn state_icrf(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
    ) -> Result<State<Cartesian>, EvalError> {
        self.dataset.state_icrf_mode(body, time, true)
    }

    /// States of one body at many dates, without a range check.
    ///
    /// # Errors
    ///
    /// [`EvalError::UnsupportedBody`], [`EvalError::LengthMismatch`] or
    /// [`EvalError::Degenerate`]; range errors are never returned.
    pub fn state_batch(
        &self,
        body: Body,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.dataset.state_batch_impl(body, times, out, false, true)
    }

    /// [`Planetary::state_batch`] parallel dispatch for any series length,
    /// without a range check.
    ///
    /// # Errors
    ///
    /// See [`Extrapolating::state_batch`].
    pub fn state_batch_parallel(
        &self,
        body: Body,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.dataset.state_batch_impl(body, times, out, true, true)
    }

    /// [`Planetary::state_batch_parallel_with`] with a caller-owned workspace,
    /// without a range check.
    ///
    /// # Errors
    ///
    /// See [`Extrapolating::state_batch`].
    pub fn state_batch_parallel_with(
        &self,
        body: Body,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
        workspace: &mut Workspace,
    ) -> Result<(), EvalError> {
        self.dataset
            .state_batch_dispatch(body, times, out, true, Some(workspace), true)
    }

    /// States of a chosen set of bodies at one date, without a range check.
    ///
    /// # Errors
    ///
    /// [`EvalError::LengthMismatch`] or [`EvalError::UnsupportedBody`]; range
    /// errors are never returned. A later [`EvalError::Degenerate`] can follow
    /// partial writes.
    pub fn states_for_bodies_at(
        &self,
        bodies: &[Body],
        time: JulianDate<Tdb>,
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.dataset.with_scratch(|workspace| {
            self.dataset
                .states_for_bodies_at_with_mode(bodies, time, out, workspace, true)
        })
    }

    /// [`Planetary::states_for_bodies_at_with`] with a caller-owned workspace,
    /// without a range check.
    ///
    /// # Errors
    ///
    /// See [`Extrapolating::states_for_bodies_at`].
    pub fn states_for_bodies_at_with(
        &self,
        bodies: &[Body],
        time: JulianDate<Tdb>,
        out: &mut [State<Cartesian>],
        workspace: &mut Workspace,
    ) -> Result<(), EvalError> {
        self.dataset
            .states_for_bodies_at_with_mode(bodies, time, out, workspace, true)
    }

    /// States of a chosen set of bodies at many dates, date-major, without a
    /// range check.
    ///
    /// # Errors
    ///
    /// [`EvalError::LengthMismatch`] or [`EvalError::UnsupportedBody`]; range
    /// errors are never returned. A later [`EvalError::Degenerate`] can follow
    /// partial writes.
    pub fn states_for_bodies_batch(
        &self,
        bodies: &[Body],
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.dataset
            .states_for_bodies_batch_mode(bodies, times, out, true)
    }

    /// States of every body at every date, date-major, without a range check.
    ///
    /// # Errors
    ///
    /// [`EvalError::LengthMismatch`]; range errors are never returned. A later
    /// [`EvalError::Degenerate`] can follow partial writes.
    pub fn states_batch(
        &self,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.dataset.states_batch_mode(times, out, true)
    }
}

impl core::fmt::Debug for Planetary<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("Planetary")
            .field("theory", &self.theory)
            .field("bodies", &self.bodies())
            .field("terms", &self.term_count())
            .field("arguments", &self.argument_count())
            .field("time_unit", &self.time_unit)
            .field("kernel", &self.kernel)
            .field("strategy", &self.strategy)
            .finish()
    }
}

impl Clone for Planetary<'_> {
    fn clone(&self) -> Self {
        Self {
            container: self.container,
            theory: self.theory,
            bodies: self.bodies.clone(),
            kernel: self.kernel,
            kernels: self.kernels,
            time_unit: self.time_unit,
            strategy: self.strategy,
        }
    }
}

/// Reads one little-endian `f64` from a plane chunk.
#[inline]
fn read_f64(chunk: &[u8]) -> f64 {
    f64::from_le_bytes(chunk.try_into().unwrap_or([0; 8]))
}

/// Fills the workspace `sin`/`cos` tables for `count` distinct arguments whose
/// `(phi0, phi1)` pairs live in two zero-copy planes.
fn fill_trig_planes(
    kernels: KernelSet,
    phase0: F64Array<'_>,
    phase1: F64Array<'_>,
    t: f64,
    count: usize,
    workspace: &mut Workspace,
) {
    // Phase plane first, then one batch kernel call over the whole prefix.
    // Keeping the batch prefix a multiple of `LANES` leaves at most three
    // arguments, which the scalar kernel evaluates bit-identically to lane 0
    // of `sin_cos4`; this is what preserves exact agreement with the dense
    // strategy.
    if let (Some(p0), Some(p1)) = (phase0.as_slice(), phase1.as_slice()) {
        let p0 = &p0[..count.min(p0.len())];
        let p1 = &p1[..count.min(p1.len())];
        for (slot, (&a, &b)) in workspace.phases[..count].iter_mut().zip(p0.iter().zip(p1)) {
            *slot = a + b * t;
        }
        for slot in &mut workspace.phases[p0.len().min(p1.len()).min(count)..count] {
            *slot = 0.0;
        }
    } else {
        let mut phases = phase0
            .as_bytes()
            .chunks_exact(8)
            .zip(phase1.as_bytes().chunks_exact(8));
        for slot in &mut workspace.phases[..count] {
            if let Some((left, right)) = phases.next() {
                *slot = read_f64(left) + read_f64(right) * t;
            } else {
                *slot = 0.0;
            }
        }
    }
    let batch_len = count - count % LANES;
    if batch_len > 0 {
        kernels.sin_cos_batch(
            &workspace.phases[..batch_len],
            &mut workspace.sin[..batch_len],
            &mut workspace.cos[..batch_len],
        );
    }
    for index in batch_len..count {
        let (sin, cos) = kernels.sin_cos(workspace.phases[index]);
        workspace.sin[index] = sin;
        workspace.cos[index] = cos;
    }
    for index in 0..count {
        workspace.trig[index] = [workspace.sin[index], workspace.cos[index]];
    }
}

/// Fills the workspace four-date `sin`/`cos` table for `count` distinct
/// arguments and four date variables; `trig4[row]` holds
/// `[sin(d0..d3), cos(d0..d3)]` for argument `row`.
fn fill_trig_4dates(
    kernels: KernelSet,
    phase0: F64Array<'_>,
    phase1: F64Array<'_>,
    times: [f64; 4],
    count: usize,
    workspace: &mut Workspace,
) {
    if let (Some(p0), Some(p1)) = (phase0.as_slice(), phase1.as_slice()) {
        let p0 = &p0[..count.min(p0.len())];
        let p1 = &p1[..count.min(p1.len())];
        for (argument, (&p0, &p1)) in p0.iter().zip(p1).enumerate() {
            let base = argument * 4;
            workspace.phases4[base] = p0 + p1 * times[0];
            workspace.phases4[base + 1] = p0 + p1 * times[1];
            workspace.phases4[base + 2] = p0 + p1 * times[2];
            workspace.phases4[base + 3] = p0 + p1 * times[3];
        }
        let filled = p0.len().min(p1.len());
        for slot in &mut workspace.phases4[filled * 4..count * 4] {
            *slot = 0.0;
        }
    } else {
        let mut phases = phase0
            .as_bytes()
            .chunks_exact(8)
            .zip(phase1.as_bytes().chunks_exact(8));
        for argument in 0..count {
            let (p0, p1) = match phases.next() {
                Some((left, right)) => (read_f64(left), read_f64(right)),
                None => (0.0, 0.0),
            };
            let base = argument * 4;
            for date in 0..4 {
                workspace.phases4[base + date] = p0 + p1 * times[date];
            }
        }
    }
    kernels.sin_cos_4dates(
        &workspace.phases4[..count * 4],
        &mut workspace.trig4[..count],
    );
}

/// Parallel variant of [`fill_trig_4dates`]: phase generation and the
/// four-date `sin`/`cos` kernel run over disjoint argument chunks, so the rows
/// are produced exactly like the sequential fill.
#[cfg(feature = "parallel")]
fn fill_trig_4dates_parallel(
    kernels: KernelSet,
    phase0: F64Array<'_>,
    phase1: F64Array<'_>,
    times: [f64; 4],
    count: usize,
    workspace: &mut Workspace,
    chunk: usize,
) {
    use rayon::prelude::*;
    if count == 0 {
        return;
    }
    let chunk = chunk.max(1);
    let native = match (phase0.as_slice(), phase1.as_slice()) {
        (Some(p0), Some(p1)) => Some((p0, p1)),
        _ => None,
    };
    let phase0 = phase0.as_bytes();
    let phase1 = phase1.as_bytes();
    let phases = &mut workspace.phases4[..count * 4];
    let trigs = &mut workspace.trig4[..count];
    trigs
        .par_chunks_mut(chunk)
        .zip(phases.par_chunks_mut(chunk * 4))
        .enumerate()
        .for_each(|(chunk_index, (trig_chunk, phase_chunk))| {
            let start = chunk_index * chunk;
            for argument in 0..trig_chunk.len() {
                let index = start + argument;
                let (p0, p1) = match native {
                    Some((p0, p1)) => (
                        p0.get(index).copied().unwrap_or(0.0),
                        p1.get(index).copied().unwrap_or(0.0),
                    ),
                    None => {
                        let offset = index * 8;
                        match (
                            phase0.get(offset..offset + 8),
                            phase1.get(offset..offset + 8),
                        ) {
                            (Some(p0), Some(p1)) => (read_f64(p0), read_f64(p1)),
                            _ => (0.0, 0.0),
                        }
                    }
                };
                let base = argument * 4;
                for (date, &t) in times.iter().enumerate() {
                    phase_chunk[base + date] = p0 + p1 * t;
                }
            }
            kernels.sin_cos_4dates(phase_chunk, trig_chunk);
        });
}

/// Rejects sections that do not belong to a planetary universal v4 analytical
/// container.
fn validate_section(section: &octant_data::Section<'_>, theory: Theory) -> Result<(), DataError> {
    if section.frame != octant_data::ids::frame_id(octant_core::Frame::HeliocentricEclipticJ2000) {
        return Err(DataError::UnsupportedFrame {
            found: section.frame,
        });
    }
    if section.time_scale != TimeScale::Tdb.id() {
        return Err(DataError::UnsupportedTimeScale {
            found: section.time_scale,
        });
    }
    if section.coordinate_system != CoordinateSystem::Elements.id() {
        return Err(DataError::UnsupportedCoordinateSystem {
            found: section.coordinate_system,
        });
    }
    if section.units != Units::AuRadElements.id() {
        return Err(DataError::UnsupportedUnits {
            found: section.units,
        });
    }
    if section.term_schema != TermSchema::Universal.id() {
        return Err(DataError::UnsupportedTermSchema {
            found: section.term_schema,
        });
    }
    if section.time_unit() != Some(TimeUnit::Millennium) {
        return Err(DataError::BadTimeUnit {
            found: section.time_unit_id(),
        });
    }
    if section.bank_mode() != Some(BankMode::LinearShared) {
        return Err(DataError::BadBankMode {
            found: u8::try_from(section.bank_mode_id()).unwrap_or(u8::MAX),
        });
    }
    if section.arg_set != expected_arg_set(theory) {
        return Err(DataError::UnsupportedArgSet {
            found: section.arg_set,
        });
    }
    if section.param_set != expected_param_set(theory) {
        return Err(DataError::UnsupportedParamSet {
            found: section.param_set,
        });
    }
    if section.series_id != 0 || section.coordinate == 0 || section.coordinate > 6 {
        return Err(DataError::InvalidSection);
    }
    Ok(())
}

/// `arg_set` of a theory.
#[must_use]
const fn expected_arg_set(theory: Theory) -> u8 {
    match theory {
        Theory::Vsop2013 => arg_set::VSOP2013,
        Theory::Vsop2010 => arg_set::VSOP2010,
        Theory::Top2013 => arg_set::TOP2013,
        Theory::Top2010 => arg_set::TOP2010,
    }
}

/// `param_set` of a theory (planetary mass set).
#[must_use]
const fn expected_param_set(theory: Theory) -> u8 {
    match theory {
        Theory::Vsop2013 | Theory::Top2013 => param_set::INPOP10A,
        Theory::Vsop2010 | Theory::Top2010 => param_set::DE405,
    }
}
