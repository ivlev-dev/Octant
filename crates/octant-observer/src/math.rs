//! Deterministic elementary functions used by `octant-observer`.
//!
//! `octant-time` does not expose `pow`, `exp` or `log`, and `std`/`libm` are
//! not used in the no_std core. This module provides a small fixed-precision
//! decimal power used by the atmospheric refraction model.

use octant_time::__math::floor;

/// `ln(10)` to 17 significant digits.
const LN_10: f64 = core::f64::consts::LN_10;

/// Positive powers of ten `10^(16*k)`, `k = 0..=19`.
const POW10_POS_16: [f64; 20] = [
    1e0, 1e16, 1e32, 1e48, 1e64, 1e80, 1e96, 1e112, 1e128, 1e144, 1e160, 1e176, 1e192, 1e208,
    1e224, 1e240, 1e256, 1e272, 1e288, 1e304,
];

/// Negative powers of ten `10^(-16*k)`, `k = 0..=19`.
const POW10_NEG_16: [f64; 20] = [
    1e0, 1e-16, 1e-32, 1e-48, 1e-64, 1e-80, 1e-96, 1e-112, 1e-128, 1e-144, 1e-160, 1e-176, 1e-192,
    1e-208, 1e-224, 1e-240, 1e-256, 1e-272, 1e-288, 1e-304,
];

/// Positive powers `10^r`, `r = 0..=15`.
const POW10_POS_SMALL: [f64; 16] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
];

/// Negative powers `10^(-r)`, `r = 0..=15`.
const POW10_NEG_SMALL: [f64; 16] = [
    1e0, 1e-1, 1e-2, 1e-3, 1e-4, 1e-5, 1e-6, 1e-7, 1e-8, 1e-9, 1e-10, 1e-11, 1e-12, 1e-13, 1e-14,
    1e-15,
];

fn scale_pow10_int(n: i32) -> f64 {
    if n >= 0 {
        let Ok(index) = usize::try_from(n) else {
            return f64::INFINITY;
        };
        let hi = index / 16;
        let lo = index % 16;
        match (POW10_POS_16.get(hi), POW10_POS_SMALL.get(lo)) {
            (Some(a), Some(b)) => a * b,
            _ => f64::INFINITY,
        }
    } else {
        let magnitude = match n.checked_neg() {
            Some(value) => value,
            None => return 0.0,
        };
        let Ok(index) = usize::try_from(magnitude) else {
            return 0.0;
        };
        let hi = index / 16;
        let lo = index % 16;
        match (POW10_NEG_16.get(hi), POW10_NEG_SMALL.get(lo)) {
            (Some(a), Some(b)) => a * b,
            _ => 0.0,
        }
    }
}

/// Deterministic `10^x` without `std`, `libm` or FMA.
///
/// The fractional part is evaluated as `exp(f * ln 10)` by a fixed 24-term
/// Taylor series after reducing the argument to `f in [-0.5, 0.5]`. The
/// scaling uses exact decimal literals split into 16-decade chunks. The
/// supported finite range covers `[-308, 308]`; outside it saturates to
/// `0.0` or `+inf`.
#[must_use]
pub(crate) fn pow10(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    if x > 308.0 {
        return f64::INFINITY;
    }
    if x < -308.0 {
        return 0.0;
    }
    let n_f = floor(x + 0.5);
    if !n_f.is_finite() || n_f < -308.0 || n_f > 308.0 {
        return if x < 0.0 { 0.0 } else { f64::INFINITY };
    }
    let Ok(n) = i32::try_from(n_f as i64) else {
        return if x < 0.0 { 0.0 } else { f64::INFINITY };
    };
    let fraction = x - f64::from(n);
    let r = fraction * LN_10;
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    let mut k = 1_i32;
    while k <= 24 {
        term *= r / f64::from(k);
        sum += term;
        k += 1;
    }
    sum * scale_pow10_int(n)
}

#[cfg(test)]
mod tests {
    use super::pow10;

    fn rel_close(actual: f64, expected: f64, tol: f64) -> bool {
        let diff = (actual - expected).abs();
        let scale = if expected.abs() > 1.0 {
            expected.abs()
        } else {
            1.0
        };
        diff <= tol * scale
    }

    #[test]
    fn pow10_values_are_finite_and_accurate_in_refraction_domain() {
        for (x, expected) in [
            (0.0, 1.0),
            (1.0, 10.0),
            (-1.0, 0.1),
            (3.0, 1000.0),
            (-5.0, 1.0e-5),
            (0.5, 3.162_277_660_168_379_5),
            (-2.5, 3.162_277_660_168_379_5e-3),
            (2.0, 100.0),
            (-4.57, 2.691_534_803_926_914e-5),
        ] {
            let value = pow10(x);
            assert!(value.is_finite(), "pow10({x}) = {value}");
            assert!(
                rel_close(value, expected, 1e-13),
                "pow10({x}) = {value}, expected {expected}"
            );
        }
    }

    #[test]
    fn pow10_large_domain_is_finite() {
        assert!(pow10(200.0).is_finite());
        assert!(pow10(200.0) > 0.0);
        assert!(pow10(-150.0).is_finite());
        assert!(pow10(-150.0) > 0.0);
        assert!(rel_close(pow10(100.0), 1.0e100, 1e-13));
        assert!(rel_close(pow10(-50.0), 1.0e-50, 1e-13));
        assert!(pow10(f64::NAN).is_nan());
    }
}
