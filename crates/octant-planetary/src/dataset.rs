//! The validated planetary dataset and its evaluation API.
//!
//! A container is a v2 file with one `term_schema = 5` or `6` section per
//! `(body, coordinate, alpha)`: `theory_id` 6..9, `frame = 1` (heliocentric
//! ecliptic J2000), `coordinate_system = 3` (elliptic elements),
//! `units = 2` (au, rad, dimensionless), `time_scale = 1` (TDB),
//! `arg_set`/`param_set` matching the theory and `series_id = 0`. All sections
//! of one body must use the same linear-phase schema.
//!
//! Construction decodes the sections, obtains the body argument table (built
//! from the per-term pairs for schema 5, read zero-copy for schema 6) and reads
//! the validity window **from the sections**; [`crate::Theory`] keeps the
//! documented calendar-year window and is used as a cross-check.

use alloc::vec::Vec;

use octant_core::{Cartesian, JulianDate, State, Tdb};
use octant_data::ids::{CoordinateSystem, TermSchema, TimeScale, Units, arg_set, param_set};
use octant_data::{Container, DataError, DataStore, F64Array, TermView, Verify};
use octant_series::KernelSet;

use crate::error::EvalError;
use crate::eval::{self, Elements};
use crate::kernel::KernelKind;
use crate::series::{ArgumentTable, BodyData, LANES, SectionData};
use crate::slots::ArgumentSlots;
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

/// Largest `|t|` of any documented validity window, in Julian millennia.
///
/// VSOP2013/TOP2013 are documented for the calendar years -4000..+8000, i.e.
/// `|t| <= 6.0`; the bound is used to prove that the polynomial reduction never
/// sees an argument beyond its documented range.
const MAX_ABS_T: f64 = 6.0;
/// Tolerance when comparing the stored window with the documented interval.
const WINDOW_TOLERANCE_DAYS: f64 = 400.0;

/// How a dataset evaluates its series.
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
/// One workspace per thread; the batch API allocates them internally.
#[derive(Clone, Debug, Default)]
pub struct Workspace {
    sin: Vec<f64>,
    cos: Vec<f64>,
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
        }
    }

    /// Creates a workspace with room for `arguments` distinct arguments.
    #[must_use]
    pub fn with_capacity(arguments: usize) -> Self {
        Self {
            sin: Vec::with_capacity(arguments),
            cos: Vec::with_capacity(arguments),
        }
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
        }
    }
}

// Per-thread scratch buffer for the allocation-free convenience calls.
//
// `state()` and `elements()` reuse it, so a single-state call allocates nothing
// after the first call on that thread. The batch methods do not touch it: they
// keep one workspace per rayon worker (or one for the whole sequential loop),
// which is also allocation-free after the first item.
#[cfg(feature = "std")]
std::thread_local! {
    static SCRATCH: core::cell::RefCell<Workspace> =
        const { core::cell::RefCell::new(Workspace::new()) };
}

/// A validated planetary dataset.
pub struct Planetary<'a> {
    container: Container<'a>,
    theory: Theory,
    bodies: Vec<BodyData<'a>>,
    kernel: KernelKind,
    /// The resolved kernel: dispatching once per dataset instead of per call is
    /// what keeps the hot loop free of `is_x86_feature_detected!` checks.
    kernels: KernelSet,
    strategy: Strategy,
    extrapolate: bool,
}

impl<'a> Planetary<'a> {
    /// Parses and validates a complete container payload.
    ///
    /// # Errors
    ///
    /// Returns [`DataError`] for a malformed container, a theory outside
    /// VSOP2013/VSOP2010/TOP2013/TOP2010, a section layout other than a
    /// linear-phase bank (schema 5 or 6), a mismatched frame/coordinate system/units/
    /// argument set/parameter set, a missing or unknown body, or sections of one
    /// body that disagree on their validity window.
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

