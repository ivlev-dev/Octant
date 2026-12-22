//! Validation of search windows/options and the uniform TDB grid.

use core::cmp::Ordering;
use core::f64::consts::FRAC_PI_2;

use octant_time::{Epoch, Tdb, TimeDelta};

use crate::error::{EventsError, MAX_EVENTS_HARD, MAX_SAMPLES_HARD};

use octant_time::__math::floor;

/// Half-open time window `[start, end)` and nominal sampling step.
///
/// The actual grid step is `h = span / ceil(span / step)` so that the final
/// node lands exactly on `end`. Validation happens when a search function is
/// called.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EventWindow {
    /// Inclusive start epoch (TDB).
    pub start: Epoch<Tdb>,
    /// Exclusive end epoch (TDB).
    pub end: Epoch<Tdb>,
    /// Positive finite nominal grid step.
    pub step: TimeDelta,
}

fn fixed_seconds(seconds: f64) -> TimeDelta {
    match TimeDelta::from_seconds(seconds) {
        Ok(delta) => delta,
        Err(_) => TimeDelta::ZERO,
    }
}

impl EventWindow {
    /// Creates a window from explicit TDB bounds and step.
    #[must_use]
    pub const fn new(start: Epoch<Tdb>, end: Epoch<Tdb>, step: TimeDelta) -> Self {
        Self { start, end, step }
    }

    /// Creates a window with a 0.25-day (21 600 s) step, suitable for lunar
    /// phases and any search involving the Moon.
    #[must_use]
    pub fn lunar(start: Epoch<Tdb>, end: Epoch<Tdb>) -> Self {
        Self {
            start,
            end,
            step: fixed_seconds(21_600.0),
        }
    }

    /// Creates a window with a 0.5-day (43 200 s) step, suitable for planets,
    /// the Sun and stars without the Moon.
    #[must_use]
    pub fn planetary(start: Epoch<Tdb>, end: Epoch<Tdb>) -> Self {
        Self {
            start,
            end,
            step: fixed_seconds(43_200.0),
        }
    }
}

/// Numerical options for event searches.
///
/// The structure is `#[non_exhaustive]` so that future stages can add options
/// without breaking users; construct it with [`SearchOptions::default`] and
/// modify public fields.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SearchOptions {
    /// Maximum Brent/golden refinement iterations (default 64, valid `1..=1024`).
    pub max_iter: u32,
    /// Bracket width tolerance in seconds (default `1e-3`).
    pub time_tol_seconds: f64,
    /// Residual/value tolerance in radians or dimensionless units (default `1e-10`).
    pub value_tol: f64,
    /// Maximum angular change per cell before adaptive splitting (default `pi/4`).
    pub angular_guard_rad: f64,
    /// Finite-difference step for event rates in seconds (default 60).
    pub derivative_step_seconds: f64,
    /// Maximum recursive guard-splitting depth (default 8).
    pub max_depth: u8,
    /// Evaluation budget and grid-node limit (default 100 000, hard cap
    /// [`MAX_SAMPLES_HARD`]).
    pub max_samples: usize,
    /// Maximum number of events returned (default 256, hard cap
    /// [`MAX_EVENTS_HARD`]).
    pub max_events: usize,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            max_iter: 64,
            time_tol_seconds: 1.0e-3,
            value_tol: 1.0e-10,
            angular_guard_rad: core::f64::consts::FRAC_PI_4,
            derivative_step_seconds: 60.0,
            max_depth: 8,
            max_samples: 100_000,
            max_events: 256,
        }
    }
}

