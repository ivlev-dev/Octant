// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA

//! Celestial intermediate system and J2000/date frame rotations.
//!
//! Ports ERFA v2.0.1 `c2ixys.c:eraC2ixys`, `bpn2xy.c:eraBpn2xy` (the CIP
//! coordinates are rows of the NPB matrix) and the `eraPmat06`/`eraFw2m`
//! composition used for precession and nutation.

use octant_time::{EarthOrientation, Epoch, Tt};

use crate::error::FrameError;
use crate::frame::{
    Cirs, EclipticJ2000, EquatorJ2000, EquatorOfDate, Icrs, PnModel, Transform, TrueEquatorOfDate,
};
use crate::fw::{EPS0_J2000, frame_bias, pnm, precession_bias};
use crate::math_bridge::{atan2, sqrt};
use crate::rot::Rot3;
use crate::s06::s06;

/// Checks that all Earth orientation fields are finite.
pub(crate) fn validate_orientation(orient: EarthOrientation) -> Result<(), FrameError> {
    if orient.xp.is_finite()
        && orient.yp.is_finite()
        && orient.dx.is_finite()
        && orient.dy.is_finite()
    {
        Ok(())
    } else {
        Err(FrameError::InvalidOrientation)
    }
}

/// Validates a CIP `(x, y)` pair and returns `r² = x² + y²`.
///
/// The CIP lies on the unit sphere, so finite `x`, `y` with `x² + y² <= 1`
/// are required.
fn cip_radius_squared(x: f64, y: f64) -> Result<f64, FrameError> {
    if !x.is_finite() || !y.is_finite() {
        return Err(FrameError::NonFinite);
    }
    let r2 = x * x + y * y;
    if !r2.is_finite() || r2 > 1.0 {
        return Err(FrameError::OutOfRange);
    }
    Ok(r2)
}

/// Celestial-to-intermediate matrix from CIP `x`, `y` and CIO locator `s`
/// (`eraC2ixys`).
///
/// The matrix is `Rz(-(e + s)) Ry(d) Rz(e)`, where `e = atan2(y, x)` and
/// `d = asin(sqrt(x² + y²))`. The returned rotation has zero rate; see
/// [`gcrs_to_cirs`] for the time-dependent version with analytic rates.
///
/// # Errors
///
/// Returns [`FrameError::NonFinite`] if any argument is not finite and
/// [`FrameError::OutOfRange`] when `x² + y² > 1` (the CIP must lie on the
/// unit sphere).
#[must_use = "this function returns a Result"]
pub fn c2ixys(x: f64, y: f64, s: f64) -> Result<Rot3, FrameError> {
    c2ixys_rot3(x, y, s, 0.0, 0.0, 0.0)
}

/// Time-dependent celestial-to-intermediate matrix with analytic rates.
///
/// `xd`, `yd` and `sd` are derivatives with respect to TT days. `sdot` is
/// zero in the MVP; the omitted contribution is far below the velocity
/// accuracy targeted by the design.
pub(crate) fn c2ixys_rot3(
    x: f64,
    y: f64,
    s: f64,
    xd: f64,
    yd: f64,
    sd: f64,
) -> Result<Rot3, FrameError> {
    if !(s.is_finite() && xd.is_finite() && yd.is_finite() && sd.is_finite()) {
        return Err(FrameError::NonFinite);
    }
    let r2 = cip_radius_squared(x, y)?;
    let (e, d, ed, dd) = if r2 > 0.0 {
        let r = sqrt(r2);
        let q = sqrt(1.0 - r2);
        let e = atan2(y, x);
        let d = atan2(r, q);
        let ed = (x * yd - y * xd) / r2;
        let dd = if r > 0.0 && q > 0.0 {
            (x * xd + y * yd) / (r * q)
        } else {
            0.0
        };
        (e, d, ed, dd)
    } else {
        (0.0, 0.0, 0.0, 0.0)
    };
    if !(e.is_finite() && d.is_finite() && ed.is_finite() && dd.is_finite()) {
        return Err(FrameError::OutOfRange);
    }
    Ok(Rot3::rz(e, ed)
        .then(Rot3::ry(d, dd))
        .then(Rot3::rz(-(e + s), -(ed + sd))))
}

