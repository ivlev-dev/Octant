//! SSE4.1 and AVX2 `sin`/`cos` kernels.
//!
//! This is one of the workspace's three `unsafe` files (five
//! `#[allow(unsafe_code)]` attributes in total, alongside
//! `octant-data/src/mmap.rs` and `octant-data/src/container.rs`). Everything
//! below is `#[target_feature]`-gated and
//! only reachable through [`avx2`]/[`sse41`], which consult
//! `is_x86_feature_detected!` first, so safe callers never execute an
//! unsupported instruction.
//!
//! # Numerics
//!
//! Both ISAs run the same algorithm as `portable`: a two-constant `pi/2`
//! reduction through FMA, then the minimax series and a branch-free quadrant
//! blend. The intrinsics are lane-wise exact, so a lane of `sin_cos4` and the
//! same lane of `sin_cos2` produce identical bits; the tests pin that.

#![allow(unsafe_code)]
// The `unsafe` blocks below are explicit on purpose: every function documents
// its target-feature preconditions. Rust 1.86+ treats intrinsics whose features
// are already enabled as safe calls, which makes those blocks redundant *there*,
// while the 1.85 MSRV still requires them; allowing `unused_unsafe` keeps both
// toolchains warning-free under `-D warnings`.
#![allow(unused_unsafe)]

use core::arch::x86_64::*;

use super::coeffs::{COS_0, COS_1, COS_2, COS_3, COS_4, COS_5};
use super::coeffs::{SIN_0, SIN_1, SIN_2, SIN_3, SIN_4, SIN_5};
use super::portable::{FRAC_2_PI, PIO2_HI, PIO2_LO};
use super::{KernelSet, Strategy};

/// Returns whether AVX2 and FMA are available at run time.
#[must_use]
pub(crate) fn avx2_available() -> bool {
    std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma")
}

/// Returns whether SSE4.1 and FMA are available at run time.
#[must_use]
pub(crate) fn sse41_available() -> bool {
    std::is_x86_feature_detected!("sse4.1") && std::is_x86_feature_detected!("fma")
}

// ---------------------------------------------------------------- avx2 helpers

/// Reduces four arguments to `(|r| <= pi/4, r*r, quadrant)`.
#[target_feature(enable = "avx2,fma")]
unsafe fn reduce4(x: __m256d) -> (__m256d, __m256d, __m256i) {
    // SAFETY: `avx2` and `fma` are guaranteed by this function's contract;
    // every intrinsic below only touches SIMD registers.
    unsafe {
        let scaled = _mm256_mul_pd(x, _mm256_set1_pd(FRAC_2_PI));
        // Round-to-nearest-even, exactly what the magic-number bias computes,
        // but in one instruction and without its two broadcasts.
        let k = _mm256_round_pd(scaled, _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC);
        let mut r = _mm256_fnmadd_pd(k, _mm256_set1_pd(PIO2_HI), x);
        r = _mm256_fnmadd_pd(k, _mm256_set1_pd(PIO2_LO), r);
        // Same nearest integer as `k`, and independent of the reduction chain,
        // so the quadrant conversion does not extend the critical path.
        let quadrant = _mm256_cvtepi32_epi64(_mm256_cvtpd_epi32(scaled));
        (r, _mm256_mul_pd(r, r), quadrant)
    }
}

/// `sin(r)` for `|r| <= pi/4`, given `u = r*r` and `u2 = u*u`.
#[target_feature(enable = "avx2,fma")]
unsafe fn sin_poly4(r: __m256d, u: __m256d, u2: __m256d) -> __m256d {
    // SAFETY: `avx2` and `fma` are guaranteed by this function's contract.
    unsafe {
        let p45 = _mm256_fmadd_pd(_mm256_set1_pd(SIN_5), u, _mm256_set1_pd(SIN_4));
        let p23 = _mm256_fmadd_pd(_mm256_set1_pd(SIN_3), u, _mm256_set1_pd(SIN_2));
        let p01 = _mm256_fmadd_pd(_mm256_set1_pd(SIN_1), u, _mm256_set1_pd(SIN_0));
        let p = _mm256_fmadd_pd(p45, u2, p23);
        let p = _mm256_fmadd_pd(p, u2, p01);
        _mm256_fmadd_pd(_mm256_mul_pd(r, u), p, r)
    }
}

/// `cos(r)` for `|r| <= pi/4`, given `u = r*r` and `u2 = u*u`.
#[target_feature(enable = "avx2,fma")]
unsafe fn cos_poly4(u: __m256d, u2: __m256d) -> __m256d {
    // SAFETY: `avx2` and `fma` are guaranteed by this function's contract.
    unsafe {
        let p45 = _mm256_fmadd_pd(_mm256_set1_pd(COS_5), u, _mm256_set1_pd(COS_4));
        let p23 = _mm256_fmadd_pd(_mm256_set1_pd(COS_3), u, _mm256_set1_pd(COS_2));
        let p01 = _mm256_fmadd_pd(_mm256_set1_pd(COS_1), u, _mm256_set1_pd(COS_0));
        let p = _mm256_fmadd_pd(p45, u2, p23);
        let p = _mm256_fmadd_pd(p, u2, p01);
        let base = _mm256_fmadd_pd(_mm256_set1_pd(-0.5), u, _mm256_set1_pd(1.0));
        _mm256_fmadd_pd(u2, p, base)
    }
}