    fn build(container: Container<'a>) -> Result<Self, DataError> {
        let theory =
            Theory::from_id(container.header().theory_id).ok_or(DataError::UnsupportedTheory {
                found: container.header().theory_id,
            })?;

        let mut bodies: Vec<BodyData<'a>> = Vec::new();
        // One open-addressed table, cleared per body: `O(1)` lookups instead of
        // the `O(log n)` tree map that dominated the load time.
        let mut slots = ArgumentSlots::new();
        let mut max_argument = 0.0_f64;
        // True once the current body took its argument table from a schema-6
        // bank; schema 5 and schema 6 sections may not be mixed within a body.
        let mut shared_table = false;

        for section in container.sections() {
            validate_section(&section, theory)?;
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
                    arguments: ArgumentTable::Owned(Vec::new()),
                    sections: Vec::new(),
                    validity: (section.validity_start, section.validity_end),
                });
                slots.clear();
                shared_table = false;
            }
            let data = bodies.last_mut().ok_or(DataError::InvalidSection)?;
            if data.validity != (section.validity_start, section.validity_end) {
                return Err(DataError::InconsistentValidity {
                    body_id: section.body_id,
                });
            }

            match section.terms_view()? {
                TermView::LinearPhase(bank) => {
                    if shared_table {
                        return Err(DataError::InvalidSection);
                    }
                    // Walk the four planes in lockstep: four little-endian
                    // `f64` reads per term, no `LinearPhaseTerm` construction.
                    let mut table = Vec::with_capacity(bank.len());
                    let mut phase0 = bank.phase0_plane().as_bytes().chunks_exact(8);
                    let mut phase1 = bank.phase1_plane().as_bytes().chunks_exact(8);
                    for (p0, p1) in (&mut phase0).zip(&mut phase1) {
                        let p0 = read_f64(p0);
                        let p1 = read_f64(p1);
                        max_argument = max_argument.max(p0.abs() + p1.abs() * MAX_ABS_T);
                        let key = (p0.to_bits(), p1.to_bits());
                        let slot = match slots.get(key) {
                            Some(slot) => slot,
                            None => {
                                let slot = u32::try_from(data.arguments.len())
                                    .map_err(|_| DataError::InvalidSection)?;
                                match &mut data.arguments {
                                    ArgumentTable::Owned(values) => values.push((p0, p1)),
                                    ArgumentTable::Shared { .. } => {
                                        return Err(DataError::InvalidSection);
                                    }
                                }
                                slots.insert(key, slot);
                                slot
                            }
                        };
                        table.push(slot);
                    }
                    data.sections.push(SectionData::new_owned(
                        section.coordinate,
                        section.alpha,
                        table,
                        bank.phase0_plane(),
                        bank.phase1_plane(),
                        bank.sine_plane(),
                        bank.cosine_plane(),
                    ));
                }
                TermView::SharedLinearPhase(bank) => {
                    let phase0 = bank.argument_phase0_plane();
                    let phase1 = bank.argument_phase1_plane();
                    if shared_table {
                        if bank.argument_count() != data.arguments.len() {
                            return Err(DataError::InvalidSection);
                        }
                    } else {
                        if !matches!(data.arguments, ArgumentTable::Owned(ref values) if values.is_empty())
                        {
                            return Err(DataError::InvalidSection);
                        }
                        for index in 0..bank.argument_count() {
                            let p0 = phase0.get(index).unwrap_or(0.0);
                            let p1 = phase1.get(index).unwrap_or(0.0);
                            max_argument = max_argument.max(p0.abs() + p1.abs() * MAX_ABS_T);
                        }
                        data.arguments = ArgumentTable::Shared { phase0, phase1 };
                        shared_table = true;
                    }
                    data.sections.push(SectionData::new_shared(
                        section.coordinate,
                        section.alpha,
                        bank.index_plane(),
                        bank.sine_plane(),
                        bank.cosine_plane(),
                    ));
                }
                _ => {
                    return Err(DataError::UnsupportedTermSchema {
                        found: section.term_schema,
                    });
                }
            }
        }

        for data in &bodies {
            let (start, end) = theory.validity_jd(data.body);
            let (stored_start, stored_end) = data.validity;
            debug_assert!(
                (stored_start - start).abs() <= WINDOW_TOLERANCE_DAYS
                    && (stored_end - end).abs() <= WINDOW_TOLERANCE_DAYS,
                "{} {}: container stores [{stored_start}, {stored_end}], \
                 documented [{start}, {end}]",
                theory.name(),
                data.body.name()
            );
        }

        let kernel = KernelKind::select(max_argument);
        let kernels = kernel.kernels();
        Ok(Self {
            container,
            theory,
            bodies,
            kernel,
            kernels,
            strategy: Strategy::Shared,
            extrapolate: false,
        })
    }

    /// The theory of this dataset.
    #[must_use]
    pub const fn theory(&self) -> Theory {
        self.theory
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
    #[must_use]
    pub fn validity(&self, body: Body) -> Option<(f64, f64)> {
        self.body(body).map(|data| data.validity)
    }

    /// Whether dates outside the validity window are evaluated anyway.
    #[must_use]
    pub const fn extrapolate(&self) -> bool {
        self.extrapolate
    }

    /// Returns a view that evaluates outside the validity window on purpose.
    #[must_use]
    pub fn with_extrapolation(&self) -> Self {
        Self {
            container: self.container,
            theory: self.theory,
            bodies: self.bodies.clone(),
            kernel: self.kernel,
            kernels: self.kernels,
            strategy: self.strategy,
            extrapolate: true,
        }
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
    /// that only has SSE4.1.
    #[must_use]
    pub fn kernel_name(&self) -> &'static str {
        self.kernels.name()
    }

    /// Number of arguments one `sin_cos4` call evaluates (4 for AVX2).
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
    /// Allocation-free after the first call on the calling thread: the scratch
    /// buffer is cached per thread, so concurrent callers never share it.
    ///
    /// # Errors
    ///
    /// [`EvalError::UnsupportedBody`], [`EvalError::OutOfRange`], or
    /// [`EvalError::Degenerate`].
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
        let data = self.checked(body, time.to_jd())?;
        Ok(self.elements_at(data, time.julian_millennia(), workspace))
    }

    /// Heliocentric ecliptic-J2000 state in au and au/day.
    ///
    /// Allocation-free after the first call on the calling thread (see
    /// [`Planetary::elements`]); use [`Planetary::state_with`] to supply the
    /// buffer explicitly.
    ///
    /// # Errors
    ///
    /// See [`Planetary::elements`].
    pub fn state(&self, body: Body, time: JulianDate<Tdb>) -> Result<State<Cartesian>, EvalError> {
        self.with_scratch(|workspace| self.state_with(body, time, workspace))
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
    /// # Errors
    ///
    /// See [`Planetary::elements`].
    pub fn state_with(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
        workspace: &mut Workspace,
    ) -> Result<State<Cartesian>, EvalError> {
        let data = self.checked(body, time.to_jd())?;
        self.state_unchecked(data, time, workspace)
    }

    /// State as `[x, y, z, vx, vy, vz]` in au and au/day.
    ///
    /// # Errors
    ///
    /// See [`Planetary::elements`].
    pub fn state_xyz(&self, body: Body, time: JulianDate<Tdb>) -> Result<[f64; 6], EvalError> {
        let state = self.state(body, time)?;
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
    /// # Errors
    ///
    /// See [`Planetary::elements`].
    pub fn state_icrf(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
    ) -> Result<State<Cartesian>, EvalError> {
        let state = self.state(body, time)?;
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
    /// Every date is validated before anything is written, so a range error
    /// leaves `out` untouched. With the `parallel` feature and at least
    /// [`PARALLEL_MIN_DATES`] dates the work is spread over a rayon pool.
    ///
    /// # Errors
    ///
    /// [`EvalError::LengthMismatch`] when the slices differ in length, or the
    /// first range/degenerate error.
    pub fn state_batch(
        &self,
        body: Body,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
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
            self.check_range(body, data, time.to_jd())?;
        }

        #[cfg(feature = "parallel")]
        if times.len() >= PARALLEL_MIN_DATES {
            use rayon::prelude::*;
            out.par_iter_mut().zip(times.par_iter()).try_for_each_init(
                Workspace::new,
                |workspace, (slot, &time)| {
                    *slot = self.state_unchecked(data, time, workspace)?;
                    Ok::<(), EvalError>(())
                },
            )?;
            return Ok(());
        }

        let mut workspace = Workspace::new();
        for (slot, &time) in out.iter_mut().zip(times) {
            *slot = self.state_unchecked(data, time, &mut workspace)?;
        }
        Ok(())
    }

    /// States of a chosen set of bodies at one date.
    ///
    /// `out[i]` receives `bodies[i]`, so the two slices must have the same
    /// length; the order of `bodies` is the order of the output. Every body is
    /// resolved and the date validated **before** the first write, so an error
    /// leaves `out` untouched. The call shares one [`Workspace`] across the
    /// bodies and evaluates each body's shared argument table once.
    ///
    /// # Errors
    ///
    /// [`EvalError::LengthMismatch`] when the slices differ in length,
    /// [`EvalError::UnsupportedBody`] for a body the theory does not carry
    /// (reported before any range error), or the first range/degenerate error.
    pub fn states_for_bodies_at(
        &self,
        bodies: &[Body],
        time: JulianDate<Tdb>,
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        let mut workspace = Workspace::new();
        self.states_for_bodies_at_with(bodies, time, out, &mut workspace)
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
        if bodies.len() != out.len() {
            return Err(EvalError::LengthMismatch {
                expected: bodies.len(),
                found: out.len(),
            });
        }
        let jd = time.to_jd();
        for &body in bodies {
            self.checked(body, jd)?;
        }

        self.eval_block(&|index| bodies[index], time, out, workspace)
    }

    /// States of a chosen set of bodies at many dates, date-major.
    ///
    /// `out` must hold `times.len() * bodies.len()` states; the block for date
    /// `i` starts at `i * bodies.len()` and `out[i * bodies.len() + j]` receives
    /// `bodies[j]`. Length, body support and every date's validity window are
    /// checked before the first write, so an error leaves `out` untouched. With
    /// the `parallel` feature and at least [`PARALLEL_MIN_DATES`] dates the date
    /// blocks are spread over a rayon pool, one workspace per worker; otherwise
    /// one workspace serves the whole loop.
    ///
    /// # Errors
    ///
    /// [`EvalError::LengthMismatch`], [`EvalError::UnsupportedBody`] for a body
    /// the theory does not carry (reported before any range error), or the
    /// first range/degenerate error.
    pub fn states_for_bodies_batch(
        &self,
        bodies: &[Body],
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.states_matrix(bodies.len(), times, out, |index| bodies[index])
    }

    /// States of every body at every date, date-major.
    ///
    /// `out` must hold `times.len() * bodies().len()` states; the block for
    /// date `i` starts at `i * bodies().len()` and follows [`Planetary::bodies`]
    /// order. This is [`Planetary::states_for_bodies_batch`] over
    /// [`Planetary::bodies`]: the same validation order, the same date-major
    /// layout and the same rayon pool for long time series.
    ///
    /// # Errors
    ///
    /// [`EvalError::LengthMismatch`], or the first range/degenerate error.
    pub fn states_batch(
        &self,
        times: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.states_matrix(self.bodies.len(), times, out, |index| {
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
                self.checked(body_at(index), jd)?;
            }
        }
        if expected == 0 {
            return Ok(());
        }

        #[cfg(feature = "parallel")]
        if times.len() >= PARALLEL_MIN_DATES {
            use rayon::prelude::*;
            // A date's block is contiguous, so the chunks are disjoint and the
            // workers never contend.
            out.par_chunks_mut(width)
                .zip(times.par_iter())
                .try_for_each_init(Workspace::new, |workspace, (chunk, &time)| {
                    self.eval_block(&body_at, time, chunk, workspace)
                })?;
            return Ok(());
        }

        let mut workspace = Workspace::new();
        for (chunk, &time) in out.chunks_mut(width).zip(times) {
            self.eval_block(&body_at, time, chunk, &mut workspace)?;
        }
        Ok(())
    }

    /// Evaluates one date block; the caller validated lengths and dates.
    fn eval_block<F: Fn(usize) -> Body + ?Sized>(
        &self,
        body_at: &F,
        time: JulianDate<Tdb>,
        chunk: &mut [State<Cartesian>],
        workspace: &mut Workspace,
    ) -> Result<(), EvalError> {
        for (index, slot) in chunk.iter_mut().enumerate() {
            let body = body_at(index);
            // `states_matrix` proved the body is present; the check keeps the
            // helper total without an unwrap.
            let data = self
                .body(body)
                .ok_or(EvalError::UnsupportedBody { body_id: body.id() })?;
            *slot = self.state_unchecked(data, time, workspace)?;
        }
        Ok(())
    }

    fn body(&self, body: Body) -> Option<&BodyData<'a>> {
        self.bodies.iter().find(|data| data.body == body)
    }

    fn checked(&self, body: Body, jd: f64) -> Result<&BodyData<'a>, EvalError> {
        let data = self
            .body(body)
            .ok_or(EvalError::UnsupportedBody { body_id: body.id() })?;
        self.check_range(body, data, jd)?;
        Ok(data)
    }

    fn check_range(&self, body: Body, data: &BodyData<'a>, jd: f64) -> Result<(), EvalError> {
        if self.extrapolate {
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
                match &data.arguments {
                    ArgumentTable::Owned(values) => {
                        fill_trig(self.kernels, count, workspace, |index| {
                            let (phase0, phase1) = values[index];
                            phase0 + phase1 * t
                        });
                    }
                    ArgumentTable::Shared { phase0, phase1 } => {
                        fill_trig_planes(self.kernels, *phase0, *phase1, t, count, workspace);
                    }
                }
                data.elements_shared(t, &workspace.sin, &workspace.cos)
            }
        }
    }

    /// Evaluates one body without range checks; the caller validated the date.
    fn state_unchecked(
        &self,
        data: &BodyData<'a>,
        time: JulianDate<Tdb>,
        workspace: &mut Workspace,
    ) -> Result<State<Cartesian>, EvalError> {
        let elements = self.elements_at(data, time.julian_millennia(), workspace);
        eval::ellxyz(&elements, data.rgm).ok_or(EvalError::Degenerate {
            body_id: data.body.id(),
            jd: time.to_jd(),
        })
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
            .field("kernel", &self.kernel)
            .field("strategy", &self.strategy)
            .field("extrapolate", &self.extrapolate)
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
            strategy: self.strategy,
            extrapolate: self.extrapolate,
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
    let mut pairs = phase0
        .as_bytes()
        .chunks_exact(8)
        .zip(phase1.as_bytes().chunks_exact(8));
    let mut index = 0;
    while index + LANES <= count {
        let mut phases = [0.0_f64; LANES];
        for phase in &mut phases {
            if let Some((left, right)) = pairs.next() {
                *phase = read_f64(left) + read_f64(right) * t;
            }
        }
        let (sin, cos) = kernels.sin_cos4(phases);
        workspace.sin[index..index + LANES].copy_from_slice(&sin);
        workspace.cos[index..index + LANES].copy_from_slice(&cos);
        index += LANES;
    }
    while index < count {
        if let Some((left, right)) = pairs.next() {
            let (sin, cos) = kernels.sin_cos(read_f64(left) + read_f64(right) * t);
            workspace.sin[index] = sin;
            workspace.cos[index] = cos;
        }
        index += 1;
    }
}

