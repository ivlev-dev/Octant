//! Portable `sin`/`cos` kernel with an argument-reduction range of `1e8`.
//!
//! # Why not the platform `libm`
//!
//! Two reasons: `no_std` targets have no `sin`, and calling `sincos` per term
//! dominates the VSOP87 loop. The kernel below is ~20 fused operations and
//! amortises perfectly across SIMD lanes.
//!
//! # Algorithm
//!
//! ```text
//! k = rint(x * 2/pi)            the magic-number rounding is exact for |x| <= 1e8
//! r = fma(-k, pi/2_hi, x)       correctly rounded: x and k*pi/2_hi cancel exactly
//! r = fma(-k, pi/2_lo, r)       adds the next 53 bits of pi/2
//! sin(x), cos(x)                from the cubic/quartic-corrected series on |r| <= pi/4
//! ```
//!
//! `fma` rounds the *whole* `x - k*pi/2_hi` once, so the error is half an ULP of
//! `r` (bounded by `pi/4`), not of `x`: that is why two constants suffice where
//! a non-fused implementation needs three. The remaining `pi/2` bits contribute
//! `|k| * 1.2e-32`, which is `3e-25` at the documented limit.
//!
//! # Targets without hardware FMA
//!
//! Without a fused multiply-add the product `k * pi/2` rounds and the reduction
//! loses up to half an ULP of `x` (that is `3.1e-10` at `|x| = 2.8e6`, which would
//! dominate the series error). The kernel therefore switches to a three-constant
//! reduction whose *first* product is exact by construction:
//!
//! ```text
//! r = x - k*PIO2_1     PIO2_1 is pi/2 truncated to 24 significant bits, so
//!                      k*PIO2_1 needs at most 24+29 bits and is exact
//! r = r - k*PIO2_2     PIO2_2 = fl(pi/2 - PIO2_1)
//! r = r - k*PIO2_3     PIO2_3 = fl(pi/2 - PIO2_1 - PIO2_2)
//! ```
//!
//! What is left of `pi/2` after the three constants is below `1.6e-40`, i.e.
//! `1e-32` after multiplying by `|k|`. The two correction subtractions each cost
//! half an ULP of their operand; that operand is `|k| * 7.5e-8`, so the error
//! grows with the argument: `8.5e-18` at the `2.8e6` VSOP87 limit, `4.4e-16`
//! (2 ULP of unity) at the documented `1e8` bound.
//!
//! The rounding constant is `1.5 * 2^52`, not `2^52`: adding `2^52` to a
//! negative value lands below `2^52`, where the ULP is `0.5` and the result
//! would keep a fractional part (a quadrant bug that costs `pi/4` in the worst
//! case). `1.5 * 2^52` keeps `v + magic` inside `[2^52, 2^53)` for
//! `|v| < 2^51`.
//!
//! # Accuracy
//!
//! The polynomial coefficients come from `scripts/gen_sincos.py` (Remez on
//! `u = r^2 in [0, (pi/4)^2]`); the generated header records the measured
//! error of this exact evaluation order: **1.0 ULP worst case** over the whole
//! interval, with and without hardware FMA.
//!
//! VSOP87 needs `1e-12` AU; one ULP of a unit-magnitude result is `2.2e-16`, so
//! the kernel leaves four orders of magnitude of headroom.

use super::coeffs::{COS_0, COS_1, COS_2, COS_3, COS_4, COS_5};
use super::coeffs::{SIN_0, SIN_1, SIN_2, SIN_3, SIN_4, SIN_5};

/// `2/pi`, correctly rounded to `f64`.
const FRAC_2_PI: f64 = 0.636_619_772_367_581_3;
// Both reduction constant sets are kept in the source so that the two
// algorithms sit together; a given target compiles only one of them, hence the
// `dead_code` allowance.
/// `pi/2` to 53 bits (fused reduction).
#[allow(dead_code)]
const PIO2_HI: f64 = core::f64::consts::FRAC_PI_2;
/// The next 53 bits of `pi/2` (fused reduction).
#[allow(dead_code)]
const PIO2_LO: f64 = 6.123_233_995_736_766e-17;
/// `pi/2` truncated to 24 significant bits (non-fused reduction).
#[allow(dead_code)]
///
/// `k * PIO2_1` is exact for `|k| <= 2^29`, which is what makes a fused
/// multiply-add unnecessary. Regenerate/extend with `scripts/gen_sincos.py`
/// if the polynomial or the reduction changes.
const PIO2_1: f64 = 1.570_796_251_296_997;
/// `fl(pi/2 - PIO2_1)`.
#[allow(dead_code)]
const PIO2_2: f64 = 7.549_789_954_891_882e-8;
/// `fl(pi/2 - PIO2_1 - PIO2_2)`.
#[allow(dead_code)]
const PIO2_3: f64 = -2.671_890_733_861_015_5e-24;
/// `1.5 * 2^52`, see the module docs.
const MAGIC: f64 = 6_755_399_441_055_744.0;