/// Selects `sin`/`cos` of the reduced argument into the right quadrant.
#[target_feature(enable = "avx2,fma")]
unsafe fn quadrant4(sin: __m256d, cos: __m256d, quadrant: __m256i) -> (__m256d, __m256d) {
    // SAFETY: `avx2` is guaranteed by this function's contract; the integer
    // intrinsics operate on SIMD registers only.
    unsafe {
        let one = _mm256_set1_epi64x(1);
        let two = _mm256_set1_epi64x(2);
        let odd = _mm256_slli_epi64(_mm256_and_si256(quadrant, one), 63);
        let sign_sin = _mm256_slli_epi64(_mm256_and_si256(quadrant, two), 62);
        let sign_cos =
            _mm256_slli_epi64(_mm256_and_si256(_mm256_add_epi64(quadrant, one), two), 62);
        let swap = _mm256_castsi256_pd(odd);
        let a = _mm256_blendv_pd(sin, cos, swap);
        let b = _mm256_blendv_pd(cos, sin, swap);
        (
            _mm256_xor_pd(a, _mm256_castsi256_pd(sign_sin)),
            _mm256_xor_pd(b, _mm256_castsi256_pd(sign_cos)),
        )
    }
}

/// `sin`/`cos` of four arguments.
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn sincos4(x: __m256d) -> (__m256d, __m256d) {
    // SAFETY: the helpers it calls require exactly `avx2` and `fma`, which this
    // function's contract provides.
    unsafe {
        let (r, u, quadrant) = reduce4(x);
        let u2 = _mm256_mul_pd(u, u);
        quadrant4(sin_poly4(r, u, u2), cos_poly4(u, u2), quadrant)
    }
}

/// `sin`/`cos` of eight arguments as two vectors. Every coefficient broadcast
/// feeds both independent Horner chains, and the sine stage runs fully before
/// the cosine stage so only one polynomial is live at a time.
#[target_feature(enable = "avx2,fma")]
unsafe fn sincos4_pair(xa: __m256d, xb: __m256d) -> ((__m256d, __m256d), (__m256d, __m256d)) {
    // SAFETY: `avx2` and `fma` are guaranteed by this function's contract.
    unsafe {
        let frac_2_pi = _mm256_set1_pd(FRAC_2_PI);
        let sa = _mm256_mul_pd(xa, frac_2_pi);
        let sb = _mm256_mul_pd(xb, frac_2_pi);
        let ka = _mm256_round_pd(sa, _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC);
        let kb = _mm256_round_pd(sb, _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC);
        let pio2_hi = _mm256_set1_pd(PIO2_HI);
        let pio2_lo = _mm256_set1_pd(PIO2_LO);
        let mut ra = _mm256_fnmadd_pd(ka, pio2_hi, xa);
        let mut rb = _mm256_fnmadd_pd(kb, pio2_hi, xb);
        ra = _mm256_fnmadd_pd(ka, pio2_lo, ra);
        rb = _mm256_fnmadd_pd(kb, pio2_lo, rb);
        let qa = _mm256_cvtepi32_epi64(_mm256_cvtpd_epi32(sa));
        let qb = _mm256_cvtepi32_epi64(_mm256_cvtpd_epi32(sb));
        let ua = _mm256_mul_pd(ra, ra);
        let ub = _mm256_mul_pd(rb, rb);
        let u2a = _mm256_mul_pd(ua, ua);
        let u2b = _mm256_mul_pd(ub, ub);

        let c5 = _mm256_set1_pd(SIN_5);
        let c4 = _mm256_set1_pd(SIN_4);
        let c3 = _mm256_set1_pd(SIN_3);
        let c2 = _mm256_set1_pd(SIN_2);
        let c1 = _mm256_set1_pd(SIN_1);
        let c0 = _mm256_set1_pd(SIN_0);
        let p45a = _mm256_fmadd_pd(c5, ua, c4);
        let p45b = _mm256_fmadd_pd(c5, ub, c4);
        let p23a = _mm256_fmadd_pd(c3, ua, c2);
        let p23b = _mm256_fmadd_pd(c3, ub, c2);
        let p01a = _mm256_fmadd_pd(c1, ua, c0);
        let p01b = _mm256_fmadd_pd(c1, ub, c0);
        let pa = _mm256_fmadd_pd(_mm256_fmadd_pd(p45a, u2a, p23a), u2a, p01a);
        let pb = _mm256_fmadd_pd(_mm256_fmadd_pd(p45b, u2b, p23b), u2b, p01b);
        let sina = _mm256_fmadd_pd(_mm256_mul_pd(ra, ua), pa, ra);
        let sinb = _mm256_fmadd_pd(_mm256_mul_pd(rb, ub), pb, rb);

        let c5 = _mm256_set1_pd(COS_5);
        let c4 = _mm256_set1_pd(COS_4);
        let c3 = _mm256_set1_pd(COS_3);
        let c2 = _mm256_set1_pd(COS_2);
        let c1 = _mm256_set1_pd(COS_1);
        let c0 = _mm256_set1_pd(COS_0);
        let q45a = _mm256_fmadd_pd(c5, ua, c4);
        let q45b = _mm256_fmadd_pd(c5, ub, c4);
        let q23a = _mm256_fmadd_pd(c3, ua, c2);
        let q23b = _mm256_fmadd_pd(c3, ub, c2);
        let q01a = _mm256_fmadd_pd(c1, ua, c0);
        let q01b = _mm256_fmadd_pd(c1, ub, c0);
        let qa2 = _mm256_fmadd_pd(_mm256_fmadd_pd(q45a, u2a, q23a), u2a, q01a);
        let qb2 = _mm256_fmadd_pd(_mm256_fmadd_pd(q45b, u2b, q23b), u2b, q01b);
        let neg_half = _mm256_set1_pd(-0.5);
        let one = _mm256_set1_pd(1.0);
        let cosa = _mm256_fmadd_pd(u2a, qa2, _mm256_fmadd_pd(neg_half, ua, one));
        let cosb = _mm256_fmadd_pd(u2b, qb2, _mm256_fmadd_pd(neg_half, ub, one));

        (quadrant4(sina, cosa, qa), quadrant4(sinb, cosb, qb))
    }
}