/// Fills the workspace `sin`/`cos` tables for `count` distinct arguments.
///
/// The phases are produced by `phase_at`; the closure form keeps the hot loop
/// free of a per-argument `match` on the argument-table representation.
fn fill_trig(
    kernels: KernelSet,
    count: usize,
    workspace: &mut Workspace,
    phase_at: impl Fn(usize) -> f64,
) {
    let mut index = 0;
    while index + LANES <= count {
        let mut phases = [0.0_f64; LANES];
        for (lane, phase) in phases.iter_mut().enumerate() {
            *phase = phase_at(index + lane);
        }
        let (sin, cos) = kernels.sin_cos4(phases);
        workspace.sin[index..index + LANES].copy_from_slice(&sin);
        workspace.cos[index..index + LANES].copy_from_slice(&cos);
        index += LANES;
    }
    while index < count {
        let (sin, cos) = kernels.sin_cos(phase_at(index));
        workspace.sin[index] = sin;
        workspace.cos[index] = cos;
        index += 1;
    }
}

/// Rejects sections that do not belong to a planetary schema-5/6 container.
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
    if section.term_schema != TermSchema::LinearPhase.id()
        && section.term_schema != TermSchema::SharedLinearPhase.id()
    {
        return Err(DataError::UnsupportedTermSchema {
            found: section.term_schema,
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
