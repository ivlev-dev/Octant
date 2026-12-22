//! Conjunctions, oppositions, minimum angular separations and angle crossings.

use core::f64::consts::PI;

use octant_time::{__math::atan2, Epoch, Tdb};

use crate::coords::{AngleCoordinate, Direction, DirectionPair};
use crate::error::EventsError;
use crate::extrema::{DirectionSource, ExtremaHit, ExtremaMode, scan_extrema};
use crate::math::{SECONDS_PER_DAY, wrap_2pi, wrap_pi};
use crate::root::{
    Budget, Control, EventSortKey, Hit, PairSource, ScalarSource, ThetaSource, finalize_events,
    scan_theta,
};
use crate::window::{EventWindow, Grid, SearchOptions};

/// Conjunction or opposition aspect in an angular coordinate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aspect {
    /// `theta_a - theta_b = 0 (mod 2 pi)`.
    Conjunction,
    /// `theta_a - theta_b = pi (mod 2 pi)`.
    Opposition,
}

impl Aspect {
    fn target_rad(self) -> f64 {
        match self {
            Self::Conjunction => 0.0,
            Self::Opposition => PI,
        }
    }
}

/// Which event family produced a [`ConjunctionEvent`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConjunctionKind {
    /// Equality of visible ecliptic longitudes of date.
    EclipticLongitude,
    /// Equality of visible right ascensions of date.
    RightAscension,
    /// Local minimum of the angular separation of two directions.
    MinimumSeparation,
}

/// A conjunction, opposition or minimum-separation event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConjunctionEvent {
    /// Event epoch in TDB.
    pub epoch_tdb: Epoch<Tdb>,
    /// Event family.
    pub kind: ConjunctionKind,
    /// Conjunction or opposition; always [`Aspect::Conjunction`] for
    /// [`ConjunctionKind::MinimumSeparation`].
    pub aspect: Aspect,
    /// Coordinate convention of the search. For
    /// [`ConjunctionKind::MinimumSeparation`] this field is a nominal tag
    /// (`EclipticLongitudeOfDate`); the actual inertial system is the one
    /// supplied by the caller's direction closure.
    pub coordinate: AngleCoordinate,
    /// Common longitude/RA in `[0, 2 pi)` for conjunctions/oppositions, or
    /// the minimum angular separation in `[0, pi]` for minimum separation.
    pub value_rad: f64,
    /// `d(value_rad)/dt` in radians per day: rate of coordinate A at a
    /// conjunction/opposition, or the numerical slope of separation at a
    /// minimum (close to zero).
    pub rate_rad_per_day: f64,
    /// Whether coordinate A had a negative rate at the event.
    pub retrograde_a: bool,
    /// Whether coordinate B had a negative rate at the event.
    pub retrograde_b: bool,
    /// True when the root was found by tangency detection.
    pub tangential: bool,
}

impl EventSortKey for ConjunctionEvent {
    fn epoch(&self) -> Epoch<Tdb> {
        self.epoch_tdb
    }

    fn rank(&self) -> u8 {
        match (self.kind, self.aspect) {
            (ConjunctionKind::MinimumSeparation, _) => 0,
            (ConjunctionKind::EclipticLongitude, Aspect::Conjunction) => 1,
            (ConjunctionKind::EclipticLongitude, Aspect::Opposition) => 2,
            (ConjunctionKind::RightAscension, Aspect::Conjunction) => 3,
            (ConjunctionKind::RightAscension, Aspect::Opposition) => 4,
        }
    }
}

/// A root of a scalar angular function modulo `2 pi`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrossingEvent {
    /// Event epoch in TDB.
    pub epoch_tdb: Epoch<Tdb>,
    /// Wrapped residual `wrap_pi(f(t))` in `(-pi, pi]` at the root.
    pub value_rad: f64,
    /// True when the root was found by tangency detection.
    pub tangential: bool,
}

impl EventSortKey for CrossingEvent {
    fn epoch(&self) -> Epoch<Tdb> {
        self.epoch_tdb
    }

    fn rank(&self) -> u8 {
        0
    }
}

fn finite_rate<E>(value: f64) -> Result<f64, EventsError<E>> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(EventsError::NonFinite)
    }
}

