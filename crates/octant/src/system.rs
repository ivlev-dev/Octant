//! Mixed-theory systems: planets from VSOP2013/VSOP2010 or TOP2013/TOP2010
//! plus the ELP2000-82B Moon in **one** call.
//!
//! A [`System`] registers one [`Planetary`] dataset per theory and, optionally,
//! an [`Elp82b`] dataset. A [`Target`] then names either a planet together with
//! the theory that should evaluate it or the Moon, and
//! [`System::states_batch`] fills a **date-major** matrix:
//!
//! ```text
//! out[date * targets.len() + target]
//! ```
//!
//! [`System::states_batch_vec`] returns the same matrix as a [`SystemBatch`],
//! an owning view with [`SystemBatch::get`] instead of manual indexing.
//!
//! # Units
//!
//! [`SystemState`] keeps the units of its source: a planet is heliocentric
//! ecliptic-J2000 in au and au/day, the Moon is geocentric ecliptic-J2000 in
//! arcseconds, kilometres and per-day rates. [`SystemState::units`] reports
//! which pair a slot carries, and [`SystemState::to_cartesian_au`] converts
//! both into a [`State<Cartesian>`] in au and au/day using the exact
//! [`AU_KM`] constant. The origin (heliocentric versus
//! geocentric) is part of the frame, not of the units, so the conversion does
//! not shift the Moon to the Sun. `to_cartesian_au()` returns `Some` for every
//! current [`SystemState::Planet`] and [`SystemState::Moon`] slot; the `Option`
//! exists for forward compatibility with the `#[non_exhaustive]` enum (a future
//! slot kind might have no au representation).
//!
//! Validity is enforced per registered dataset against the container window
//! (`Planetary::validity` per body and `Elp82b::validity()` for the Moon); the
//! system registry takes immutable dataset references, not extrapolating views,
//! so every registered dataset is range-checked.
//!
//! # What is parallel
//!
//! [`Parallelism`] selects the axis: dates ([`Parallelism::Dates`]), targets
//! within a date ([`Parallelism::Targets`]), both at once
//! ([`Parallelism::Both`]), a deterministic single-threaded call
//! ([`Parallelism::Sequential`]) or a heuristic ([`Parallelism::Auto`]). Work
//! is spread over a rayon pool only with the `parallel` feature and at least
//! [`PARALLEL_MIN_TASKS`] items on the chosen axis; otherwise the same code
//! runs sequentially. When the library initializes the global rayon pool it
//! sizes it to physical CPU cores unless `RAYON_NUM_THREADS` or the legacy
//! `RAYON_RS_NUM_CPUS` is set (in which case rayon's own configuration is left
//! untouched); an already-initialized application pool is kept. No call enters
//! a second rayon pool: all nested work-sharing stays on the process's one
//! global pool.
//!
//! # Long series: four-date batch path
//!
//! At [`BATCH_MIN_DATES`] or more dates every mode switches from per-date
//! scalar calls to the blocked planetary batch path. [`Parallelism::Sequential`]
//! evaluates each date block (up to four dates) target by target through
//! `Planetary::state_batch` and `Elp82b::state_batch` in date order, reusing
//! their thread-local workspaces and allocating no per-date memory. The
//! non-sequential modes evaluate planetary targets through
//! `Planetary::state_batch_parallel_with` in bounded staging chunks (at most
//! 256 dates), reusing the calling worker's workspace: each four-date block
//! fans its sections over the rayon pool around one shared four-date argument
//! table, so the large `trig4` table is not duplicated per worker. Lunar slots
//! are then filled either in parallel over the four-date blocks (shorter
//! series) or through `Elp82b::state_batch` in bounded chunks where ELP's own
//! date pool engages. The planetary target loop and the lunar pass are
//! sequential phases run inside one rayon worker context, so repeated section
//! loops stay on the same global pool instead of injecting an external job per
//! block. Results stay bit-identical to the per-date scalar calls, and memory
//! is bounded by one staging chunk plus the reusable thread-local workspaces
//! instead of growing with the full series length.
//!
//! Below [`BATCH_MIN_DATES`] (and for Moon-only non-sequential requests, which
//! keep their date-axis parallelism),
//! [`Parallelism::Dates`] groups the targets of a date by theory, so the
//! planetary bodies of one container are evaluated together: one workspace is
//! shared across the group and each body's shared argument table is evaluated
//! once. The grouping is prepared once per call and one reusable workspace plus
//! state buffer lives per rayon worker, so a date never allocates.
//! [`Parallelism::Targets`] and [`Parallelism::Both`] trade that sharing for
//! more parallelism.
//!
//! # Errors and atomicity
//!
//! Lengths, body support, the presence of every needed dataset and every
//! date's validity window are checked **before** the first write, so those
//! errors leave `out` untouched. The error type is [`SystemError`]; the two
//! theory-specific variants wrap the original evaluator errors,
//! [`SystemError::OutOfRange`] is reported up front for the composite call, and
//! the request-dependent variants carry the offending [`Target`].
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(all(feature = "system", feature = "mmap"))]
//! # {
//! use octant::JulianDate;
//! use octant::elp2000::File as MoonFile;
//! use octant::planetary::{Body, File as PlanetFile, Theory};
//! use octant::system::{Parallelism, System, Target};
//!
//! let vsop_file = PlanetFile::open_from_env(Theory::Vsop2013)?;
//! let top_file = PlanetFile::open_from_env(Theory::Top2013)?;
//! let moon_file = MoonFile::open_from_env()?;
//! let vsop = vsop_file.dataset()?;
//! let top = top_file.dataset()?;
//! let moon = moon_file.dataset()?;
//!
//! let system = System::new()
//!     .with_planetary(&vsop)
//!     .with_planetary(&top)
//!     .with_moon(&moon);
//!
//! let targets = [
//!     Target::planet(Theory::Vsop2013, Body::Mars),
//!     Target::planet(Theory::Top2013, Body::Neptune),
//!     Target::moon(),
//! ];
//! let dates = [JulianDate::J2000];
//! let batch = system.states_batch_vec(&targets, &dates, Parallelism::Auto)?;
//! let mars = batch.get(0, 0).expect("in range");
//! let mars_au = mars.to_cartesian_au().expect("au conversion");
//! # let _ = mars_au;
//! # }
//! # Ok(())
//! # }
//! ```

use std::error::Error;
use std::fmt;

use crate::elp2000::{self, Elp82b, LunarState};
use crate::planetary::{Body, EvalError as PlanetEvalError, Planetary, Theory, Workspace};
use crate::{AU_KM, Cartesian, JulianDate, State, Tdb};

/// Arcseconds in one radian: `648 000 / π`.
const ARCSEC_TO_RAD: f64 = core::f64::consts::PI / 648_000.0;

/// Number of items on a chosen axis before the composite uses a rayon pool.
///
/// Dates, targets and `(date, target)` pairs share the threshold: one task is
/// always sequential and two is where a pool starts to pay for itself.
pub const PARALLEL_MIN_TASKS: usize = 2;

/// Number of `(date, target)` pairs at which [`Parallelism::Auto`] prefers
/// [`Parallelism::Both`] over [`Parallelism::Dates`].
///
/// The composite benchmark shows the flat loop already winning at two dates and
/// five targets (ten pairs, over 20 % faster than the date axis) because the
/// date axis only fills two workers while `Both` uses one task per target. Four
/// pairs is the smallest useful switch; below it the pool barely matters and
/// the simpler date loop is kept.
pub const AUTO_BOTH_MIN_PAIRS: usize = 4;