/// Evaluates every argument, four at a time.
#[target_feature(enable = "avx2,fma")]
unsafe fn batch_avx2(arguments: &[f64], sin: &mut [f64], cos: &mut [f64]) {
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract. The
    // slices are bounds-checked by the caller (`arguments.len() == sin.len() ==
    // cos.len()`), the loop condition keeps every 32-byte store inside the
    // buffers, and all accesses are unaligned loads/stores.
    unsafe {
        let count = arguments.len();
        let argp = arguments.as_ptr();
        let sinp = sin.as_mut_ptr();
        let cosp = cos.as_mut_ptr();
        let mut index = 0;
        while index + 8 <= count {
            let xa = _mm256_loadu_pd(argp.add(index));
            let xb = _mm256_loadu_pd(argp.add(index + 4));
            let ((sa, ca), (sb, cb)) = sincos4_pair(xa, xb);
            _mm256_storeu_pd(sinp.add(index), sa);
            _mm256_storeu_pd(cosp.add(index), ca);
            _mm256_storeu_pd(sinp.add(index + 4), sb);
            _mm256_storeu_pd(cosp.add(index + 4), cb);
            index += 8;
        }
        if index + 4 <= count {
            let x = _mm256_loadu_pd(argp.add(index));
            let (s, c) = sincos4(x);
            _mm256_storeu_pd(sinp.add(index), s);
            _mm256_storeu_pd(cosp.add(index), c);
            index += 4;
        }
        // At most three leftovers: the portable kernel keeps them exact.
        while index < count {
            let (s, c) = crate::sincos::portable::sin_cos(arguments[index]);
            sin[index] = s;
            cos[index] = c;
            index += 1;
        }
    }
}

/// Safe wrapper for [`batch_avx2`].
fn batch(arguments: &[f64], sin: &mut [f64], cos: &mut [f64]) {
    debug_assert!(avx2_available());
    // SAFETY: reachable only through a kernel set built by `avx2()`, which
    // checked `avx2` + `fma`; the wrapper keeps the lengths equal.
    unsafe { batch_avx2(arguments, sin, cos) }
}

/// Four arguments, four results.
fn four(x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    debug_assert!(avx2_available());
    // SAFETY: the kernel set that owns this function is only built by `avx2()`,
    // which checked `avx2` + `fma`; the loads and stores touch only the local
    // arrays passed by value.
    unsafe {
        let (sin, cos) = sincos4(_mm256_loadu_pd(x.as_ptr()));
        let mut out_sin = [0.0; 4];
        let mut out_cos = [0.0; 4];
        _mm256_storeu_pd(out_sin.as_mut_ptr(), sin);
        _mm256_storeu_pd(out_cos.as_mut_ptr(), cos);
        (out_sin, out_cos)
    }
}

/// Lane 0 of [`four`], so single values and four-lane groups agree exactly.
fn one(x: f64) -> (f64, f64) {
    debug_assert!(avx2_available());
    // SAFETY: the kernel set that owns this function is only built by `avx2()`,
    // which checked `avx2` + `fma`; the load touches only the local array.
    unsafe {
        let (sin, cos) = sincos4(_mm256_loadu_pd([x, 0.0, 0.0, 0.0].as_ptr()));
        (_mm256_cvtsd_f64(sin), _mm256_cvtsd_f64(cos))
    }
}

/// Two arguments routed through the 128-bit kernel when it is available.
fn two(x: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    if sse41_available() {
        sse::two(x)
    } else {
        // AVX2 implies SSE4.1 on every CPU that has it, but stay safe if a
        // hypervisor masks the flag: fall back to lanes of the 256-bit kernel.
        let (sin, cos) = four([x[0], x[1], 0.0, 0.0]);
        ([sin[0], sin[1]], [cos[0], cos[1]])
    }
}

