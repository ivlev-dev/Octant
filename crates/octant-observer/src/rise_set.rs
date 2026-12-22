//! Rise, set and meridional-transit searches by bracketing and Brent's method.

use octant_time::__math::{floor, sin_cos};
use octant_time::{Epoch, TimeDelta, Tt};

use crate::error::RiseSetError;

/// Options for rise/set and transit searches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiseSetOptions {
    /// Altitude threshold in radians for [`find_rise_set`].
    pub altitude_rad: f64,
    /// Coarse grid step in seconds (default 600).
    pub step_seconds: f64,
    /// Maximum Brent iterations per root (default 64).
    pub max_iter: u32,
    /// Time tolerance for a root in seconds (default `1e-3`).
    pub tol_seconds: f64,
    /// Maximum number of grid points in the window (default 20,000).
    pub max_samples: usize,
}

impl Default for RiseSetOptions {
    fn default() -> Self {
        Self {
            altitude_rad: 0.0,
            step_seconds: 600.0,
            max_iter: 64,
            tol_seconds: 1.0e-3,
            max_samples: 20_000,
        }
    }
}

/// Classification of rise/set events in a search window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RiseSetKind {
    /// One or more rise or set events were found (normally one of each).
    RisesSets,
    /// The sampled altitude stayed strictly above the threshold.
    AlwaysAbove,
    /// The sampled altitude stayed strictly below the threshold.
    AlwaysBelow,
    /// No sign change was found but the samples bracket the threshold
    /// (tangency or a narrow extremum between grid nodes).
    NoCrossing,
}

/// Rise and set results.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiseSet {
    /// Classification of the search.
    pub kind: RiseSetKind,
    /// Rising event, if found.
    pub rise: Option<Epoch<Tt>>,
    /// Setting event, if found.
    pub set: Option<Epoch<Tt>>,
}

/// Upper and lower meridional transit results.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransitSet {
    /// Upper culmination (hour angle `0 mod 2π`), if found.
    pub upper: Option<Epoch<Tt>>,
    /// Lower culmination (hour angle `π mod 2π`), if found.
    pub lower: Option<Epoch<Tt>>,
}

struct Grid {
    start: Epoch<Tt>,
    span_seconds: f64,
    count: usize,
    step_seconds: f64,
}

fn ceil_positive(value: f64) -> f64 {
    let whole = floor(value);
    if value > whole { whole + 1.0 } else { whole }
}

fn prepare_grid(
    start: Epoch<Tt>,
    end: Epoch<Tt>,
    opts: &RiseSetOptions,
) -> Result<Grid, RiseSetError> {
    if !opts.altitude_rad.is_finite()
        || opts.altitude_rad.abs() > core::f64::consts::FRAC_PI_2
        || !opts.step_seconds.is_finite()
        || opts.step_seconds <= 0.0
        || opts.max_iter == 0
        || !opts.tol_seconds.is_finite()
        || opts.tol_seconds <= 0.0
        || opts.max_samples < 2
    {
        return Err(RiseSetError::InvalidOptions);
    }
    if start.partial_cmp(&end) != Some(core::cmp::Ordering::Less) {
        return Err(RiseSetError::InvalidWindow);
    }
    let span = end
        .difference(start)
        .map_err(|_| RiseSetError::InvalidWindow)?
        .to_seconds();
    if !span.is_finite() || span <= 0.0 {
        return Err(RiseSetError::InvalidWindow);
    }
    let ratio = span / opts.step_seconds;
    if !ratio.is_finite() || ratio > opts.max_samples as f64 {
        return Err(RiseSetError::WindowTooLong);
    }
    let count_f = ceil_positive(ratio) + 1.0;
    if !count_f.is_finite() || count_f < 2.0 || count_f > opts.max_samples as f64 {
        return Err(RiseSetError::WindowTooLong);
    }
    let count = count_f as usize;
    if count < 2 || count > opts.max_samples {
        return Err(RiseSetError::WindowTooLong);
    }
    let step_seconds = span / (count - 1) as f64;
    if !step_seconds.is_finite() || step_seconds <= 0.0 {
        return Err(RiseSetError::InvalidWindow);
    }
    Ok(Grid {
        start,
        span_seconds: span,
        count,
        step_seconds,
    })
}

