//! Greatest-elongation events from directions in the true ecliptic of date.

use octant_time::{Epoch, Tdb};

use crate::coords::DirectionPair;
use crate::error::EventsError;
use crate::extrema::{DirectionSource, ExtremaHit, ExtremaMode, scan_extrema};
use crate::root::{Budget, Control, EventSortKey, finalize_events};
use crate::window::{EventWindow, Grid, SearchOptions};

/// A local maximum of a body's elongation from the Sun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GreatestElongation {
    /// Event epoch in TDB.
    pub epoch_tdb: Epoch<Tdb>,
    /// Sun-body angular separation in radians at the local maximum.
    pub elongation_rad: f64,
    /// True when the body is east of the Sun (evening visibility).
    pub east: bool,
}

impl EventSortKey for GreatestElongation {
    fn epoch(&self) -> Epoch<Tdb> {
        self.epoch_tdb
    }

    fn rank(&self) -> u8 {
        0
    }
}

/// Finds local maxima of the elongation of a body from the Sun.
///
/// `directions(t)` returns `(body_direction, sun_direction)` in the true
/// ecliptic of date: `x` toward the equinox, `z` toward the north ecliptic
/// pole. Both east/west classification and the elongation angle use that
/// frame. East is `((u_sun x u_body) . z_hat) > 0`, i.e. the body has
/// `0 < lambda_body - lambda_sun < pi (mod 2 pi)`. If the z component is not
/// distinguishable from zero within `opts.value_tol`, the event is
/// classified as [`EventsError::Ambiguous`].
///
/// For inferior planets (Mercury, Venus) these are the greatest eastern and
/// western elongations. For superior planets the local maximum approaches
/// `pi` near opposition (the same event family, but typically the z
/// component is ill-defined); the function does not special-case them.
/// Extrema at the window boundaries are not returned; widen the window.
///
/// # Errors
///
/// Typed errors for invalid window/options, window too long, too many events,
/// non-finite values, budget exhaustion, ambiguous flat/east-west cases and
/// non-convergence.
pub fn find_greatest_elongations<F, E>(
    window: EventWindow,
    mut directions: F,
    opts: SearchOptions,
    out: &mut [GreatestElongation],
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
    let value_tol = opts.value_tol;

    let mut sink = |src: &mut DirectionSource<&mut F>,
                    budget: &mut Budget,
                    hit: ExtremaHit|
     -> Result<Control, EventsError<E>> {
        let epoch = grid.epoch_at::<E>(hit.offset)?;
        if !grid.contains(epoch) {
            return Ok(Control::Continue);
        }
        let pair = src.pair(&grid, budget, hit.offset)?;
        let elongation = pair.a.separation(pair.b);
        if !elongation.is_finite() {
            return Err(EventsError::NonFinite);
        }
        let body = pair.a.as_array();
        let sun = pair.b.as_array();
        let z = sun[0] * body[1] - sun[1] * body[0];
        if z.abs() <= value_tol {
            return Err(EventsError::Ambiguous);
        }
        if count >= out_len || count >= max_events {
            return Err(EventsError::TooManyEvents);
        }
        let event = GreatestElongation {
            epoch_tdb: epoch,
            elongation_rad: elongation,
            east: z > 0.0,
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
        ExtremaMode::Maximum,
        &mut src,
        &mut budget,
        &mut sink,
    )?;
    finalize_events::<GreatestElongation, E>(out, count, &opts, Some(grid.step_seconds))
}