/// The AVX2 kernel set, when this CPU supports it.
pub(crate) fn avx2() -> Option<KernelSet> {
    if avx2_available() && sse41_available() {
        Some(KernelSet::new(Strategy::Avx2, one, two, four, batch))
    } else {
        None
    }
}

// -------------------------------------------------------------- sse4.1 helpers

/// The 128-bit kernels, shared by the SSE4.1 strategy and the AVX2 `sin_cos2`.
mod sse {
    use super::*;

    /// Reduces two arguments to `(|r| <= pi/4, r*r, quadrant)`.
    #[target_feature(enable = "sse4.1,fma")]
    unsafe fn reduce2(x: __m128d) -> (__m128d, __m128d, __m128i) {
        // SAFETY: `sse4.1` and `fma` are guaranteed by this function's contract;
        // every intrinsic below only touches SIMD registers.
        unsafe {
            let scaled = _mm_mul_pd(x, _mm_set1_pd(FRAC_2_PI));
            let k = _mm_round_pd(scaled, _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC);
            let mut r = _mm_fnmadd_pd(k, _mm_set1_pd(PIO2_HI), x);
            r = _mm_fnmadd_pd(k, _mm_set1_pd(PIO2_LO), r);
            // PMOVSXDQ: the low two i32 lanes become the two i64 lanes.
            let quadrant = _mm_cvtepi32_epi64(_mm_cvtpd_epi32(scaled));
            (r, _mm_mul_pd(r, r), quadrant)
        }
    }

    /// `sin(r)` for `|r| <= pi/4`, two lanes, given `u = r*r` and `u2 = u*u`.
    #[target_feature(enable = "sse4.1,fma")]
    unsafe fn sin_poly2(r: __m128d, u: __m128d, u2: __m128d) -> __m128d {
        // SAFETY: `sse4.1` and `fma` are guaranteed by this function's contract.
        unsafe {
            let p45 = _mm_fmadd_pd(_mm_set1_pd(SIN_5), u, _mm_set1_pd(SIN_4));
            let p23 = _mm_fmadd_pd(_mm_set1_pd(SIN_3), u, _mm_set1_pd(SIN_2));
            let p01 = _mm_fmadd_pd(_mm_set1_pd(SIN_1), u, _mm_set1_pd(SIN_0));
            let p = _mm_fmadd_pd(p45, u2, p23);
            let p = _mm_fmadd_pd(p, u2, p01);
            _mm_fmadd_pd(_mm_mul_pd(r, u), p, r)
        }
    }

    /// `cos(r)` for `|r| <= pi/4`, two lanes, given `u = r*r` and `u2 = u*u`.
    #[target_feature(enable = "sse4.1,fma")]
    unsafe fn cos_poly2(u: __m128d, u2: __m128d) -> __m128d {
        // SAFETY: `sse4.1` and `fma` are guaranteed by this function's contract.
        unsafe {
            let p45 = _mm_fmadd_pd(_mm_set1_pd(COS_5), u, _mm_set1_pd(COS_4));
            let p23 = _mm_fmadd_pd(_mm_set1_pd(COS_3), u, _mm_set1_pd(COS_2));
            let p01 = _mm_fmadd_pd(_mm_set1_pd(COS_1), u, _mm_set1_pd(COS_0));
            let p = _mm_fmadd_pd(p45, u2, p23);
            let p = _mm_fmadd_pd(p, u2, p01);
            let base = _mm_fmadd_pd(_mm_set1_pd(-0.5), u, _mm_set1_pd(1.0));
            _mm_fmadd_pd(u2, p, base)
        }
    }

    /// Selects `sin`/`cos` of the reduced argument into the right quadrant.
    #[target_feature(enable = "sse4.1,fma")]
    unsafe fn quadrant2(sin: __m128d, cos: __m128d, quadrant: __m128i) -> (__m128d, __m128d) {
        // SAFETY: `sse4.1` is guaranteed by this function's contract; the integer
        // intrinsics operate on SIMD registers only.
        unsafe {
            let one = _mm_set1_epi64x(1);
            let two = _mm_set1_epi64x(2);
            let odd = _mm_slli_epi64(_mm_and_si128(quadrant, one), 63);
            let sign_sin = _mm_slli_epi64(_mm_and_si128(quadrant, two), 62);
            let sign_cos = _mm_slli_epi64(_mm_and_si128(_mm_add_epi64(quadrant, one), two), 62);
            let swap = _mm_castsi128_pd(odd);
            let a = _mm_blendv_pd(sin, cos, swap);
            let b = _mm_blendv_pd(cos, sin, swap);
            (
                _mm_xor_pd(a, _mm_castsi128_pd(sign_sin)),
                _mm_xor_pd(b, _mm_castsi128_pd(sign_cos)),
            )
        }
    }