/// Shortest date series for which [`System`] uses the four-date blocked
/// planetary batch path instead of per-date scalar evaluation.
///
/// Four dates fill one complete block of the planetary multi-date kernel
/// (`octant-planetary` evaluates four dates as four lanes and reads each term
/// plane once per block). Measurements on the interleaved baseline/current
/// benchmark place the crossover at four dates: two and three dates have no
/// full block and stay on the scalar path (their per-date evaluation is not
/// faster in the batch entry points because the planetary API falls back to
/// single-date calls for a partial block), as does a single date so
/// `Sequential` and `Auto` keep their old latency.
pub const BATCH_MIN_DATES: usize = 4;

/// Number of dates per blocked batch; matches the four-lane planetary kernel.
const BATCH_BLOCK_DATES: usize = 4;

/// Dates per staged chunk on the parallel long-series path.
///
/// The parallel path evaluates each target over a bounded chunk of dates
/// through the batch API and scatters it into the date-major result, so the
/// staging buffer stays at most this many states per worker regardless of the
/// requested series length (a 1000-date request does not stage the whole
/// matrix). The chunk is a multiple of four dates; the batch loop inside the
/// planetary/ELP API still walks it in four-date blocks.
#[cfg(feature = "parallel")]
const BATCH_CHUNK_DATES: usize = 256;

/// A zero planetary state, used for [`SystemState::default`] and to size
/// reusable scratch buffers.
const ZERO_PLANET: State<Cartesian> =
    State::new(Cartesian::new(0.0, 0.0, 0.0), Cartesian::new(0.0, 0.0, 0.0));

/// A zero lunar state, used to size stack staging for the Moon batch path.
const ZERO_LUNAR: LunarState = LunarState {
    longitude_arcsec: 0.0,
    latitude_arcsec: 0.0,
    distance_km: 0.0,
    longitude_rate_arcsec_per_day: 0.0,
    latitude_rate_arcsec_per_day: 0.0,
    distance_rate_km_per_day: 0.0,
};

/// One entry of a mixed system request.
///
/// The enum is `#[non_exhaustive]`: future releases may add a target kind
/// (for example another lunar or planetary theory) without a breaking change.
/// Match with a wildcard arm.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// A planet evaluated by the named theory.
    Planet {
        /// Theory whose container supplies the body.
        theory: Theory,
        /// Body to evaluate.
        body: Body,
    },
    /// The Moon from the ELP2000-82B dataset.
    Moon,
}

impl Target {
    /// A planet of `theory`.
    #[must_use]
    pub const fn planet(theory: Theory, body: Body) -> Self {
        Self::Planet { theory, body }
    }

    /// The Moon.
    #[must_use]
    pub const fn moon() -> Self {
        Self::Moon
    }

    /// The theory of a planetary target, or `None` for [`Target::Moon`].
    #[must_use]
    pub const fn theory(self) -> Option<Theory> {
        match self {
            Self::Planet { theory, .. } => Some(theory),
            Self::Moon => None,
        }
    }

    /// The body of a planetary target, or `None` for [`Target::Moon`].
    #[must_use]
    pub const fn body(self) -> Option<Body> {
        match self {
            Self::Planet { body, .. } => Some(body),
            Self::Moon => None,
        }
    }

    /// Whether this target is the Moon.
    #[must_use]
    pub const fn is_moon(self) -> bool {
        matches!(self, Self::Moon)
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Planet { theory, body } => {
                write!(f, "{} {}", theory.name(), body.name())
            }
            Self::Moon => f.write_str("Moon"),
        }
    }
}

/// The unit pair carried by a [`SystemState`].
///
/// The enum is `#[non_exhaustive]`: a future source with a different unit pair
/// can be added without a breaking change. Match with a wildcard arm.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SystemUnits {
    /// au and au/day, heliocentric ecliptic J2000.
    AstronomicalUnits,
    /// Arcseconds and kilometres, geocentric ecliptic J2000.
    ArcsecondsKilometres,
}

impl SystemUnits {
    /// A short description of the pair, for logs and diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AstronomicalUnits => "au, au/day",
            Self::ArcsecondsKilometres => "arcsec, km",
        }
    }
}

impl fmt::Display for SystemUnits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One evaluated slot of a mixed system.
///
/// The enum is `#[non_exhaustive]`: future releases may add a slot kind
/// without a breaking change. Match with a wildcard arm; use
/// [`SystemState::as_planet`], [`SystemState::as_moon`] or
/// [`SystemState::to_cartesian_au`] when the concrete slot is not needed.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SystemState {
    /// Heliocentric ecliptic-J2000 state in au and au/day.
    Planet(State<Cartesian>),
    /// Geocentric ecliptic-J2000 lunar state in arcseconds and kilometres.
    Moon(LunarState),
}

impl SystemState {
    /// The planetary state, or `None` for a lunar slot.
    #[must_use]
    pub const fn as_planet(&self) -> Option<&State<Cartesian>> {
        match self {
            Self::Planet(state) => Some(state),
            Self::Moon(_) => None,
        }
    }

    /// The lunar state, or `None` for a planetary slot.
    #[must_use]
    pub const fn as_moon(&self) -> Option<&LunarState> {
        match self {
            Self::Moon(state) => Some(state),
            Self::Planet(_) => None,
        }
    }

    /// Whether this slot holds the Moon.
    #[must_use]
    pub const fn is_moon(&self) -> bool {
        matches!(self, Self::Moon(_))
    }

    /// Whether this slot holds a planet.
    #[must_use]
    pub const fn is_planet(&self) -> bool {
        matches!(self, Self::Planet(_))
    }

    /// The unit pair of this slot.
    ///
    /// A planetary slot is in au and au/day; a lunar slot is in arcseconds,
    /// kilometres and per-day rates. [`SystemState::to_cartesian_au`] normalises
    /// both.
    #[must_use]
    pub const fn units(&self) -> SystemUnits {
        match self {
            Self::Planet(_) => SystemUnits::AstronomicalUnits,
            Self::Moon(_) => SystemUnits::ArcsecondsKilometres,
        }
    }

    /// The slot as a Cartesian state in au and au/day.
    ///
    /// A planetary slot is returned unchanged (it is already heliocentric
    /// ecliptic J2000 in au). A lunar slot is converted from its spherical
    /// geocentric form `(longitude/latitude arcsec, distance km)` to
    /// `(au, au/day)` analytically, with the exact [`AU_KM`] constant and the
    /// same angular-rate transformation the ELP2000 evaluator uses; the origin
    /// stays geocentric (the Moon is **not** shifted to the Sun).
    ///
    /// # Contract of `Option`
    ///
    /// Both current variants convert: this method returns `Some` for every
    /// [`SystemState::Planet`] and [`SystemState::Moon`] slot produced by this
    /// module (or constructed by the caller). The return type is `Option` only
    /// for forward compatibility because [`SystemState`] is
    /// `#[non_exhaustive]`: a future variant could represent a slot with no au
    /// representation, and that is the only case in which `None` would be
    /// returned. The signature is intentionally not changed to
    /// `State<Cartesian>`.
    ///
    /// # Examples
    ///
    /// ```
    /// use octant::system::SystemState;
    /// use octant::{Cartesian, State};
    ///
    /// let planet = SystemState::Planet(State::new(
    ///     Cartesian::new(1.0, 0.0, 0.0),
    ///     Cartesian::new(0.0, 1.0, 0.0),
    /// ));
    /// let cartesian = planet.to_cartesian_au().expect("current variants convert");
    /// assert_eq!(cartesian.position.x, 1.0);
    ///
    /// let lunar = SystemState::Moon(octant::elp2000::LunarState {
    ///     longitude_arcsec: 0.0,
    ///     latitude_arcsec: 0.0,
    ///     distance_km: octant::AU_KM,
    ///     longitude_rate_arcsec_per_day: 0.0,
    ///     latitude_rate_arcsec_per_day: 0.0,
    ///     distance_rate_km_per_day: octant::AU_KM,
    /// });
    /// let moon = lunar.to_cartesian_au().expect("the Moon converts");
    /// assert!((moon.position.x - 1.0).abs() < 1e-15);
    /// assert!((moon.velocity.x - 1.0).abs() < 1e-15);
    /// ```
    #[must_use]
    pub fn to_cartesian_au(&self) -> Option<State<Cartesian>> {
        match self {
            Self::Planet(state) => Some(*state),
            Self::Moon(state) => Some(lunar_to_cartesian_au(state)),
        }
    }
}