fn derivative_bounds(offset: f64, delta: f64, span: f64) -> (f64, f64) {
    let mut lo = offset - delta;
    if lo < 0.0 {
        lo = 0.0;
    }
    let mut hi = offset + delta;
    if hi > span {
        hi = span;
    }
    (lo, hi)
}

/// Finds conjunctions and/or oppositions of two angles in a half-open window.
///
/// `angles(t)` must return `(theta_a, theta_b)` in radians in the same
/// coordinate system (by convention visible ecliptic longitudes of date or
/// visible right ascensions of date in the true frame of date). `coordinate`
/// is recorded in the event and selects `ConjunctionKind`; the search itself
/// only uses the supplied pair of angles.
///
/// All roots in the window are returned chronologically, including multiple
/// solutions inside a retrograde loop. Rate signs and `rate_rad_per_day` are
/// finite-difference estimates using `opts.derivative_step_seconds`, clipped
/// to the window so the closure is never called outside `[start, end]`.
///
/// # Errors
///
/// Same error families as [`find_lunar_phases`](crate::find_lunar_phases):
/// invalid window/options, `WindowTooLong`, `TooManyEvents`, `BudgetExceeded`,
/// `NonFinite`, `Ambiguous`, `NoConvergence` and `Source(e)`.
pub fn find_longitude_aspects<F, E>(
    window: EventWindow,
    coordinate: AngleCoordinate,
    aspects: &[Aspect],
    mut angles: F,
    opts: SearchOptions,
    out: &mut [ConjunctionEvent],
) -> Result<usize, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<(f64, f64), E>,
{
    let grid = Grid::plan::<E>(&window, &opts)?;
    let mut unique = [Aspect::Conjunction; 2];
    let mut unique_count = 0usize;
    for aspect in aspects {
        let mut found = false;
        let mut i = 0usize;
        while i < unique_count {
            if unique[i] == *aspect {
                found = true;
            }
            i += 1;
        }
        if !found && unique_count < unique.len() {
            unique[unique_count] = *aspect;
            unique_count += 1;
        }
    }
    if unique_count == 0 {
        return Ok(0);
    }
    let mut targets = [0.0f64; 2];
    let mut i = 0usize;
    while i < unique_count {
        targets[i] = unique[i].target_rad();
        i += 1;
    }
    let targets = &targets[..unique_count];

    let mut budget = Budget::new(opts.max_samples);
    let mut src = PairSource { f: &mut angles };
    let mut count = 0usize;
    let out_len = out.len();
    let max_events = opts.max_events;
    let delta = opts.derivative_step_seconds;
    let span = grid.span_seconds;
    let kind = match coordinate {
        AngleCoordinate::EclipticLongitudeOfDate => ConjunctionKind::EclipticLongitude,
        AngleCoordinate::RightAscensionOfDate => ConjunctionKind::RightAscension,
    };

    let mut sink = |src: &mut PairSource<&mut F>,
                    budget: &mut Budget,
                    hit: Hit|
     -> Result<Control, EventsError<E>> {
        let epoch = grid.epoch_at::<E>(hit.offset)?;
        if !grid.contains(epoch) {
            return Ok(Control::Continue);
        }
        let aspect = match unique.get(hit.target) {
            Some(value) => *value,
            None => return Err(EventsError::InvalidOptions),
        };
        let (a0, b0) = src.angles(&grid, budget, hit.offset)?;
        let (lo, hi) = derivative_bounds(hit.offset, delta, span);
        let (alo, blo) = if lo == hit.offset {
            (a0, b0)
        } else {
            src.angles(&grid, budget, lo)?
        };
        let (ahi, bhi) = if hi == hit.offset {
            (a0, b0)
        } else {
            src.angles(&grid, budget, hi)?
        };
        let dt_days = (hi - lo) / SECONDS_PER_DAY;
        if !dt_days.is_finite() || dt_days <= 0.0 {
            return Err(EventsError::OutOfRange);
        }
        let rate_a = finite_rate::<E>(wrap_pi(ahi - alo) / dt_days)?;
        let rate_b = finite_rate::<E>(wrap_pi(bhi - blo) / dt_days)?;
        if count >= out_len || count >= max_events {
            return Err(EventsError::TooManyEvents);
        }
        let event = ConjunctionEvent {
            epoch_tdb: epoch,
            kind,
            aspect,
            coordinate,
            value_rad: wrap_2pi(a0),
            rate_rad_per_day: rate_a,
            retrograde_a: rate_a < 0.0,
            retrograde_b: rate_b < 0.0,
            tangential: hit.tangential,
        };
        if let Some(slot) = out.get_mut(count) {
            *slot = event;
            count += 1;
        }
        Ok(Control::Continue)
    };

    scan_theta(&grid, &opts, targets, &mut src, &mut budget, &mut sink)?;
    finalize_events::<ConjunctionEvent, E>(out, count, &opts, None)
}