    /// `sin`/`cos` of two arguments, visible to the linear-phase bank.
    #[inline]
    #[target_feature(enable = "sse4.1,fma")]
    pub(super) unsafe fn sincos2_inner(x: __m128d) -> (__m128d, __m128d) {
        // SAFETY: the caller guarantees `sse4.1` + `fma`, which is this
        // function's contract too.
        unsafe { sincos2(x) }
    }

    /// `sin`/`cos` of two arguments.
    #[target_feature(enable = "sse4.1,fma")]
    unsafe fn sincos2(x: __m128d) -> (__m128d, __m128d) {
        // SAFETY: the helpers it calls require exactly `sse4.1` and `fma`, which
        // this function's contract provides.
        unsafe {
            let (r, u, quadrant) = reduce2(x);
            let u2 = _mm_mul_pd(u, u);
            quadrant2(sin_poly2(r, u, u2), cos_poly2(u, u2), quadrant)
        }
    }

    /// Two arguments, two results.
    pub(super) fn two(x: [f64; 2]) -> ([f64; 2], [f64; 2]) {
        debug_assert!(sse41_available());
        // SAFETY: reachable only through a kernel set built by `sse41()`/`avx2()`,
        // which checked `sse4.1` + `fma`; the loads and stores touch only the
        // local arrays passed by value.
        unsafe {
            let (sin, cos) = sincos2(_mm_loadu_pd(x.as_ptr()));
            let mut out_sin = [0.0; 2];
            let mut out_cos = [0.0; 2];
            _mm_storeu_pd(out_sin.as_mut_ptr(), sin);
            _mm_storeu_pd(out_cos.as_mut_ptr(), cos);
            (out_sin, out_cos)
        }
    }

    /// Lane 0 of [`two`].
    pub(super) fn one(x: f64) -> (f64, f64) {
        let (sin, cos) = two([x, 0.0]);
        (sin[0], cos[0])
    }

    /// Evaluates every argument, two at a time.
    #[target_feature(enable = "sse4.1,fma")]
    unsafe fn batch_sse(arguments: &[f64], sin: &mut [f64], cos: &mut [f64]) {
        // SAFETY: `sse4.1` + `fma` are guaranteed by this function's contract;
        // the loop condition keeps every 16-byte store inside the buffers and
        // all accesses are unaligned.
        unsafe {
            let count = arguments.len();
            let mut index = 0;
            while index + 2 <= count {
                let x = _mm_loadu_pd(arguments.as_ptr().add(index));
                let (s, c) = sincos2(x);
                _mm_storeu_pd(sin.as_mut_ptr().add(index), s);
                _mm_storeu_pd(cos.as_mut_ptr().add(index), c);
                index += 2;
            }
            while index < count {
                let (s, c) = crate::sincos::portable::sin_cos(arguments[index]);
                sin[index] = s;
                cos[index] = c;
                index += 1;
            }
        }
    }

    /// Safe wrapper for [`batch_sse`].
    pub(super) fn batch(arguments: &[f64], sin: &mut [f64], cos: &mut [f64]) {
        debug_assert!(sse41_available());
        // SAFETY: reachable only through a kernel set built by `sse41()`/`avx2()`,
        // which checked `sse4.1` + `fma`.
        unsafe { batch_sse(arguments, sin, cos) }
    }

    /// Four arguments as two 128-bit calls.
    pub(super) fn four(x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
        let (sin_lo, cos_lo) = two([x[0], x[1]]);
        let (sin_hi, cos_hi) = two([x[2], x[3]]);
        (
            [sin_lo[0], sin_lo[1], sin_hi[0], sin_hi[1]],
            [cos_lo[0], cos_lo[1], cos_hi[0], cos_hi[1]],
        )
    }
}

/// The SSE4.1 kernel set, when this CPU supports it.
pub(crate) fn sse41() -> Option<KernelSet> {
    if sse41_available() {
        Some(KernelSet::new(
            Strategy::Sse41,
            sse::one,
            sse::two,
            sse::four,
            sse::batch,
        ))
    } else {
        None
    }
}

// ------------------------------------------------------- linear-phase banks

/// Sums the four lanes of `v`.
#[inline]
#[target_feature(enable = "avx")]
unsafe fn hsum4(v: __m256d) -> f64 {
    // SAFETY: `avx` is guaranteed by the caller's contract; the intrinsics only
    // touch SIMD registers.
    unsafe {
        let low = _mm256_castpd256_pd128(v);
        let high = _mm256_extractf128_pd(v, 1);
        let pair = _mm_add_pd(low, high);
        let total = _mm_add_sd(pair, _mm_unpackhi_pd(pair, pair));
        _mm_cvtsd_f64(total)
    }
}

/// Sums the two lanes of `v`.
#[inline]
#[target_feature(enable = "sse4.1")]
unsafe fn hsum2(v: __m128d) -> f64 {
    // SAFETY: `sse4.1` is guaranteed by the caller's contract; the intrinsics
    // only touch SIMD registers.
    unsafe {
        let total = _mm_add_sd(v, _mm_unpackhi_pd(v, v));
        _mm_cvtsd_f64(total)
    }
}