impl Grid {
    fn offset_at(&self, index: usize) -> f64 {
        if index + 1 == self.count {
            self.span_seconds
        } else {
            self.step_seconds * index as f64
        }
    }

    fn epoch_at(&self, offset_seconds: f64) -> Result<Epoch<Tt>, RiseSetError> {
        let delta = TimeDelta::from_seconds(offset_seconds).map_err(|_| RiseSetError::Source)?;
        self.start
            .checked_add(delta)
            .map_err(|_| RiseSetError::Source)
    }
}

/// Bracketed root search using Brent's method with deterministic bisection
/// fallback.
fn brent<G>(
    mut function: G,
    mut a: f64,
    mut b: f64,
    mut fa: f64,
    mut fb: f64,
    tol: f64,
    max_iter: u32,
) -> Result<f64, RiseSetError>
where
    G: FnMut(f64) -> Result<f64, RiseSetError>,
{
    if fa == 0.0 {
        return Ok(a);
    }
    if fb == 0.0 {
        return Ok(b);
    }
    if fa.signum() == fb.signum() {
        return Err(RiseSetError::NoConvergence);
    }
    let mut c = a;
    let mut fc = fa;
    let mut d = b - a;
    let mut e = d;
    for _ in 0..max_iter {
        if (fb > 0.0 && fc > 0.0) || (fb < 0.0 && fc < 0.0) {
            c = a;
            fc = fa;
            d = b - a;
            e = d;
        }
        if fc.abs() < fb.abs() {
            a = b;
            b = c;
            c = a;
            fa = fb;
            fb = fc;
            fc = fa;
        }
        let tol1 = 2.0 * f64::EPSILON * b.abs() + 0.5 * tol;
        let xm = 0.5 * (c - b);
        if xm.abs() <= tol1 || fb == 0.0 {
            return Ok(b);
        }
        if e.abs() >= tol1 && fa.abs() > fb.abs() {
            let s = fb / fa;
            let (p, q) = if a == c {
                (2.0 * xm * s, 1.0 - s)
            } else {
                let q = fa / fc;
                let r = fb / fc;
                (
                    s * (2.0 * xm * q * (q - r) - (b - a) * (r - 1.0)),
                    (q - 1.0) * (r - 1.0) * (s - 1.0),
                )
            };
            let (p, q) = if p > 0.0 { (p, -q) } else { (-p, q) };
            let min1 = 3.0 * xm * q - (tol1 * q).abs();
            let min2 = (e * q).abs();
            if 2.0 * p < min1.min(min2) {
                e = d;
                d = p / q;
            } else {
                d = xm;
                e = d;
            }
        } else {
            d = xm;
            e = d;
        }
        a = b;
        fa = fb;
        if d.abs() > tol1 {
            b += d;
        } else if xm >= 0.0 {
            b += tol1;
        } else {
            b -= tol1;
        }
        fb = function(b)?;
        if !fb.is_finite() {
            return Err(RiseSetError::NonFinite);
        }
        if fb == 0.0 {
            return Ok(b);
        }
    }
    Err(RiseSetError::NoConvergence)
}

fn eval_altitude<F>(altitude: &mut F, grid: &Grid, offset: f64) -> Result<f64, RiseSetError>
where
    F: FnMut(Epoch<Tt>) -> Result<f64, RiseSetError>,
{
    let epoch = grid.epoch_at(offset)?;
    let value = altitude(epoch)?;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(RiseSetError::NonFinite)
    }
}

fn record_rise_set(
    rise: &mut Option<Epoch<Tt>>,
    set: &mut Option<Epoch<Tt>>,
    rising: bool,
    epoch: Epoch<Tt>,
) -> Result<(), RiseSetError> {
    let slot = if rising { rise } else { set };
    if slot.is_some() {
        return Err(RiseSetError::MultipleCrossings);
    }
    *slot = Some(epoch);
    Ok(())
}