fn angle_of(dir: Direction) -> f64 {
    let v = dir.as_array();
    atan2(v[1], v[0])
}

/// Finds local minima of the angular separation of two unit directions.
///
/// `directions(t)` returns a [`DirectionPair`] in any common inertial frame.
/// The separation is `atan2(||a x b||, a . b)` in `[0, pi]`; a zero minimum
/// is still located (classification of occultations/transits is out of scope
/// for the MVP). Retrograde flags use the rates of the projected azimuths
/// `atan2(y, x)` in the caller's frame.
///
/// # Errors
///
/// Same typed errors as [`find_longitude_aspects`], plus non-finite output
/// values and ambiguity from a flat/constant separation curve.
pub fn find_minimum_separations<F, E>(
    window: EventWindow,
    mut directions: F,
    opts: SearchOptions,
    out: &mut [ConjunctionEvent],
) -> Result<usize, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<DirectionPair, E>,
{
    let grid = Grid::plan::<E>(&window, &opts)?;
    let mut budget = Budget::new(opts.max_samples);
    let mut src = DirectionSource { f: &mut directions };
    let mut count = 0usize;
    let out_len = out.len();
    let max_events = opts.max_events;
    let delta = opts.derivative_step_seconds;
    let span = grid.span_seconds;

    let mut sink = |src: &mut DirectionSource<&mut F>,
                    budget: &mut Budget,
                    hit: ExtremaHit|
     -> Result<Control, EventsError<E>> {
        let epoch = grid.epoch_at::<E>(hit.offset)?;
        if !grid.contains(epoch) {
            return Ok(Control::Continue);
        }
        let pair0 = src.pair(&grid, budget, hit.offset)?;
        let (lo, hi) = derivative_bounds(hit.offset, delta, span);
        let pair_lo = if lo == hit.offset {
            pair0
        } else {
            src.pair(&grid, budget, lo)?
        };
        let pair_hi = if hi == hit.offset {
            pair0
        } else {
            src.pair(&grid, budget, hi)?
        };
        let dt_days = (hi - lo) / SECONDS_PER_DAY;
        if !dt_days.is_finite() || dt_days <= 0.0 {
            return Err(EventsError::OutOfRange);
        }
        let rho0 = pair0.a.separation(pair0.b);
        let rho_lo = pair_lo.a.separation(pair_lo.b);
        let rho_hi = pair_hi.a.separation(pair_hi.b);
        if !rho0.is_finite() || !rho_lo.is_finite() || !rho_hi.is_finite() {
            return Err(EventsError::NonFinite);
        }
        let rate_rho = finite_rate::<E>((rho_hi - rho_lo) / dt_days)?;
        let rate_a =
            finite_rate::<E>(wrap_pi(angle_of(pair_hi.a) - angle_of(pair_lo.a)) / dt_days)?;
        let rate_b =
            finite_rate::<E>(wrap_pi(angle_of(pair_hi.b) - angle_of(pair_lo.b)) / dt_days)?;
        if count >= out_len || count >= max_events {
            return Err(EventsError::TooManyEvents);
        }
        let event = ConjunctionEvent {
            epoch_tdb: epoch,
            kind: ConjunctionKind::MinimumSeparation,
            aspect: Aspect::Conjunction,
            coordinate: AngleCoordinate::EclipticLongitudeOfDate,
            value_rad: rho0,
            rate_rad_per_day: rate_rho,
            retrograde_a: rate_a < 0.0,
            retrograde_b: rate_b < 0.0,
            tangential: false,
        };
        if let Some(slot) = out.get_mut(count) {
            *slot = event;
            count += 1;
        }
        Ok(Control::Continue)
    };

    scan_extrema(
        &grid,
        &opts,
        ExtremaMode::Minimum,
        &mut src,
        &mut budget,
        &mut sink,
    )?;
    finalize_events::<ConjunctionEvent, E>(out, count, &opts, Some(grid.step_seconds))
}