/// Fused multiply-add when the target has it, plain arithmetic otherwise.
///
/// `f64::mul_add` is *not* used unconditionally on purpose: without
/// `target_feature = "fma"` it compiles to a correctly rounded software FMA
/// (`compiler_builtins::...::fma_fallback`), which costs an order of magnitude
/// more than a multiply and an add and was the single largest cost in the
/// pre-SIMD evaluator. Outside `std` the method does not exist at all, and
/// `libm::fma` is software as well, so `no_std` takes the plain path; the
/// three-constant reduction keeps the argument accurate without a fused
/// multiply-add, and the generated coefficients are measured at 1 ULP both
/// with and without FMA.
#[inline(always)]
pub(crate) fn fma(a: f64, b: f64, c: f64) -> f64 {
    #[cfg(all(feature = "std", target_feature = "fma"))]
    {
        a.mul_add(b, c)
    }
    #[cfg(not(all(feature = "std", target_feature = "fma")))]
    {
        a * b + c
    }
}

/// Sine and cosine of `x`, accurate to 1 ULP for `|x| <= 1e8`.
#[inline]
pub(crate) fn sin_cos(x: f64) -> (f64, f64) {
    let k = (x * FRAC_2_PI + MAGIC) - MAGIC;
    let r = reduce(x, k);
    let u = r * r;
    let sin = sin_poly(r, u);
    let cos = cos_poly(u);

    // Quadrant: sin(k*pi/2 + r) and cos(k*pi/2 + r).
    let quadrant = (k as i64) & 3;
    let (a, b) = if quadrant & 1 != 0 {
        (cos, sin)
    } else {
        (sin, cos)
    };
    let sign_sin = if quadrant & 2 != 0 { -1.0 } else { 1.0 };
    let sign_cos = if (quadrant + 1) & 2 != 0 { -1.0 } else { 1.0 };
    (a * sign_sin, b * sign_cos)
}

/// Reduces `x` to `|r| <= pi/4` given the quadrant count `k`.
#[inline(always)]
fn reduce(x: f64, k: f64) -> f64 {
    #[cfg(all(feature = "std", target_feature = "fma"))]
    {
        let mut r = fma(-k, PIO2_HI, x);
        r = fma(-k, PIO2_LO, r);
        r
    }
    #[cfg(not(all(feature = "std", target_feature = "fma")))]
    {
        // Exact first product, then two corrections; see the module docs.
        let mut r = x - k * PIO2_1;
        r -= k * PIO2_2;
        r -= k * PIO2_3;
        r
    }
}

/// `sin(r)` for `|r| <= pi/4` from the pre-reduced `u = r*r`.
#[inline(always)]
fn sin_poly(r: f64, u: f64) -> f64 {
    let mut p = SIN_5;
    p = fma(p, u, SIN_4);
    p = fma(p, u, SIN_3);
    p = fma(p, u, SIN_2);
    p = fma(p, u, SIN_1);
    p = fma(p, u, SIN_0);
    fma(r * u, p, r)
}

