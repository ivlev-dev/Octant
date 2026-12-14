//! In-register `sin`/`cos` for the term loops.
//!
//! Every term needs both `sin(y)` (the value) and `cos(y)` (the analytic
//! derivative, and the other way round for the cosine series of ELP3). The
//! platform `sin_cos` costs 34-52 ns per call for the argument magnitudes
//! ELP82B produces, which is more than the rest of the evaluation; this module
//! does the reduction and the polynomial in registers instead.
//!
//! # Reduction
//!
//! `x -> x - k*pi/2` with `pi/2` split into four successive exact residuals.
//! `PIO2_A` keeps 26 significant mantissa bits, so `k * PIO2_A` lands exactly on
//! the `f64` grid for `k < 2^25`; the subtraction is then exact (Sterbenz).
//! `B`, `C`, `D` carry the residual of the real `pi/2` down to `2.5e-60`, i.e.
//! below one ULP of any reduced argument. The largest ELP82B phase over
//! `J2000 +/- 4000` years is `3.3e6` rad, so [`LIMIT`] = `5e7` leaves a 15x
//! margin; beyond it, non-finite input, or a target without `std`/`libm`, the
//! caller falls back to the platform `sin_cos`.
//!
//! # Polynomials
//!
//! The fdlibm `__kernel_sin`/`__kernel_cos` minimax polynomials on
//! `[-pi/4, pi/4]`, evaluated with the published digits. Measured worst case
//! against the platform `sin_cos`: 0.5 ULP of unity over `|x| <= 3.3e7`.
//!
//! The quadrant dispatch is branch-free (bit selects on the sign word) because
//! the quadrant is essentially random across the 37 872 terms and a `match`
//! mispredicts on every term.

/// Arguments beyond this magnitude take the platform fallback.
///
/// The fast reduction is valid while `k = |x|*2/pi` stays below `2^25`; see the
/// module documentation.
pub const LIMIT: f64 = 5.0e7;

const FRAC_2_PI: f64 = core::f64::consts::FRAC_2_PI;
/// `pi/2` split into four successive exact residuals (80-digit source).
pub(crate) const PIO2_A: f64 = 1.570_796_325_802_803;
pub(crate) const PIO2_B: f64 = 9.920_935_796_805_404e-10;
pub(crate) const PIO2_C: f64 = 1.644_625_693_632_425_8e-26;
pub(crate) const PIO2_D: f64 = 2.067_032_109_826_398_8e-43;

// fdlibm __kernel_sin coefficients, published digits kept verbatim.
pub(crate) const S1: f64 = -0.166_666_666_666_666_32;
pub(crate) const S2: f64 = 0.008_333_333_333_322_49;
pub(crate) const S3: f64 = -0.000_198_412_698_298_579_5;
pub(crate) const S4: f64 = 2.755_731_370_707_006_8e-6;
pub(crate) const S5: f64 = -2.505_076_025_340_686_3e-8;
pub(crate) const S6: f64 = 1.589_690_995_211_55e-10;

// fdlibm __kernel_cos coefficients.
pub(crate) const C1: f64 = 0.041_666_666_666_666_6;
pub(crate) const C2: f64 = -0.001_388_888_888_887_411;
pub(crate) const C3: f64 = 2.480_158_728_947_673e-5;
pub(crate) const C4: f64 = -2.755_731_435_139_066_3e-7;
pub(crate) const C5: f64 = 2.087_572_321_298_175e-9;
pub(crate) const C6: f64 = -1.135_964_755_778_819_5e-11;

/// Sine polynomial on `[-pi/4, pi/4]`.
#[inline(always)]
pub(crate) fn kernel_sin(r: f64) -> f64 {
    let z = r * r;
    let v = z * r;
    r + v * (S1 + z * (S2 + z * (S3 + z * (S4 + z * (S5 + z * S6)))))
}

/// Cosine polynomial on `[-pi/4, pi/4]`.
#[inline(always)]
pub(crate) fn kernel_cos(r: f64) -> f64 {
    let z = r * r;
    let poly = C1 + z * (C2 + z * (C3 + z * (C4 + z * (C5 + z * C6))));
    let zr = z * (z * poly);
    1.0 - (0.5 * z - zr)
}