/// Converts a geocentric spherical lunar state to geocentric Cartesian au.
///
/// The angular rates are transformed with the same formulas as the ELP2000
/// evaluator, then every length is divided by the exact [`AU_KM`].
fn lunar_to_cartesian_au(state: &LunarState) -> State<Cartesian> {
    let (sin_l, cos_l) = (state.longitude_arcsec * ARCSEC_TO_RAD).sin_cos();
    let (sin_b, cos_b) = (state.latitude_arcsec * ARCSEC_TO_RAD).sin_cos();
    let longitude_rate = state.longitude_rate_arcsec_per_day * ARCSEC_TO_RAD;
    let latitude_rate = state.latitude_rate_arcsec_per_day * ARCSEC_TO_RAD;
    let radius = state.distance_km / AU_KM;
    let radius_rate = state.distance_rate_km_per_day / AU_KM;

    State::new(
        Cartesian::new(
            radius * cos_b * cos_l,
            radius * cos_b * sin_l,
            radius * sin_b,
        ),
        Cartesian::new(
            radius_rate * cos_b * cos_l
                - radius * sin_b * latitude_rate * cos_l
                - radius * cos_b * sin_l * longitude_rate,
            radius_rate * cos_b * sin_l - radius * sin_b * latitude_rate * sin_l
                + radius * cos_b * cos_l * longitude_rate,
            radius_rate * sin_b + radius * cos_b * latitude_rate,
        ),
    )
}

impl Default for SystemState {
    /// A placeholder planetary state at the origin with zero velocity.
    fn default() -> Self {
        Self::Planet(ZERO_PLANET)
    }
}

/// An owned date-major matrix of [`SystemState`] values.
///
/// [`System::states_batch_vec`] returns this type. It stores the flat states
/// together with the target width, so rows and columns are addressed by
/// [`SystemBatch::get`] or [`SystemBatch::date_states`] instead of
/// `date * targets.len() + target` arithmetic. The flat matrix stays available
/// through [`SystemBatch::as_slice`] (and `Deref`), and `len()` is its total
/// number of states.
///
/// ```text
/// get(date, target) == as_slice()[date * target_count() + target]
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct SystemBatch {
    states: Vec<SystemState>,
    width: usize,
    dates: usize,
}

impl SystemBatch {
    /// Wraps an existing flat date-major matrix.
    ///
    /// Returns `None` unless `states.len() == targets * dates`. The check uses
    /// checked multiplication, so an impossible shape cannot wrap around.
    #[must_use]
    pub fn new(states: Vec<SystemState>, targets: usize, dates: usize) -> Option<Self> {
        (targets.checked_mul(dates) == Some(states.len())).then_some(Self {
            states,
            width: targets,
            dates,
        })
    }

    /// Number of dates (rows).
    #[must_use]
    pub const fn date_count(&self) -> usize {
        self.dates
    }

    /// Number of targets per date (row width).
    #[must_use]
    pub const fn target_count(&self) -> usize {
        self.width
    }

    /// Number of states, `date_count() * target_count()`.
    #[must_use]
    pub fn len(&self) -> usize {
        self.states.len()
    }

    /// Whether the matrix holds no states.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// The state at `date` and `target`, or `None` when either is out of range.
    #[must_use]
    pub fn get(&self, date: usize, target: usize) -> Option<&SystemState> {
        if date >= self.dates || target >= self.width {
            return None;
        }
        self.states.get(date * self.width + target)
    }

    /// The `date`-th row, one state per target, or `None` when out of range.
    ///
    /// A batch with no targets still reports one empty row per date.
    #[must_use]
    pub fn date_states(&self, date: usize) -> Option<&[SystemState]> {
        if date >= self.dates {
            return None;
        }
        if self.width == 0 {
            return Some(&[]);
        }
        let start = date * self.width;
        self.states.get(start..start + self.width)
    }

    /// The flat date-major matrix.
    #[must_use]
    pub fn as_slice(&self) -> &[SystemState] {
        &self.states
    }

    /// Consumes the view and returns the flat date-major matrix.
    #[must_use]
    pub fn into_states(self) -> Vec<SystemState> {
        self.states
    }
}

impl AsRef<[SystemState]> for SystemBatch {
    fn as_ref(&self) -> &[SystemState] {
        &self.states
    }
}

impl core::ops::Deref for SystemBatch {
    type Target = [SystemState];

    fn deref(&self) -> &[SystemState] {
        &self.states
    }
}

impl From<SystemBatch> for Vec<SystemState> {
    fn from(batch: SystemBatch) -> Self {
        batch.states
    }
}

impl<'a> IntoIterator for &'a SystemBatch {
    type Item = &'a SystemState;
    type IntoIter = core::slice::Iter<'a, SystemState>;

    fn into_iter(self) -> Self::IntoIter {
        self.states.iter()
    }
}

impl IntoIterator for SystemBatch {
    type Item = SystemState;
    type IntoIter = std::vec::IntoIter<SystemState>;

    fn into_iter(self) -> Self::IntoIter {
        self.states.into_iter()
    }
}

/// Errors produced by a composite [`System`] call.
///
/// The variants that depend only on the request (lengths, body support, missing
/// datasets, validity windows) are all raised before the first output write.
/// [`SystemError::Planet`] and [`SystemError::Moon`] wrap the original
/// evaluator errors and are returned from `Error::source()`; they can occur
/// during evaluation after part of a matrix was written.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SystemError {
    /// The output slice does not hold `targets.len() * dates.len()` states.
    LengthMismatch {
        /// Number of output slots the call requires.
        expected: usize,
        /// Number of output slots supplied by the caller.
        found: usize,
    },
    /// No planetary dataset was registered for a theory a target names.
    MissingTheory {
        /// The target whose theory has no dataset.
        target: Target,
    },
    /// A [`Target::Moon`] was requested but no lunar dataset was registered.
    MissingMoon,
    /// The theory in the registered container does not carry the body.
    UnsupportedBody {
        /// The rejected target.
        target: Target,
    },
    /// A date lies outside the validity window of a target.
    ///
    /// The window comes from the registered container, not from the theory's
    /// documented span. [`System`] validates every registered dataset against
    /// its container window.
    OutOfRange {
        /// The target whose window rejected the date.
        target: Target,
        /// First valid Julian date (TDB).
        start_jd: f64,
        /// Last valid Julian date (TDB).
        end_jd: f64,
        /// Requested Julian date (TDB).
        jd: f64,
    },
    /// A planetary evaluation failed after validation.
    Planet(PlanetEvalError),
    /// A lunar evaluation failed after validation.
    Moon(elp2000::EvalError),
}

impl fmt::Display for SystemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LengthMismatch { expected, found } => write!(
                f,
                "output length {found} does not match the {expected} required system states"
            ),
            Self::MissingTheory { target } => {
                write!(f, "no planetary dataset is registered for {target}")
            }
            Self::MissingMoon => f.write_str("no lunar (ELP2000-82B) dataset is registered"),
            Self::UnsupportedBody { target } => {
                write!(f, "{target} is not part of the requested theory")
            }
            Self::OutOfRange {
                target,
                start_jd,
                end_jd,
                jd,
            } => write!(
                f,
                "{target} is valid in JD {start_jd}..={end_jd}, requested {jd}; \
                 use extrapolate() on the dataset to evaluate outside"
            ),
            Self::Planet(error) => write!(f, "planetary evaluation failed: {error}"),
            Self::Moon(error) => write!(f, "lunar evaluation failed: {error}"),
        }
    }
}

