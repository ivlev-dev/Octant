// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA

//! Internal numerical constants and small helpers.
//!
//! The constants mirror ERFA v2.0.1 `erfam.h` and are kept private so that the
//! public API of the crate expresses angles in radians and time in Julian
//! centuries or days.

/// 2π.
pub(crate) const D2PI: f64 = core::f64::consts::TAU;

/// Arcseconds to radians.
pub(crate) const DAS2R: f64 = 4.848_136_811_095_36e-6;

/// Days per Julian century.
pub(crate) const DJC: f64 = 36_525.0;

/// Arcseconds in a full turn.
pub(crate) const TURNAS: f64 = 1_296_000.0;

/// Cauchy's `fabs` without a libm dependency.
pub(crate) fn abs(x: f64) -> f64 {
    if x < 0.0 { -x } else { x }
}

/// Normalises an angle to the half-open interval `[0, 2π)`.
pub(crate) fn normalize_angle(angle: f64) -> f64 {
    let mut w = crate::math_bridge::fmod(angle, D2PI);
    if w < 0.0 {
        w += D2PI;
    }
    if w == 0.0 { 0.0 } else { w }
}