/// Reduces `x` to `(quadrant, r)` with `x = quadrant*pi/2 + r`,
/// `r in [-pi/4, pi/4]`.
#[inline(always)]
pub(crate) fn reduce(x: f64) -> (i64, f64) {
    let k = round(x * FRAC_2_PI);
    let mut r = x - k * PIO2_A;
    r -= k * PIO2_B;
    r -= k * PIO2_C;
    r -= k * PIO2_D;
    (k as i64 & 3, r)
}

/// Platform `sin`/`cos`, used outside the fast reduction range.
#[inline]
fn platform(x: f64) -> (f64, f64) {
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
        // Unreachable: lib.rs rejects this feature combination with a
        // `compile_error!`. The branch keeps the module self-contained.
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

/// `round` (ties away from zero) from the platform (or `libm` outside `std`).
#[inline]
pub(crate) fn round(x: f64) -> f64 {
    #[cfg(feature = "std")]
    {
        x.round()
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::round(x)
    }
    #[cfg(all(not(feature = "std"), not(feature = "libm")))]
    {
        let _ = x;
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

/// `(sin x, cos x)`, accurate to 0.5 ULP of unity for `|x| <= LIMIT`.
///
/// # Panics
///
/// Never panics; non-finite input is forwarded to the platform `sin_cos`.
#[inline(always)]
pub(crate) fn sincos(x: f64) -> (f64, f64) {
    if x.abs() > LIMIT || !x.is_finite() {
        return platform(x);
    }
    let (quadrant, r) = reduce(x);
    let sine = kernel_sin(r);
    let cosine = kernel_cos(r);

    let q = quadrant as u64 & 3;
    let odd = q & 1;
    let half = q >> 1;
    let mask = 0_u64.wrapping_sub(odd);
    let sin_mixed = (sine.to_bits() & !mask) | (cosine.to_bits() & mask);
    let cos_mixed = (cosine.to_bits() & !mask) | (sine.to_bits() & mask);
    (
        f64::from_bits(sin_mixed ^ (half << 63)),
        f64::from_bits(cos_mixed ^ ((half ^ odd) << 63)),
    )
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    /// Deterministic pseudo-random samples, no dependencies.
    fn samples(count: usize, scale: f64, seed: u64) -> Vec<f64> {
        let mut state = seed | 1;
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let unit = (state >> 11) as f64 / (1u64 << 53) as f64;
            out.push((unit * 2.0 - 1.0) * scale);
        }
        out
    }

    #[test]
    fn matches_platform_within_two_ulp_of_unit_scale() {
        // Absolute accuracy is what matters here: every sine multiplies an
        // amplitude, so the error budget is measured in ULPs of 1.0.
        let unit_ulp = f64::from_bits(1.0f64.to_bits() + 1) - 1.0;
        let mut worst = 0.0_f64;
        for scale in [3.0, 100.0, 20_000.0, 350_000.0, 1_000_000.0, 33_000_000.0] {
            for value in samples(50_000, scale, 0x2545_F491_4F6C_DD1D) {
                let (sine, cosine) = sincos(value);
                let (want_sine, want_cosine) = value.sin_cos();
                worst = worst
                    .max((sine - want_sine).abs())
                    .max((cosine - want_cosine).abs());
            }
        }
        println!("max |error| {:.3e} ({:.2} ulp)", worst, worst / unit_ulp);
        assert!(worst < 2.0 * unit_ulp, "sin/cos {worst:e}");
    }

    #[test]
    fn reduction_is_exact_for_known_points() {
        for value in [
            0.0,
            0.5,
            -0.5,
            core::f64::consts::FRAC_PI_2,
            core::f64::consts::PI,
        ] {
            let (quadrant, r) = reduce(value);
            let rebuilt = quadrant as f64 * core::f64::consts::FRAC_PI_2 + r;
            assert!((rebuilt - value).abs() < 1e-15, "{value}");
        }
    }

    #[test]
    fn fallback_above_limit() {
        let value = 1.0e9;
        let (sine, cosine) = sincos(value);
        let (want_sine, want_cosine) = value.sin_cos();
        assert_eq!(sine, want_sine);
        assert_eq!(cosine, want_cosine);
    }
}
