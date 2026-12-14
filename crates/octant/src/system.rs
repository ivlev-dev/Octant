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
//! # What is parallel
//!
//! [`Parallelism`] selects the axis: dates ([`Parallelism::Dates`]), targets
//! within a date ([`Parallelism::Targets`]), both at once
//! ([`Parallelism::Both`]) or a heuristic ([`Parallelism::Auto`]). Work is
//! spread over a rayon pool only with the `parallel` feature and at least
//! [`PARALLEL_MIN_TASKS`] items on the chosen axis; otherwise the same code
//! runs sequentially. The three modes never nest: [`Parallelism::Dates`] calls
//! the sequential `Planetary::states_for_bodies_at` and `Elp82b::state`, and
//! the per-target modes call `Planetary::state` and `Elp82b::state`. A single
//! call therefore never joins a rayon pool from inside another.
//!
//! [`Parallelism::Dates`] groups the targets of a date by theory, so the
//! planetary bodies of one container are evaluated together: one workspace is
//! shared across the group and each body's shared argument table is evaluated
//! once, which is the efficient path for long time series.
//! [`Parallelism::Targets`] and [`Parallelism::Both`] trade that sharing for
//! more parallelism.
//!
//! # Errors and atomicity
//!
//! Lengths, body support, the presence of every needed dataset and every
//! date's validity window are checked **before** the first write, so those
//! errors leave `out` untouched. The error type is [`SystemError`]; the two
//! theory-specific variants wrap the original evaluator errors, and
//! [`SystemError::OutOfRange`] is reported up front for the composite call.
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(all(feature = "system", feature = "mmap"))]
//! # {
//! use octant::JulianDate;
//! use octant::elp2000::File as MoonFile;
//! use octant::planetary::{Body, File as PlanetFile, Theory};
//! use octant::system::{Parallelism, System, SystemState, Target};
//!
//! let vsop_file = PlanetFile::open_from_env(Theory::Vsop2013)?;
//! let top_file = PlanetFile::open_from_env(Theory::Top2013)?;
//! let moon_file = MoonFile::open_from_env()?;
//! let vsop = vsop_file.dataset()?;
//! let top = top_file.dataset()?;
//! let moon = moon_file.dataset()?;
//!
//! let system = System::new()
//!     .with_planetary(Theory::Vsop2013, &vsop)
//!     .with_planetary(Theory::Top2013, &top)
//!     .with_moon(&moon);
//!
//! let targets = [
//!     Target::planet(Theory::Vsop2013, Body::Mars),
//!     Target::planet(Theory::Top2013, Body::Neptune),
//!     Target::moon(),
//! ];
//! let dates = [JulianDate::J2000];
//! let mut out = vec![SystemState::default(); targets.len() * dates.len()];
//! system.states_batch(&targets, &dates, &mut out, Parallelism::Auto)?;
//! # }
//! # Ok(())
//! # }
//! ```

use std::error::Error;
use std::fmt;

use crate::elp2000::{self, Elp82b, LunarState};
use crate::planetary::{Body, EvalError as PlanetEvalError, Planetary, Theory};
use crate::{Cartesian, JulianDate, State, Tdb};

/// Number of items on a chosen axis before the composite uses a rayon pool.
///
/// Dates, targets and `(date, target)` pairs share the threshold: one task is
/// always sequential and two is where a pool starts to pay for itself.
pub const PARALLEL_MIN_TASKS: usize = 2;

/// A zero planetary state, used for [`SystemState::default`] and to size
/// reusable scratch buffers.
const ZERO_PLANET: State<Cartesian> =
    State::new(Cartesian::new(0.0, 0.0, 0.0), Cartesian::new(0.0, 0.0, 0.0));

/// One entry of a mixed system request.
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
}

/// One evaluated slot of a mixed system.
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
}

impl Default for SystemState {
    /// A placeholder planetary state at the origin with zero velocity.
    fn default() -> Self {
        Self::Planet(ZERO_PLANET)
    }
}

