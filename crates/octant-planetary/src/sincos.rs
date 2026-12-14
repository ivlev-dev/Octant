//! Portable `sin`/`cos` (1 ULP over `|x| <= 1e8`) and the math shims.
//!
//! # Why not the platform `libm` in the hot loop
//!
//! Calling `sin`/`cos` per argument dominates a series evaluator, and `no_std`
//! targets have no platform implementation at all. The kernel below is the same
//! one `octant-vsop87` uses (same Remez coefficients, same reduction); it is
//! duplicated here until `octant-series` exists (see `docs/planetary.md`).
//!
//! # Algorithm
//!
//! ```text
//! k = rint(x * 2/pi)            exact for |x| <= 1e8
//! r = x - k*PIO2_1              PIO2_1 is pi/2 truncated to 24 bits, so the
//!                               product is exact without a fused multiply-add
//! r = r - k*PIO2_2 - k*PIO2_3   the remaining bits of pi/2
//! sin(r), cos(r)                minimax polynomials on |r| <= pi/4
//! ```
//!
//! With a fused multiply-add the two-constant reduction is used instead; both
//! paths are measured at 1 ULP of unity over the whole range.
//!
//! # Consistency with the SIMD kernel
//!
//! [`Kernel::sin_cos`] is defined as lane 0 of [`Kernel::sin_cos4`] for every
//! kernel, so a value computed in a four-lane group and the same value computed
//! alone are bit-identical. That is what makes the dense and shared strategies
//! agree exactly, and it is asserted by the tests.

/// Largest argument magnitude the polynomial reduction supports.
pub const LIMIT: f64 = 1e8;

/// `2/pi`, correctly rounded.
pub(crate) const FRAC_2_PI: f64 = 0.636_619_772_367_581_3;
/// `pi/2` to 53 bits (fused reduction).
///
/// Used by the `target_feature = "fma"` path and by the AVX2 kernel; a portable
/// build that selects neither still compiles the constant.
#[allow(dead_code)]
pub(crate) const PIO2_HI: f64 = core::f64::consts::FRAC_PI_2;
/// The next 53 bits of `pi/2` (fused reduction).
#[allow(dead_code)]
pub(crate) const PIO2_LO: f64 = 6.123_233_995_736_766e-17;
/// `pi/2` truncated to 24 significant bits (non-fused reduction).
const PIO2_1: f64 = 1.570_796_251_296_997;
/// `fl(pi/2 - PIO2_1)`.
const PIO2_2: f64 = 7.549_789_954_891_882e-8;
/// `fl(pi/2 - PIO2_1 - PIO2_2)`.
const PIO2_3: f64 = -2.671_890_733_861_015_5e-24;
/// `1.5 * 2^52`; see `octant-vsop87` for why it is not `2^52`.
pub(crate) const MAGIC: f64 = 6_755_399_441_055_744.0;

/// Minimax `sin` coefficients on `|r| <= pi/4`, ascending powers of `u = r*r`.
pub(crate) const SIN: [f64; 6] = [
    f64::from_bits(0xbfc5_5555_5555_5555),
    f64::from_bits(0x3f81_1111_1111_0bb3),
    f64::from_bits(0xbf2a_01a0_19e8_3e30),
    f64::from_bits(0x3ec7_1de3_796c_9c3a),
    f64::from_bits(0xbe5a_e600_b3db_8167),
    f64::from_bits(0x3de5_e0b2_d1a3_e465),
];
/// Minimax `cos` coefficients on `|r| <= pi/4`, ascending powers of `u = r*r`.
pub(crate) const COS: [f64; 6] = [
    f64::from_bits(0x3fa5_5555_5555_5555),
    f64::from_bits(0xbf56_c16c_16c1_6967),
    f64::from_bits(0x3efa_01a0_19f4_ec90),
    f64::from_bits(0xbe92_7e4f_a17f_65ee),
    f64::from_bits(0x3e21_eeb6_9037_9f5d),
    f64::from_bits(0xbda9_07db_46c2_917e),
];

/// Fused multiply-add when the target has it, plain arithmetic otherwise.
///
/// `f64::mul_add` without `target_feature = "fma"` compiles to a correctly
/// rounded software FMA, which is far slower than a multiply and an add; the
/// three-constant reduction keeps the argument accurate without it.
#[inline(always)]
pub(crate) fn fma(a: f64, b: f64, c: f64) -> f64 {
    #[cfg(target_feature = "fma")]
    {
        a.mul_add(b, c)
    }
    #[cfg(not(target_feature = "fma"))]
    {
        a * b + c
    }
}