/// GCRS-to-CIRS rotation `Q` at a TT epoch and Earth orientation.
///
/// The CIP coordinates are taken from the NPB matrix returned by [`pnm`] and
/// corrected by `orient.dx`, `orient.dy`. The CIO locator is evaluated with
/// [`s06`]. The `Qdot` derivative uses the analytic NPB rates; the derivative
/// of `s` and of the CIP corrections is set to zero in the MVP (documented
/// approximation, far below the required velocity accuracy).
///
/// # Errors
///
/// Returns [`FrameError::InvalidOrientation`] for non-finite orientation
/// parameters or a non-unit CIP vector, and propagates
/// [`FrameError::ModelUnavailable`].
#[must_use = "this function returns a Result"]
pub fn gcrs_to_cirs(
    tt: Epoch<Tt>,
    model: PnModel,
    orient: EarthOrientation,
) -> Result<Transform<Icrs, Cirs>, FrameError> {
    validate_orientation(orient)?;
    let npb = pnm(tt, model)?;
    let matrix = npb.matrix.rows();
    let rate = npb.rate.rows();
    let x = matrix[2][0] + orient.dx;
    let y = matrix[2][1] + orient.dy;
    let r2 = x * x + y * y;
    if !x.is_finite() || !y.is_finite() || !r2.is_finite() || r2 >= 1.0 {
        return Err(FrameError::InvalidOrientation);
    }
    let xd = rate[2][0];
    let yd = rate[2][1];
    let s = s06(tt, x, y);
    let rot = c2ixys_rot3(x, y, s, xd, yd, 0.0).map_err(|_| FrameError::InvalidOrientation)?;
    Ok(Transform::from_rot3(rot))
}

/// ICRS/GCRS to the mean equator and equinox of J2000.0 (frame bias `B`).
#[must_use]
pub fn icrs_to_equator_j2000() -> Transform<Icrs, EquatorJ2000> {
    Transform::from_rot3(frame_bias())
}

/// Equator J2000 to ICRS/GCRS: inverse of [`icrs_to_equator_j2000`].
#[must_use]
pub fn equator_j2000_to_icrs() -> Transform<EquatorJ2000, Icrs> {
    icrs_to_equator_j2000().inverse()
}

/// Mean equator/equinox J2000 to mean ecliptic/equinox J2000: `Rx(+ε₀)`.
///
/// The obliquity is [`EPS0_J2000`] from IAU 2006 (`84381.406` arcsec), not the
/// older IAU 1976 value. The rotation is constant, so its rate is zero.
#[must_use]
pub fn equator_j2000_to_ecliptic_j2000() -> Transform<EquatorJ2000, EclipticJ2000> {
    Transform::from_rot3(Rot3::rx(EPS0_J2000, 0.0))
}

/// Mean ecliptic/equinox J2000 to mean equator/equinox J2000: `Rx(-ε₀)`.
#[must_use]
pub fn ecliptic_j2000_to_equator_j2000() -> Transform<EclipticJ2000, EquatorJ2000> {
    equator_j2000_to_ecliptic_j2000().inverse()
}

/// ICRS/GCRS to the mean ecliptic and equinox of J2000.0: `Rx(+ε₀) · B`.
///
/// The obliquity is [`EPS0_J2000`] from IAU 2006 (`84381.406` arcsec), not the
/// older IAU 1976 value. The rotation is constant, so its rate is zero.
#[must_use]
pub fn icrs_to_ecliptic_j2000() -> Transform<Icrs, EclipticJ2000> {
    icrs_to_equator_j2000().then(&equator_j2000_to_ecliptic_j2000())
}

/// Ecliptic J2000 to ICRS/GCRS: inverse of [`icrs_to_ecliptic_j2000`].
#[must_use]
pub fn ecliptic_j2000_to_icrs() -> Transform<EclipticJ2000, Icrs> {
    icrs_to_ecliptic_j2000().inverse()
}

/// ICRS/GCRS to the mean equator and equinox of date (IAU 2006 P03).
///
/// # Errors
///
/// This function currently has no failure cases and always returns `Ok`; the
/// `Result` keeps the signature compatible with future precession models and
/// with the design contract.
#[must_use = "this function returns a Result"]
pub fn icrs_to_equator_of_date(
    tt: Epoch<Tt>,
) -> Result<Transform<Icrs, EquatorOfDate>, FrameError> {
    Ok(Transform::from_rot3(precession_bias(tt)))
}

/// ICRS/GCRS to the true equator and equinox of date (`NPB` matrix).
///
/// # Errors
///
/// Propagates [`FrameError::ModelUnavailable`] from [`pnm`].
#[must_use = "this function returns a Result"]
pub fn icrs_to_true_equator_of_date(
    tt: Epoch<Tt>,
    model: PnModel,
) -> Result<Transform<Icrs, TrueEquatorOfDate>, FrameError> {
    Ok(Transform::from_rot3(pnm(tt, model)?))
}
