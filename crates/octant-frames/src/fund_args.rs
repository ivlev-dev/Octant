// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA

//! Fundamental arguments of the IERS 2003 conventions used by `s06`.
//!
//! Direct ports of ERFA v2.0.1 `fal03.c`, `falp03.c`, `faf03.c`, `fad03.c`,
//! `faom03.c`, `fave03.c`, `fae03.c` and `fapa03.c`. The argument `t` is the
//! number of Julian centuries of TT since J2000.0.

use crate::consts::{D2PI, DAS2R, TURNAS};
use crate::math_bridge::fmod;

/// Mean anomaly of the Moon (`eraFal03`), in radians.
#[must_use]
pub fn fal03(t: f64) -> f64 {
    let a = 485_868.249_036
        + t * (1_717_915_923.217_8 + t * (31.879_2 + t * (0.051_635 + t * (-0.000_244_70))));
    fmod(a, TURNAS) * DAS2R
}

/// Mean anomaly of the Sun (`eraFalp03`), in radians.
#[must_use]
pub fn falp03(t: f64) -> f64 {
    let a = 1_287_104.793_048
        + t * (129_596_581.048_1 + t * (-0.553_2 + t * (0.000_136 + t * (-0.000_011_49))));
    fmod(a, TURNAS) * DAS2R
}

/// Mean longitude of the Moon minus that of the ascending node (`eraFaf03`),
/// in radians.
#[must_use]
pub fn faf03(t: f64) -> f64 {
    let a = 335_779.526_232
        + t * (1_739_527_262.847_8 + t * (-12.751_2 + t * (-0.001_037 + t * 0.000_004_17)));
    fmod(a, TURNAS) * DAS2R
}

/// Mean elongation of the Moon from the Sun (`eraFad03`), in radians.
#[must_use]
pub fn fad03(t: f64) -> f64 {
    let a = 1_072_260.703_692
        + t * (1_602_961_601.209_0 + t * (-6.370_6 + t * (0.006_593 + t * (-0.000_031_69))));
    fmod(a, TURNAS) * DAS2R
}

/// Mean longitude of the Moon's ascending node (`eraFaom03`), in radians.
#[must_use]
pub fn faom03(t: f64) -> f64 {
    let a = 450_160.398_036
        + t * (-6_962_890.543_1 + t * (7.472_2 + t * (0.007_702 + t * (-0.000_059_39))));
    fmod(a, TURNAS) * DAS2R
}

/// Mean longitude of Venus (`eraFave03`), in radians.
#[must_use]
pub fn fave03(t: f64) -> f64 {
    fmod(3.176_146_697 + 1_021.328_554_621_1 * t, D2PI)
}

/// Mean longitude of Earth (`eraFae03`), in radians.
#[must_use]
pub fn fae03(t: f64) -> f64 {
    fmod(1.753_470_314 + 628.307_584_999_1 * t, D2PI)
}

/// General accumulated precession in longitude (`eraFapa03`), in radians.
#[must_use]
pub fn fapa03(t: f64) -> f64 {
    (0.024_381_750 + 0.000_005_386_91 * t) * t
}