/// Finds rise and set crossings of `altitude(t) - altitude_rad` in `[start,
/// end]`.
///
/// The closure returns the geometric (or caller-refracted) altitude in
/// radians at each TT epoch. The search samples a uniform grid, brackets
/// sign changes, refines them with Brent's method, and reports typed polar
/// classifications when there is no crossing. More than one rise or set in
/// the window is an error rather than silently dropping events.
///
/// # Errors
///
/// Returns [`RiseSetError::InvalidWindow`], [`RiseSetError::WindowTooLong`]
/// or [`RiseSetError::InvalidOptions`] for invalid arguments,
/// [`RiseSetError::NonFinite`] for non-finite source values or results,
/// [`RiseSetError::NoConvergence`] if Brent fails, and
/// [`RiseSetError::MultipleCrossings`] for duplicate events of one kind.
pub fn find_rise_set<F>(
    start: Epoch<Tt>,
    end: Epoch<Tt>,
    mut altitude: F,
    opts: RiseSetOptions,
) -> Result<RiseSet, RiseSetError>
where
    F: FnMut(Epoch<Tt>) -> Result<f64, RiseSetError>,
{
    let grid = prepare_grid(start, end, &opts)?;
    let h0 = opts.altitude_rad;
    let mut min_h = f64::INFINITY;
    let mut max_h = f64::NEG_INFINITY;
    let mut last_nonzero: Option<(f64, f64)> = None;
    let mut pending_zero: Option<f64> = None;
    let mut rise: Option<Epoch<Tt>> = None;
    let mut set: Option<Epoch<Tt>> = None;

    for index in 0..grid.count {
        let offset = grid.offset_at(index);
        let height = eval_altitude(&mut altitude, &grid, offset)?;
        if height < min_h {
            min_h = height;
        }
        if height > max_h {
            max_h = height;
        }
        let f = height - h0;
        if !f.is_finite() {
            return Err(RiseSetError::NonFinite);
        }

        if f == 0.0 {
            if pending_zero.is_none() {
                pending_zero = Some(offset);
            }
            continue;
        }

        if let Some(zero_offset) = pending_zero.take() {
            if let Some((prev_f, _)) = last_nonzero {
                if prev_f.signum() != f.signum() {
                    let epoch = grid.epoch_at(zero_offset)?;
                    record_rise_set(&mut rise, &mut set, f > 0.0, epoch)?;
                }
            } else {
                // The window starts exactly at the threshold.
                let epoch = grid.epoch_at(zero_offset)?;
                record_rise_set(&mut rise, &mut set, f > 0.0, epoch)?;
            }
        } else if let Some((prev_f, prev_offset)) = last_nonzero {
            if prev_f.signum() != f.signum() {
                let grid_ref = &grid;
                let root = brent(
                    |t| {
                        let h = eval_altitude(&mut altitude, grid_ref, t)?;
                        Ok(h - h0)
                    },
                    prev_offset,
                    offset,
                    prev_f,
                    f,
                    opts.tol_seconds,
                    opts.max_iter,
                )?;
                let epoch = grid.epoch_at(root)?;
                record_rise_set(&mut rise, &mut set, f > 0.0, epoch)?;
            }
        }
        last_nonzero = Some((f, offset));
    }

    if let Some(zero_offset) = pending_zero {
        if let Some((prev_f, _)) = last_nonzero {
            let epoch = grid.epoch_at(zero_offset)?;
            record_rise_set(&mut rise, &mut set, prev_f < 0.0, epoch)?;
        }
    }

    if rise.is_some() || set.is_some() {
        return Ok(RiseSet {
            kind: RiseSetKind::RisesSets,
            rise,
            set,
        });
    }
    let kind = if min_h > h0 {
        RiseSetKind::AlwaysAbove
    } else if max_h < h0 {
        RiseSetKind::AlwaysBelow
    } else {
        RiseSetKind::NoCrossing
    };
    Ok(RiseSet {
        kind,
        rise: None,
        set: None,
    })
}

fn record_transit(
    upper: &mut Option<Epoch<Tt>>,
    lower: &mut Option<Epoch<Tt>>,
    is_upper: bool,
    epoch: Epoch<Tt>,
) -> Result<(), RiseSetError> {
    let slot = if is_upper { upper } else { lower };
    if slot.is_some() {
        return Err(RiseSetError::MultipleCrossings);
    }
    *slot = Some(epoch);
    Ok(())
}