/// Validates search options, mapping failures to the provided error family.
pub(crate) fn validate_options<E>(opts: &SearchOptions) -> Result<(), EventsError<E>> {
    if !(1..=1024).contains(&opts.max_iter) {
        return Err(EventsError::InvalidOptions);
    }
    if !opts.time_tol_seconds.is_finite() || opts.time_tol_seconds <= 0.0 {
        return Err(EventsError::InvalidOptions);
    }
    if !opts.value_tol.is_finite() || opts.value_tol < 0.0 {
        return Err(EventsError::InvalidOptions);
    }
    if !opts.angular_guard_rad.is_finite()
        || opts.angular_guard_rad <= 0.0
        || opts.angular_guard_rad >= FRAC_PI_2
    {
        return Err(EventsError::InvalidOptions);
    }
    if !opts.derivative_step_seconds.is_finite() || opts.derivative_step_seconds <= 0.0 {
        return Err(EventsError::InvalidOptions);
    }
    if opts.max_depth == 0 {
        return Err(EventsError::InvalidOptions);
    }
    if !(2..=MAX_SAMPLES_HARD).contains(&opts.max_samples) {
        return Err(EventsError::InvalidOptions);
    }
    if !(1..=MAX_EVENTS_HARD).contains(&opts.max_events) {
        return Err(EventsError::InvalidOptions);
    }
    Ok(())
}

/// Validated uniform grid over `[start, end)`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grid {
    pub(crate) start: Epoch<Tdb>,
    pub(crate) end: Epoch<Tdb>,
    pub(crate) span_seconds: f64,
    pub(crate) step_seconds: f64,
    pub(crate) intervals: usize,
}

impl Grid {
    pub(crate) fn plan<E>(
        window: &EventWindow,
        opts: &SearchOptions,
    ) -> Result<Self, EventsError<E>> {
        validate_options::<E>(opts)?;
        if !matches!(window.start.partial_cmp(&window.end), Some(Ordering::Less)) {
            return Err(EventsError::InvalidWindow);
        }
        let span = window
            .end
            .difference(window.start)
            .map_err(|_| EventsError::InvalidWindow)?
            .to_seconds();
        if !span.is_finite() || span <= 0.0 {
            return Err(EventsError::InvalidWindow);
        }
        let step = window.step.to_seconds();
        if !step.is_finite() || step <= 0.0 {
            return Err(EventsError::InvalidOptions);
        }
        let ratio = span / step;
        if !ratio.is_finite() {
            return Err(EventsError::WindowTooLong);
        }
        let max_n = opts.max_samples - 1;
        if ratio > max_n as f64 {
            return Err(EventsError::WindowTooLong);
        }
        let floor_ratio = floor(ratio);
        let n_f = if ratio > floor_ratio {
            floor_ratio + 1.0
        } else {
            floor_ratio
        };
        if !n_f.is_finite() || n_f < 1.0 || n_f > max_n as f64 {
            return Err(EventsError::WindowTooLong);
        }
        let n = n_f as usize;
        if n == 0 || n > max_n {
            return Err(EventsError::WindowTooLong);
        }
        let h = span / n as f64;
        if !h.is_finite() || h <= 0.0 {
            return Err(EventsError::InvalidWindow);
        }
        Ok(Self {
            start: window.start,
            end: window.end,
            span_seconds: span,
            step_seconds: h,
            intervals: n,
        })
    }

    /// Offset of grid node `index` in seconds from `start`; the last node is
    /// exactly `end`.
    pub(crate) fn node_offset(&self, index: usize) -> f64 {
        if index >= self.intervals {
            self.span_seconds
        } else if index == 0 {
            0.0
        } else {
            self.step_seconds * index as f64
        }
    }

    /// Maps a scalar offset in seconds from `start` to an epoch.
    ///
    /// Offsets at or beyond the bounds are clamped to the exact window
    /// endpoints; internal offsets use checked two-part epoch addition.
    pub(crate) fn epoch_at<E>(&self, offset: f64) -> Result<Epoch<Tdb>, EventsError<E>> {
        if !offset.is_finite() {
            return Err(EventsError::NonFinite);
        }
        if offset <= 0.0 {
            return Ok(self.start);
        }
        if offset >= self.span_seconds {
            return Ok(self.end);
        }
        let delta = TimeDelta::from_seconds(offset).map_err(|_| EventsError::OutOfRange)?;
        self.start
            .checked_add(delta)
            .map_err(|_| EventsError::OutOfRange)
    }

    /// Whether `epoch` lies in the half-open window `[start, end)`.
    pub(crate) fn contains(&self, epoch: Epoch<Tdb>) -> bool {
        matches!(
            epoch.partial_cmp(&self.start),
            Some(Ordering::Equal | Ordering::Greater)
        ) && matches!(epoch.partial_cmp(&self.end), Some(Ordering::Less))
    }
}