/// Finds all roots of a scalar angular function `f(t)` modulo `2 pi`.
///
/// The closure returns an angle in radians; the searched residual is
/// `wrap_pi(f(t))`. The adaptive guard limits the change of the wrapped angle
/// per cell to `opts.angular_guard_rad`. `CrossingEvent::value_rad` records
/// the wrapped residual at the root.
///
/// # Errors
///
/// Same typed errors as the other search functions.
pub fn find_angle_crossings<F, E>(
    window: EventWindow,
    mut f: F,
    opts: SearchOptions,
    out: &mut [CrossingEvent],
) -> Result<usize, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<f64, E>,
{
    let grid = Grid::plan::<E>(&window, &opts)?;
    let mut budget = Budget::new(opts.max_samples);
    let mut src = ScalarSource { f: &mut f };
    let mut count = 0usize;
    let out_len = out.len();
    let max_events = opts.max_events;
    let targets = [0.0f64];

    let mut sink = |src: &mut ScalarSource<&mut F>,
                    budget: &mut Budget,
                    hit: Hit|
     -> Result<Control, EventsError<E>> {
        let epoch = grid.epoch_at::<E>(hit.offset)?;
        if !grid.contains(epoch) {
            return Ok(Control::Continue);
        }
        let theta = src.theta(&grid, budget, hit.offset)?;
        let value = wrap_pi(theta);
        if !value.is_finite() {
            return Err(EventsError::NonFinite);
        }
        if count >= out_len || count >= max_events {
            return Err(EventsError::TooManyEvents);
        }
        let event = CrossingEvent {
            epoch_tdb: epoch,
            value_rad: value,
            tangential: hit.tangential,
        };
        if let Some(slot) = out.get_mut(count) {
            *slot = event;
            count += 1;
        }
        Ok(Control::Continue)
    };

    scan_theta(&grid, &opts, &targets, &mut src, &mut budget, &mut sink)?;
    finalize_events::<CrossingEvent, E>(out, count, &opts, None)
}

/// Returns the first root of `f(t) = 0 (mod 2 pi)` in the half-open window,
/// or [`EventsError::NoRoot`] if there is none.
///
/// The scan stops as soon as the chronologically first root is found; later
/// roots do not cause [`EventsError::TooManyEvents`].
///
/// # Errors
///
/// Same typed errors as [`find_angle_crossings`], plus `NoRoot`.
pub fn find_first_angle_crossing<F, E>(
    window: EventWindow,
    mut f: F,
    opts: SearchOptions,
) -> Result<CrossingEvent, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<f64, E>,
{
    let grid = Grid::plan::<E>(&window, &opts)?;
    let mut budget = Budget::new(opts.max_samples);
    let mut src = ScalarSource { f: &mut f };
    let targets = [0.0f64];
    let mut found: Option<CrossingEvent> = None;

    let mut sink = |src: &mut ScalarSource<&mut F>,
                    budget: &mut Budget,
                    hit: Hit|
     -> Result<Control, EventsError<E>> {
        if found.is_some() {
            return Ok(Control::Stop);
        }
        let epoch = grid.epoch_at::<E>(hit.offset)?;
        if !grid.contains(epoch) {
            return Ok(Control::Continue);
        }
        let theta = src.theta(&grid, budget, hit.offset)?;
        let value = wrap_pi(theta);
        if !value.is_finite() {
            return Err(EventsError::NonFinite);
        }
        found = Some(CrossingEvent {
            epoch_tdb: epoch,
            value_rad: value,
            tangential: hit.tangential,
        });
        Ok(Control::Stop)
    };

    scan_theta(&grid, &opts, &targets, &mut src, &mut budget, &mut sink)?;
    found.ok_or(EventsError::NoRoot)
}
