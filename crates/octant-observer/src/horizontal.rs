// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA

//! CIRS to local horizontal coordinates, observed place and refraction.

use octant_apparent::{ApparentPlace, ObserverError, ObserverState};
use octant_frames::{Rot3, eors, era00, pnm, pom00, s06, sp00};
use octant_time::__math::{atan2, fmod, sin_cos, sqrt};

use crate::refraction::Refraction;

/// Three degrees in radians (the minimum allowed true altitude for the
/// standard refraction model).
const THREE_DEG_RAD: f64 = 3.0 * core::f64::consts::PI / 180.0;

/// Minimum sine of altitude and cosine of altitude used by the ERFA
/// `eraAtioq` refraction step (`SELMIN`, `CELMIN`).
const SELMIN: f64 = 0.05;
const CELMIN: f64 = 1.0e-6;

/// Observed horizontal and equatorial coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObservedPlace {
    /// Azimuth measured from north toward east, in `[0, 2π)`.
    pub azimuth_rad: f64,
    /// Observed zenith distance (with refraction when enabled).
    pub zenith_rad: f64,
    /// Observed altitude `π/2 - zenith_rad`.
    pub altitude_rad: f64,
    /// Geometric (unrefracted) zenith distance.
    pub true_zenith_rad: f64,
    /// Local hour angle in the CIO/ERA convention (`hob` of `eraAtioq`).
    pub hour_angle_rad: f64,
    /// Observed declination.
    pub declination_rad: f64,
    /// Observed CIRS/CIO-based right ascension in `[0, 2π)`.
    pub ra_observed_rad: f64,
    /// Equation of the origins `ERA - GAST` (as returned by ERFA `eraEors`).
    pub equation_of_origins_rad: Option<f64>,
}

