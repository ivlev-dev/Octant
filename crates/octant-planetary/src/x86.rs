//! AVX2 + FMA `sin`/`cos`: four arguments per vector.
//!
//! This is the fourth `unsafe` site of the workspace (the others are
//! `octant-data/src/mmap.rs`, `octant-vsop87/src/eval/x86.rs` and
//! `octant-elp2000/src/kernel/x86.rs`) and the only one in this crate. It is
//! temporary: once `octant-series` exists, the sine/cosine kernels of VSOP87,
//! ELP2000 and the planetary theories move there and the count drops to two
//! (`mmap` plus the single shared kernel module).
//!
//! Everything below is `#[target_feature]`-gated and only reachable through
//! [`available`], which consults `is_x86_feature_detected!` first, so safe
//! callers never execute an unsupported instruction. The algorithm is the
//! scalar [`crate::sincos`] kernel, four-wide: the same coefficients, the same
//! fused reduction and the same branch-free quadrant select.

#![allow(unsafe_code)]
// Inside a `#[target_feature]` body the intrinsics are safe calls on newer
// toolchains but still `unsafe` on the 1.85 MSRV; allowing the lint keeps both
// toolchains warning-free under `-D warnings` without duplicating every call
// into an `unsafe` block. Every function documents its preconditions.
#![allow(unsafe_op_in_unsafe_fn)]

use core::arch::x86_64::{
    __m256d, __m256i, _mm256_add_epi64, _mm256_add_pd, _mm256_and_si256, _mm256_blendv_pd,
    _mm256_castsi256_pd, _mm256_cvtepi32_epi64, _mm256_cvttpd_epi32, _mm256_fmadd_pd,
    _mm256_fnmadd_pd, _mm256_loadu_pd, _mm256_mul_pd, _mm256_set1_epi64x, _mm256_set1_pd,
    _mm256_slli_epi64, _mm256_storeu_pd, _mm256_sub_pd, _mm256_xor_pd,
};

use crate::sincos::{COS, FRAC_2_PI, MAGIC, PIO2_HI, PIO2_LO, SIN};

/// Returns whether AVX2 and FMA are available at run time.
#[must_use]
pub(crate) fn available() -> bool {
    std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma")
}

/// Reduces four arguments to `(|r| <= pi/4, r*r, quadrant)`.
///
/// # Safety
///
/// Requires AVX2 and FMA (guaranteed by the `target_feature` attribute).
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn reduce4(x: __m256d) -> (__m256d, __m256d, __m256i) {
    let magic = _mm256_set1_pd(MAGIC);
    let scaled = _mm256_mul_pd(x, _mm256_set1_pd(FRAC_2_PI));
    let k = _mm256_sub_pd(_mm256_add_pd(scaled, magic), magic);
    let mut r = _mm256_fnmadd_pd(k, _mm256_set1_pd(PIO2_HI), x);
    r = _mm256_fnmadd_pd(k, _mm256_set1_pd(PIO2_LO), r);
    let quadrant = _mm256_cvtepi32_epi64(_mm256_cvttpd_epi32(k));
    (r, _mm256_mul_pd(r, r), quadrant)
}

/// `sin(r)` for `|r| <= pi/4`.
///
/// # Safety
///
/// Requires AVX2 and FMA (guaranteed by the `target_feature` attribute).
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn sin_poly4(r: __m256d, u: __m256d) -> __m256d {
    let mut p = _mm256_set1_pd(SIN[5]);
    for coefficient in SIN.iter().rev().skip(1) {
        p = _mm256_fmadd_pd(p, u, _mm256_set1_pd(*coefficient));
    }
    _mm256_fmadd_pd(_mm256_mul_pd(r, u), p, r)
}

/// `cos(r)` for `|r| <= pi/4`.
///
/// # Safety
///
/// Requires AVX2 and FMA (guaranteed by the `target_feature` attribute).
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn cos_poly4(u: __m256d) -> __m256d {
    let mut p = _mm256_set1_pd(COS[5]);
    for coefficient in COS.iter().rev().skip(1) {
        p = _mm256_fmadd_pd(p, u, _mm256_set1_pd(*coefficient));
    }
    _mm256_fmadd_pd(
        _mm256_mul_pd(u, u),
        p,
        _mm256_fmadd_pd(_mm256_set1_pd(-0.5), u, _mm256_set1_pd(1.0)),
    )
}

/// Selects `sin`/`cos` of the reduced argument into the right quadrant.
///
/// # Safety
///
/// Requires AVX2 (guaranteed by the `target_feature` attribute).
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn quadrant4(sin: __m256d, cos: __m256d, quadrant: __m256i) -> (__m256d, __m256d) {
    let one = _mm256_set1_epi64x(1);
    let two = _mm256_set1_epi64x(2);
    let odd = _mm256_slli_epi64(_mm256_and_si256(quadrant, one), 63);
    let sign_sin = _mm256_slli_epi64(_mm256_and_si256(quadrant, two), 62);
    let sign_cos = _mm256_slli_epi64(_mm256_and_si256(_mm256_add_epi64(quadrant, one), two), 62);
    let swap = _mm256_castsi256_pd(odd);
    let a = _mm256_blendv_pd(sin, cos, swap);
    let b = _mm256_blendv_pd(cos, sin, swap);
    (
        _mm256_xor_pd(a, _mm256_castsi256_pd(sign_sin)),
        _mm256_xor_pd(b, _mm256_castsi256_pd(sign_cos)),
    )
}

/// `sin`/`cos` of four arguments.
///
/// # Safety
///
/// Requires AVX2 and FMA (guaranteed by the `target_feature` attribute).
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn sin_cos4_v(x: __m256d) -> (__m256d, __m256d) {
    let (r, u, quadrant) = reduce4(x);
    quadrant4(sin_poly4(r, u), cos_poly4(u), quadrant)
}

/// `sin`/`cos` of four arguments.
///
/// Only call this after [`available`] returned `true`; the wrapper keeps the
/// `unsafe` inside this module so the rest of the crate stays under
/// `deny(unsafe_code)`.
#[inline]
pub(crate) fn sin_cos4(x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    debug_assert!(
        available(),
        "AVX2 kernel used without the required features"
    );
    // SAFETY: `available()` is checked by the caller (and asserted above); the
    // function only touches SIMD registers.
    unsafe { sin_cos4_unchecked(x) }
}

/// `sin`/`cos` of four arguments.
///
/// # Safety
///
/// The caller must ensure the CPU supports `avx2` and `fma`.
#[target_feature(enable = "avx2,fma")]
unsafe fn sin_cos4_unchecked(x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    let v = _mm256_loadu_pd(x.as_ptr());
    let (sin, cos) = sin_cos4_v(v);
    let mut s = [0.0_f64; 4];
    let mut c = [0.0_f64; 4];
    _mm256_storeu_pd(s.as_mut_ptr(), sin);
    _mm256_storeu_pd(c.as_mut_ptr(), cos);
    (s, c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sincos as scalar;

    #[test]
    fn matches_the_scalar_kernel() {
        if !available() {
            return;
        }
        let xs = [1.0, -2.0, 3.5e3, 1.0e5];
        let (s4, c4) = sin_cos4(xs);
        for index in 0..4 {
            let (s, c) = scalar::sin_cos(xs[index]);
            assert!((s4[index] - s).abs() < 1e-12, "lane {index}");
            assert!((c4[index] - c).abs() < 1e-12, "lane {index}");
        }
    }
}
