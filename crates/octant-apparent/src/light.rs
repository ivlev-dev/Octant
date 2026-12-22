//! Light-time iteration for solar-system bodies.

use octant_time::{Epoch, Tdb, TimeDelta};

use crate::error::ApparentError;
use crate::state::C_AU_PER_DAY;

/// Number of seconds in a day.
const SECONDS_PER_DAY: f64 = 86_400.0;

/// Default maximum number of light-time iterations.
pub const DEFAULT_LIGHT_TIME_MAX_ITER: u32 = 16;

/// Default light-time convergence tolerance, in days (~8.6 ns).
pub const DEFAULT_LIGHT_TIME_TOL_DAYS: f64 = 1.0e-13;

/// Options for the iterative light-time solution.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightTimeOptions {
    /// Maximum number of iterations (must be positive).
    pub max_iter: u32,
    /// Convergence tolerance in days (must be finite and positive).
    pub tol_days: f64,
}

impl Default for LightTimeOptions {
    fn default() -> Self {
        Self {
            max_iter: DEFAULT_LIGHT_TIME_MAX_ITER,
            tol_days: DEFAULT_LIGHT_TIME_TOL_DAYS,
        }
    }
}

impl LightTimeOptions {
    pub(crate) fn validate(self) -> Result<(), ApparentError> {
        if !self.tol_days.is_finite() {
            return Err(ApparentError::NonFinite);
        }
        if self.max_iter == 0 || self.tol_days <= 0.0 {
            return Err(ApparentError::OutOfRange);
        }
        Ok(())
    }
}

/// Result of a converged light-time solution.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LightTimeSolution {
    /// Emission epoch in TDB.
    pub t_emit: Epoch<Tdb>,
    /// Observer-to-target vector at emission, AU.
    pub delta_au: [f64; 3],
    /// Distance in AU.
    pub distance_au: f64,
    /// Light time in days.
    pub light_time_days: f64,
}

/// Solves `t_emit = t_obs - |r_target(t_emit) - r_observer(t_obs)| / c`.
///
/// `position_at(t)` returns the target barycentric position in AU at TDB
/// epoch `t`. The iteration stops only after the change between successive
/// emission epochs is within `tol_days`; exhausting `max_iter` iterations
/// returns [`ApparentError::NoConvergence`] rather than the last iterate.
pub(crate) fn solve_light_time<F>(
    t_obs: Epoch<Tdb>,
    r_obs: [f64; 3],
    opts: LightTimeOptions,
    mut position_at: F,
) -> Result<LightTimeSolution, ApparentError>
where
    F: FnMut(Epoch<Tdb>) -> Result<[f64; 3], ApparentError>,
{
    opts.validate()?;
    if !r_obs.iter().all(|value| value.is_finite()) {
        return Err(ApparentError::InvalidState);
    }

    let mut t_emit = t_obs;
    for _ in 0..opts.max_iter {
        let target = position_at(t_emit)?;
        if !target.iter().all(|value| value.is_finite()) {
            return Err(ApparentError::InvalidState);
        }
        let mut delta = [0.0; 3];
        for i in 0..3 {
            delta[i] = target[i] - r_obs[i];
        }
        let distance = crate::relativity::norm(delta);
        if !distance.is_finite() {
            return Err(ApparentError::NonFinite);
        }
        if distance == 0.0 {
            return Err(ApparentError::OutOfRange);
        }
        let tau_days = distance / C_AU_PER_DAY;
        if !tau_days.is_finite() {
            return Err(ApparentError::NonFinite);
        }
        let delta_t =
            TimeDelta::from_seconds(tau_days * SECONDS_PER_DAY).map_err(ApparentError::Time)?;
        let t_new = t_obs.checked_sub(delta_t).map_err(ApparentError::Time)?;
        let change_seconds = t_new
            .difference(t_emit)
            .map_err(ApparentError::Time)?
            .to_seconds();
        if !change_seconds.is_finite() {
            return Err(ApparentError::NonFinite);
        }
        if change_seconds.abs() <= opts.tol_days * SECONDS_PER_DAY {
            // Recompute the direction at the converged emission epoch so the
            // returned vector and distance are consistent with `t_emit`.
            let target = position_at(t_new)?;
            if !target.iter().all(|value| value.is_finite()) {
                return Err(ApparentError::InvalidState);
            }
            let mut delta = [0.0; 3];
            for i in 0..3 {
                delta[i] = target[i] - r_obs[i];
            }
            let distance = crate::relativity::norm(delta);
            if !distance.is_finite() {
                return Err(ApparentError::NonFinite);
            }
            if distance == 0.0 {
                return Err(ApparentError::OutOfRange);
            }
            let light_time_days = distance / C_AU_PER_DAY;
            return Ok(LightTimeSolution {
                t_emit: t_new,
                delta_au: delta,
                distance_au: distance,
                light_time_days,
            });
        }
        t_emit = t_new;
    }
    Err(ApparentError::NoConvergence)
}