/// Errors produced by a composite [`System`] call.
///
/// The variants that depend only on the request (lengths, body support, missing
/// datasets, validity windows) are all raised before the first output write.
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
        /// Theory that has no dataset.
        theory: Theory,
    },
    /// A [`Target::Moon`] was requested but no lunar dataset was registered.
    MissingMoon,
    /// The theory in the registered container does not carry the body.
    UnsupportedBody {
        /// Global body identifier.
        body_id: u16,
    },
    /// A date lies outside the validity window of a target.
    ///
    /// The window comes from the registered container, not from the theory's
    /// documented span. A planetary dataset registered through
    /// [`Planetary::with_extrapolation`] skips this check.
    OutOfRange {
        /// Global body identifier (the Moon is `12`).
        body_id: u16,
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
            Self::MissingTheory { theory } => write!(
                f,
                "no planetary dataset is registered for theory {}",
                theory.name()
            ),
            Self::MissingMoon => f.write_str("no lunar (ELP2000-82B) dataset is registered"),
            Self::UnsupportedBody { body_id } => {
                write!(f, "body {body_id} is not part of the requested theory")
            }
            Self::OutOfRange {
                body_id,
                start_jd,
                end_jd,
                jd,
            } => write!(
                f,
                "body {body_id} is valid in JD {start_jd}..={end_jd}, requested {jd}; \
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Parallelism {
    /// Many dates use [`Parallelism::Dates`]; one date with more than one
    /// target uses [`Parallelism::Targets`]; anything else runs sequentially.
    #[default]
    Auto,
    /// Parallel dates. Within a date the targets are grouped by theory and
    /// evaluated sequentially with one shared workspace per group.
    Dates,
    /// Parallel targets within each date, dates processed in order.
    Targets,
    /// One flat parallel loop over every `(date, target)` pair.
    Both,
}

impl Parallelism {
    /// Resolves [`Parallelism::Auto`] against the request shape.
    const fn resolve(self, targets: usize, dates: usize) -> Mode {
        match self {
            Self::Auto => {
                if dates >= 2 {
                    Mode::Dates
                } else if targets > 1 {
                    Mode::Targets
                } else {
                    Mode::Dates
                }
            }
            Self::Dates => Mode::Dates,
            Self::Targets => Mode::Targets,
            Self::Both => Mode::Both,
        }
    }
}

/// The resolved evaluation mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Dates,
    Targets,
    Both,
}