/// Finds upper and lower meridional transits from a caller-supplied hour
/// angle `hour_angle(t)` in radians (any branch).
///
/// Upper culmination is `H ≡ 0 (mod 2π)` (`cos H > 0`), lower culmination
/// is `H ≡ π (mod 2π)` (`cos H < 0`). Roots of `sin H = 0` are bracketed
/// on a uniform grid and refined with Brent's method; the branch is verified
/// with `cos H` at each root.
///
/// # Errors
///
/// Returns the same argument/source errors as [`find_rise_set`], plus
/// [`RiseSetError::MultipleCrossings`] if more than one upper or lower
/// transit is found, and [`RiseSetError::NoConvergence`] if a refined root
/// does not lie on the expected cosine branch.
pub fn find_meridional_transits<F>(
    start: Epoch<Tt>,
    end: Epoch<Tt>,
    mut hour_angle: F,
    opts: RiseSetOptions,
) -> Result<TransitSet, RiseSetError>
where
    F: FnMut(Epoch<Tt>) -> Result<f64, RiseSetError>,
{
    let grid = prepare_grid(start, end, &opts)?;
    let mut last_nonzero: Option<(f64, f64, f64)> = None; // (sin, cos, offset)
    let mut pending_zero: Option<(f64, f64)> = None; // (offset, cos)
    let mut upper: Option<Epoch<Tt>> = None;
    let mut lower: Option<Epoch<Tt>> = None;

    let eval_sc =
        |hour_angle: &mut F, grid: &Grid, offset: f64| -> Result<(f64, f64), RiseSetError> {
            let epoch = grid.epoch_at(offset)?;
            let angle = hour_angle(epoch)?;
            if !angle.is_finite() {
                return Err(RiseSetError::NonFinite);
            }
            let (s, c) = sin_cos(angle);
            if !(s.is_finite() && c.is_finite()) {
                return Err(RiseSetError::NonFinite);
            }
            Ok((s, c))
        };

    for index in 0..grid.count {
        let offset = grid.offset_at(index);
        let (s, c) = eval_sc(&mut hour_angle, &grid, offset)?;

        if s == 0.0 {
            if pending_zero.is_none() {
                pending_zero = Some((offset, c));
            }
            continue;
        }

        if let Some((zero_offset, zero_c)) = pending_zero.take() {
            let crossing = match last_nonzero {
                Some((prev_s, _, _)) => prev_s.signum() != s.signum(),
                None => true,
            };
            if crossing {
                if zero_c == 0.0 {
                    return Err(RiseSetError::NoConvergence);
                }
                let epoch = grid.epoch_at(zero_offset)?;
                record_transit(&mut upper, &mut lower, zero_c > 0.0, epoch)?;
            }
        } else if let Some((prev_s, _, prev_offset)) = last_nonzero {
            if prev_s.signum() != s.signum() {
                let grid_ref = &grid;
                let root = brent(
                    |t| {
                        let (sin_h, _) = eval_sc(&mut hour_angle, grid_ref, t)?;
                        Ok(sin_h)
                    },
                    prev_offset,
                    offset,
                    prev_s,
                    s,
                    opts.tol_seconds,
                    opts.max_iter,
                )?;
                let (sin_root, cos_root) = eval_sc(&mut hour_angle, &grid, root)?;
                if !(sin_root.is_finite() && cos_root.is_finite()) {
                    return Err(RiseSetError::NonFinite);
                }
                if cos_root == 0.0 {
                    return Err(RiseSetError::NoConvergence);
                }
                let epoch = grid.epoch_at(root)?;
                record_transit(&mut upper, &mut lower, cos_root > 0.0, epoch)?;
            }
        }
        last_nonzero = Some((s, c, offset));
    }

    if let Some((zero_offset, zero_c)) = pending_zero {
        if last_nonzero.is_some() {
            if zero_c == 0.0 {
                return Err(RiseSetError::NoConvergence);
            }
            let epoch = grid.epoch_at(zero_offset)?;
            record_transit(&mut upper, &mut lower, zero_c > 0.0, epoch)?;
        }
    }

    Ok(TransitSet { upper, lower })
}
