//! Lunar phase events from visible geocentric (or topocentric) longitudes.

use core::f64::consts::{FRAC_PI_2, PI};

use octant_time::{Epoch, Tdb};

use crate::error::EventsError;
use crate::root::{Budget, Control, EventSortKey, Hit, PairSource, finalize_events, scan_theta};
use crate::window::{EventWindow, Grid, SearchOptions};

/// One of the four principal lunar phases.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// New moon (`Delta lambda = 0 mod 2 pi`).
    NewMoon,
    /// First quarter (`Delta lambda = pi/2 mod 2 pi`).
    FirstQuarter,
    /// Full moon (`Delta lambda = pi mod 2 pi`).
    FullMoon,
    /// Last quarter (`Delta lambda = 3 pi/2 mod 2 pi`).
    LastQuarter,
}

impl Phase {
    /// Target value of `lambda_moon - lambda_sun` modulo `2 pi`:
    /// `0, pi/2, pi, 3 pi/2`.
    #[must_use]
    pub fn longitude_target_rad(self) -> f64 {
        match self {
            Self::NewMoon => 0.0,
            Self::FirstQuarter => FRAC_PI_2,
            Self::FullMoon => PI,
            Self::LastQuarter => 1.5 * PI,
        }
    }

    fn rank(self) -> u8 {
        match self {
            Self::NewMoon => 0,
            Self::FirstQuarter => 1,
            Self::FullMoon => 2,
            Self::LastQuarter => 3,
        }
    }
}

/// A lunar phase event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhaseEvent {
    /// Event epoch in TDB.
    pub epoch_tdb: Epoch<Tdb>,
    /// Which principal phase occurred.
    pub phase: Phase,
    /// True when the root was found as a tangency (no sign change).
    pub tangential: bool,
}

impl EventSortKey for PhaseEvent {
    fn epoch(&self) -> Epoch<Tdb> {
        self.epoch_tdb
    }

    fn rank(&self) -> u8 {
        self.phase.rank()
    }
}

const TARGETS: [f64; 4] = [0.0, FRAC_PI_2, PI, 1.5 * PI];

const PHASES: [Phase; 4] = [
    Phase::NewMoon,
    Phase::FirstQuarter,
    Phase::FullMoon,
    Phase::LastQuarter,
];

/// Finds lunar phases in a half-open TDB window `[start, end)`.
///
/// The closure returns `(lambda_moon, lambda_sun)` in radians — by convention
/// visible geocentric (or topocentric) ecliptic longitudes of date in the
/// same frame. Phases are defined by the standard almanac convention
/// `lambda_moon - lambda_sun = 0, pi/2, pi, 3 pi/2 (mod 2 pi)`; they are not
/// identical to the instants of 50% illuminated fraction in the exact 3-D
/// model. Use [`EventWindow::lunar`] (0.25-day step) for a safe grid.
///
/// All four phases are searched in one pass over the grid; each node calls
/// the closure once. The output is written to `out` sorted by epoch and
/// returns the number of events written. If more events are found than
/// `out.len()` or `opts.max_events`, [`EventsError::TooManyEvents`] is
/// returned and no success count is reported.
///
/// # Errors
///
/// Returns typed [`EventsError`] values for invalid window/options, a window
/// exceeding `max_samples`, closure errors wrapped in
/// [`EventsError::Source`], non-finite values, budget exhaustion,
/// ambiguity/plateaus and non-convergence.
pub fn find_lunar_phases<F, E>(
    window: EventWindow,
    mut moon_sun_longitudes: F,
    opts: SearchOptions,
    out: &mut [PhaseEvent],
) -> Result<usize, EventsError<E>>
where
    F: FnMut(Epoch<Tdb>) -> Result<(f64, f64), E>,
{
    let grid = Grid::plan::<E>(&window, &opts)?;
    let mut budget = Budget::new(opts.max_samples);
    let mut src = PairSource {
        f: &mut moon_sun_longitudes,
    };
    let mut count = 0usize;
    let out_len = out.len();
    let max_events = opts.max_events;
    let mut sink = |src: &mut PairSource<&mut F>,
                    budget: &mut Budget,
                    hit: Hit|
     -> Result<Control, EventsError<E>> {
        let epoch = grid.epoch_at::<E>(hit.offset)?;
        if !grid.contains(epoch) {
            return Ok(Control::Continue);
        }
        let phase = match PHASES.get(hit.target) {
            Some(value) => *value,
            None => return Err(EventsError::InvalidOptions),
        };
        if count >= out_len || count >= max_events {
            return Err(EventsError::TooManyEvents);
        }
        let event = PhaseEvent {
            epoch_tdb: epoch,
            phase,
            tangential: hit.tangential,
        };
        if let Some(slot) = out.get_mut(count) {
            *slot = event;
            count += 1;
        }
        let _ = (src, budget);
        Ok(Control::Continue)
    };
    scan_theta(&grid, &opts, &TARGETS, &mut src, &mut budget, &mut sink)?;
    finalize_events::<PhaseEvent, E>(out, count, &opts, None)
}