/// A registry of the datasets a mixed system needs.
///
/// Build it with [`System::new`] and the `with_*` methods. Registration is
/// keyed by the dataset's own theory, so the `theory` argument of
/// [`System::with_planetary`] is only a checked hint.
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

    /// Registers a planetary dataset.
    ///
    /// The dataset is filed under [`Planetary::theory`]. In debug builds this
    /// argument must agree with it, so a typo cannot silently route a target to
    /// a different theory.
    ///
    /// # Panics
    ///
    /// Debug builds only: panics when `theory` differs from `dataset.theory()`.
    #[must_use]
    pub fn with_planetary(mut self, theory: Theory, dataset: &'a Planetary<'a>) -> Self {
        debug_assert_eq!(
            dataset.theory(),
            theory,
            "the dataset theory must match the registry key"
        );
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
        match parallelism.resolve(targets.len(), times.len()) {
            Mode::Dates => self.eval_dates(targets, times, out),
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
    /// # Errors
    ///
    /// See [`System::states_batch`].
    pub fn states_batch_vec(
        &self,
        targets: &[Target],
        times: &[JulianDate<Tdb>],
        parallelism: Parallelism,
    ) -> Result<Vec<SystemState>, SystemError> {
        let mut out = vec![SystemState::default(); targets.len().saturating_mul(times.len())];
        self.states_batch(targets, times, &mut out, parallelism)?;
        Ok(out)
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

    /// The registered planetary dataset of `theory`.
    fn dataset(&self, theory: Theory) -> Result<&'a Planetary<'a>, SystemError> {
        self.planetary[theory_slot(theory)].ok_or(SystemError::MissingTheory { theory })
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
                        return Err(SystemError::UnsupportedBody { body_id: body.id() });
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
            if let Target::Planet { theory, body } = target {
                let dataset = self.dataset(*theory)?;
                if !dataset.has(*body) {
                    return Err(SystemError::UnsupportedBody { body_id: body.id() });
                }
            }
        }

        // Every date of every target, before the first write.
        for target in targets {
            match target {
                Target::Planet { theory, body } => {
                    let dataset = self.dataset(*theory)?;
                    if dataset.extrapolate() {
                        continue;
                    }
                    let Some((start_jd, end_jd)) = dataset.validity(*body) else {
                        continue;
                    };
                    for time in times {
                        let jd = time.to_jd();
                        if jd < start_jd || jd > end_jd {
                            return Err(SystemError::OutOfRange {
                                body_id: body.id(),
                                start_jd,
                                end_jd,
                                jd,
                            });
                        }
                    }
                }
                Target::Moon => {
                    let moon = self.moon.ok_or(SystemError::MissingMoon)?;
                    let (start_jd, end_jd) = moon.validity();
                    for time in times {
                        let jd = time.to_jd();
                        if jd < start_jd || jd > end_jd {
                            return Err(SystemError::OutOfRange {
                                body_id: elp2000::BODY_ID,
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
        let mut moon_slots = Vec::new();
        for (slot, target) in targets.iter().enumerate() {
            match target {
                Target::Planet { theory, body } => {
                    let dataset = self.dataset(*theory)?;
                    let group = groups[theory_slot(*theory)].get_or_insert_with(|| Group {
                        dataset,
                        bodies: Vec::new(),
                        slots: Vec::new(),
                    });
                    group.bodies.push(*body);
                    group.slots.push(slot);
                }
                Target::Moon => moon_slots.push(slot),
            }
        }
        Ok(Plan {
            groups: groups.into_iter().flatten().collect(),
            moon_slots,
        })
    }

    /// Parallel dates, sequential target groups inside each date.
    fn eval_dates(
        &self,
        targets: &[Target],
        times: &[JulianDate<Tdb>],
        out: &mut [SystemState],
    ) -> Result<(), SystemError> {
        let plan = self.plan(targets)?;
        let width = targets.len();

        #[cfg(feature = "parallel")]
        if times.len() >= PARALLEL_MIN_TASKS {
            use rayon::prelude::*;

            out.par_chunks_mut(width)
                .zip(times.par_iter())
                .try_for_each_init(Vec::new, |scratch, (block, &time)| {
                    self.eval_date(&plan, time, block, scratch)
                })?;
            return Ok(());
        }

        let mut scratch = Vec::new();
        for (block, &time) in out.chunks_mut(width).zip(times) {
            self.eval_date(&plan, time, block, &mut scratch)?;
        }
        Ok(())
    }

    /// One date of [`Mode::Dates`]: groups by theory, Moon afterwards.
    fn eval_date(
        &self,
        plan: &Plan<'a>,
        time: JulianDate<Tdb>,
        out: &mut [SystemState],
        scratch: &mut Vec<State<Cartesian>>,
    ) -> Result<(), SystemError> {
        for group in &plan.groups {
            let count = group.bodies.len();
            scratch.resize(count, ZERO_PLANET);
            group
                .dataset
                .states_for_bodies_at(&group.bodies, time, &mut scratch[..count])
                .map_err(SystemError::Planet)?;
            for (value, &slot) in scratch[..count].iter().zip(&group.slots) {
                out[slot] = SystemState::Planet(*value);
            }
        }

        let moon = self.moon.ok_or(SystemError::MissingMoon)?;
        for &slot in &plan.moon_slots {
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
            Target::Planet { theory, body } => self
                .dataset(theory)?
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
    bodies: Vec<Body>,
    slots: Vec<usize>,
}

/// A prepared [`Mode::Dates`] evaluation.
struct Plan<'a> {
    groups: Vec<Group<'a>>,
    moon_slots: Vec<usize>,
}