impl Error for SystemError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Planet(error) => Some(error),
            Self::Moon(error) => Some(error),
            _ => None,
        }
    }
}

impl From<PlanetEvalError> for SystemError {
    fn from(error: PlanetEvalError) -> Self {
        Self::Planet(error)
    }
}

impl From<elp2000::EvalError> for SystemError {
    fn from(error: elp2000::EvalError) -> Self {
        Self::Moon(error)
    }
}

/// Which axis a composite call parallelises.
///
/// The enum is non-exhaustive: future releases may add axes (for example one
/// task per theory, or a bounded worker count) without breaking callers.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Parallelism {
    /// Resolves by request shape (`Parallelism::resolve`): `dates <= 1 &&
    /// targets <= 1` uses [`Parallelism::Sequential`]; otherwise exactly one
    /// date uses [`Parallelism::Targets`]; otherwise more than one target with
    /// at least [`AUTO_BOTH_MIN_PAIRS`] `(date, target)` pairs uses
    /// [`Parallelism::Both`]; everything else uses [`Parallelism::Dates`].
    #[default]
    Auto,
    /// Single-threaded, date-major evaluation in request order.
    ///
    /// This is the deterministic reference mode: it never enters a rayon pool,
    /// even with the `parallel` feature and a request large enough for a
    /// parallel mode, so results and timing are reproducible on any machine.
    /// From [`BATCH_MIN_DATES`] dates it walks four-date blocks through the
    /// serial planetary/lunar batch APIs. [`Parallelism::Auto`] selects it for
    /// the `1 x 1` request.
    Sequential,
    /// Parallel dates below [`BATCH_MIN_DATES`]. Within a date the targets are
    /// grouped by theory and evaluated sequentially with one shared workspace
    /// per group. Longer series with a planetary target use the blocked batch
    /// path instead (see [`System`]).
    Dates,
    /// Parallel targets within each date below [`BATCH_MIN_DATES`], dates
    /// processed in order. Longer series with a planetary target use the
    /// blocked batch path instead.
    Targets,
    /// One flat parallel loop over every `(date, target)` pair below
    /// [`BATCH_MIN_DATES`]. Longer series with a planetary target use the
    /// blocked batch path instead.
    Both,
}

impl Parallelism {
    /// Resolves [`Parallelism::Auto`] against the request shape.
    ///
    /// A single target at a single date is the sequential shape; one date with
    /// several targets spreads the targets; several dates with more than one
    /// target use the flat [`Mode::Both`] loop once it has at least
    /// [`AUTO_BOTH_MIN_PAIRS`] pairs, because the benchmark shows it balances
    /// the pool better than the date axis alone. Everything else uses
    /// [`Mode::Dates`], whose per-worker planetary workspace pays off on long
    /// single-target series.
    const fn resolve(self, targets: usize, dates: usize) -> Mode {
        match self {
            Self::Auto => {
                if dates <= 1 && targets <= 1 {
                    Mode::Sequential
                } else if dates == 1 {
                    Mode::Targets
                } else if targets > 1 && dates.saturating_mul(targets) >= AUTO_BOTH_MIN_PAIRS {
                    Mode::Both
                } else {
                    Mode::Dates
                }
            }
            Self::Sequential => Mode::Sequential,
            Self::Dates => Mode::Dates,
            Self::Targets => Mode::Targets,
            Self::Both => Mode::Both,
        }
    }
}

/// The resolved evaluation mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Sequential,
    Dates,
    Targets,
    Both,
}

/// A registry of the datasets a mixed system needs.
///
/// Build it with [`System::new`] and the `with_*` methods. Registration is
/// keyed by the dataset's own [`Planetary::theory`], so there is no separate
/// theory argument that could disagree with the data.
pub struct System<'a> {
    planetary: [Option<&'a Planetary<'a>>; 4],
    moon: Option<&'a Elp82b<'a>>,
}

