//! Geometric, astrometric and apparent body places.

use octant_frames::{PnModel, gcrs_to_cirs};
use octant_time::__math::{atan2, sqrt};
use octant_time::{Epoch, Tdb};

use crate::error::ApparentError;
use crate::light::{LightTimeOptions, solve_light_time};
use crate::observer::ObserverState;
use crate::relativity::{ab, finite3, ldsun, norm};
use crate::state::{BarycentricState, GeometricState};

/// Geometric place (no light time, aberration or deflection).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeometricPlace {
    /// Observation epoch in TDB.
    pub epoch_tdb: Epoch<Tdb>,
    /// Unit direction in ICRS/BCRS axes.
    pub unit_icrs: [f64; 3],
    /// Distance from the observer in AU.
    pub distance_au: f64,
}

/// Astrometric place: light time and solar deflection included, no
/// aberration or precession-nutation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AstrometricPlace {
    /// Right ascension in ICRS, radians in `[0, 2π)`.
    pub ra_icrs_rad: f64,
    /// Declination in ICRS, radians.
    pub dec_icrs_rad: f64,
    /// Unit direction in ICRS/BCRS axes.
    pub unit_icrs: [f64; 3],
    /// Distance in AU (`None` for the infinite-distance star model).
    pub distance_au: Option<f64>,
    /// Emission epoch in TDB (`None` for stars).
    pub t_emit_tdb: Option<Epoch<Tdb>>,
    /// Light time in days (`None` for stars).
    pub light_time_days: Option<f64>,
}

/// Topocentric apparent place in CIRS.
///
/// The observer's full barycentric velocity (annual plus diurnal) is included
/// in [`ab`], so diurnal aberration is already present. Downstream
/// horizontal-coordinate code must not apply aberration again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ApparentPlace {
    /// Right ascension in CIRS, radians in `[0, 2π)`.
    pub ra_cirs_rad: f64,
    /// Declination in CIRS, radians.
    pub dec_cirs_rad: f64,
    /// Unit direction in CIRS.
    pub unit_cirs: [f64; 3],
    /// Light time in days (`None` for stars).
    pub light_time_days: Option<f64>,
    /// Emission epoch in TDB (`None` for stars).
    pub t_emit_tdb: Option<Epoch<Tdb>>,
}

/// Solar light-deflection selector for body places.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Deflection {
    /// Do not apply deflection.
    None,
    /// Apply solar deflection (`eraLdsun`).
    #[default]
    Solar,
}

/// Options for [`apparent_body`] and [`apparent_body_geometric`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ApparentBodyOptions {
    /// Light deflection model.
    pub deflection: Deflection,
    /// Iterative light-time solver options.
    pub light_time: LightTimeOptions,
}

impl Default for ApparentBodyOptions {
    fn default() -> Self {
        Self {
            deflection: Deflection::Solar,
            light_time: LightTimeOptions::default(),
        }
    }
}

/// Ephemeris adapter returning a barycentric state at a TDB epoch.
pub trait BarycentricEphemeris {
    /// Returns the SSB→target state in BCRS, AU and AU/day.
    ///
    /// # Errors
    ///
    /// Returns [`ApparentError`] when the state is unavailable or invalid.
    fn state_at(&mut self, tdb: Epoch<Tdb>) -> Result<BarycentricState, ApparentError>;
}

/// Ephemeris adapter returning a topocentric geometric state relative to the
/// observer at `t_obs`; the argument is the emission epoch.
pub trait GeometricEphemeris {
    /// Returns the observer→target geometric state in AU and AU/day.
    ///
    /// # Errors
    ///
    /// Returns [`ApparentError`] when the state is unavailable or invalid.
    fn state_at(&mut self, tdb: Epoch<Tdb>) -> Result<GeometricState, ApparentError>;
}

impl<F> BarycentricEphemeris for F
where
    F: FnMut(Epoch<Tdb>) -> Result<BarycentricState, ApparentError>,
{
    fn state_at(&mut self, tdb: Epoch<Tdb>) -> Result<BarycentricState, ApparentError> {
        self(tdb)
    }
}

