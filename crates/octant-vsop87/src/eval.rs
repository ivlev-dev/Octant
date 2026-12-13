//! Series evaluation over raw term bytes.
//!
//! A section stores `A`, `B`, `C` triples as little-endian `f64` values. Its
//! contribution is `A * cos(B + C*T) * T^alpha`; the analytical derivative with
//! respect to `T` is
//!
//! ```text
//! dP/dT = alpha * T^(alpha-1) * sum(A cos(...)) - T^alpha * sum(A C sin(...))
//! ```
//!
//! and velocity in AU/day is `dP/dT / 365250`.

use octant_core::DAYS_PER_JULIAN_MILLENNIUM;

/// Size of one term record in bytes.
const TERM_SIZE: usize = 24;

#[cfg(feature = "std")]
fn sin_cos(angle: f64) -> (f64, f64) {
    angle.sin_cos()
}

#[cfg(all(not(feature = "std"), feature = "libm"))]
fn sin_cos(angle: f64) -> (f64, f64) {
    libm::sincos(angle)
}

#[cfg(feature = "std")]
fn fma(a: f64, b: f64, c: f64) -> f64 {
    a.mul_add(b, c)
}

#[cfg(all(not(feature = "std"), feature = "libm"))]
fn fma(a: f64, b: f64, c: f64) -> f64 {
    libm::fma(a, b, c)
}

/// Integer power without the `std`-only `f64::powi`.
fn integer_power(base: f64, exponent: u32) -> f64 {
    let mut result = 1.0;
    let mut factor = base;
    let mut remaining = exponent;
    while remaining > 0 {
        if remaining & 1 == 1 {
            result *= factor;
        }
        factor *= factor;
        remaining >>= 1;
    }
    result
}

fn read_f64(bytes: &[u8], offset: usize) -> f64 {
    f64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

fn cosine_sum(terms: &[u8], t: f64) -> f64 {
    let mut sum = 0.0;
    for term in terms.chunks_exact(TERM_SIZE) {
        let a = read_f64(term, 0);
        let b = read_f64(term, 8);
        let c = read_f64(term, 16);
        let (_, cosine) = sin_cos(fma(c, t, b));
        sum = fma(a, cosine, sum);
    }
    sum
}

fn state_sums(terms: &[u8], t: f64) -> (f64, f64) {
    let mut cosine_sum = 0.0;
    let mut sine_sum = 0.0;
    for term in terms.chunks_exact(TERM_SIZE) {
        let a = read_f64(term, 0);
        let b = read_f64(term, 8);
        let c = read_f64(term, 16);
        let (sine, cosine) = sin_cos(fma(c, t, b));
        cosine_sum = fma(a, cosine, cosine_sum);
        sine_sum = fma(a * c, sine, sine_sum);
    }
    (cosine_sum, sine_sum)
}

/// Evaluates `sum(A cos(B + C*T)) * T^alpha`.
pub(crate) fn position_terms(terms: &[u8], t: f64, alpha: u8) -> f64 {
    cosine_sum(terms, t) * integer_power(t, u32::from(alpha))
}

/// Evaluates the position and its time derivative in AU/day.
///
/// The derivative is divided by 365250 to convert from per-Julian-millennium
/// to per-day units. `alpha == 0` is handled without dividing by `T`, so
/// `T = 0` is safe.
pub(crate) fn state_terms(terms: &[u8], t: f64, alpha: u8) -> (f64, f64) {
    let (cosine_sum, sine_sum) = state_sums(terms, t);
    let t_power = integer_power(t, u32::from(alpha));
    let position = cosine_sum * t_power;
    let derivative = if alpha == 0 {
        -sine_sum
    } else {
        let lift = f64::from(alpha) * integer_power(t, u32::from(alpha) - 1);
        fma(lift, cosine_sum, -(sine_sum * t_power))
    };
    (position, derivative / DAYS_PER_JULIAN_MILLENNIUM)
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    fn terms(values: &[(f64, f64, f64)]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(values.len() * TERM_SIZE);
        for (a, b, c) in values {
            bytes.extend_from_slice(&a.to_le_bytes());
            bytes.extend_from_slice(&b.to_le_bytes());
            bytes.extend_from_slice(&c.to_le_bytes());
        }
        bytes
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-12 * b.abs().max(1.0)
    }

    #[test]
    fn constant_term_alpha_zero() {
        let bytes = terms(&[(2.0, 0.0, 0.0)]);
        assert!(close(position_terms(&bytes, 1.25, 0), 2.0));
        let (position, velocity) = state_terms(&bytes, 1.25, 0);
        assert!(close(position, 2.0));
        assert_eq!(velocity, 0.0);
    }

    #[test]
    fn alpha_zero_at_epoch_is_safe() {
        let bytes = terms(&[(1.0, 0.0, 1.0)]);
        let (position, velocity) = state_terms(&bytes, 0.0, 0);
        assert_eq!(position, 1.0);
        assert_eq!(velocity, 0.0);
        assert_eq!(position_terms(&bytes, 0.0, 0), 1.0);
    }

    #[test]
    fn linear_term_alpha_one() {
        let bytes = terms(&[(1.0, 0.0, 0.0)]);
        let t = 0.5;
        let (position, velocity) = state_terms(&bytes, t, 1);
        assert!(close(position, t));
        assert!(close(velocity, 1.0 / DAYS_PER_JULIAN_MILLENNIUM));
    }

    #[test]
    fn linear_term_at_epoch() {
        let bytes = terms(&[(1.0, 0.0, 0.0)]);
        let (position, velocity) = state_terms(&bytes, 0.0, 1);
        assert_eq!(position, 0.0);
        assert!(close(velocity, 1.0 / DAYS_PER_JULIAN_MILLENNIUM));
    }

    #[test]
    fn cosine_series_and_derivative() {
        let bytes = terms(&[(1.0, 0.0, 1.0)]);
        let t = 0.75;
        let (position, velocity) = state_terms(&bytes, t, 0);
        assert!(close(position, t.cos()));
        assert!(close(velocity, -t.sin() / DAYS_PER_JULIAN_MILLENNIUM));
    }

    #[test]
    fn sum_of_terms() {
        let bytes = terms(&[(1.0, 0.0, 0.0), (2.0, 0.0, 0.0), (-0.5, 0.0, 0.0)]);
        assert!(close(position_terms(&bytes, 3.0, 2), 2.5 * 9.0));
    }

    #[test]
    fn derivative_matches_central_difference() {
        let bytes = terms(&[(0.3, 0.1, 0.7), (-1.2, 2.0, -0.4), (0.05, -0.3, 2.1)]);
        for alpha in [0_u8, 1, 2] {
            for t in [-0.5_f64, 0.0, 0.25] {
                let h = 1e-7;
                let plus = position_terms(&bytes, t + h, alpha);
                let minus = position_terms(&bytes, t - h, alpha);
                let numeric = (plus - minus) / (2.0 * h * DAYS_PER_JULIAN_MILLENNIUM);
                let (_, analytical) = state_terms(&bytes, t, alpha);
                let tolerance = 1e-6 * analytical.abs().max(1.0);
                assert!(
                    (numeric - analytical).abs() <= tolerance,
                    "alpha={alpha} t={t}: numeric={numeric} analytical={analytical}"
                );
            }
        }
    }

    #[test]
    fn empty_terms_are_zero() {
        assert_eq!(position_terms(&[], 1.0, 3), 0.0);
        assert_eq!(state_terms(&[], 1.0, 3), (0.0, 0.0));
    }
}