impl Default for System<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> System<'a> {
    /// An empty registry.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            planetary: [None; 4],
            moon: None,
        }
    }

    /// Registers a planetary dataset under its own [`Planetary::theory`].
    ///
    /// The theory is read from the dataset, so it cannot disagree with the
    /// container: registering the same theory twice replaces the earlier
    /// dataset.
    #[must_use]
    pub fn with_planetary(mut self, dataset: &'a Planetary<'a>) -> Self {
        self.planetary[theory_slot(dataset.theory())] = Some(dataset);
        self
    }

    /// Registers the ELP2000-82B lunar dataset.
    #[must_use]
    pub fn with_moon(mut self, moon: &'a Elp82b<'a>) -> Self {
        self.moon = Some(moon);
        self
    }

    /// Evaluates `targets` at every date into a date-major matrix.
    ///
    /// `out` must hold `targets.len() * times.len()` slots; the block for date
    /// `i` starts at `i * targets.len()`, and `out[i * targets.len() + j]`
    /// receives `targets[j]`.
    ///
    /// From [`BATCH_MIN_DATES`] dates (with at least one planetary target)
    /// the call switches to the four-date blocked batch path described in the
    /// module documentation, regardless of which [`Parallelism`] axis was
    /// selected; [`Parallelism::Sequential`] still never enters a rayon pool.
    ///
    /// # Errors
    ///
    /// [`SystemError::LengthMismatch`] for a wrong output length,
    /// [`SystemError::MissingTheory`] / [`SystemError::MissingMoon`] for an
    /// unregistered dataset, [`SystemError::UnsupportedBody`] for a body the
    /// theory does not carry, or [`SystemError::OutOfRange`]. All of those are
    /// raised before the first write. A later [`SystemError::Planet`] or
    /// [`SystemError::Moon`] (for example a degenerate element set) may leave a
    /// partially written matrix.
    pub fn states_batch(
        &self,
        targets: &[Target],
        times: &[JulianDate<Tdb>],
        out: &mut [SystemState],
        parallelism: Parallelism,
    ) -> Result<(), SystemError> {
        self.validate(targets, times, out.len())?;
        if out.is_empty() {
            return Ok(());
        }
        let mode = parallelism.resolve(targets.len(), times.len());
        if times.len() >= BATCH_MIN_DATES {
            if mode == Mode::Sequential {
                return self.eval_batch_serial(targets, times, out);
            }
            if targets
                .iter()
                .any(|target| matches!(target, Target::Planet { .. }))
            {
                return self.eval_batch_parallel(targets, times, out);
            }
        }
        match mode {
            Mode::Sequential | Mode::Dates => {
                // Grouping allocates once per call, never per date.
                let plan = self.plan(targets)?;
                if mode == Mode::Sequential {
                    self.eval_dates_serial(&plan, times, out)
                } else {
                    self.eval_dates(&plan, times, out)
                }
            }
            Mode::Targets => self.eval_targets(targets, times, out),
            Mode::Both => self.eval_both(targets, times, out),
        }
    }

    /// [`System::states_batch`] with [`Parallelism::Auto`].
    ///
    /// # Errors
    ///
    /// See [`System::states_batch`].
    pub fn states_batch_auto(
        &self,
        targets: &[Target],
        times: &[JulianDate<Tdb>],
        out: &mut [SystemState],
    ) -> Result<(), SystemError> {
        self.states_batch(targets, times, out, Parallelism::Auto)
    }

    /// Evaluates `targets` at one date.
    ///
    /// `out` must hold one slot per target, in target order.
    ///
    /// # Errors
    ///
    /// See [`System::states_batch`].
    pub fn states(
        &self,
        targets: &[Target],
        time: JulianDate<Tdb>,
        out: &mut [SystemState],
        parallelism: Parallelism,
    ) -> Result<(), SystemError> {
        self.states_batch(targets, core::slice::from_ref(&time), out, parallelism)
    }

    /// [`System::states`] with [`Parallelism::Auto`].
    ///
    /// # Errors
    ///
    /// See [`System::states_batch`].
    pub fn states_auto(
        &self,
        targets: &[Target],
        time: JulianDate<Tdb>,
        out: &mut [SystemState],
    ) -> Result<(), SystemError> {
        self.states(targets, time, out, Parallelism::Auto)
    }

    /// Allocates the date-major matrix and evaluates it.
    ///
    /// The returned [`SystemBatch`] owns the flat `Vec<SystemState>` and the
    /// target width, so [`SystemBatch::get`] replaces manual
    /// `date * targets.len() + target` indexing.
    ///
    /// # Errors
    ///
    /// See [`System::states_batch`].
    pub fn states_batch_vec(
        &self,
        targets: &[Target],
        times: &[JulianDate<Tdb>],
        parallelism: Parallelism,
    ) -> Result<SystemBatch, SystemError> {
        let mut states = vec![SystemState::default(); targets.len().saturating_mul(times.len())];
        self.states_batch(targets, times, &mut states, parallelism)?;
        Ok(SystemBatch {
            states,
            width: targets.len(),
            dates: times.len(),
        })
    }

    /// Allocates one slot per target and evaluates a single date.
    ///
    /// # Errors
    ///
    /// See [`System::states_batch`].
    pub fn states_vec(
        &self,
        targets: &[Target],
        time: JulianDate<Tdb>,
        parallelism: Parallelism,
    ) -> Result<Vec<SystemState>, SystemError> {
        let mut out = vec![SystemState::default(); targets.len()];
        self.states(targets, time, &mut out, parallelism)?;
        Ok(out)
    }

    /// The registered planetary dataset of a planetary target.
    fn dataset(&self, target: Target) -> Result<&'a Planetary<'a>, SystemError> {
        match target {
            Target::Planet { theory, .. } => {
                self.planetary[theory_slot(theory)].ok_or(SystemError::MissingTheory { target })
            }
            Target::Moon => Err(SystemError::MissingMoon),
        }
    }

    /// Checks everything that can be checked before the first write.
    fn validate(
        &self,
        targets: &[Target],
        times: &[JulianDate<Tdb>],
        out_len: usize,
    ) -> Result<(), SystemError> {
        let expected = targets.len().saturating_mul(times.len());
        if out_len != expected {
            return Err(SystemError::LengthMismatch {
                expected,
                found: out_len,
            });
        }

        // Structural checks first: they do not need a dataset, so a TOP
        // container asked for the Earth is `UnsupportedBody` even when no
        // container is registered at all.
        for target in targets {
            match target {
                Target::Planet { theory, body } => {
                    if !theory.bodies().contains(body) {
                        return Err(SystemError::UnsupportedBody { target: *target });
                    }
                }
                Target::Moon => {
                    if self.moon.is_none() {
                        return Err(SystemError::MissingMoon);
                    }
                }
            }
        }

        for target in targets {
            if let Target::Planet { body, .. } = target {
                let dataset = self.dataset(*target)?;
                if !dataset.has(*body) {
                    return Err(SystemError::UnsupportedBody { target: *target });
                }
            }
        }

        // Every date of every target, before the first write.
        for target in targets {
            match target {
                Target::Planet { body, .. } => {
                    let dataset = self.dataset(*target)?;
                    let Some((start_jd, end_jd)) = dataset.validity(*body) else {
                        continue;
                    };
                    for time in times {
                        let jd = time.to_jd();
                        if jd < start_jd || jd > end_jd {
                            return Err(SystemError::OutOfRange {
                                target: *target,
                                start_jd,
                                end_jd,
                                jd,
                            });
                        }
                    }
                }
                Target::Moon => {
                    let moon = self.moon.ok_or(SystemError::MissingMoon)?;
                    let Some((start_jd, end_jd)) = moon.validity() else {
                        continue;
                    };
                    for time in times {
                        let jd = time.to_jd();
                        if jd < start_jd || jd > end_jd {
                            return Err(SystemError::OutOfRange {
                                target: *target,
                                start_jd,
                                end_jd,
                                jd,
                            });
                        }
                    }
                }
            }
        }

        Ok(())
    }

    /// Groups the targets of one date by theory.
    fn plan(&self, targets: &[Target]) -> Result<Plan<'a>, SystemError> {
        let mut groups: [Option<Group<'a>>; 4] = [None, None, None, None];
        let mut moon_slots = InlineList::new(0);
        let mut max_arguments = 0_usize;
        for (slot, target) in targets.iter().enumerate() {
            match target {
                Target::Planet { theory, body } => {
                    let dataset = self.dataset(*target)?;
                    let group = groups[theory_slot(*theory)].get_or_insert_with(|| Group {
                        dataset,
                        bodies: InlineList::new(Body::ALL[0]),
                        slots: InlineList::new(0),
                    });
                    group.bodies.push(*body);
                    group.slots.push(slot);
                    max_arguments = max_arguments.max(body_argument_count(dataset, *body));
                }
                Target::Moon => moon_slots.push(slot),
            }
        }
        let max_bodies = groups
            .iter()
            .flatten()
            .map(|group| group.bodies.len())
            .max()
            .unwrap_or(0);
        Ok(Plan {
            width: targets.len(),
            groups,
            moon_slots,
            max_arguments,
            max_bodies,
        })
    }

    /// Long-series path without a rayon pool: four-date blocks in date order.
    ///
    /// Each block evaluates every target through the planetary or lunar batch
    /// API over the block's dates. The planetary batch reuses its thread-local
    /// workspace, and the four-date kernel reads each term plane once for the
    /// four lanes, exactly as the single-target batch entry points do. Memory is
    /// bounded by one block and the reusable TLS workspace, never by the whole
    /// date series.
    fn eval_batch_serial(
        &self,
        targets: &[Target],
        times: &[JulianDate<Tdb>],
        out: &mut [SystemState],
    ) -> Result<(), SystemError> {
        let width = targets.len();
        let stride = width.saturating_mul(BATCH_BLOCK_DATES);
        for (block, times_chunk) in out.chunks_mut(stride).zip(times.chunks(BATCH_BLOCK_DATES)) {
            for (slot, &target) in targets.iter().enumerate() {
                self.eval_batch_slot_into(target, times_chunk, block, width, slot)?;
            }
        }
        Ok(())
    }

    /// Parallel long-series path: staged target chunks with shared section
    /// parallelism.
    ///
    /// Planetary targets are evaluated over bounded [`BATCH_CHUNK_DATES`]
    /// chunks through [`Planetary::state_batch_parallel_with`], using the
    /// calling thread's [`WorkerScratch`] workspace and chunk staging; the
    /// planetary API fans each four-date block's sections over the pool around
    /// one shared four-date argument table (so the large `trig4` table is
    /// never duplicated per worker). The result is scattered into the
    /// date-major matrix. Lunar slots are then filled either through
    /// [`Elp82b::state_batch`] over bounded chunks (long series, where ELP's
    /// own date pool engages) or by one parallel loop over the four-date
    /// blocks for shorter series. The whole inner sequence runs inside one
    /// rayon worker context (`rayon::join`), so the repeated section par loops
    /// stay on the same global pool and do not bounce through the global
    /// injector; the phases are still sequential. Without the `parallel`
    /// feature this is the serial path.
    fn eval_batch_parallel(
        &self,
        targets: &[Target],
        times: &[JulianDate<Tdb>],
        out: &mut [SystemState],
    ) -> Result<(), SystemError> {
        #[cfg(feature = "parallel")]
        if times.len() >= PARALLEL_MIN_TASKS {
            ensure_parallel_pool();
            return WorkerScratch::with(|scratch| {
                let (result, ()) = rayon::join(
                    || self.eval_batch_parallel_inner(targets, times, out, scratch),
                    || (),
                );
                result
            });
        }

        self.eval_batch_serial(targets, times, out)
    }

    /// Body of [`System::eval_batch_parallel`], running inside one rayon
    /// worker context with the caller's [`WorkerScratch`] borrowed.
    #[cfg(feature = "parallel")]
    fn eval_batch_parallel_inner(
        &self,
        targets: &[Target],
        times: &[JulianDate<Tdb>],
        out: &mut [SystemState],
        scratch: &mut WorkerScratch,
    ) -> Result<(), SystemError> {
        use rayon::prelude::*;

        let width = targets.len();
        let stride = width.saturating_mul(BATCH_BLOCK_DATES);
        let planet_chunk = times.len().min(BATCH_CHUNK_DATES);
        for (slot, &target) in targets.iter().enumerate() {
            let Target::Planet { body, .. } = target else {
                continue;
            };
            let dataset = self.dataset(target)?;
            scratch.prepare_planet_batch(planet_chunk);
            let mut start = 0_usize;
            for times_chunk in times.chunks(BATCH_CHUNK_DATES) {
                let count = times_chunk.len();
                let states = &mut scratch.planet_batch[..count];
                dataset
                    .state_batch_parallel_with(body, times_chunk, states, &mut scratch.workspace)
                    .map_err(SystemError::Planet)?;
                for (offset, state) in states.iter().enumerate() {
                    out[(start + offset) * width + slot] = SystemState::Planet(*state);
                }
                start += count;
            }
        }
        if targets.iter().any(|target| target.is_moon()) {
            if times.len() >= crate::elp2000::PARALLEL_MIN_DATES {
                let moon = self.moon.ok_or(SystemError::MissingMoon)?;
                let moon_chunk = times.len().min(BATCH_CHUNK_DATES);
                for (slot, &target) in targets.iter().enumerate() {
                    if !target.is_moon() {
                        continue;
                    }
                    scratch.prepare_moon_batch(moon_chunk);
                    let mut start = 0_usize;
                    for times_chunk in times.chunks(BATCH_CHUNK_DATES) {
                        let count = times_chunk.len();
                        let states = &mut scratch.moon_batch[..count];
                        moon.state_batch(times_chunk, states)
                            .map_err(SystemError::Moon)?;
                        for (offset, state) in states.iter().enumerate() {
                            out[(start + offset) * width + slot] = SystemState::Moon(*state);
                        }
                        start += count;
                    }
                }
            } else {
                out.par_chunks_mut(stride)
                    .zip(times.par_chunks(BATCH_BLOCK_DATES))
                    .try_for_each(|(block, times_chunk)| {
                        for (slot, &target) in targets.iter().enumerate() {
                            if target.is_moon() {
                                self.eval_batch_slot_into(target, times_chunk, block, width, slot)?;
                            }
                        }
                        Ok::<(), SystemError>(())
                    })?;
            }
        }
        Ok(())
    }

    /// Evaluates one target over one date block into a strided output block.
    ///
    /// `out` holds `times.len()` date rows of `width` slots; this writes
    /// `out[date * width + slot]`. A planet is evaluated through
    /// [`Planetary::state_batch`], the Moon through
    /// [`Elp82b::state_batch`], so both keep their exact per-date values and
    /// units.
    fn eval_batch_slot_into(
        &self,
        target: Target,
        times: &[JulianDate<Tdb>],
        out: &mut [SystemState],
        width: usize,
        slot: usize,
    ) -> Result<(), SystemError> {
        let count = times.len();
        debug_assert!(count <= BATCH_BLOCK_DATES);
        match target {
            Target::Planet { body, .. } => {
                let dataset = self.dataset(target)?;
                let mut states = [ZERO_PLANET; BATCH_BLOCK_DATES];
                dataset
                    .state_batch(body, times, &mut states[..count])
                    .map_err(SystemError::Planet)?;
                for (date, state) in states[..count].iter().enumerate() {
                    out[date * width + slot] = SystemState::Planet(*state);
                }
            }
            Target::Moon => {
                let moon = self.moon.ok_or(SystemError::MissingMoon)?;
                let mut states = [ZERO_LUNAR; BATCH_BLOCK_DATES];
                moon.state_batch(times, &mut states[..count])
                    .map_err(SystemError::Moon)?;
                for (date, state) in states[..count].iter().enumerate() {
                    out[date * width + slot] = SystemState::Moon(*state);
                }
            }
        }
        Ok(())
    }

    /// Parallel dates, sequential target groups inside each date.
    ///
    /// One [`WorkerScratch`] lives per rayon worker (or one for the whole
    /// sequential loop), so both the planetary workspace and the per-group
    /// state buffer are allocated once per worker instead of once per date.
    fn eval_dates(
        &self,
        plan: &Plan<'a>,
        times: &[JulianDate<Tdb>],
        out: &mut [SystemState],
    ) -> Result<(), SystemError> {
        #[cfg(feature = "parallel")]
        if times.len() >= PARALLEL_MIN_TASKS {
            use rayon::prelude::*;

            ensure_parallel_pool();
            let width = plan.width;
            out.par_chunks_mut(width)
                .zip(times.par_iter())
                .try_for_each(|(block, &time)| {
                    WorkerScratch::with(|scratch| {
                        scratch.prepare(plan.max_arguments, plan.max_bodies);
                        self.eval_date(plan, time, block, scratch)
                    })
                })?;
            return Ok(());
        }

        self.eval_dates_serial(plan, times, out)
    }

    /// [`System::eval_dates`] without a rayon pool.
    ///
    /// This is the body of [`Parallelism::Sequential`] and the fallback of the
    /// parallel path, so both produce identical states in date order.
    fn eval_dates_serial(
        &self,
        plan: &Plan<'a>,
        times: &[JulianDate<Tdb>],
        out: &mut [SystemState],
    ) -> Result<(), SystemError> {
        WorkerScratch::with(|scratch| {
            scratch.prepare(plan.max_arguments, plan.max_bodies);
            for (block, &time) in out.chunks_mut(plan.width).zip(times) {
                self.eval_date(plan, time, block, scratch)?;
            }
            Ok(())
        })
    }

    /// One date of [`Mode::Dates`]: groups by theory, Moon afterwards.
    fn eval_date(
        &self,
        plan: &Plan<'a>,
        time: JulianDate<Tdb>,
        out: &mut [SystemState],
        scratch: &mut WorkerScratch,
    ) -> Result<(), SystemError> {
        for group in plan.groups.iter().flatten() {
            let bodies = group.bodies.as_slice();
            let count = bodies.len();
            scratch.states.resize(count, ZERO_PLANET);
            group
                .dataset
                .states_for_bodies_at_with(
                    bodies,
                    time,
                    &mut scratch.states[..count],
                    &mut scratch.workspace,
                )
                .map_err(SystemError::Planet)?;
            for (value, &slot) in scratch.states[..count].iter().zip(group.slots.as_slice()) {
                out[slot] = SystemState::Planet(*value);
            }
        }

        let moon = self.moon.ok_or(SystemError::MissingMoon)?;
        for &slot in plan.moon_slots.as_slice() {
            out[slot] = SystemState::Moon(moon.state(time).map_err(SystemError::Moon)?);
        }
        Ok(())
    }

    /// Parallel targets per date, dates in order.
    fn eval_targets(
        &self,
        targets: &[Target],
        times: &[JulianDate<Tdb>],
        out: &mut [SystemState],
    ) -> Result<(), SystemError> {
        let width = targets.len();
        for (block, &time) in out.chunks_mut(width).zip(times) {
            #[cfg(feature = "parallel")]
            if width >= PARALLEL_MIN_TASKS {
                use rayon::prelude::*;

                ensure_parallel_pool();
                block.par_iter_mut().zip(targets.par_iter()).try_for_each(
                    |(slot, &target)| -> Result<(), SystemError> {
                        *slot = self.eval_target(target, time)?;
                        Ok(())
                    },
                )?;
                continue;
            }

            for (slot, &target) in block.iter_mut().zip(targets) {
                *slot = self.eval_target(target, time)?;
            }
        }
        Ok(())
    }

    /// One flat parallel loop over every `(date, target)` pair.
    fn eval_both(
        &self,
        targets: &[Target],
        times: &[JulianDate<Tdb>],
        out: &mut [SystemState],
    ) -> Result<(), SystemError> {
        let width = targets.len();

        #[cfg(feature = "parallel")]
        if out.len() >= PARALLEL_MIN_TASKS {
            use rayon::prelude::*;

            ensure_parallel_pool();
            out.par_iter_mut().enumerate().try_for_each(
                |(index, slot)| -> Result<(), SystemError> {
                    *slot = self.eval_target(targets[index % width], times[index / width])?;
                    Ok(())
                },
            )?;
            return Ok(());
        }

        for (index, slot) in out.iter_mut().enumerate() {
            *slot = self.eval_target(targets[index % width], times[index / width])?;
        }
        Ok(())
    }

    /// Evaluates one target at one date on the scalar paths.
    fn eval_target(
        &self,
        target: Target,
        time: JulianDate<Tdb>,
    ) -> Result<SystemState, SystemError> {
        match target {
            Target::Planet { body, .. } => self
                .dataset(target)?
                .state(body, time)
                .map(SystemState::Planet)
                .map_err(SystemError::Planet),
            Target::Moon => self
                .moon
                .ok_or(SystemError::MissingMoon)?
                .state(time)
                .map(SystemState::Moon)
                .map_err(SystemError::Moon),
        }
    }
}