/// `sum A*trig(phi0 + phi1*t)` and its rate, four terms at a time.
#[target_feature(enable = "avx2,fma")]
unsafe fn linear_phase_avx2<const COSINE: bool>(
    phi0: &[f64],
    phi1: &[f64],
    amplitude: &[f64],
    t: f64,
) -> (f64, f64) {
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract; the
    // three slices have equal length (checked by the safe wrapper) and every
    // load stays inside them.
    unsafe {
        let count = phi0.len();
        let time = _mm256_set1_pd(t);
        let mut value = _mm256_setzero_pd();
        let mut rate = _mm256_setzero_pd();
        let mut index = 0;
        let p0p = phi0.as_ptr();
        let p1p = phi1.as_ptr();
        let ampp = amplitude.as_ptr();
        while index + 8 <= count {
            let p0a = _mm256_loadu_pd(p0p.add(index));
            let p1a = _mm256_loadu_pd(p1p.add(index));
            let p0b = _mm256_loadu_pd(p0p.add(index + 4));
            let p1b = _mm256_loadu_pd(p1p.add(index + 4));
            let phasea = _mm256_fmadd_pd(p1a, time, p0a);
            let phaseb = _mm256_fmadd_pd(p1b, time, p0b);
            let ((sina, cosa), (sinb, cosb)) = sincos4_pair(phasea, phaseb);
            let gaina = _mm256_loadu_pd(ampp.add(index));
            let gainb = _mm256_loadu_pd(ampp.add(index + 4));
            let carriera = _mm256_mul_pd(gaina, p1a);
            let carrierb = _mm256_mul_pd(gainb, p1b);
            if COSINE {
                value = _mm256_fmadd_pd(gaina, cosa, value);
                value = _mm256_fmadd_pd(gainb, cosb, value);
                rate = _mm256_fnmadd_pd(carriera, sina, rate);
                rate = _mm256_fnmadd_pd(carrierb, sinb, rate);
            } else {
                value = _mm256_fmadd_pd(gaina, sina, value);
                value = _mm256_fmadd_pd(gainb, sinb, value);
                rate = _mm256_fmadd_pd(carriera, cosa, rate);
                rate = _mm256_fmadd_pd(carrierb, cosb, rate);
            }
            index += 8;
        }
        if index + 4 <= count {
            let p0 = _mm256_loadu_pd(p0p.add(index));
            let p1 = _mm256_loadu_pd(p1p.add(index));
            let gain = _mm256_loadu_pd(ampp.add(index));
            let phase = _mm256_fmadd_pd(p1, time, p0);
            let (sin, cos) = sincos4(phase);
            let carrier = _mm256_mul_pd(gain, p1);
            if COSINE {
                value = _mm256_fmadd_pd(gain, cos, value);
                rate = _mm256_fnmadd_pd(carrier, sin, rate);
            } else {
                value = _mm256_fmadd_pd(gain, sin, value);
                rate = _mm256_fmadd_pd(carrier, cos, rate);
            }
            index += 4;
        }
        let mut total = hsum4(value);
        let mut total_rate = hsum4(rate);
        while index < count {
            let phase = *phi0.get_unchecked(index) + *phi1.get_unchecked(index) * t;
            let gain = *amplitude.get_unchecked(index);
            let freq = *phi1.get_unchecked(index);
            let (sin, cos) = crate::sincos::portable::sin_cos(phase);
            if COSINE {
                total += gain * cos;
                total_rate -= gain * freq * sin;
            } else {
                total += gain * sin;
                total_rate += gain * freq * cos;
            }
            index += 1;
        }
        (total, total_rate)
    }
}

/// `sum A*trig(phi0 + phi1*t)` and its rate, two terms at a time.
#[target_feature(enable = "sse4.1,fma")]
unsafe fn linear_phase_sse41<const COSINE: bool>(
    phi0: &[f64],
    phi1: &[f64],
    amplitude: &[f64],
    t: f64,
) -> (f64, f64) {
    // SAFETY: `sse4.1` + `fma` are guaranteed by this function's contract; the
    // slices have equal length and every load stays inside them.
    unsafe {
        let count = phi0.len();
        let time = _mm_set1_pd(t);
        let mut value = _mm_setzero_pd();
        let mut rate = _mm_setzero_pd();
        let mut index = 0;
        while index + 2 <= count {
            let p0 = _mm_loadu_pd(phi0.as_ptr().add(index));
            let p1 = _mm_loadu_pd(phi1.as_ptr().add(index));
            let gain = _mm_loadu_pd(amplitude.as_ptr().add(index));
            let phase = _mm_fmadd_pd(p1, time, p0);
            let (sin, cos) = sse::sincos2_inner(phase);
            let carrier = _mm_mul_pd(gain, p1);
            if COSINE {
                value = _mm_fmadd_pd(gain, cos, value);
                rate = _mm_fnmadd_pd(carrier, sin, rate);
            } else {
                value = _mm_fmadd_pd(gain, sin, value);
                rate = _mm_fmadd_pd(carrier, cos, rate);
            }
            index += 2;
        }
        let mut total = hsum2(value);
        let mut total_rate = hsum2(rate);
        while index < count {
            let phase = *phi0.get_unchecked(index) + *phi1.get_unchecked(index) * t;
            let gain = *amplitude.get_unchecked(index);
            let freq = *phi1.get_unchecked(index);
            let (sin, cos) = crate::sincos::portable::sin_cos(phase);
            if COSINE {
                total += gain * cos;
                total_rate -= gain * freq * sin;
            } else {
                total += gain * sin;
                total_rate += gain * freq * cos;
            }
            index += 1;
        }
        (total, total_rate)
    }
}

