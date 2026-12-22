//! Deterministic angle reduction and vector helpers built on
//! `octant_time::__math`.

use core::f64::consts::{PI, TAU};

use octant_time::__math::{fmod, sqrt};

/// Seconds in a nominal day (TDB/TT uniform day).
pub(crate) const SECONDS_PER_DAY: f64 = 86_400.0;

/// Wraps an angle to `(-pi, pi]` without relying on `%` of negative values or
/// platform `libm`.
///
/// Non-finite inputs return `NaN`; finite inputs always return a finite value.
#[must_use]
pub fn wrap_pi(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    let mut r = fmod(x + PI, TAU);
    if r <= 0.0 {
        r += TAU;
    }
    let out = r - PI;
    if out == 0.0 { 0.0 } else { out }
}

/// Wraps an angle to `[0, 2*pi)`.
///
/// Non-finite inputs return `NaN`; finite inputs always return a finite value.
#[must_use]
pub fn wrap_2pi(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    let mut r = fmod(x, TAU);
    if r < 0.0 {
        r += TAU;
    }
    if r >= TAU || r == 0.0 { 0.0 } else { r }
}

/// Euclidean norm of a 3-vector with scaling to avoid intermediate overflow.
pub(crate) fn norm3(v: [f64; 3]) -> f64 {
    let mut m = v[0].abs();
    if v[1].abs() > m {
        m = v[1].abs();
    }
    if v[2].abs() > m {
        m = v[2].abs();
    }
    if !m.is_finite() {
        return f64::NAN;
    }
    if m == 0.0 {
        return 0.0;
    }
    let x = v[0] / m;
    let y = v[1] / m;
    let z = v[2] / m;
    m * sqrt(x * x + y * y + z * z)
}

/// Dot product of two 3-vectors.
pub(crate) fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Cross product of two 3-vectors.
pub(crate) fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Clamps a value to `[-1, 1]`.
pub(crate) fn clamp_unit(x: f64) -> f64 {
    x.clamp(-1.0, 1.0)
}