impl fmt::Debug for System<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut list = f.debug_list();
        for theory in Theory::ALL {
            if let Some(dataset) = self.planetary[theory_slot(theory)] {
                list.entry(&(theory.name(), dataset.kernel_name()));
            }
        }
        list.entry(&("moon", self.moon.is_some()));
        list.finish()
    }
}

/// Fixed-slot registry index of a theory (container ids are `6..=9`).
const fn theory_slot(theory: Theory) -> usize {
    (theory.id() as usize) - 6
}

/// The targets of one date that share a planetary container.
struct Group<'a> {
    dataset: &'a Planetary<'a>,
    bodies: InlineList<Body, INLINE_TARGETS>,
    slots: InlineList<usize, INLINE_TARGETS>,
}

/// A small fixed-capacity list that spills to the heap only for long requests.
struct InlineList<T: Copy, const N: usize> {
    inline: [T; N],
    len: usize,
    heap: Option<Vec<T>>,
}

impl<T: Copy, const N: usize> InlineList<T, N> {
    const fn new(empty: T) -> Self {
        Self {
            inline: [empty; N],
            len: 0,
            heap: None,
        }
    }

    fn push(&mut self, value: T) {
        if let Some(heap) = &mut self.heap {
            heap.push(value);
        } else if self.len < N {
            self.inline[self.len] = value;
            self.len += 1;
        } else {
            let mut heap = Vec::with_capacity(N.saturating_mul(2));
            heap.extend_from_slice(&self.inline[..self.len]);
            heap.push(value);
            self.heap = Some(heap);
        }
    }