/// Runs the linear-phase bank with `strategy`, or `None` when it is not a SIMD
/// kernel this CPU can run.
pub(super) fn linear_phase(
    strategy: Strategy,
    phi0: &[f64],
    phi1: &[f64],
    amplitude: &[f64],
    cosine: bool,
    t: f64,
) -> Option<(f64, f64)> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            debug_assert!(sse41_available());
            // SAFETY: `linear_phase_avx2` requires `avx2` + `fma`, which the
            // guard above confirmed; the slices are equal length (checked by
            // the safe wrapper in `KernelSet::linear_phase`).
            Some(unsafe {
                if cosine {
                    linear_phase_avx2::<true>(phi0, phi1, amplitude, t)
                } else {
                    linear_phase_avx2::<false>(phi0, phi1, amplitude, t)
                }
            })
        }
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `linear_phase_sse41` requires `sse4.1` + `fma`, confirmed
            // above; the slices are equal length.
            Some(unsafe {
                if cosine {
                    linear_phase_sse41::<true>(phi0, phi1, amplitude, t)
                } else {
                    linear_phase_sse41::<false>(phi0, phi1, amplitude, t)
                }
            })
        }
        _ => None,
    }
}

// ------------------------------------------------------- multi-argument banks

/// Converts four little-endian `i16` multipliers at `row` to four `f64`.
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn multipliers4(row: *const i16) -> __m256d {
    // SAFETY: the caller guarantees `row` points at four readable `i16`.
    unsafe {
        let packed = _mm_loadl_epi64(row.cast());
        _mm256_cvtepi32_pd(_mm_cvtepi16_epi32(packed))
    }
}

