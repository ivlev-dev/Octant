// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA

//! Earth rotation angle, Greenwich sidereal time and equation of the origins.
//!
//! Direct ports of ERFA v2.0.1 `era00.c:eraEra00`,
//! `gmst06.c:eraGmst06` and `eors.c:eraEors`.

use octant_time::{Epoch, Tt, Ut1};

use crate::consts::{D2PI, DAS2R, normalize_angle};
use crate::error::FrameError;
use crate::frame::PnModel;
use crate::fw::pnm;
use crate::mat::Mat3;
use crate::math_bridge::atan2;
use crate::s06::s06;

/// Earth rotation angle (IAU 2000 model) in `[0, 2π)` (`eraEra00`).
///
/// `ut1` is the UT1 epoch. The epoch representation split into whole days and
/// seconds of day keeps the fractional-day term separate from the integer
/// day, as in ERFA.
#[must_use]
pub fn era00(ut1: Epoch<Ut1>) -> f64 {
    let day = ut1.day() as f64;
    let frac = ut1.seconds_of_day() / 86_400.0;
    let t = day - 0.5 + frac;
    // Fractional part of the JD: the nominal MJD epoch is at 0.5 day, so
    // the fraction of JD is 0.5 + fraction of day (not the design's typo
    // `sec/86400`, which omits the half-day offset; the ERFA golden vector
    // in `tests/golden_erfa.rs` pins this).
    let f = frac + 0.5;
    let theta = D2PI * (f + 0.779_057_273_264_0 + 0.002_737_811_911_354_48 * t);
    normalize_angle(theta)
}

/// Greenwich mean sidereal time, consistent with IAU 2006 precession
/// (`eraGmst06`), in `[0, 2π)`.
#[must_use]
pub fn gmst06(ut1: Epoch<Ut1>, tt: Epoch<Tt>) -> f64 {
    let t = tt.julian_centuries();
    let polynomial = 0.014_506
        + t * (4_612.156_534
            + t * (1.391_581_7
                + t * (-0.000_000_44 + t * (-0.000_029_956 + t * (-0.000_000_036_8)))));
    normalize_angle(era00(ut1) + polynomial * DAS2R)
}

/// Equation of the origins from the classical NPB matrix and CIO locator `s`
/// (`eraEors`), in radians.
///
/// # Errors
///
/// Returns [`FrameError::NonFinite`] if `s` or any matrix element is not
/// finite, and [`FrameError::OutOfRange`] for the singular case
/// `r[2][2] == -1` (division by `1 + r[2][2]` would be undefined) or if the
/// intermediate result is not finite.
#[must_use = "this function returns a Result"]
pub fn eors(rnpb: Mat3, s: f64) -> Result<f64, FrameError> {
    let r = rnpb.rows();
    if !s.is_finite() {
        return Err(FrameError::NonFinite);
    }
    for row in r {
        for value in row {
            if !value.is_finite() {
                return Err(FrameError::NonFinite);
            }
        }
    }
    let denominator = 1.0 + r[2][2];
    if denominator == 0.0 {
        return Err(FrameError::OutOfRange);
    }
    let x = r[2][0];
    let ax = x / denominator;
    if !ax.is_finite() {
        return Err(FrameError::OutOfRange);
    }
    let xs = 1.0 - ax * x;
    let ys = -ax * r[2][1];
    let zs = -x;
    let p = r[0][0] * xs + r[0][1] * ys + r[0][2] * zs;
    let q = r[1][0] * xs + r[1][1] * ys + r[1][2] * zs;
    if !(p.is_finite() && q.is_finite()) {
        return Err(FrameError::OutOfRange);
    }
    let eo = if p != 0.0 || q != 0.0 {
        s - atan2(q, p)
    } else {
        s
    };
    if eo.is_finite() {
        Ok(eo)
    } else {
        Err(FrameError::OutOfRange)
    }
}

/// Greenwich apparent sidereal time, `normalize(ERA - EO)`, in `[0, 2π)`.
///
/// The equation of the origins uses the classical NPB matrix from [`pnm`] and
/// the CIO locator [`s06`] evaluated at its CIP coordinates.
///
/// # Errors
///
/// Propagates [`FrameError::ModelUnavailable`] from [`pnm`].
#[must_use = "this function returns a Result"]
pub fn gast06(tt: Epoch<Tt>, ut1: Epoch<Ut1>, model: PnModel) -> Result<f64, FrameError> {
    let npb = pnm(tt, model)?;
    let rows = npb.matrix.rows();
    let x = rows[2][0];
    let y = rows[2][1];
    let s = s06(tt, x, y);
    let eo = eors(npb.matrix, s)?;
    let gast = normalize_angle(era00(ut1) - eo);
    if gast.is_finite() {
        Ok(gast)
    } else {
        Err(FrameError::OutOfRange)
    }
}