/// Reduces `x` to `|r| <= pi/4` given the quadrant count `k`.
#[inline(always)]
pub(crate) fn reduce(x: f64, k: f64) -> f64 {
    #[cfg(target_feature = "fma")]
    {
        let mut r = fma(-k, PIO2_HI, x);
        r = fma(-k, PIO2_LO, r);
        r
    }
    #[cfg(not(target_feature = "fma"))]
    {
        let mut r = x - k * PIO2_1;
        r -= k * PIO2_2;
        r -= k * PIO2_3;
        r
    }
}

/// `(sin x, cos x)` for one argument of the portable kernel.
#[inline]
#[must_use]
pub(crate) fn sin_cos(x: f64) -> (f64, f64) {
    let k = (x * FRAC_2_PI + MAGIC) - MAGIC;
    let r = reduce(x, k);
    let u = r * r;

    let mut p = SIN[5];
    p = fma(p, u, SIN[4]);
    p = fma(p, u, SIN[3]);
    p = fma(p, u, SIN[2]);
    p = fma(p, u, SIN[1]);
    p = fma(p, u, SIN[0]);
    let sin = fma(r * u, p, r);

    let mut q = COS[5];
    q = fma(q, u, COS[4]);
    q = fma(q, u, COS[3]);
    q = fma(q, u, COS[2]);
    q = fma(q, u, COS[1]);
    q = fma(q, u, COS[0]);
    let cos = fma(u * u, q, fma(-0.5, u, 1.0));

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

/// Platform `sin`/`cos`, used when an argument exceeds [`LIMIT`].
#[inline]
pub(crate) fn platform_sin_cos(x: f64) -> (f64, f64) {
    #[cfg(feature = "std")]
    {
        x.sin_cos()
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::sincos(x)
    }
    #[cfg(all(not(feature = "std"), not(feature = "libm")))]
    {
        // Unreachable: lib.rs rejects this combination with a `compile_error!`.
        let _ = x;
        (f64::NAN, f64::NAN)
    }
}

/// `sqrt` from the platform (or `libm` outside `std`).
#[inline]
pub(crate) fn sqrt(x: f64) -> f64 {
    #[cfg(feature = "std")]
    {
        x.sqrt()
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::sqrt(x)
    }
    #[cfg(all(not(feature = "std"), not(feature = "libm")))]
    {
        let _ = x;
        f64::NAN
    }
}

/// `hypot(x, y)` from the platform (or `libm` outside `std`).
#[inline]
pub(crate) fn hypot(x: f64, y: f64) -> f64 {
    #[cfg(feature = "std")]
    {
        x.hypot(y)
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::hypot(x, y)
    }
    #[cfg(all(not(feature = "std"), not(feature = "libm")))]
    {
        let _ = (x, y);
        f64::NAN
    }
}

/// `atan2(y, x)` from the platform (or `libm` outside `std`).
#[inline]
pub(crate) fn atan2(y: f64, x: f64) -> f64 {
    #[cfg(feature = "std")]
    {
        y.atan2(x)
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::atan2(y, x)
    }
    #[cfg(all(not(feature = "std"), not(feature = "libm")))]
    {
        let _ = (y, x);
        f64::NAN
    }
}

/// `x^y` from the platform (or `libm` outside `std`).
#[inline]
pub(crate) fn powf(x: f64, y: f64) -> f64 {
    #[cfg(feature = "std")]
    {
        x.powf(y)
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::pow(x, y)
    }
    #[cfg(all(not(feature = "std"), not(feature = "libm")))]
    {
        let _ = (x, y);
        f64::NAN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_platform() {
        for &x in &[
            0.0,
            1e-9,
            0.3,
            1.0,
            3.0,
            -2.5,
            100.0,
            1.0e4,
            -3.0e5,
            1.0e6,
            1.0e8 - 1.0,
        ] {
            let (s, c) = sin_cos(x);
            assert!((s - x.sin()).abs() < 1e-15, "sin {x}");
            assert!((c - x.cos()).abs() < 1e-15, "cos {x}");
        }
    }

    #[test]
    fn limit_is_conservative() {
        // The largest planetary argument at the validity edges is ~1.4e6 rad.
        const { assert!(LIMIT >= 1.0e7) };
    }
}
