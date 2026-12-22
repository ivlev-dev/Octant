// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA

//! Polar motion and GCRS↔ITRS transformations.
//!
//! Ports ERFA v2.0.1 `sp00.c:eraSp00`, `pom00.c:eraPom00` and
//! `c2tcio.c:eraC2tcio`.

use octant_time::{EarthOrientation, Epoch, Tt, Ut1};

use crate::ciel::gcrs_to_cirs;
use crate::consts::{D2PI, DAS2R};
use crate::error::FrameError;
use crate::frame::{Icrs, Itrs, PnModel, Transform};
use crate::rot::Rot3;
use crate::sidereal::era00;

/// Earth rotation rate in radians per day: `2π · 1.0027378119113546`.
const ERA_RATE_PER_DAY: f64 = D2PI * 1.002_737_811_911_354_6;

/// TIO locator `s'`, positioning the Terrestrial Intermediate Origin on the
/// equator of the CIP (`eraSp00`), in radians.
///
/// The implementation uses the IERS 2003 secular approximation
/// `s' = -47 µas · t` with `t` in Julian centuries of TT.
#[must_use]
pub fn sp00(tt: Epoch<Tt>) -> f64 {
    -47e-6 * tt.julian_centuries() * DAS2R
}

/// Polar motion matrix `W = Rx(-yp) Ry(-xp) Rz(sp)` (`eraPom00`).
///
/// The matrix maps the intermediate terrestrial system to ITRS. Its rate is
/// zero in the MVP: polar motion changes on the order of 0.004 arcsec/day,
/// which contributes less than a millimetre per second at geostationary
/// radius and two orders of magnitude less at Earth's surface.
#[must_use]
pub fn pom00(xp: f64, yp: f64, sp: f64) -> Rot3 {
    Rot3::rz(sp, 0.0)
        .then(Rot3::ry(-xp, 0.0))
        .then(Rot3::rx(-yp, 0.0))
}

/// GCRS to ITRS transformation: `W(xp, yp, s') · Rz(ERA) · Q`.
///
/// `Q` is obtained from [`gcrs_to_cirs`] with the CIP corrections in
/// `orient`, `Rz(ERA)` uses the exact Earth rotation rate
/// `2π · 1.00273781191135448` rad/day, and `W` is [`pom00`] with
/// [`sp00`]. The derivative of `W` is zero and the derivative of `s` and the
/// CIP corrections is zero in the MVP, as specified in section 3.6 of the
/// design; `Qdot` and `ERA_dot` are included.
///
/// # Errors
///
/// Returns [`FrameError::InvalidOrientation`] for non-finite orientation
/// parameters and propagates [`FrameError::ModelUnavailable`].
#[must_use = "this function returns a Result"]
pub fn gcrs_to_itrs(
    tt: Epoch<Tt>,
    ut1: Epoch<Ut1>,
    orient: EarthOrientation,
    model: PnModel,
) -> Result<Transform<Icrs, Itrs>, FrameError> {
    let q = gcrs_to_cirs(tt, model, orient)?.rot3();
    let r_era = Rot3::rz(era00(ut1), ERA_RATE_PER_DAY);
    let w = pom00(orient.xp, orient.yp, sp00(tt));
    let rot = q.then(r_era).then(w);
    Ok(Transform::from_rot3(rot))
}

/// ITRS to GCRS transformation: exact inverse of [`gcrs_to_itrs`].
///
/// The inverse includes all non-zero analytic rates of the forward transform.
///
/// # Errors
///
/// Returns [`FrameError::InvalidOrientation`] for non-finite orientation
/// parameters and propagates [`FrameError::ModelUnavailable`].
#[must_use = "this function returns a Result"]
pub fn itrs_to_gcrs(
    tt: Epoch<Tt>,
    ut1: Epoch<Ut1>,
    orient: EarthOrientation,
    model: PnModel,
) -> Result<Transform<Itrs, Icrs>, FrameError> {
    Ok(gcrs_to_itrs(tt, ut1, orient, model)?.inverse())
}