impl<F> GeometricEphemeris for F
where
    F: FnMut(Epoch<Tdb>) -> Result<GeometricState, ApparentError>,
{
    fn state_at(&mut self, tdb: Epoch<Tdb>) -> Result<GeometricState, ApparentError> {
        self(tdb)
    }
}

fn state_finite(state: &BarycentricState) -> bool {
    finite3(state.position_au) && finite3(state.velocity_au_per_day)
}

fn check_barycentric(state: BarycentricState) -> Result<BarycentricState, ApparentError> {
    if state_finite(&state) {
        Ok(state)
    } else {
        Err(ApparentError::InvalidState)
    }
}

fn check_geometric(state: GeometricState) -> Result<GeometricState, ApparentError> {
    if finite3(state.position_au) && finite3(state.velocity_au_per_day) {
        Ok(state)
    } else {
        Err(ApparentError::InvalidState)
    }
}

fn ra_dec_from_unit(unit: [f64; 3]) -> Result<(f64, f64), ApparentError> {
    if !finite3(unit) {
        return Err(ApparentError::NonFinite);
    }
    let mut ra = atan2(unit[1], unit[0]);
    if ra < 0.0 {
        ra += core::f64::consts::TAU;
    }
    if ra == 0.0 {
        ra = 0.0;
    }
    let xy = sqrt(unit[0] * unit[0] + unit[1] * unit[1]);
    let dec = atan2(unit[2], xy);
    if !ra.is_finite() || !dec.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    Ok((ra, dec))
}

fn finite_direction(delta: [f64; 3]) -> Result<([f64; 3], f64), ApparentError> {
    if !finite3(delta) {
        return Err(ApparentError::NonFinite);
    }
    let distance = norm(delta);
    if !distance.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    if distance == 0.0 {
        return Err(ApparentError::OutOfRange);
    }
    let unit = [
        delta[0] / distance,
        delta[1] / distance,
        delta[2] / distance,
    ];
    if !finite3(unit) {
        return Err(ApparentError::NonFinite);
    }
    Ok((unit, distance))
}

/// Computes the geometric place of a body from its barycentric position at
/// the observation epoch.
///
/// # Errors
///
/// Returns [`ApparentError::InvalidState`] for non-finite target states and
/// [`ApparentError::OutOfRange`] when the target coincides with the observer.
pub fn geometric_body<F>(
    observer: &ObserverState,
    mut target_at: F,
) -> Result<GeometricPlace, ApparentError>
where
    F: FnMut(Epoch<Tdb>) -> Result<BarycentricState, ApparentError>,
{
    let t_obs = observer.tdb();
    let target = check_barycentric(target_at(t_obs)?)?;
    let r_obs = observer.observer_barycentric().position_au;
    let delta = [
        target.position_au[0] - r_obs[0],
        target.position_au[1] - r_obs[1],
        target.position_au[2] - r_obs[2],
    ];
    let (unit_icrs, distance_au) = finite_direction(delta)?;
    Ok(GeometricPlace {
        epoch_tdb: t_obs,
        unit_icrs,
        distance_au,
    })
}

fn astrometric_from_delta(
    delta: [f64; 3],
    distance_au: f64,
    t_emit: Epoch<Tdb>,
    light_time_days: f64,
    observer: &ObserverState,
    deflection: Deflection,
) -> Result<AstrometricPlace, ApparentError> {
    let (p_emit, _) = finite_direction(delta)?;
    let pnat = match deflection {
        Deflection::None => p_emit,
        Deflection::Solar => ldsun(
            p_emit,
            observer.sun_to_observer_unit(),
            observer.sun_distance_au(),
        )?,
    };
    let r = norm(pnat);
    if !r.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    if r == 0.0 {
        return Err(ApparentError::OutOfRange);
    }
    let unit_icrs = [pnat[0] / r, pnat[1] / r, pnat[2] / r];
    let (ra_icrs_rad, dec_icrs_rad) = ra_dec_from_unit(unit_icrs)?;
    Ok(AstrometricPlace {
        ra_icrs_rad,
        dec_icrs_rad,
        unit_icrs,
        distance_au: Some(distance_au),
        t_emit_tdb: Some(t_emit),
        light_time_days: Some(light_time_days),
    })
}