    fn as_slice(&self) -> &[T] {
        match &self.heap {
            Some(heap) => heap.as_slice(),
            None => &self.inline[..self.len],
        }
    }

    fn len(&self) -> usize {
        self.as_slice().len()
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.as_slice().is_empty()
    }
}

/// Inline capacity for a date's target slots before spilling to the heap.
const INLINE_TARGETS: usize = 16;

/// A prepared [`Mode::Dates`] evaluation.
struct Plan<'a> {
    /// Targets per date (the stride of the date-major matrix).
    width: usize,
    groups: [Option<Group<'a>>; 4],
    moon_slots: InlineList<usize, INLINE_TARGETS>,
    /// Largest distinct-argument table among the requested bodies.
    max_arguments: usize,
    /// Largest number of bodies in one theory group.
    max_bodies: usize,
}

/// Number of distinct arguments stored for `body` in `dataset`.
///
/// The container's first section for a body carries its shared argument table;
/// returning zero simply leaves the workspace to grow lazily.
fn body_argument_count(dataset: &Planetary<'_>, body: Body) -> usize {
    let Some(section) = dataset.container().sections_for_body(body.id()).next() else {
        return 0;
    };
    let Ok(bank) = section.schema6_bank() else {
        return 0;
    };
    match bank.view() {
        octant_data::Schema6View::Linear(view) => view.argument_count(),
        octant_data::Schema6View::MultiArg(_) => 0,
        _ => 0,
    }
}

/// Per-worker reusable buffers for [`Mode::Dates`].
///
/// The planetary workspace keeps every body's `sin`/`cos` argument table
/// allocated; `states` is the per-group output staging area. One of these is
/// cached per thread, so neither dates nor calls allocate after warm-up.
struct WorkerScratch {
    workspace: Workspace,
    states: Vec<State<Cartesian>>,
    /// Bounded planetary staging for one target chunk on the parallel path.
    #[cfg(feature = "parallel")]
    planet_batch: Vec<State<Cartesian>>,
    /// Bounded lunar staging for one target chunk on the parallel path.
    #[cfg(feature = "parallel")]
    moon_batch: Vec<LunarState>,
}

std::thread_local! {
    static SCRATCH: core::cell::RefCell<WorkerScratch> =
        const { core::cell::RefCell::new(WorkerScratch::new()) };
}

impl WorkerScratch {
    /// Empty buffers; the workspace and the state vector grow on first use.
    const fn new() -> Self {
        Self {
            workspace: Workspace::new(),
            states: Vec::new(),
            #[cfg(feature = "parallel")]
            planet_batch: Vec::new(),
            #[cfg(feature = "parallel")]
            moon_batch: Vec::new(),
        }
    }

    /// Sizes the bounded planetary staging buffer.
    #[cfg(feature = "parallel")]
    fn prepare_planet_batch(&mut self, dates: usize) {
        if self.planet_batch.len() < dates {
            self.planet_batch.resize(dates, ZERO_PLANET);
        }
    }

    /// Sizes the bounded lunar staging buffer.
    #[cfg(feature = "parallel")]
    fn prepare_moon_batch(&mut self, dates: usize) {
        if self.moon_batch.len() < dates {
            self.moon_batch.resize(dates, ZERO_LUNAR);
        }
    }

    /// Runs `f` with the calling thread's cached scratch buffers.
    fn with<R>(f: impl FnOnce(&mut Self) -> R) -> R {
        SCRATCH.with(|cell| f(&mut cell.borrow_mut()))
    }

    /// Sizes the buffers for the largest body table and theory group up front.
    fn prepare(&mut self, arguments: usize, bodies: usize) {
        if self.workspace.capacity() < arguments {
            self.workspace = Workspace::with_capacity(arguments);
        }
        if self.states.capacity() < bodies {
            self.states
                .reserve_exact(bodies.saturating_sub(self.states.len()));
        }
    }
}