/// `sum A*trig(phase0 + sum m*v)` and its rate, sixteen terms at a time.
///
/// The fundamental values and value rates are loop-invariant, so one broadcast
/// feeds four phase vectors (and the matching four rate vectors) instead of
/// being re-issued for every four-term group.
#[target_feature(enable = "avx2,fma")]
unsafe fn multi_arg_avx2<const COSINE: bool>(
    bank: &crate::sincos::bank::MultiArgBank<'_>,
    values: &[f64],
    value_rates: &[f64],
    amplitudes: &[f64],
) -> (f64, f64) {
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract. The
    // columns were checked by `MultiArgBank::is_consistent`, the loop keeps
    // every 4-lane load inside `count`, and all accesses are unaligned.
    unsafe {
        let count = bank.count;
        let phases = bank.phases.as_ptr().cast::<f64>();
        let multipliers = bank.multipliers.as_ptr().cast::<i16>();
        let mut value = _mm256_setzero_pd();
        let mut rate = _mm256_setzero_pd();
        let mut index = 0;
        while index + 16 <= count {
            let mut phase0 = _mm256_loadu_pd(phases.add(index));
            let mut phase1 = _mm256_loadu_pd(phases.add(index + 4));
            let mut phase2 = _mm256_loadu_pd(phases.add(index + 8));
            let mut phase3 = _mm256_loadu_pd(phases.add(index + 12));
            let mut rate0 = _mm256_setzero_pd();
            let mut rate1 = _mm256_setzero_pd();
            let mut rate2 = _mm256_setzero_pd();
            let mut rate3 = _mm256_setzero_pd();
            for argument in 0..bank.arg_count {
                let row = multipliers.add(argument * count + index);
                // Four little-endian i16 groups -> four f64 vectors.
                let lo = _mm256_cvtepi16_epi32(_mm_loadu_si128(row.cast()));
                let hi = _mm256_cvtepi16_epi32(_mm_loadu_si128(row.add(8).cast()));
                let m0 = _mm256_cvtepi32_pd(_mm256_castsi256_si128(lo));
                let m1 = _mm256_cvtepi32_pd(_mm256_extracti128_si256(lo, 1));
                let m2 = _mm256_cvtepi32_pd(_mm256_castsi256_si128(hi));
                let m3 = _mm256_cvtepi32_pd(_mm256_extracti128_si256(hi, 1));
                let v = _mm256_set1_pd(values[argument]);
                let vr = _mm256_set1_pd(value_rates[argument]);
                phase0 = _mm256_fmadd_pd(m0, v, phase0);
                phase1 = _mm256_fmadd_pd(m1, v, phase1);
                phase2 = _mm256_fmadd_pd(m2, v, phase2);
                phase3 = _mm256_fmadd_pd(m3, v, phase3);
                rate0 = _mm256_fmadd_pd(m0, vr, rate0);
                rate1 = _mm256_fmadd_pd(m1, vr, rate1);
                rate2 = _mm256_fmadd_pd(m2, vr, rate2);
                rate3 = _mm256_fmadd_pd(m3, vr, rate3);
            }
            let ((sin0, cos0), (sin1, cos1)) = sincos4_pair(phase0, phase1);
            let gain0 = _mm256_loadu_pd(amplitudes.as_ptr().add(index));
            let gain1 = _mm256_loadu_pd(amplitudes.as_ptr().add(index + 4));
            let carrier0 = _mm256_mul_pd(gain0, rate0);
            let carrier1 = _mm256_mul_pd(gain1, rate1);
            if COSINE {
                value = _mm256_fmadd_pd(gain0, cos0, value);
                value = _mm256_fmadd_pd(gain1, cos1, value);
                rate = _mm256_fnmadd_pd(carrier0, sin0, rate);
                rate = _mm256_fnmadd_pd(carrier1, sin1, rate);
            } else {
                value = _mm256_fmadd_pd(gain0, sin0, value);
                value = _mm256_fmadd_pd(gain1, sin1, value);
                rate = _mm256_fmadd_pd(carrier0, cos0, rate);
                rate = _mm256_fmadd_pd(carrier1, cos1, rate);
            }
            let ((sin2, cos2), (sin3, cos3)) = sincos4_pair(phase2, phase3);
            let gain2 = _mm256_loadu_pd(amplitudes.as_ptr().add(index + 8));
            let gain3 = _mm256_loadu_pd(amplitudes.as_ptr().add(index + 12));
            let carrier2 = _mm256_mul_pd(gain2, rate2);
            let carrier3 = _mm256_mul_pd(gain3, rate3);
            if COSINE {
                value = _mm256_fmadd_pd(gain2, cos2, value);
                value = _mm256_fmadd_pd(gain3, cos3, value);
                rate = _mm256_fnmadd_pd(carrier2, sin2, rate);
                rate = _mm256_fnmadd_pd(carrier3, sin3, rate);
            } else {
                value = _mm256_fmadd_pd(gain2, sin2, value);
                value = _mm256_fmadd_pd(gain3, sin3, value);
                rate = _mm256_fmadd_pd(carrier2, cos2, rate);
                rate = _mm256_fmadd_pd(carrier3, cos3, rate);
            }
            index += 16;
        }
        while index + 4 <= count {
            let mut phase = _mm256_loadu_pd(phases.add(index));
            let mut phase_rate = _mm256_setzero_pd();
            for argument in 0..bank.arg_count {
                let row = multipliers.add(argument * count + index);
                let m = multipliers4(row);
                phase = _mm256_fmadd_pd(m, _mm256_set1_pd(values[argument]), phase);
                phase_rate = _mm256_fmadd_pd(m, _mm256_set1_pd(value_rates[argument]), phase_rate);
            }
            let (sin, cos) = sincos4(phase);
            let gain = _mm256_loadu_pd(amplitudes.as_ptr().add(index));
            let carrier = _mm256_mul_pd(gain, phase_rate);
            if COSINE {
                value = _mm256_fmadd_pd(gain, cos, value);
                rate = _mm256_fnmadd_pd(carrier, sin, rate);
            } else {
                value = _mm256_fmadd_pd(gain, sin, value);
                rate = _mm256_fmadd_pd(carrier, cos, rate);
            }
            index += 4;
        }
        let mut total = hsum4(value);
        let mut total_rate = hsum4(rate);
        while index < count {
            let mut phase = crate::sincos::bank::phase_at(bank.phases, index);
            let mut phase_rate = 0.0;
            for argument in 0..bank.arg_count {
                let multiplier = f64::from(crate::sincos::bank::multiplier_at(
                    bank.multipliers,
                    argument * count + index,
                ));
                phase += multiplier * values[argument];
                phase_rate += multiplier * value_rates[argument];
            }
            let gain = amplitudes[index];
            let (sin, cos) = crate::sincos::portable::sin_cos(phase);
            if COSINE {
                total += gain * cos;
                total_rate -= gain * phase_rate * sin;
            } else {
                total += gain * sin;
                total_rate += gain * phase_rate * cos;
            }
            index += 1;
        }
        (total, total_rate)
    }
}

/// Runs the multi-argument bank with `strategy`, or `None` when it is not a
/// SIMD kernel this CPU can run.
pub(super) fn multi_arg(
    strategy: Strategy,
    bank: &crate::sincos::bank::MultiArgBank<'_>,
    values: &[f64],
    value_rates: &[f64],
    amplitudes: &[f64],
) -> Option<(f64, f64)> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `multi_arg_avx2` requires `avx2` + `fma`, confirmed above;
            // the column layout was validated by the safe wrapper.
            Some(unsafe {
                if bank.cosine {
                    multi_arg_avx2::<true>(bank, values, value_rates, amplitudes)
                } else {
                    multi_arg_avx2::<false>(bank, values, value_rates, amplitudes)
                }
            })
        }
        _ => None,
    }
}