fn apparent_from_astrometric(
    astrometric: AstrometricPlace,
    observer: &ObserverState,
    model: PnModel,
) -> Result<ApparentPlace, ApparentError> {
    let ppr = ab(
        astrometric.unit_icrs,
        observer.velocity_over_c(),
        observer.sun_distance_au(),
        observer.bm1(),
    )?;
    let q =
        gcrs_to_cirs(observer.tt(), model, observer.orientation()).map_err(ApparentError::Frame)?;
    let rotated = q.apply_position(ppr);
    let (unit_cirs, _) = finite_direction(rotated)?;
    let (ra_cirs_rad, dec_cirs_rad) = ra_dec_from_unit(unit_cirs)?;
    Ok(ApparentPlace {
        ra_cirs_rad,
        dec_cirs_rad,
        unit_cirs,
        light_time_days: astrometric.light_time_days,
        t_emit_tdb: astrometric.t_emit_tdb,
    })
}

/// Computes the astrometric place of a body from a barycentric ephemeris.
///
/// # Errors
///
/// Propagates ephemeris errors and returns [`ApparentError::NoConvergence`]
/// if light time does not converge, or domain errors for invalid states.
pub fn astrometric_body<F>(
    observer: &ObserverState,
    mut target_at: F,
    opts: ApparentBodyOptions,
) -> Result<AstrometricPlace, ApparentError>
where
    F: FnMut(Epoch<Tdb>) -> Result<BarycentricState, ApparentError>,
{
    let t_obs = observer.tdb();
    let r_obs = observer.observer_barycentric().position_au;
    let solution = solve_light_time(t_obs, r_obs, opts.light_time, |t| {
        let state = check_barycentric(target_at(t)?)?;
        Ok(state.position_au)
    })?;
    astrometric_from_delta(
        solution.delta_au,
        solution.distance_au,
        solution.t_emit,
        solution.light_time_days,
        observer,
        opts.deflection,
    )
}

/// Computes the apparent place of a body from a barycentric ephemeris.
///
/// The light-time iteration solves
/// `t_emit = t_obs - |r_target(t_emit) - r_observer(t_obs)| / c` with the
/// configured iteration limit and tolerance. Solar deflection is applied
/// according to `opts.deflection`; planetary deflectors are not part of the
/// MVP. Aberration uses the observer's full barycentric velocity and `Q` is
/// the GCRS→CIRS rotation from `octant-frames`.
///
/// # Errors
///
/// Propagates ephemeris errors and returns
/// [`ApparentError::NoConvergence`] if light time does not converge, or
/// domain errors for invalid states.
pub fn apparent_body<F>(
    observer: &ObserverState,
    model: PnModel,
    target_at: F,
    opts: ApparentBodyOptions,
) -> Result<ApparentPlace, ApparentError>
where
    F: FnMut(Epoch<Tdb>) -> Result<BarycentricState, ApparentError>,
{
    let astrometric = astrometric_body(observer, target_at, opts)?;
    apparent_from_astrometric(astrometric, observer, model)
}

/// Computes the apparent place of a body from a topocentric geometric
/// ephemeris.
///
/// The closure receives the emission epoch and must return the
/// observer→target vector for an observer fixed at `observer.tdb()`; the
/// caller is responsible for that convention. Light time is iterated with
/// the same solver as [`apparent_body`].
///
/// # Errors
///
/// Propagates ephemeris errors and returns
/// [`ApparentError::NoConvergence`] if light time does not converge, or
/// domain errors for invalid states.
pub fn apparent_body_geometric<F>(
    observer: &ObserverState,
    model: PnModel,
    mut geometric_at: F,
    opts: ApparentBodyOptions,
) -> Result<ApparentPlace, ApparentError>
where
    F: FnMut(Epoch<Tdb>) -> Result<GeometricState, ApparentError>,
{
    let t_obs = observer.tdb();
    let solution = solve_light_time(t_obs, [0.0; 3], opts.light_time, |t| {
        let state = check_geometric(geometric_at(t)?)?;
        Ok(state.position_au)
    })?;
    let astrometric = astrometric_from_delta(
        solution.delta_au,
        solution.distance_au,
        solution.t_emit,
        solution.light_time_days,
        observer,
        opts.deflection,
    )?;
    apparent_from_astrometric(astrometric, observer, model)
}