/// Observes an apparent CIRS place from the given observer.
///
/// The input [`ApparentPlace`] already contains topocentric annual plus
/// diurnal aberration, light deflection and the GCRS→CIRS rotation `Q`
/// (including CIP `dX/dY`). This function applies Earth rotation, polar
/// motion, the local geodetic horizon, optional refraction and the
/// observed hour-angle/declination conversion. It never applies aberration
/// again.
///
/// For [`Refraction::Standard`] with nonzero pressure, true altitudes below
/// 3° are rejected; this corresponds to the `RefractionDomain` restriction
/// in the design (mapped to [`ObserverError::OutOfRange`] because the shared
/// `octant-apparent` error enum has no dedicated variant yet). With zero
/// pressure the refraction constants are zero and the observed zenith
/// distance equals the geometric one.
///
/// # Errors
///
/// Returns [`ObserverError::NonFinite`] for non-finite inputs/intermediates,
/// [`ObserverError::OutOfRange`] for invalid declinations, refraction-domain
/// violations or singular geometry, [`ObserverError::InvalidWeather`] for
/// invalid weather supplied through the public [`crate::Weather`] fields,
/// and [`ObserverError::Frame`] if the precession-nutation matrix or
/// equation of origins cannot be evaluated.
pub fn observe(
    apparent: &ApparentPlace,
    observer: &ObserverState,
    refraction: Refraction,
) -> Result<ObservedPlace, ObserverError> {
    if !(apparent.ra_cirs_rad.is_finite()
        && apparent.dec_cirs_rad.is_finite()
        && apparent.unit_cirs.iter().all(|v| v.is_finite()))
    {
        return Err(ObserverError::NonFinite);
    }
    if apparent.dec_cirs_rad.abs() > core::f64::consts::FRAC_PI_2 {
        return Err(ObserverError::OutOfRange);
    }
    let site = observer.site().geodetic;
    if !(site.lon_rad.is_finite()
        && site.lat_rad.is_finite()
        && site.height_m.is_finite()
        && site.lat_rad.abs() <= core::f64::consts::FRAC_PI_2)
    {
        return Err(ObserverError::InvalidSite);
    }

    let tt = observer.tt();
    let ut1 = observer.ut1();
    let orientation = observer.orientation();
    let model = observer.model();

    // ERFA `eraApco` local matrix: Rz(elong) * W * Rz(theta).
    let sp = sp00(tt);
    let w = pom00(orientation.xp, orientation.yp, sp);
    let earth_rotation = Rot3::rz(era00(ut1), 0.0);
    let cirs_to_itrs = earth_rotation.then(w);
    let local_rotation = cirs_to_itrs.then(Rot3::rz(site.lon_rad, 0.0));
    let rows = local_rotation.matrix.rows();
    let a = rows[0][0];
    let b = rows[0][1];
    let c = rows[0][2];
    let r12 = rows[1][2];
    let r22 = rows[2][2];
    if !(a.is_finite() && b.is_finite() && c.is_finite() && r12.is_finite() && r22.is_finite()) {
        return Err(ObserverError::NonFinite);
    }
    let eral = if a != 0.0 || b != 0.0 {
        atan2(b, a)
    } else {
        0.0
    };
    let radial_xy = sqrt(a * a + b * b);
    let xpl = atan2(c, radial_xy);
    let ypl = if r12 != 0.0 || r22 != 0.0 {
        -atan2(r12, r22)
    } else {
        0.0
    };
    if !(eral.is_finite() && xpl.is_finite() && ypl.is_finite()) {
        return Err(ObserverError::NonFinite);
    }

    // ERFA `eraS2c(ri - eral, di)`.
    let (sin_theta, cos_theta) = sin_cos(apparent.ra_cirs_rad - eral);
    let (sin_di, cos_di) = sin_cos(apparent.dec_cirs_rad);
    let x = cos_theta * cos_di;
    let y = sin_theta * cos_di;
    let z = sin_di;

    // Local polar-motion rotation (ERFA `eraAtioq`).
    let (sxpl, cxpl) = sin_cos(xpl);
    let (sypl, cypl) = sin_cos(ypl);
    let xhd = cxpl * x + sxpl * z;
    let yhd = sxpl * sypl * x + cypl * y - cxpl * sypl * z;
    let zhd = -sxpl * cypl * x + sypl * y + cxpl * cypl * z;

    // Local horizontal components: south positive (-N), east positive, up.
    let (sphi, cphi) = sin_cos(site.lat_rad);
    let x_south = sphi * xhd - cphi * zhd;
    let east = yhd;
    let up = cphi * xhd + sphi * zhd;
    if !(x_south.is_finite() && east.is_finite() && up.is_finite()) {
        return Err(ObserverError::NonFinite);
    }

    let horizontal = sqrt(x_south * x_south + east * east);
    if !horizontal.is_finite() {
        return Err(ObserverError::NonFinite);
    }
    if horizontal == 0.0 && up == 0.0 {
        return Err(ObserverError::OutOfRange);
    }
    let true_zenith = atan2(horizontal, up);
    if !true_zenith.is_finite() {
        return Err(ObserverError::NonFinite);
    }

    let north = -x_south;
    // Near the zenith/nadir the horizontal projection is numerical noise;
    // use the documented azimuth convention 0 there.
    let azimuth_raw = if horizontal <= 8.0 * f64::EPSILON {
        0.0
    } else {
        atan2(east, north)
    };
    let azimuth = normalize_two_pi(azimuth_raw)?;

    let (x_obs, y_obs, z_obs, zenith_obs) = match refraction {
        Refraction::None => (x_south, east, up, true_zenith),
        Refraction::Standard(weather) => {
            let (refa, refb) = crate::refraction::refco(weather)?;
            if refa == 0.0 && refb == 0.0 {
                (x_south, east, up, true_zenith)
            } else {
                if true_zenith >= core::f64::consts::FRAC_PI_2 - THREE_DEG_RAD {
                    // `RefractionDomain` in the design; the shared error
                    // enum currently exposes this through OutOfRange.
                    return Err(ObserverError::OutOfRange);
                }
                let r_clamped = if horizontal > CELMIN {
                    horizontal
                } else {
                    CELMIN
                };
                let z_clamped = if up > SELMIN { up } else { SELMIN };
                let tz = r_clamped / z_clamped;
                let wterm = refb * tz * tz;
                let denominator = 1.0 + (refa + 3.0 * wterm) / (z_clamped * z_clamped);
                if !denominator.is_finite() || denominator == 0.0 {
                    return Err(ObserverError::OutOfRange);
                }
                let del = (refa + wterm) * tz / denominator;
                let cosdel = 1.0 - del * del / 2.0;
                let f = cosdel - del * z_clamped / r_clamped;
                let x_new = x_south * f;
                let y_new = east * f;
                let z_new = cosdel * up + del * r_clamped;
                if !(del.is_finite()
                    && cosdel.is_finite()
                    && f.is_finite()
                    && x_new.is_finite()
                    && y_new.is_finite()
                    && z_new.is_finite())
                {
                    return Err(ObserverError::NonFinite);
                }
                let new_horizontal = sqrt(x_new * x_new + y_new * y_new);
                if !new_horizontal.is_finite() || (new_horizontal == 0.0 && z_new == 0.0) {
                    return Err(ObserverError::NonFinite);
                }
                let zenith = atan2(new_horizontal, z_new);
                if !zenith.is_finite() {
                    return Err(ObserverError::NonFinite);
                }
                (x_new, y_new, z_new, zenith)
            }
        }
    };

    // Observed local horizontal vector back to HA/Dec coordinates
    // (ERFA `eraAtioq` final rotation).
    let x_eq = sphi * x_obs + cphi * z_obs;
    let y_eq = y_obs;
    let z_eq = -cphi * x_obs + sphi * z_obs;
    if !(x_eq.is_finite() && y_eq.is_finite() && z_eq.is_finite()) {
        return Err(ObserverError::NonFinite);
    }
    let xy_obs = sqrt(x_eq * x_eq + y_eq * y_eq);
    let declination_obs = atan2(z_eq, xy_obs);
    let hmobs = if x_eq != 0.0 || y_eq != 0.0 {
        atan2(y_eq, x_eq)
    } else {
        0.0
    };
    let hour_angle = if hmobs == 0.0 { 0.0 } else { -hmobs };
    let ra_observed = normalize_two_pi(eral + hmobs)?;
    if !(declination_obs.is_finite() && hour_angle.is_finite()) {
        return Err(ObserverError::NonFinite);
    }

    // Equation of the origins from the equinox-based NPB matrix.
    let npb = pnm(tt, model).map_err(ObserverError::Frame)?;
    let npb_rows = npb.matrix.rows();
    let cip_x = npb_rows[2][0];
    let cip_y = npb_rows[2][1];
    let s = s06(tt, cip_x, cip_y);
    let eo = eors(npb.matrix, s).map_err(ObserverError::Frame)?;
    if !eo.is_finite() {
        return Err(ObserverError::NonFinite);
    }

    let altitude = core::f64::consts::FRAC_PI_2 - zenith_obs;
    if !(altitude.is_finite() && zenith_obs.is_finite() && azimuth.is_finite()) {
        return Err(ObserverError::NonFinite);
    }

    Ok(ObservedPlace {
        azimuth_rad: azimuth,
        zenith_rad: zenith_obs,
        altitude_rad: altitude,
        true_zenith_rad: true_zenith,
        hour_angle_rad: hour_angle,
        declination_rad: declination_obs,
        ra_observed_rad: ra_observed,
        equation_of_origins_rad: Some(eo),
    })
}

fn normalize_two_pi(angle: f64) -> Result<f64, ObserverError> {
    if !angle.is_finite() {
        return Err(ObserverError::NonFinite);
    }
    let tau = core::f64::consts::TAU;
    let mut value = fmod(angle, tau);
    if !value.is_finite() {
        return Err(ObserverError::NonFinite);
    }
    if value < 0.0 {
        value += tau;
    }
    if value >= tau || value == 0.0 {
        value = 0.0;
    }
    Ok(value)
}