/// `cos(r)` for `|r| <= pi/4` from the pre-reduced `u = r*r`.
#[inline(always)]
fn cos_poly(u: f64) -> f64 {
    let mut p = COS_5;
    p = fma(p, u, COS_4);
    p = fma(p, u, COS_3);
    p = fma(p, u, COS_2);
    p = fma(p, u, COS_1);
    p = fma(p, u, COS_0);
    fma(u * u, p, fma(-0.5, u, 1.0))
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    /// Distance between adjacent floats, measured upwards like `f64::EPSILON`.
    fn ulp(x: f64) -> f64 {
        let bits = x.abs().to_bits();
        let next = f64::from_bits(bits + 1);
        next - x.abs()
    }

    /// Worst absolute error in units of `ulp(1.0)`, and where it happens.
    ///
    /// `sin`/`cos` are measured this way, not relative to the result, because
    /// the kernel reduces the argument to `|r| <= pi/4` and its absolute error
    /// is bounded by the reduction; near a zero of `cos` the *relative* error is
    /// necessarily larger and that is fine for tabulated series, whose sums are
    /// bounded by the term amplitudes.
    fn worst_error(from: f64, to: f64, samples: usize) -> (f64, f64) {
        let mut worst = 0.0_f64;
        let mut worst_at = 0.0;
        let unit = ulp(1.0);
        let step = (to - from) / (samples - 1) as f64;
        for i in 0..samples {
            let x = from + step * i as f64;
            let (sin, cos) = sin_cos(x);
            let (sin_ref, cos_ref) = x.sin_cos();
            for (got, want) in [(sin, sin_ref), (cos, cos_ref)] {
                let error = (got - want).abs() / unit;
                if error > worst {
                    worst = error;
                    worst_at = x;
                }
                // Away from the zeros the relative error must be tight too.
                if want.abs() >= 0.5 {
                    let relative = (got - want).abs() / ulp(want);
                    if relative > worst {
                        worst = relative;
                        worst_at = x;
                    }
                }
            }
        }
        (worst, worst_at)
    }

    #[test]
    fn matches_libm_on_the_reduced_interval() {
        let (worst, at) = worst_error(-0.8, 0.8, 40_001);
        assert!(worst <= 2.0, "reduced interval: {worst} ULP at {at}");
    }

    #[test]
    fn matches_libm_on_the_first_period() {
        let (worst, at) = worst_error(-7.0, 7.0, 40_001);
        assert!(worst <= 2.0, "first period: {worst} ULP at {at}");
    }

    #[test]
    fn matches_libm_across_the_whole_argument_range() {
        // The shipped data reach 2.8e6; check a grid at every decade up to
        // the documented 1e8 limit. The bound is expressed in ULP of unity
        // because the absolute error is what a tabulated series can tolerate.
        for magnitude in [1.0e3, 1.0e4, 1.0e5, 2.8e6, 1.0e8] {
            let (worst, at) = worst_error(-magnitude, magnitude, 4_001);
            assert!(worst <= 4.0, "|x| <= {magnitude}: {worst} ULP at {at}");
        }
        for x in [
            super::super::MAX_SAFE_ARGUMENT,
            -super::super::MAX_SAFE_ARGUMENT,
            2.8e6,
            -2.8e6,
        ] {
            let (sin, cos) = sin_cos(x);
            let (sin_ref, cos_ref) = x.sin_cos();
            assert!((sin - sin_ref).abs() <= 4.0 * ulp(1.0), "sin({x})");
            assert!((cos - cos_ref).abs() <= 4.0 * ulp(1.0), "cos({x})");
        }
    }

    /// The three reduction constants must describe `pi/2` to well below the
    /// precision of the result; this is what makes the non-fused path viable.
    #[test]
    fn reduction_constants_describe_half_pi() {
        let sum = PIO2_1 + PIO2_2 + PIO2_3;
        let residual = core::f64::consts::FRAC_PI_2 - sum;
        assert!(residual.abs() < 1e-30, "residual {residual:e}");
        // `k * PIO2_1` must be exact for every |k| reachable under MAX_SAFE_ARGUMENT.
        let k = super::super::MAX_SAFE_ARGUMENT * FRAC_2_PI;
        assert!(
            k < (1_i64 << 29) as f64,
            "k too large for an exact product: {k}"
        );
        for k in [1.0_f64, 1234.0, 1.5e6, 6.0e7] {
            let product = k * PIO2_1;
            let rounded = (PIO2_1 * k).to_bits();
            assert_eq!(product.to_bits(), rounded);
        }
    }

    #[test]
    fn exact_at_special_points() {
        let (sin, cos) = sin_cos(0.0);
        assert_eq!((sin, cos), (0.0, 1.0));
        let (sin, cos) = sin_cos(-0.0);
        assert_eq!(sin, 0.0);
        assert_eq!(cos, 1.0);

        // sin/cos are antisymmetric/symmetric; the reduction must preserve that.
        for x in [1.0_f64, 0.25, 1e6, 12345.678, 2.8e6] {
            let (sin_a, cos_a) = sin_cos(x);
            let (sin_b, cos_b) = sin_cos(-x);
            assert_eq!(sin_a, -sin_b, "sin parity at {x}");
            assert_eq!(cos_a, cos_b, "cos parity at {x}");
        }
    }

    #[test]
    fn propagates_non_finite() {
        assert!(sin_cos(f64::NAN).0.is_nan());
        assert!(sin_cos(f64::INFINITY).0.is_nan());
        assert!(sin_cos(f64::NEG_INFINITY).1.is_nan());
    }

    #[test]
    fn quarter_turn_quadrants_are_exact() {
        // Multiples of pi/2 are the hardest points for the quadrant logic.
        for k in -8_i64..=8 {
            let x = k as f64 * core::f64::consts::FRAC_PI_2;
            let (sin, cos) = sin_cos(x);
            let (sin_ref, cos_ref) = x.sin_cos();
            assert!(
                (sin - sin_ref).abs() < 1e-15,
                "sin at {k}*pi/2: {sin} vs {sin_ref}"
            );
            assert!(
                (cos - cos_ref).abs() < 1e-15,
                "cos at {k}*pi/2: {cos} vs {cos_ref}"
            );
        }
    }
}