/// Sizes the global rayon pool to physical cores on the first library use.
///
/// An explicit `RAYON_NUM_THREADS` (or legacy `RAYON_RS_NUM_CPUS`) is left to
/// rayon, and an application that already initialized the global pool or runs
/// inside its own pool keeps its configuration.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_resolves_by_request_shape() {
        // One date and one target is the deterministic sequential shape.
        assert_eq!(Parallelism::Auto.resolve(1, 1), Mode::Sequential);
        // One date with several targets spreads the targets.
        assert_eq!(Parallelism::Auto.resolve(5, 1), Mode::Targets);
        // A single target never needs the flat pair loop.
        assert_eq!(Parallelism::Auto.resolve(1, 1000), Mode::Dates);
        // Several dates and targets: `Both` from the calibrated pair count.
        assert_eq!(Parallelism::Auto.resolve(2, 2), Mode::Both);
        assert_eq!(Parallelism::Auto.resolve(5, 2), Mode::Both);
        assert_eq!(Parallelism::Auto.resolve(5, 1000), Mode::Both);
        // An empty request is sequential too.
        assert_eq!(Parallelism::Auto.resolve(0, 0), Mode::Sequential);
        // Explicit modes ignore the request shape.
        assert_eq!(Parallelism::Sequential.resolve(5, 1000), Mode::Sequential);
        assert_eq!(Parallelism::Dates.resolve(5, 1000), Mode::Dates);
        assert_eq!(Parallelism::Targets.resolve(5, 1000), Mode::Targets);
        assert_eq!(Parallelism::Both.resolve(1, 1), Mode::Both);
    }

    #[test]
    fn target_accessors_and_display() {
        let planet = Target::planet(Theory::Vsop2013, Body::Mars);
        assert_eq!(planet.theory(), Some(Theory::Vsop2013));
        assert_eq!(planet.body(), Some(Body::Mars));
        assert!(!planet.is_moon());
        assert_eq!(planet.to_string(), "vsop2013 Mars");

        let moon = Target::moon();
        assert_eq!(moon.theory(), None);
        assert_eq!(moon.body(), None);
        assert!(moon.is_moon());
        assert_eq!(moon.to_string(), "Moon");
    }

    #[test]
    fn state_units_follow_the_slot() {
        let planet = SystemState::Planet(ZERO_PLANET);
        assert!(planet.is_planet());
        assert!(!planet.is_moon());
        assert_eq!(planet.units(), SystemUnits::AstronomicalUnits);
        assert_eq!(planet.units().as_str(), "au, au/day");
        assert_eq!(planet.units().to_string(), "au, au/day");
        assert_eq!(planet.to_cartesian_au(), Some(ZERO_PLANET));

        let lunar = LunarState {
            longitude_arcsec: 0.0,
            latitude_arcsec: 0.0,
            distance_km: AU_KM,
            longitude_rate_arcsec_per_day: 0.0,
            latitude_rate_arcsec_per_day: 0.0,
            distance_rate_km_per_day: AU_KM,
        };
        let moon = SystemState::Moon(lunar);
        assert!(moon.is_moon());
        assert!(!moon.is_planet());
        assert_eq!(moon.units(), SystemUnits::ArcsecondsKilometres);
        let cartesian = moon.to_cartesian_au().expect("the Moon converts");
        assert!((cartesian.position.x - 1.0).abs() < 1e-15);
        assert!(cartesian.position.y.abs() < 1e-15);
        assert!(cartesian.position.z.abs() < 1e-15);
        assert!((cartesian.velocity.x - 1.0).abs() < 1e-15);
    }

    #[test]
    fn lunar_arcseconds_convert_to_cartesian_au() {
        // A quarter turn east, on the equator, one au away: +Y.
        let lunar = LunarState {
            longitude_arcsec: 324_000.0,
            latitude_arcsec: 0.0,
            distance_km: 2.0 * AU_KM,
            longitude_rate_arcsec_per_day: 0.0,
            latitude_rate_arcsec_per_day: 0.0,
            distance_rate_km_per_day: 0.0,
        };
        let state = lunar_to_cartesian_au(&lunar);
        assert!(state.position.x.abs() < 1e-15);
        assert!((state.position.y - 2.0).abs() < 1e-15);
        assert!(state.position.z.abs() < 1e-15);

        // A 90 degree latitude is the pole, `r` along +Z.
        let pole = LunarState {
            longitude_arcsec: 0.0,
            latitude_arcsec: 324_000.0,
            distance_km: AU_KM,
            longitude_rate_arcsec_per_day: 0.0,
            latitude_rate_arcsec_per_day: 0.0,
            distance_rate_km_per_day: 0.0,
        };
        let state = lunar_to_cartesian_au(&pole);
        assert!(state.position.x.abs() < 1e-12);
        assert!(state.position.y.abs() < 1e-12);
        assert!((state.position.z - 1.0).abs() < 1e-15);
    }

    #[test]
    fn batch_view_indexes_like_the_flat_matrix() {
        let states = vec![
            SystemState::Planet(State::new(
                Cartesian::new(1.0, 0.0, 0.0),
                Cartesian::new(0.0, 0.0, 0.0),
            )),
            SystemState::Planet(State::new(
                Cartesian::new(2.0, 0.0, 0.0),
                Cartesian::new(0.0, 0.0, 0.0),
            )),
            SystemState::Planet(State::new(
                Cartesian::new(3.0, 0.0, 0.0),
                Cartesian::new(0.0, 0.0, 0.0),
            )),
            SystemState::Planet(State::new(
                Cartesian::new(4.0, 0.0, 0.0),
                Cartesian::new(0.0, 0.0, 0.0),
            )),
            SystemState::Planet(State::new(
                Cartesian::new(5.0, 0.0, 0.0),
                Cartesian::new(0.0, 0.0, 0.0),
            )),
            SystemState::Planet(State::new(
                Cartesian::new(6.0, 0.0, 0.0),
                Cartesian::new(0.0, 0.0, 0.0),
            )),
        ];
        let batch = SystemBatch::new(states.clone(), 2, 3).expect("2 x 3");
        assert_eq!(batch.date_count(), 3);
        assert_eq!(batch.target_count(), 2);
        assert_eq!(batch.len(), 6);
        assert!(!batch.is_empty());

        for date in 0..batch.date_count() {
            for target in 0..batch.target_count() {
                assert_eq!(batch.get(date, target), Some(&states[date * 2 + target]));
            }
        }
        assert_eq!(batch.get(3, 0), None);
        assert_eq!(batch.get(0, 2), None);
        assert_eq!(batch.date_states(1), Some(&states[2..4]));
        assert_eq!(batch.date_states(3), None);
        assert_eq!(batch.as_slice(), states.as_slice());
        assert_eq!(&batch[..], states.as_slice());
        assert_eq!(batch.into_states(), states);

        assert!(SystemBatch::new(vec![SystemState::default(); 5], 2, 3).is_none());

        // An empty target list still has one empty row per date.
        let empty = SystemBatch::new(Vec::new(), 0, 4).expect("0 x 4");
        assert_eq!(empty.date_count(), 4);
        assert_eq!(empty.target_count(), 0);
        assert!(empty.is_empty());
        assert_eq!(empty.date_states(3), Some(&[] as &[SystemState]));
        assert_eq!(empty.date_states(4), None);
        assert_eq!(empty.get(0, 0), None);
    }

    #[test]
    fn plan_spills_long_target_lists_to_the_heap() {
        let system = System::new();
        let targets = vec![Target::moon(); 20];
        let plan = system.plan(&targets).expect("moon targets need no data");
        assert_eq!(plan.width, 20);
        assert!(plan.groups.iter().all(Option::is_none));
        let expected: Vec<usize> = (0..20).collect();
        assert_eq!(plan.moon_slots.as_slice(), expected.as_slice());
    }

    #[test]
    fn plan_is_empty_or_single_target() {
        let system = System::new();

        let empty = system.plan(&[]).expect("an empty request needs no data");
        assert_eq!(empty.width, 0);
        assert!(empty.groups.iter().all(Option::is_none));
        assert!(empty.moon_slots.is_empty());

        let one = system
            .plan(&[Target::moon()])
            .expect("the Moon is not a planetary group");
        assert_eq!(one.width, 1);
        assert!(one.groups.iter().all(Option::is_none));
        assert_eq!(one.moon_slots.as_slice(), [0]);

        let repeated = system
            .plan(&[Target::moon(), Target::moon()])
            .expect("the Moon is not a planetary group");
        assert_eq!(repeated.width, 2);
        assert!(repeated.groups.iter().all(Option::is_none));
        assert_eq!(repeated.moon_slots.as_slice(), [0, 1]);
    }
}
