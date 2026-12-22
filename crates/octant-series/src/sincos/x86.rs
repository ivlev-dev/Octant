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
use super::{FourDateTrig, KernelSet, Strategy};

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

/// Evaluates four dates per argument into interleaved `(sin4, cos4)` rows.
#[target_feature(enable = "avx2,fma")]
unsafe fn batch4_avx2(arguments: &[f64], out: &mut [FourDateTrig]) {
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract. The
    // safe wrapper checks `arguments.len() == out.len() * 4`; each row is
    // 64-byte aligned, every load and store stays inside the slices, and all
    // accesses are unaligned (arguments are not over-aligned).
    unsafe {
        let count = out.len();
        let argp = arguments.as_ptr();
        let outp = out.as_mut_ptr();
        let mut index = 0;
        while index + 2 <= count {
            let xa = _mm256_loadu_pd(argp.add(index * 4));
            let xb = _mm256_loadu_pd(argp.add(index * 4 + 4));
            let ((sa, ca), (sb, cb)) = sincos4_pair(xa, xb);
            let pa = (*outp.add(index)).values.as_mut_ptr();
            let pb = (*outp.add(index + 1)).values.as_mut_ptr();
            _mm256_store_pd(pa, sa);
            _mm256_store_pd(pa.add(4), ca);
            _mm256_store_pd(pb, sb);
            _mm256_store_pd(pb.add(4), cb);
            index += 2;
        }
        if index < count {
            let x = _mm256_loadu_pd(argp.add(index * 4));
            let (sin, cos) = sincos4(x);
            let p = (*outp.add(index)).values.as_mut_ptr();
            _mm256_store_pd(p, sin);
            _mm256_store_pd(p.add(4), cos);
        }
    }
}

/// Safe wrapper for [`batch4_avx2`].
fn batch4(arguments: &[f64], out: &mut [FourDateTrig]) {
    debug_assert!(avx2_available());
    // SAFETY: reachable only through a kernel set built by `avx2()`, which
    // checked `avx2` + `fma`; the wrapper keeps the lengths equal.
    unsafe { batch4_avx2(arguments, out) }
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
        Some(KernelSet::new(
            Strategy::Avx2,
            one,
            two,
            four,
            batch,
            batch4,
        ))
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

    /// Evaluates four dates per argument into interleaved `(sin4, cos4)` rows.
    #[target_feature(enable = "sse4.1,fma")]
    unsafe fn batch4_sse(arguments: &[f64], out: &mut [FourDateTrig]) {
        // SAFETY: `sse4.1` + `fma` are guaranteed by this function's contract;
        // the safe wrapper checks `arguments.len() == out.len() * 4` and every
        // load/store stays inside the slices; each row is 64-byte aligned, so
        // the aligned 128-bit stores are valid.
        unsafe {
            let argp = arguments.as_ptr();
            for (index, row) in out.iter_mut().enumerate() {
                let base = argp.add(index * 4);
                let (s_lo, c_lo) = sincos2(_mm_loadu_pd(base));
                let (s_hi, c_hi) = sincos2(_mm_loadu_pd(base.add(2)));
                let p = row.values.as_mut_ptr();
                _mm_store_pd(p, s_lo);
                _mm_store_pd(p.add(2), s_hi);
                _mm_store_pd(p.add(4), c_lo);
                _mm_store_pd(p.add(6), c_hi);
            }
        }
    }

    /// Safe wrapper for [`batch4_sse`].
    pub(super) fn batch4(arguments: &[f64], out: &mut [FourDateTrig]) {
        debug_assert!(sse41_available());
        // SAFETY: reachable only through a kernel set built by `sse41()`/`avx2()`,
        // which checked `sse4.1` + `fma`.
        unsafe { batch4_sse(arguments, out) }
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
            sse::batch4,
        ))
    } else {
        None
    }
}

// ----------------------------------------------------- four-date term sums

/// Adds one term to the four-date accumulators of a term lane.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn accumulate4_avx2(acc: __m256d, s: f64, c: f64, row: &FourDateTrig) -> __m256d {
    // SAFETY: `avx2` is guaranteed by the caller's contract; `row` is 64-byte
    // aligned and holds eight `f64`, so both aligned 32-byte loads are inside
    // it.
    unsafe {
        let sin = _mm256_load_pd(row.values.as_ptr());
        let cos = _mm256_load_pd(row.values.as_ptr().add(4));
        let term = _mm256_add_pd(
            _mm256_mul_pd(_mm256_set1_pd(s), sin),
            _mm256_mul_pd(_mm256_set1_pd(c), cos),
        );
        _mm256_add_pd(acc, term)
    }
}

/// Sums a shared linear term bank for four dates in one AVX2 term pass.
#[target_feature(enable = "avx2")]
unsafe fn sum_terms_4dates_avx2(
    sine: &[f64],
    cosine: &[f64],
    index: &[u32],
    trig: &[FourDateTrig],
) -> [f64; 4] {
    // SAFETY: `avx2` is guaranteed by this function's contract; the safe
    // wrapper checked the three plane lengths, the loop keeps every load inside
    // them, and indexing `trig` bounds-checks each argument index.
    unsafe {
        let count = sine.len();
        let sp = sine.as_ptr();
        let cp = cosine.as_ptr();
        let ip = index.as_ptr();
        let zero = _mm256_setzero_pd();
        let mut acc0 = zero;
        let mut acc1 = zero;
        let mut acc2 = zero;
        let mut acc3 = zero;
        // The term order is fixed but argument indices are irregular, so the
        // trig gather is a random stream over a table larger than L2. Prefetch
        // the row a few terms ahead to hide the L3 latency while the four
        // independent accumulators keep the arithmetic pipeline busy.
        // 48 term rows are about 3 KiB ahead, which fits in L1 alongside the
        // active accumulator state and hides a typical L3 hit latency.
        const PREFETCH_TERMS: usize = 48;
        let prefetch_end = PREFETCH_TERMS.min(count);
        for ahead in 0..prefetch_end {
            let row = &trig[*ip.add(ahead) as usize];
            _mm_prefetch(row.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
        }
        let mut term = 0;
        while term + 4 <= count {
            let ahead = term + PREFETCH_TERMS;
            if ahead + 3 < count {
                let row0 = &trig[*ip.add(ahead) as usize];
                let row1 = &trig[*ip.add(ahead + 1) as usize];
                let row2 = &trig[*ip.add(ahead + 2) as usize];
                let row3 = &trig[*ip.add(ahead + 3) as usize];
                _mm_prefetch(row0.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row1.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row2.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row3.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
            }
            acc0 = accumulate4_avx2(
                acc0,
                *sp.add(term),
                *cp.add(term),
                &trig[*ip.add(term) as usize],
            );
            acc1 = accumulate4_avx2(
                acc1,
                *sp.add(term + 1),
                *cp.add(term + 1),
                &trig[*ip.add(term + 1) as usize],
            );
            acc2 = accumulate4_avx2(
                acc2,
                *sp.add(term + 2),
                *cp.add(term + 2),
                &trig[*ip.add(term + 2) as usize],
            );
            acc3 = accumulate4_avx2(
                acc3,
                *sp.add(term + 3),
                *cp.add(term + 3),
                &trig[*ip.add(term + 3) as usize],
            );
            term += 4;
        }
        let remaining = count - term;
        if remaining > 0 {
            acc0 = accumulate4_avx2(
                acc0,
                *sp.add(term),
                *cp.add(term),
                &trig[*ip.add(term) as usize],
            );
        }
        if remaining > 1 {
            acc1 = accumulate4_avx2(
                acc1,
                *sp.add(term + 1),
                *cp.add(term + 1),
                &trig[*ip.add(term + 1) as usize],
            );
        }
        if remaining > 2 {
            acc2 = accumulate4_avx2(
                acc2,
                *sp.add(term + 2),
                *cp.add(term + 2),
                &trig[*ip.add(term + 2) as usize],
            );
        }
        let total = _mm256_add_pd(_mm256_add_pd(acc0, acc1), _mm256_add_pd(acc2, acc3));
        let mut out = [0.0_f64; 4];
        _mm256_storeu_pd(out.as_mut_ptr(), total);
        out
    }
}

/// Adds one term to the four-date accumulators of a term lane (two 128-bit
/// halves for dates 0..1 and 2..3).
#[inline]
#[target_feature(enable = "sse4.1")]
unsafe fn accumulate4_sse41(
    acc: (__m128d, __m128d),
    s: f64,
    c: f64,
    row: &FourDateTrig,
) -> (__m128d, __m128d) {
    // SAFETY: `sse4.1` is guaranteed by the caller's contract; `row` is
    // 64-byte aligned and holds eight `f64`, so all four aligned 16-byte loads
    // are inside it.
    unsafe {
        let sv = _mm_set1_pd(s);
        let cv = _mm_set1_pd(c);
        let sin_lo = _mm_load_pd(row.values.as_ptr());
        let sin_hi = _mm_load_pd(row.values.as_ptr().add(2));
        let cos_lo = _mm_load_pd(row.values.as_ptr().add(4));
        let cos_hi = _mm_load_pd(row.values.as_ptr().add(6));
        let term_lo = _mm_add_pd(_mm_mul_pd(sv, sin_lo), _mm_mul_pd(cv, cos_lo));
        let term_hi = _mm_add_pd(_mm_mul_pd(sv, sin_hi), _mm_mul_pd(cv, cos_hi));
        (_mm_add_pd(acc.0, term_lo), _mm_add_pd(acc.1, term_hi))
    }
}

/// Sums a shared linear term bank for four dates in one SSE4.1 term pass.
#[target_feature(enable = "sse4.1")]
unsafe fn sum_terms_4dates_sse41(
    sine: &[f64],
    cosine: &[f64],
    index: &[u32],
    trig: &[FourDateTrig],
) -> [f64; 4] {
    // SAFETY: `sse4.1` is guaranteed by this function's contract; the safe
    // wrapper checked the plane lengths and indexing `trig` bounds-checks each
    // argument index.
    unsafe {
        let count = sine.len();
        let sp = sine.as_ptr();
        let cp = cosine.as_ptr();
        let ip = index.as_ptr();
        let zero = _mm_setzero_pd();
        let mut acc0 = (zero, zero);
        let mut acc1 = (zero, zero);
        let mut acc2 = (zero, zero);
        let mut acc3 = (zero, zero);
        let mut term = 0;
        while term + 4 <= count {
            acc0 = accumulate4_sse41(
                acc0,
                *sp.add(term),
                *cp.add(term),
                &trig[*ip.add(term) as usize],
            );
            acc1 = accumulate4_sse41(
                acc1,
                *sp.add(term + 1),
                *cp.add(term + 1),
                &trig[*ip.add(term + 1) as usize],
            );
            acc2 = accumulate4_sse41(
                acc2,
                *sp.add(term + 2),
                *cp.add(term + 2),
                &trig[*ip.add(term + 2) as usize],
            );
            acc3 = accumulate4_sse41(
                acc3,
                *sp.add(term + 3),
                *cp.add(term + 3),
                &trig[*ip.add(term + 3) as usize],
            );
            term += 4;
        }
        let remaining = count - term;
        if remaining > 0 {
            acc0 = accumulate4_sse41(
                acc0,
                *sp.add(term),
                *cp.add(term),
                &trig[*ip.add(term) as usize],
            );
        }
        if remaining > 1 {
            acc1 = accumulate4_sse41(
                acc1,
                *sp.add(term + 1),
                *cp.add(term + 1),
                &trig[*ip.add(term + 1) as usize],
            );
        }
        if remaining > 2 {
            acc2 = accumulate4_sse41(
                acc2,
                *sp.add(term + 2),
                *cp.add(term + 2),
                &trig[*ip.add(term + 2) as usize],
            );
        }
        let lo = _mm_add_pd(_mm_add_pd(acc0.0, acc1.0), _mm_add_pd(acc2.0, acc3.0));
        let hi = _mm_add_pd(_mm_add_pd(acc0.1, acc1.1), _mm_add_pd(acc2.1, acc3.1));
        let mut out = [0.0_f64; 4];
        _mm_storeu_pd(out.as_mut_ptr(), lo);
        _mm_storeu_pd(out.as_mut_ptr().add(2), hi);
        out
    }
}

/// Sums a shared linear term bank for four dates in one AVX2 term pass,
/// using `u16` argument indices.
#[target_feature(enable = "avx2")]
unsafe fn sum_terms_4dates_avx2_u16(
    sine: &[f64],
    cosine: &[f64],
    index: &[u16],
    trig: &[FourDateTrig],
) -> [f64; 4] {
    // SAFETY: `avx2` is guaranteed by this function's contract; the safe
    // wrapper checked the three plane lengths, every loop condition keeps the
    // loads inside the slices, and indexing `trig` bounds-checks each
    // argument index.
    unsafe {
        let count = sine.len();
        let sp = sine.as_ptr();
        let cp = cosine.as_ptr();
        let ip = index.as_ptr();
        let zero = _mm256_setzero_pd();
        let mut acc0 = zero;
        let mut acc1 = zero;
        let mut acc2 = zero;
        let mut acc3 = zero;
        const PREFETCH_TERMS: usize = 48;
        let prefetch_end = PREFETCH_TERMS.min(count);
        for ahead in 0..prefetch_end {
            let row = &trig[*ip.add(ahead) as usize];
            _mm_prefetch(row.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
        }
        let mut term = 0;
        while term + 8 <= count {
            let ahead = term + PREFETCH_TERMS;
            if ahead + 7 < count {
                let row0 = &trig[*ip.add(ahead) as usize];
                let row1 = &trig[*ip.add(ahead + 1) as usize];
                let row2 = &trig[*ip.add(ahead + 2) as usize];
                let row3 = &trig[*ip.add(ahead + 3) as usize];
                let row4 = &trig[*ip.add(ahead + 4) as usize];
                let row5 = &trig[*ip.add(ahead + 5) as usize];
                let row6 = &trig[*ip.add(ahead + 6) as usize];
                let row7 = &trig[*ip.add(ahead + 7) as usize];
                _mm_prefetch(row0.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row1.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row2.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row3.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row4.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row5.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row6.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row7.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
            }
            acc0 = accumulate4_avx2(
                acc0,
                *sp.add(term),
                *cp.add(term),
                &trig[*ip.add(term) as usize],
            );
            acc1 = accumulate4_avx2(
                acc1,
                *sp.add(term + 1),
                *cp.add(term + 1),
                &trig[*ip.add(term + 1) as usize],
            );
            acc2 = accumulate4_avx2(
                acc2,
                *sp.add(term + 2),
                *cp.add(term + 2),
                &trig[*ip.add(term + 2) as usize],
            );
            acc3 = accumulate4_avx2(
                acc3,
                *sp.add(term + 3),
                *cp.add(term + 3),
                &trig[*ip.add(term + 3) as usize],
            );
            acc0 = accumulate4_avx2(
                acc0,
                *sp.add(term + 4),
                *cp.add(term + 4),
                &trig[*ip.add(term + 4) as usize],
            );
            acc1 = accumulate4_avx2(
                acc1,
                *sp.add(term + 5),
                *cp.add(term + 5),
                &trig[*ip.add(term + 5) as usize],
            );
            acc2 = accumulate4_avx2(
                acc2,
                *sp.add(term + 6),
                *cp.add(term + 6),
                &trig[*ip.add(term + 6) as usize],
            );
            acc3 = accumulate4_avx2(
                acc3,
                *sp.add(term + 7),
                *cp.add(term + 7),
                &trig[*ip.add(term + 7) as usize],
            );
            term += 8;
        }
        while term + 4 <= count {
            acc0 = accumulate4_avx2(
                acc0,
                *sp.add(term),
                *cp.add(term),
                &trig[*ip.add(term) as usize],
            );
            acc1 = accumulate4_avx2(
                acc1,
                *sp.add(term + 1),
                *cp.add(term + 1),
                &trig[*ip.add(term + 1) as usize],
            );
            acc2 = accumulate4_avx2(
                acc2,
                *sp.add(term + 2),
                *cp.add(term + 2),
                &trig[*ip.add(term + 2) as usize],
            );
            acc3 = accumulate4_avx2(
                acc3,
                *sp.add(term + 3),
                *cp.add(term + 3),
                &trig[*ip.add(term + 3) as usize],
            );
            term += 4;
        }
        let remaining = count - term;
        if remaining > 0 {
            acc0 = accumulate4_avx2(
                acc0,
                *sp.add(term),
                *cp.add(term),
                &trig[*ip.add(term) as usize],
            );
        }
        if remaining > 1 {
            acc1 = accumulate4_avx2(
                acc1,
                *sp.add(term + 1),
                *cp.add(term + 1),
                &trig[*ip.add(term + 1) as usize],
            );
        }
        if remaining > 2 {
            acc2 = accumulate4_avx2(
                acc2,
                *sp.add(term + 2),
                *cp.add(term + 2),
                &trig[*ip.add(term + 2) as usize],
            );
        }
        let total = _mm256_add_pd(_mm256_add_pd(acc0, acc1), _mm256_add_pd(acc2, acc3));
        let mut out = [0.0_f64; 4];
        _mm256_storeu_pd(out.as_mut_ptr(), total);
        out
    }
}

/// Sums a shared linear term bank for four dates in one AVX2 term pass from
/// interleaved `[S, C]` pairs.
#[target_feature(enable = "avx2")]
unsafe fn sum_terms_4dates_avx2_pairs(
    pairs: &[f64],
    index: &[u16],
    trig: &[FourDateTrig],
) -> [f64; 4] {
    // SAFETY: `avx2` is guaranteed by this function's contract; the safe
    // wrapper checked the pair and index lengths, every loop condition keeps
    // the loads inside the slices, and indexing `trig` bounds-checks each
    // argument index.
    unsafe {
        let count = index.len();
        let pp = pairs.as_ptr();
        let ip = index.as_ptr();
        let zero = _mm256_setzero_pd();
        let mut acc0 = zero;
        let mut acc1 = zero;
        let mut acc2 = zero;
        let mut acc3 = zero;
        const PREFETCH_TERMS: usize = 48;
        let prefetch_end = PREFETCH_TERMS.min(count);
        for ahead in 0..prefetch_end {
            let row = &trig[*ip.add(ahead) as usize];
            _mm_prefetch(row.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
        }
        let mut term = 0;
        while term + 8 <= count {
            let ahead = term + PREFETCH_TERMS;
            if ahead + 7 < count {
                let row0 = &trig[*ip.add(ahead) as usize];
                let row1 = &trig[*ip.add(ahead + 1) as usize];
                let row2 = &trig[*ip.add(ahead + 2) as usize];
                let row3 = &trig[*ip.add(ahead + 3) as usize];
                let row4 = &trig[*ip.add(ahead + 4) as usize];
                let row5 = &trig[*ip.add(ahead + 5) as usize];
                let row6 = &trig[*ip.add(ahead + 6) as usize];
                let row7 = &trig[*ip.add(ahead + 7) as usize];
                _mm_prefetch(row0.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row1.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row2.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row3.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row4.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row5.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row6.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row7.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
            }
            acc0 = accumulate4_avx2(
                acc0,
                *pp.add(term * 2),
                *pp.add(term * 2 + 1),
                &trig[*ip.add(term) as usize],
            );
            acc1 = accumulate4_avx2(
                acc1,
                *pp.add((term + 1) * 2),
                *pp.add((term + 1) * 2 + 1),
                &trig[*ip.add(term + 1) as usize],
            );
            acc2 = accumulate4_avx2(
                acc2,
                *pp.add((term + 2) * 2),
                *pp.add((term + 2) * 2 + 1),
                &trig[*ip.add(term + 2) as usize],
            );
            acc3 = accumulate4_avx2(
                acc3,
                *pp.add((term + 3) * 2),
                *pp.add((term + 3) * 2 + 1),
                &trig[*ip.add(term + 3) as usize],
            );
            acc0 = accumulate4_avx2(
                acc0,
                *pp.add((term + 4) * 2),
                *pp.add((term + 4) * 2 + 1),
                &trig[*ip.add(term + 4) as usize],
            );
            acc1 = accumulate4_avx2(
                acc1,
                *pp.add((term + 5) * 2),
                *pp.add((term + 5) * 2 + 1),
                &trig[*ip.add(term + 5) as usize],
            );
            acc2 = accumulate4_avx2(
                acc2,
                *pp.add((term + 6) * 2),
                *pp.add((term + 6) * 2 + 1),
                &trig[*ip.add(term + 6) as usize],
            );
            acc3 = accumulate4_avx2(
                acc3,
                *pp.add((term + 7) * 2),
                *pp.add((term + 7) * 2 + 1),
                &trig[*ip.add(term + 7) as usize],
            );
            term += 8;
        }
        while term + 4 <= count {
            acc0 = accumulate4_avx2(
                acc0,
                *pp.add(term * 2),
                *pp.add(term * 2 + 1),
                &trig[*ip.add(term) as usize],
            );
            acc1 = accumulate4_avx2(
                acc1,
                *pp.add((term + 1) * 2),
                *pp.add((term + 1) * 2 + 1),
                &trig[*ip.add(term + 1) as usize],
            );
            acc2 = accumulate4_avx2(
                acc2,
                *pp.add((term + 2) * 2),
                *pp.add((term + 2) * 2 + 1),
                &trig[*ip.add(term + 2) as usize],
            );
            acc3 = accumulate4_avx2(
                acc3,
                *pp.add((term + 3) * 2),
                *pp.add((term + 3) * 2 + 1),
                &trig[*ip.add(term + 3) as usize],
            );
            term += 4;
        }
        let remaining = count - term;
        if remaining > 0 {
            acc0 = accumulate4_avx2(
                acc0,
                *pp.add(term * 2),
                *pp.add(term * 2 + 1),
                &trig[*ip.add(term) as usize],
            );
        }
        if remaining > 1 {
            acc1 = accumulate4_avx2(
                acc1,
                *pp.add((term + 1) * 2),
                *pp.add((term + 1) * 2 + 1),
                &trig[*ip.add(term + 1) as usize],
            );
        }
        if remaining > 2 {
            acc2 = accumulate4_avx2(
                acc2,
                *pp.add((term + 2) * 2),
                *pp.add((term + 2) * 2 + 1),
                &trig[*ip.add(term + 2) as usize],
            );
        }
        let total = _mm256_add_pd(_mm256_add_pd(acc0, acc1), _mm256_add_pd(acc2, acc3));
        let mut out = [0.0_f64; 4];
        _mm256_storeu_pd(out.as_mut_ptr(), total);
        out
    }
}

/// Sums a shared linear term bank for four dates in one SSE4.1 term pass,
/// using `u16` argument indices.
#[target_feature(enable = "sse4.1")]
unsafe fn sum_terms_4dates_sse41_u16(
    sine: &[f64],
    cosine: &[f64],
    index: &[u16],
    trig: &[FourDateTrig],
) -> [f64; 4] {
    // SAFETY: `sse4.1` is guaranteed by this function's contract; the safe
    // wrapper checked the three plane lengths, every loop condition keeps the
    // loads inside the slices, and indexing `trig` bounds-checks each
    // argument index.
    unsafe {
        let count = sine.len();
        let sp = sine.as_ptr();
        let cp = cosine.as_ptr();
        let ip = index.as_ptr();
        let zero = _mm_setzero_pd();
        let mut acc0 = (zero, zero);
        let mut acc1 = (zero, zero);
        let mut acc2 = (zero, zero);
        let mut acc3 = (zero, zero);
        const PREFETCH_TERMS: usize = 48;
        let prefetch_end = PREFETCH_TERMS.min(count);
        for ahead in 0..prefetch_end {
            let row = &trig[*ip.add(ahead) as usize];
            _mm_prefetch(row.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
        }
        let mut term = 0;
        while term + 8 <= count {
            let ahead = term + PREFETCH_TERMS;
            if ahead + 7 < count {
                let row0 = &trig[*ip.add(ahead) as usize];
                let row1 = &trig[*ip.add(ahead + 1) as usize];
                let row2 = &trig[*ip.add(ahead + 2) as usize];
                let row3 = &trig[*ip.add(ahead + 3) as usize];
                let row4 = &trig[*ip.add(ahead + 4) as usize];
                let row5 = &trig[*ip.add(ahead + 5) as usize];
                let row6 = &trig[*ip.add(ahead + 6) as usize];
                let row7 = &trig[*ip.add(ahead + 7) as usize];
                _mm_prefetch(row0.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row1.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row2.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row3.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row4.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row5.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row6.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row7.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
            }
            acc0 = accumulate4_sse41(
                acc0,
                *sp.add(term),
                *cp.add(term),
                &trig[*ip.add(term) as usize],
            );
            acc1 = accumulate4_sse41(
                acc1,
                *sp.add(term + 1),
                *cp.add(term + 1),
                &trig[*ip.add(term + 1) as usize],
            );
            acc2 = accumulate4_sse41(
                acc2,
                *sp.add(term + 2),
                *cp.add(term + 2),
                &trig[*ip.add(term + 2) as usize],
            );
            acc3 = accumulate4_sse41(
                acc3,
                *sp.add(term + 3),
                *cp.add(term + 3),
                &trig[*ip.add(term + 3) as usize],
            );
            acc0 = accumulate4_sse41(
                acc0,
                *sp.add(term + 4),
                *cp.add(term + 4),
                &trig[*ip.add(term + 4) as usize],
            );
            acc1 = accumulate4_sse41(
                acc1,
                *sp.add(term + 5),
                *cp.add(term + 5),
                &trig[*ip.add(term + 5) as usize],
            );
            acc2 = accumulate4_sse41(
                acc2,
                *sp.add(term + 6),
                *cp.add(term + 6),
                &trig[*ip.add(term + 6) as usize],
            );
            acc3 = accumulate4_sse41(
                acc3,
                *sp.add(term + 7),
                *cp.add(term + 7),
                &trig[*ip.add(term + 7) as usize],
            );
            term += 8;
        }
        while term + 4 <= count {
            acc0 = accumulate4_sse41(
                acc0,
                *sp.add(term),
                *cp.add(term),
                &trig[*ip.add(term) as usize],
            );
            acc1 = accumulate4_sse41(
                acc1,
                *sp.add(term + 1),
                *cp.add(term + 1),
                &trig[*ip.add(term + 1) as usize],
            );
            acc2 = accumulate4_sse41(
                acc2,
                *sp.add(term + 2),
                *cp.add(term + 2),
                &trig[*ip.add(term + 2) as usize],
            );
            acc3 = accumulate4_sse41(
                acc3,
                *sp.add(term + 3),
                *cp.add(term + 3),
                &trig[*ip.add(term + 3) as usize],
            );
            term += 4;
        }
        let remaining = count - term;
        if remaining > 0 {
            acc0 = accumulate4_sse41(
                acc0,
                *sp.add(term),
                *cp.add(term),
                &trig[*ip.add(term) as usize],
            );
        }
        if remaining > 1 {
            acc1 = accumulate4_sse41(
                acc1,
                *sp.add(term + 1),
                *cp.add(term + 1),
                &trig[*ip.add(term + 1) as usize],
            );
        }
        if remaining > 2 {
            acc2 = accumulate4_sse41(
                acc2,
                *sp.add(term + 2),
                *cp.add(term + 2),
                &trig[*ip.add(term + 2) as usize],
            );
        }
        let lo = _mm_add_pd(_mm_add_pd(acc0.0, acc1.0), _mm_add_pd(acc2.0, acc3.0));
        let hi = _mm_add_pd(_mm_add_pd(acc0.1, acc1.1), _mm_add_pd(acc2.1, acc3.1));
        let mut out = [0.0_f64; 4];
        _mm_storeu_pd(out.as_mut_ptr(), lo);
        _mm_storeu_pd(out.as_mut_ptr().add(2), hi);
        out
    }
}

/// Sums a shared linear term bank for four dates in one SSE4.1 term pass from
/// interleaved `[S, C]` pairs.
#[target_feature(enable = "sse4.1")]
unsafe fn sum_terms_4dates_sse41_pairs(
    pairs: &[f64],
    index: &[u16],
    trig: &[FourDateTrig],
) -> [f64; 4] {
    // SAFETY: `sse4.1` is guaranteed by this function's contract; the safe
    // wrapper checked the pair and index lengths, every loop condition keeps
    // the loads inside the slices, and indexing `trig` bounds-checks each
    // argument index.
    unsafe {
        let count = index.len();
        let pp = pairs.as_ptr();
        let ip = index.as_ptr();
        let zero = _mm_setzero_pd();
        let mut acc0 = (zero, zero);
        let mut acc1 = (zero, zero);
        let mut acc2 = (zero, zero);
        let mut acc3 = (zero, zero);
        const PREFETCH_TERMS: usize = 48;
        let prefetch_end = PREFETCH_TERMS.min(count);
        for ahead in 0..prefetch_end {
            let row = &trig[*ip.add(ahead) as usize];
            _mm_prefetch(row.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
        }
        let mut term = 0;
        while term + 8 <= count {
            let ahead = term + PREFETCH_TERMS;
            if ahead + 7 < count {
                let row0 = &trig[*ip.add(ahead) as usize];
                let row1 = &trig[*ip.add(ahead + 1) as usize];
                let row2 = &trig[*ip.add(ahead + 2) as usize];
                let row3 = &trig[*ip.add(ahead + 3) as usize];
                let row4 = &trig[*ip.add(ahead + 4) as usize];
                let row5 = &trig[*ip.add(ahead + 5) as usize];
                let row6 = &trig[*ip.add(ahead + 6) as usize];
                let row7 = &trig[*ip.add(ahead + 7) as usize];
                _mm_prefetch(row0.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row1.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row2.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row3.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row4.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row5.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row6.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
                _mm_prefetch(row7.values.as_ptr().cast::<i8>(), _MM_HINT_T0);
            }
            acc0 = accumulate4_sse41(
                acc0,
                *pp.add(term * 2),
                *pp.add(term * 2 + 1),
                &trig[*ip.add(term) as usize],
            );
            acc1 = accumulate4_sse41(
                acc1,
                *pp.add((term + 1) * 2),
                *pp.add((term + 1) * 2 + 1),
                &trig[*ip.add(term + 1) as usize],
            );
            acc2 = accumulate4_sse41(
                acc2,
                *pp.add((term + 2) * 2),
                *pp.add((term + 2) * 2 + 1),
                &trig[*ip.add(term + 2) as usize],
            );
            acc3 = accumulate4_sse41(
                acc3,
                *pp.add((term + 3) * 2),
                *pp.add((term + 3) * 2 + 1),
                &trig[*ip.add(term + 3) as usize],
            );
            acc0 = accumulate4_sse41(
                acc0,
                *pp.add((term + 4) * 2),
                *pp.add((term + 4) * 2 + 1),
                &trig[*ip.add(term + 4) as usize],
            );
            acc1 = accumulate4_sse41(
                acc1,
                *pp.add((term + 5) * 2),
                *pp.add((term + 5) * 2 + 1),
                &trig[*ip.add(term + 5) as usize],
            );
            acc2 = accumulate4_sse41(
                acc2,
                *pp.add((term + 6) * 2),
                *pp.add((term + 6) * 2 + 1),
                &trig[*ip.add(term + 6) as usize],
            );
            acc3 = accumulate4_sse41(
                acc3,
                *pp.add((term + 7) * 2),
                *pp.add((term + 7) * 2 + 1),
                &trig[*ip.add(term + 7) as usize],
            );
            term += 8;
        }
        while term + 4 <= count {
            acc0 = accumulate4_sse41(
                acc0,
                *pp.add(term * 2),
                *pp.add(term * 2 + 1),
                &trig[*ip.add(term) as usize],
            );
            acc1 = accumulate4_sse41(
                acc1,
                *pp.add((term + 1) * 2),
                *pp.add((term + 1) * 2 + 1),
                &trig[*ip.add(term + 1) as usize],
            );
            acc2 = accumulate4_sse41(
                acc2,
                *pp.add((term + 2) * 2),
                *pp.add((term + 2) * 2 + 1),
                &trig[*ip.add(term + 2) as usize],
            );
            acc3 = accumulate4_sse41(
                acc3,
                *pp.add((term + 3) * 2),
                *pp.add((term + 3) * 2 + 1),
                &trig[*ip.add(term + 3) as usize],
            );
            term += 4;
        }
        let remaining = count - term;
        if remaining > 0 {
            acc0 = accumulate4_sse41(
                acc0,
                *pp.add(term * 2),
                *pp.add(term * 2 + 1),
                &trig[*ip.add(term) as usize],
            );
        }
        if remaining > 1 {
            acc1 = accumulate4_sse41(
                acc1,
                *pp.add((term + 1) * 2),
                *pp.add((term + 1) * 2 + 1),
                &trig[*ip.add(term + 1) as usize],
            );
        }
        if remaining > 2 {
            acc2 = accumulate4_sse41(
                acc2,
                *pp.add((term + 2) * 2),
                *pp.add((term + 2) * 2 + 1),
                &trig[*ip.add(term + 2) as usize],
            );
        }
        let lo = _mm_add_pd(_mm_add_pd(acc0.0, acc1.0), _mm_add_pd(acc2.0, acc3.0));
        let hi = _mm_add_pd(_mm_add_pd(acc0.1, acc1.1), _mm_add_pd(acc2.1, acc3.1));
        let mut out = [0.0_f64; 4];
        _mm_storeu_pd(out.as_mut_ptr(), lo);
        _mm_storeu_pd(out.as_mut_ptr().add(2), hi);
        out
    }
}

/// Runs the four-date term sum with `strategy`, or returns `None` when the
/// strategy is not a SIMD kernel this CPU can run.
pub(super) fn sum_terms_4dates(
    strategy: Strategy,
    sine: &[f64],
    cosine: &[f64],
    index: &[u32],
    trig: &[FourDateTrig],
) -> Option<[f64; 4]> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `avx2` is available, confirmed above, and the safe wrapper
            // in `KernelSet::sum_terms_4dates` checked the plane lengths.
            Some(unsafe { sum_terms_4dates_avx2(sine, cosine, index, trig) })
        }
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `sse4.1` is available, confirmed above, and the safe
            // wrapper checked the plane lengths.
            Some(unsafe { sum_terms_4dates_sse41(sine, cosine, index, trig) })
        }
        _ => None,
    }
}

/// Runs the four-date term sum with `u16` indices and `strategy`, or returns
/// `None` when the strategy is not a SIMD kernel this CPU can run.
pub(super) fn sum_terms_4dates_u16(
    strategy: Strategy,
    sine: &[f64],
    cosine: &[f64],
    index: &[u16],
    trig: &[FourDateTrig],
) -> Option<[f64; 4]> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `avx2` is available, confirmed above, and the safe wrapper
            // in `KernelSet::sum_terms_4dates_u16` checked the plane lengths.
            Some(unsafe { sum_terms_4dates_avx2_u16(sine, cosine, index, trig) })
        }
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `sse4.1` is available, confirmed above, and the safe
            // wrapper checked the plane lengths.
            Some(unsafe { sum_terms_4dates_sse41_u16(sine, cosine, index, trig) })
        }
        _ => None,
    }
}

/// Runs the four-date term sum over interleaved `[S, C]` pairs with `strategy`,
/// or returns `None` when the strategy is not a SIMD kernel this CPU can run.
pub(super) fn sum_terms_4dates_pairs(
    strategy: Strategy,
    pairs: &[f64],
    index: &[u16],
    trig: &[FourDateTrig],
) -> Option<[f64; 4]> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `avx2` is available, confirmed above, and the safe wrapper
            // in `KernelSet::sum_terms_4dates_pairs` checked the plane lengths.
            Some(unsafe { sum_terms_4dates_avx2_pairs(pairs, index, trig) })
        }
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `sse4.1` is available, confirmed above, and the safe
            // wrapper checked the plane lengths.
            Some(unsafe { sum_terms_4dates_sse41_pairs(pairs, index, trig) })
        }
        _ => None,
    }
}

// ------------------------------------------------------ single-date term sums

/// Panics when a term's argument index does not address the `trig` table.
#[cold]
#[inline(never)]
fn index_out_of_bounds() -> ! {
    panic!("argument index does not address the trig table");
}

/// Panics if any `u16` index does not address a table of `len` arguments.
///
/// SIMD kernels validate the whole index plane once with a vector maximum
/// instead of branching on every term; `u16` indices always fit when the table
/// has 65,536 or more rows.
#[inline(never)]
#[target_feature(enable = "avx2")]
unsafe fn validate_indices_u16_avx2(index: &[u16], len: usize) {
    if index.is_empty() || len >= 1 << 16 {
        return;
    }
    // SAFETY: `avx2` is guaranteed by this function's contract; the vector loop
    // only reads full 16-lane chunks inside `index` and the tail is scalar.
    unsafe {
        let count = index.len();
        let ptr = index.as_ptr();
        let mut at = 0;
        let mut vmax = _mm256_setzero_si256();
        while at + 16 <= count {
            let v = _mm256_loadu_si256(ptr.add(at).cast::<__m256i>());
            vmax = _mm256_max_epu16(vmax, v);
            at += 16;
        }
        let mut lanes = [0_u16; 16];
        _mm256_storeu_si256(lanes.as_mut_ptr().cast::<__m256i>(), vmax);
        let mut max = 0_u16;
        for &value in &lanes {
            if value > max {
                max = value;
            }
        }
        while at < count {
            let value = *ptr.add(at);
            if value > max {
                max = value;
            }
            at += 1;
        }
        if usize::from(max) >= len {
            index_out_of_bounds();
        }
    }
}

/// Panics if any `u16` index does not address a table of `len` arguments.
#[inline(never)]
#[target_feature(enable = "sse4.1")]
unsafe fn validate_indices_u16_sse41(index: &[u16], len: usize) {
    if index.is_empty() || len >= 1 << 16 {
        return;
    }
    // SAFETY: `sse4.1` is guaranteed by this function's contract; the vector
    // loop only reads full 8-lane chunks inside `index` and the tail is scalar.
    unsafe {
        let count = index.len();
        let ptr = index.as_ptr();
        let mut at = 0;
        let mut vmax = _mm_setzero_si128();
        while at + 8 <= count {
            let v = _mm_loadu_si128(ptr.add(at).cast::<__m128i>());
            vmax = _mm_max_epu16(vmax, v);
            at += 8;
        }
        let mut lanes = [0_u16; 8];
        _mm_storeu_si128(lanes.as_mut_ptr().cast::<__m128i>(), vmax);
        let mut max = 0_u16;
        for &value in &lanes {
            if value > max {
                max = value;
            }
        }
        while at < count {
            let value = *ptr.add(at);
            if value > max {
                max = value;
            }
            at += 1;
        }
        if usize::from(max) >= len {
            index_out_of_bounds();
        }
    }
}

/// Loads four interleaved `(sin, cos)` pairs into separate vectors.
///
/// `trig` points at the first `f64` of a `[[f64; 2]]` table whose entries
/// `i0..=i3` have been checked against the table length.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn trig4_avx2(
    trig: *const f64,
    i0: usize,
    i1: usize,
    i2: usize,
    i3: usize,
) -> (__m256d, __m256d) {
    // SAFETY: `avx2` is guaranteed by this function's contract and every index
    // addresses a 16-byte `(sin, cos)` row of the table.
    unsafe {
        let p0 = _mm_loadu_pd(trig.add(i0 * 2));
        let p1 = _mm_loadu_pd(trig.add(i1 * 2));
        let p2 = _mm_loadu_pd(trig.add(i2 * 2));
        let p3 = _mm_loadu_pd(trig.add(i3 * 2));
        let sin_lo = _mm_unpacklo_pd(p0, p1);
        let sin_hi = _mm_unpacklo_pd(p2, p3);
        let cos_lo = _mm_unpackhi_pd(p0, p1);
        let cos_hi = _mm_unpackhi_pd(p2, p3);
        let sin = _mm256_insertf128_pd(_mm256_castpd128_pd256(sin_lo), sin_hi, 1);
        let cos = _mm256_insertf128_pd(_mm256_castpd128_pd256(cos_lo), cos_hi, 1);
        (sin, cos)
    }
}

/// Loads two interleaved `(sin, cos)` pairs into separate vectors.
#[inline]
#[target_feature(enable = "sse4.1")]
unsafe fn trig2_sse41(trig: *const f64, i0: usize, i1: usize) -> (__m128d, __m128d) {
    // SAFETY: `sse4.1` is guaranteed by this function's contract and every index
    // addresses a 16-byte `(sin, cos)` row of the table.
    unsafe {
        let p0 = _mm_loadu_pd(trig.add(i0 * 2));
        let p1 = _mm_loadu_pd(trig.add(i1 * 2));
        (_mm_unpacklo_pd(p0, p1), _mm_unpackhi_pd(p0, p1))
    }
}

/// Adds one vector of four terms to a single-date accumulator without fusing.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn accumulate4_1date_avx2(
    acc: __m256d,
    s: __m256d,
    c: __m256d,
    sin: __m256d,
    cos: __m256d,
) -> __m256d {
    // SAFETY: `avx2` is guaranteed by the caller's contract.
    unsafe {
        let term = _mm256_add_pd(_mm256_mul_pd(s, sin), _mm256_mul_pd(c, cos));
        _mm256_add_pd(acc, term)
    }
}

/// Adds one vector of four terms to a single-date accumulator without fusing.
#[inline]
#[target_feature(enable = "sse4.1")]
unsafe fn accumulate2_1date_sse41(
    acc: __m128d,
    s: __m128d,
    c: __m128d,
    sin: __m128d,
    cos: __m128d,
) -> __m128d {
    // SAFETY: `sse4.1` is guaranteed by the caller's contract.
    unsafe {
        let term = _mm_add_pd(_mm_mul_pd(s, sin), _mm_mul_pd(c, cos));
        _mm_add_pd(acc, term)
    }
}

/// Single-date sum from separate `S`/`C` `f64` planes with `u16` indices.
#[target_feature(enable = "avx2")]
unsafe fn sum_terms_1date_avx2_u16<const CHECK: bool>(
    sine: &[f64],
    cosine: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> f64 {
    // SAFETY: `avx2` is guaranteed by this function's contract; the safe wrapper
    // checked the plane lengths, the loop keeps every plane load inside them,
    // and each trig access is bounds-checked before the raw load.
    unsafe {
        let count = sine.len();
        let sp = sine.as_ptr();
        let cp = cosine.as_ptr();
        let ip = index.as_ptr();
        let trigp = trig.as_ptr().cast::<f64>();
        let tlen = trig.len();
        if CHECK {
            validate_indices_u16_avx2(index, tlen);
        }
        let mut acc = _mm256_setzero_pd();
        let mut term = 0;
        while term + 4 <= count {
            let i0 = *ip.add(term) as usize;
            let i1 = *ip.add(term + 1) as usize;
            let i2 = *ip.add(term + 2) as usize;
            let i3 = *ip.add(term + 3) as usize;
            let (sin, cos) = trig4_avx2(trigp, i0, i1, i2, i3);
            let s = _mm256_loadu_pd(sp.add(term));
            let c = _mm256_loadu_pd(cp.add(term));
            acc = accumulate4_1date_avx2(acc, s, c, sin, cos);
            term += 4;
        }
        let mut lanes = [0.0_f64; 4];
        _mm256_storeu_pd(lanes.as_mut_ptr(), acc);
        let mut lane = 0;
        while term < count {
            let i = *ip.add(term) as usize;
            if i >= tlen {
                index_out_of_bounds();
            }
            let sc = trig[i];
            lanes[lane] += sine[term] * sc[0] + cosine[term] * sc[1];
            term += 1;
            lane += 1;
        }
        (lanes[0] + lanes[1]) + (lanes[2] + lanes[3])
    }
}

/// Single-date sum from separate `S`/`C` `f64` planes with `u16` indices.
#[target_feature(enable = "sse4.1")]
unsafe fn sum_terms_1date_sse41_u16<const CHECK: bool>(
    sine: &[f64],
    cosine: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> f64 {
    // SAFETY: `sse4.1` is guaranteed by this function's contract; the safe
    // wrapper checked the plane lengths, the loop keeps every plane load inside
    // them, and each trig access is bounds-checked before the raw load.
    unsafe {
        let count = sine.len();
        let sp = sine.as_ptr();
        let cp = cosine.as_ptr();
        let ip = index.as_ptr();
        let trigp = trig.as_ptr().cast::<f64>();
        let tlen = trig.len();
        if CHECK {
            validate_indices_u16_sse41(index, tlen);
        }
        let mut acc01 = _mm_setzero_pd();
        let mut acc23 = _mm_setzero_pd();
        let mut term = 0;
        while term + 4 <= count {
            let i0 = *ip.add(term) as usize;
            let i1 = *ip.add(term + 1) as usize;
            let i2 = *ip.add(term + 2) as usize;
            let i3 = *ip.add(term + 3) as usize;
            let (sin01, cos01) = trig2_sse41(trigp, i0, i1);
            let (sin23, cos23) = trig2_sse41(trigp, i2, i3);
            let s01 = _mm_loadu_pd(sp.add(term));
            let c01 = _mm_loadu_pd(cp.add(term));
            let s23 = _mm_loadu_pd(sp.add(term + 2));
            let c23 = _mm_loadu_pd(cp.add(term + 2));
            acc01 = accumulate2_1date_sse41(acc01, s01, c01, sin01, cos01);
            acc23 = accumulate2_1date_sse41(acc23, s23, c23, sin23, cos23);
            term += 4;
        }
        let mut lanes = [0.0_f64; 4];
        _mm_storeu_pd(lanes.as_mut_ptr(), acc01);
        _mm_storeu_pd(lanes.as_mut_ptr().add(2), acc23);
        let mut lane = 0;
        while term < count {
            let i = *ip.add(term) as usize;
            if i >= tlen {
                index_out_of_bounds();
            }
            let sc = trig[i];
            lanes[lane] += sine[term] * sc[0] + cosine[term] * sc[1];
            term += 1;
            lane += 1;
        }
        (lanes[0] + lanes[1]) + (lanes[2] + lanes[3])
    }
}

/// Single-date sum from an interleaved `[S, C]` pair plane.
#[target_feature(enable = "avx2")]
unsafe fn sum_terms_1date_avx2_pairs<const CHECK: bool>(
    pairs: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> f64 {
    // SAFETY: `avx2` is guaranteed by this function's contract; the safe wrapper
    // checked the pair and index lengths, the loop keeps every plane load inside
    // them, and each trig access is bounds-checked before the raw load.
    unsafe {
        let count = index.len();
        let pp = pairs.as_ptr();
        let ip = index.as_ptr();
        let trigp = trig.as_ptr().cast::<f64>();
        let tlen = trig.len();
        if CHECK {
            validate_indices_u16_avx2(index, tlen);
        }
        let mut acc = _mm256_setzero_pd();
        let mut term = 0;
        while term + 4 <= count {
            let i0 = *ip.add(term) as usize;
            let i1 = *ip.add(term + 1) as usize;
            let i2 = *ip.add(term + 2) as usize;
            let i3 = *ip.add(term + 3) as usize;
            // Keep the interleaved `[S, C]` layout and the interleaved trig
            // rows together: two lane-wise multiplies plus an adjacent-pair
            // horizontal add produce `S·sin + C·cos` per term with the same
            // rounding (and no FMA) as the scalar expression.
            let a = _mm256_loadu_pd(pp.add(term * 2));
            let b = _mm256_loadu_pd(pp.add(term * 2 + 4));
            let r0 = _mm_loadu_pd(trigp.add(i0 * 2));
            let r1 = _mm_loadu_pd(trigp.add(i1 * 2));
            let r2 = _mm_loadu_pd(trigp.add(i2 * 2));
            let r3 = _mm_loadu_pd(trigp.add(i3 * 2));
            let t01 = _mm256_insertf128_pd(_mm256_castpd128_pd256(r0), r1, 1);
            let t23 = _mm256_insertf128_pd(_mm256_castpd128_pd256(r2), r3, 1);
            let p01 = _mm256_mul_pd(a, t01);
            let p23 = _mm256_mul_pd(b, t23);
            // `_mm256_hadd_pd` yields `[t0, t2, t1, t3]`; permute to term
            // order before adding into the four-lane accumulator.
            let terms = _mm256_permute4x64_pd(_mm256_hadd_pd(p01, p23), 0xD8);
            acc = _mm256_add_pd(acc, terms);
            term += 4;
        }
        let mut lanes = [0.0_f64; 4];
        _mm256_storeu_pd(lanes.as_mut_ptr(), acc);
        let mut lane = 0;
        while term < count {
            let i = *ip.add(term) as usize;
            if i >= tlen {
                index_out_of_bounds();
            }
            let sc = trig[i];
            lanes[lane] += pairs[term * 2] * sc[0] + pairs[term * 2 + 1] * sc[1];
            term += 1;
            lane += 1;
        }
        (lanes[0] + lanes[1]) + (lanes[2] + lanes[3])
    }
}

/// Single-date sum from an interleaved `[S, C]` pair plane.
#[target_feature(enable = "sse4.1")]
unsafe fn sum_terms_1date_sse41_pairs<const CHECK: bool>(
    pairs: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> f64 {
    // SAFETY: `sse4.1` is guaranteed by this function's contract; the safe
    // wrapper checked the pair and index lengths, the loop keeps every plane
    // load inside them, and each trig access is bounds-checked before the raw
    // load.
    unsafe {
        let count = index.len();
        let pp = pairs.as_ptr();
        let ip = index.as_ptr();
        let trigp = trig.as_ptr().cast::<f64>();
        let tlen = trig.len();
        if CHECK {
            validate_indices_u16_sse41(index, tlen);
        }
        let mut acc01 = _mm_setzero_pd();
        let mut acc23 = _mm_setzero_pd();
        let mut term = 0;
        while term + 4 <= count {
            let i0 = *ip.add(term) as usize;
            let i1 = *ip.add(term + 1) as usize;
            let i2 = *ip.add(term + 2) as usize;
            let i3 = *ip.add(term + 3) as usize;
            // Interleaved `[S, C]` pairs times interleaved trig rows: each
            // adjacent-pair horizontal add is the scalar `S·sin + C·cos` with
            // the same rounding and no FMA.
            let a01 = _mm_loadu_pd(pp.add(term * 2));
            let b01 = _mm_loadu_pd(pp.add(term * 2 + 2));
            let a23 = _mm_loadu_pd(pp.add(term * 2 + 4));
            let b23 = _mm_loadu_pd(pp.add(term * 2 + 6));
            let r0 = _mm_loadu_pd(trigp.add(i0 * 2));
            let r1 = _mm_loadu_pd(trigp.add(i1 * 2));
            let r2 = _mm_loadu_pd(trigp.add(i2 * 2));
            let r3 = _mm_loadu_pd(trigp.add(i3 * 2));
            let t01 = _mm_hadd_pd(_mm_mul_pd(a01, r0), _mm_mul_pd(b01, r1));
            let t23 = _mm_hadd_pd(_mm_mul_pd(a23, r2), _mm_mul_pd(b23, r3));
            acc01 = _mm_add_pd(acc01, t01);
            acc23 = _mm_add_pd(acc23, t23);
            term += 4;
        }
        let mut lanes = [0.0_f64; 4];
        _mm_storeu_pd(lanes.as_mut_ptr(), acc01);
        _mm_storeu_pd(lanes.as_mut_ptr().add(2), acc23);
        let mut lane = 0;
        while term < count {
            let i = *ip.add(term) as usize;
            if i >= tlen {
                index_out_of_bounds();
            }
            let sc = trig[i];
            lanes[lane] += pairs[term * 2] * sc[0] + pairs[term * 2 + 1] * sc[1];
            term += 1;
            lane += 1;
        }
        (lanes[0] + lanes[1]) + (lanes[2] + lanes[3])
    }
}

/// Single-date sine-only sum (`ZERO_C` bank).
#[target_feature(enable = "avx2")]
unsafe fn sum_terms_1date_avx2_sine<const CHECK: bool>(
    sine: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> f64 {
    // SAFETY: `avx2` is guaranteed by this function's contract; the safe wrapper
    // checked the plane lengths, the loop keeps every plane load inside them,
    // and each trig access is bounds-checked before the raw load.
    unsafe {
        let count = sine.len();
        let sp = sine.as_ptr();
        let ip = index.as_ptr();
        let trigp = trig.as_ptr().cast::<f64>();
        let tlen = trig.len();
        if CHECK {
            validate_indices_u16_avx2(index, tlen);
        }
        let mut acc = _mm256_setzero_pd();
        let mut term = 0;
        while term + 4 <= count {
            let i0 = *ip.add(term) as usize;
            let i1 = *ip.add(term + 1) as usize;
            let i2 = *ip.add(term + 2) as usize;
            let i3 = *ip.add(term + 3) as usize;
            let (sin, _) = trig4_avx2(trigp, i0, i1, i2, i3);
            let s = _mm256_loadu_pd(sp.add(term));
            acc = _mm256_add_pd(acc, _mm256_mul_pd(s, sin));
            term += 4;
        }
        let mut lanes = [0.0_f64; 4];
        _mm256_storeu_pd(lanes.as_mut_ptr(), acc);
        let mut lane = 0;
        while term < count {
            let i = *ip.add(term) as usize;
            if i >= tlen {
                index_out_of_bounds();
            }
            lanes[lane] += sine[term] * trig[i][0];
            term += 1;
            lane += 1;
        }
        (lanes[0] + lanes[1]) + (lanes[2] + lanes[3])
    }
}

/// Single-date sine-only sum (`ZERO_C` bank).
#[target_feature(enable = "sse4.1")]
unsafe fn sum_terms_1date_sse41_sine<const CHECK: bool>(
    sine: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> f64 {
    // SAFETY: `sse4.1` is guaranteed by this function's contract; the safe
    // wrapper checked the plane lengths, the loop keeps every plane load inside
    // them, and each trig access is bounds-checked before the raw load.
    unsafe {
        let count = sine.len();
        let sp = sine.as_ptr();
        let ip = index.as_ptr();
        let trigp = trig.as_ptr().cast::<f64>();
        let tlen = trig.len();
        if CHECK {
            validate_indices_u16_sse41(index, tlen);
        }
        let mut acc01 = _mm_setzero_pd();
        let mut acc23 = _mm_setzero_pd();
        let mut term = 0;
        while term + 4 <= count {
            let i0 = *ip.add(term) as usize;
            let i1 = *ip.add(term + 1) as usize;
            let i2 = *ip.add(term + 2) as usize;
            let i3 = *ip.add(term + 3) as usize;
            let (sin01, _) = trig2_sse41(trigp, i0, i1);
            let (sin23, _) = trig2_sse41(trigp, i2, i3);
            let s01 = _mm_loadu_pd(sp.add(term));
            let s23 = _mm_loadu_pd(sp.add(term + 2));
            acc01 = _mm_add_pd(acc01, _mm_mul_pd(s01, sin01));
            acc23 = _mm_add_pd(acc23, _mm_mul_pd(s23, sin23));
            term += 4;
        }
        let mut lanes = [0.0_f64; 4];
        _mm_storeu_pd(lanes.as_mut_ptr(), acc01);
        _mm_storeu_pd(lanes.as_mut_ptr().add(2), acc23);
        let mut lane = 0;
        while term < count {
            let i = *ip.add(term) as usize;
            if i >= tlen {
                index_out_of_bounds();
            }
            lanes[lane] += sine[term] * trig[i][0];
            term += 1;
            lane += 1;
        }
        (lanes[0] + lanes[1]) + (lanes[2] + lanes[3])
    }
}

/// Single-date cosine-only sum (`ZERO_S` bank).
#[target_feature(enable = "avx2")]
unsafe fn sum_terms_1date_avx2_cosine<const CHECK: bool>(
    cosine: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> f64 {
    // SAFETY: `avx2` is guaranteed by this function's contract; the safe wrapper
    // checked the plane lengths, the loop keeps every plane load inside them,
    // and each trig access is bounds-checked before the raw load.
    unsafe {
        let count = cosine.len();
        let cp = cosine.as_ptr();
        let ip = index.as_ptr();
        let trigp = trig.as_ptr().cast::<f64>();
        let tlen = trig.len();
        if CHECK {
            validate_indices_u16_avx2(index, tlen);
        }
        let mut acc = _mm256_setzero_pd();
        let mut term = 0;
        while term + 4 <= count {
            let i0 = *ip.add(term) as usize;
            let i1 = *ip.add(term + 1) as usize;
            let i2 = *ip.add(term + 2) as usize;
            let i3 = *ip.add(term + 3) as usize;
            let (_, cos) = trig4_avx2(trigp, i0, i1, i2, i3);
            let c = _mm256_loadu_pd(cp.add(term));
            acc = _mm256_add_pd(acc, _mm256_mul_pd(c, cos));
            term += 4;
        }
        let mut lanes = [0.0_f64; 4];
        _mm256_storeu_pd(lanes.as_mut_ptr(), acc);
        let mut lane = 0;
        while term < count {
            let i = *ip.add(term) as usize;
            if i >= tlen {
                index_out_of_bounds();
            }
            lanes[lane] += cosine[term] * trig[i][1];
            term += 1;
            lane += 1;
        }
        (lanes[0] + lanes[1]) + (lanes[2] + lanes[3])
    }
}

/// Single-date cosine-only sum (`ZERO_S` bank).
#[target_feature(enable = "sse4.1")]
unsafe fn sum_terms_1date_sse41_cosine<const CHECK: bool>(
    cosine: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> f64 {
    // SAFETY: `sse4.1` is guaranteed by this function's contract; the safe
    // wrapper checked the plane lengths, the loop keeps every plane load inside
    // them, and each trig access is bounds-checked before the raw load.
    unsafe {
        let count = cosine.len();
        let cp = cosine.as_ptr();
        let ip = index.as_ptr();
        let trigp = trig.as_ptr().cast::<f64>();
        let tlen = trig.len();
        if CHECK {
            validate_indices_u16_sse41(index, tlen);
        }
        let mut acc01 = _mm_setzero_pd();
        let mut acc23 = _mm_setzero_pd();
        let mut term = 0;
        while term + 4 <= count {
            let i0 = *ip.add(term) as usize;
            let i1 = *ip.add(term + 1) as usize;
            let i2 = *ip.add(term + 2) as usize;
            let i3 = *ip.add(term + 3) as usize;
            let (_, cos01) = trig2_sse41(trigp, i0, i1);
            let (_, cos23) = trig2_sse41(trigp, i2, i3);
            let c01 = _mm_loadu_pd(cp.add(term));
            let c23 = _mm_loadu_pd(cp.add(term + 2));
            acc01 = _mm_add_pd(acc01, _mm_mul_pd(c01, cos01));
            acc23 = _mm_add_pd(acc23, _mm_mul_pd(c23, cos23));
            term += 4;
        }
        let mut lanes = [0.0_f64; 4];
        _mm_storeu_pd(lanes.as_mut_ptr(), acc01);
        _mm_storeu_pd(lanes.as_mut_ptr().add(2), acc23);
        let mut lane = 0;
        while term < count {
            let i = *ip.add(term) as usize;
            if i >= tlen {
                index_out_of_bounds();
            }
            lanes[lane] += cosine[term] * trig[i][1];
            term += 1;
            lane += 1;
        }
        (lanes[0] + lanes[1]) + (lanes[2] + lanes[3])
    }
}

/// Runs the single-date separate-plane term sum with `strategy`.
pub(super) fn sum_terms_1date_u16(
    strategy: Strategy,
    sine: &[f64],
    cosine: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> Option<f64> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `avx2` is available, confirmed above, and the safe wrapper
            // in `KernelSet::sum_terms_1date_u16` checked the plane lengths.
            Some(unsafe { sum_terms_1date_avx2_u16::<true>(sine, cosine, index, trig) })
        }
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `sse4.1` is available, confirmed above, and the safe
            // wrapper checked the plane lengths.
            Some(unsafe { sum_terms_1date_sse41_u16::<true>(sine, cosine, index, trig) })
        }
        _ => None,
    }
}

/// Runs the single-date pair-plane term sum with `strategy`.
pub(super) fn sum_terms_1date_pairs(
    strategy: Strategy,
    pairs: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> Option<f64> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `avx2` is available, confirmed above, and the safe wrapper
            // in `KernelSet::sum_terms_1date_pairs` checked the plane lengths.
            Some(unsafe { sum_terms_1date_avx2_pairs::<true>(pairs, index, trig) })
        }
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `sse4.1` is available, confirmed above, and the safe
            // wrapper checked the plane lengths.
            Some(unsafe { sum_terms_1date_sse41_pairs::<true>(pairs, index, trig) })
        }
        _ => None,
    }
}

/// Runs the single-date sine-only term sum with `strategy`.
pub(super) fn sum_terms_1date_sine(
    strategy: Strategy,
    sine: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> Option<f64> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `avx2` is available, confirmed above, and the safe wrapper
            // in `KernelSet::sum_terms_1date_sine` checked the plane lengths.
            Some(unsafe { sum_terms_1date_avx2_sine::<true>(sine, index, trig) })
        }
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `sse4.1` is available, confirmed above, and the safe
            // wrapper checked the plane lengths.
            Some(unsafe { sum_terms_1date_sse41_sine::<true>(sine, index, trig) })
        }
        _ => None,
    }
}

/// Runs the single-date cosine-only term sum with `strategy`.
pub(super) fn sum_terms_1date_cosine(
    strategy: Strategy,
    cosine: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> Option<f64> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `avx2` is available, confirmed above, and the safe wrapper
            // in `KernelSet::sum_terms_1date_cosine` checked the plane lengths.
            Some(unsafe { sum_terms_1date_avx2_cosine::<true>(cosine, index, trig) })
        }
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `sse4.1` is available, confirmed above, and the safe
            // wrapper checked the plane lengths.
            Some(unsafe { sum_terms_1date_sse41_cosine::<true>(cosine, index, trig) })
        }
        _ => None,
    }
}

/// Runs the prevalidated single-date separate-plane term sum with `strategy`.
///
/// The caller (`KernelSet::sum_terms_1date_u16_prevalidated`) checked that the
/// index plane was validated and that `trig` is at least as long as the
/// validated table length, so the kernel skips its whole-plane index scan.
pub(super) fn sum_terms_1date_u16_prevalidated(
    strategy: Strategy,
    sine: &[f64],
    cosine: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> Option<f64> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `avx2` is available, confirmed above; the safe wrapper
            // checked the plane lengths and the prevalidated token guarantees
            // every index is below `trig.len()`.
            Some(unsafe { sum_terms_1date_avx2_u16::<false>(sine, cosine, index, trig) })
        }
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `sse4.1` is available, confirmed above; the safe wrapper
            // checked the plane lengths and the prevalidated token guarantees
            // every index is below `trig.len()`.
            Some(unsafe { sum_terms_1date_sse41_u16::<false>(sine, cosine, index, trig) })
        }
        _ => None,
    }
}

/// Runs the prevalidated single-date pair-plane term sum with `strategy`.
pub(super) fn sum_terms_1date_pairs_prevalidated(
    strategy: Strategy,
    pairs: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> Option<f64> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `avx2` is available, confirmed above; the safe wrapper
            // checked the pair/index lengths and the prevalidated token
            // guarantees every index is below `trig.len()`.
            Some(unsafe { sum_terms_1date_avx2_pairs::<false>(pairs, index, trig) })
        }
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `sse4.1` is available, confirmed above; the safe wrapper
            // checked the pair/index lengths and the prevalidated token
            // guarantees every index is below `trig.len()`.
            Some(unsafe { sum_terms_1date_sse41_pairs::<false>(pairs, index, trig) })
        }
        _ => None,
    }
}

/// Runs the prevalidated single-date sine-only term sum with `strategy`.
pub(super) fn sum_terms_1date_sine_prevalidated(
    strategy: Strategy,
    sine: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> Option<f64> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `avx2` is available, confirmed above; the safe wrapper
            // checked the plane lengths and the prevalidated token guarantees
            // every index is below `trig.len()`.
            Some(unsafe { sum_terms_1date_avx2_sine::<false>(sine, index, trig) })
        }
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `sse4.1` is available, confirmed above; the safe wrapper
            // checked the plane lengths and the prevalidated token guarantees
            // every index is below `trig.len()`.
            Some(unsafe { sum_terms_1date_sse41_sine::<false>(sine, index, trig) })
        }
        _ => None,
    }
}

/// Runs the prevalidated single-date cosine-only term sum with `strategy`.
pub(super) fn sum_terms_1date_cosine_prevalidated(
    strategy: Strategy,
    cosine: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> Option<f64> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `avx2` is available, confirmed above; the safe wrapper
            // checked the plane lengths and the prevalidated token guarantees
            // every index is below `trig.len()`.
            Some(unsafe { sum_terms_1date_avx2_cosine::<false>(cosine, index, trig) })
        }
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `sse4.1` is available, confirmed above; the safe wrapper
            // checked the plane lengths and the prevalidated token guarantees
            // every index is below `trig.len()`.
            Some(unsafe { sum_terms_1date_sse41_cosine::<false>(cosine, index, trig) })
        }
        _ => None,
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
        let has_phases = !bank.phases.is_empty();
        let phases = bank.phases.as_ptr().cast::<f64>();
        let multipliers = bank.multipliers.as_ptr().cast::<i16>();
        let zero = _mm256_setzero_pd();
        let mut value = zero;
        let mut rate = zero;
        let mut index = 0;
        while index + 16 <= count {
            let mut phase0 = if has_phases {
                _mm256_loadu_pd(phases.add(index))
            } else {
                zero
            };
            let mut phase1 = if has_phases {
                _mm256_loadu_pd(phases.add(index + 4))
            } else {
                zero
            };
            let mut phase2 = if has_phases {
                _mm256_loadu_pd(phases.add(index + 8))
            } else {
                zero
            };
            let mut phase3 = if has_phases {
                _mm256_loadu_pd(phases.add(index + 12))
            } else {
                zero
            };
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
            let mut phase = if has_phases {
                _mm256_loadu_pd(phases.add(index))
            } else {
                zero
            };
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
            let mut phase = if has_phases {
                crate::sincos::bank::phase_at(bank.phases, index)
            } else {
                0.0
            };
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

/// Converts two little-endian `i16` multipliers at `row` to two `f64`.
#[inline]
#[target_feature(enable = "sse4.1")]
unsafe fn multipliers2(row: *const i16) -> __m128d {
    // SAFETY: the caller guarantees `row` points at two readable `i16`.
    unsafe {
        let packed = _mm_cvtsi32_si128(core::ptr::read_unaligned(row.cast::<i32>()));
        _mm_cvtepi32_pd(_mm_cvtepi16_epi32(packed))
    }
}

/// `sum A*trig(phase0 + sum m*v)` and its rate, two terms at a time.
#[target_feature(enable = "sse4.1,fma")]
unsafe fn multi_arg_sse41<const COSINE: bool>(
    bank: &crate::sincos::bank::MultiArgBank<'_>,
    values: &[f64],
    value_rates: &[f64],
    amplitudes: &[f64],
) -> (f64, f64) {
    // SAFETY: `sse4.1` + `fma` are guaranteed by this function's contract. The
    // columns were checked by `MultiArgBank::is_consistent`, the loop keeps
    // every 2-lane load inside `count`, and all accesses are unaligned.
    unsafe {
        let count = bank.count;
        let has_phases = !bank.phases.is_empty();
        let phases = bank.phases.as_ptr().cast::<f64>();
        let multipliers = bank.multipliers.as_ptr().cast::<i16>();
        let zero = _mm_setzero_pd();
        let mut value = zero;
        let mut rate = zero;
        let mut index = 0;
        while index + 2 <= count {
            let mut phase = if has_phases {
                _mm_loadu_pd(phases.add(index))
            } else {
                zero
            };
            let mut phase_rate = zero;
            for argument in 0..bank.arg_count {
                let row = multipliers.add(argument * count + index);
                let m = multipliers2(row);
                phase = _mm_fmadd_pd(m, _mm_set1_pd(values[argument]), phase);
                phase_rate = _mm_fmadd_pd(m, _mm_set1_pd(value_rates[argument]), phase_rate);
            }
            let (sin, cos) = sse::sincos2_inner(phase);
            let gain = _mm_loadu_pd(amplitudes.as_ptr().add(index));
            let carrier = _mm_mul_pd(gain, phase_rate);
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
            let mut phase = if has_phases {
                crate::sincos::bank::phase_at(bank.phases, index)
            } else {
                0.0
            };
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
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `multi_arg_sse41` requires `sse4.1` + `fma`, confirmed
            // above; the column layout was validated by the safe wrapper.
            Some(unsafe {
                if bank.cosine {
                    multi_arg_sse41::<true>(bank, values, value_rates, amplitudes)
                } else {
                    multi_arg_sse41::<false>(bank, values, value_rates, amplitudes)
                }
            })
        }
        _ => None,
    }
}

// ------------------------------------------------- Polynomial-phase kernels

/// Evaluates four polynomial phases and their derivatives by Horner's rule.
///
/// Only one time vector is live, which leaves enough registers for the
/// inlined `sin`/`cos` coefficients without spilling.
#[target_feature(enable = "avx2,fma")]
unsafe fn poly_eval4(
    c0: __m256d,
    c1: __m256d,
    c2: __m256d,
    c3: __m256d,
    c4: __m256d,
    t: __m256d,
) -> (__m256d, __m256d) {
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract.
    unsafe {
        let mut phase = _mm256_fmadd_pd(c4, t, c3);
        let mut rate = c4;
        rate = _mm256_fmadd_pd(rate, t, phase);
        phase = _mm256_fmadd_pd(phase, t, c2);
        rate = _mm256_fmadd_pd(rate, t, phase);
        phase = _mm256_fmadd_pd(phase, t, c1);
        rate = _mm256_fmadd_pd(rate, t, phase);
        phase = _mm256_fmadd_pd(phase, t, c0);
        (phase, rate)
    }
}

/// Evaluates a polynomial-phase bank four terms at a time with AVX2 + FMA.
#[target_feature(enable = "avx2,fma")]
unsafe fn poly_avx2<const COSINE: bool>(
    bank: &crate::sincos::bank::PolyPhaseBank<'_>,
    t: f64,
    amplitudes: &[f64],
) -> (f64, f64) {
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract. The
    // bank layout was checked by the safe wrapper, every load stays inside
    // `count`, and all loads are unaligned.
    unsafe {
        let count = bank.count;
        if count == 0 {
            return (0.0, 0.0);
        }
        let c0p = bank.coefficients.as_ptr();
        let c1p = c0p.add(count);
        let c2p = c0p.add(2 * count);
        let c3p = c0p.add(3 * count);
        let c4p = c0p.add(4 * count);
        let amp = amplitudes.as_ptr();
        let tv = _mm256_set1_pd(t);
        let zero = _mm256_setzero_pd();
        let mut value = zero;
        let mut rate = zero;
        let mut index = 0;
        while index + 8 <= count {
            let (phase0, rate0) = poly_eval4(
                _mm256_loadu_pd(c0p.add(index)),
                _mm256_loadu_pd(c1p.add(index)),
                _mm256_loadu_pd(c2p.add(index)),
                _mm256_loadu_pd(c3p.add(index)),
                _mm256_loadu_pd(c4p.add(index)),
                tv,
            );
            let (phase1, rate1) = poly_eval4(
                _mm256_loadu_pd(c0p.add(index + 4)),
                _mm256_loadu_pd(c1p.add(index + 4)),
                _mm256_loadu_pd(c2p.add(index + 4)),
                _mm256_loadu_pd(c3p.add(index + 4)),
                _mm256_loadu_pd(c4p.add(index + 4)),
                tv,
            );
            let ((sin0, cos0), (sin1, cos1)) = sincos4_pair(phase0, phase1);
            let gain0 = _mm256_loadu_pd(amp.add(index));
            let gain1 = _mm256_loadu_pd(amp.add(index + 4));
            if COSINE {
                value = _mm256_fmadd_pd(gain0, cos0, value);
                value = _mm256_fmadd_pd(gain1, cos1, value);
                let carrier0 = _mm256_mul_pd(gain0, rate0);
                let carrier1 = _mm256_mul_pd(gain1, rate1);
                rate = _mm256_fnmadd_pd(carrier0, sin0, rate);
                rate = _mm256_fnmadd_pd(carrier1, sin1, rate);
            } else {
                value = _mm256_fmadd_pd(gain0, sin0, value);
                value = _mm256_fmadd_pd(gain1, sin1, value);
                let carrier0 = _mm256_mul_pd(gain0, rate0);
                let carrier1 = _mm256_mul_pd(gain1, rate1);
                rate = _mm256_fmadd_pd(carrier0, cos0, rate);
                rate = _mm256_fmadd_pd(carrier1, cos1, rate);
            }
            index += 8;
        }
        while index + 4 <= count {
            let (phase, phase_rate) = poly_eval4(
                _mm256_loadu_pd(c0p.add(index)),
                _mm256_loadu_pd(c1p.add(index)),
                _mm256_loadu_pd(c2p.add(index)),
                _mm256_loadu_pd(c3p.add(index)),
                _mm256_loadu_pd(c4p.add(index)),
                tv,
            );
            let (sin, cos) = sincos4(phase);
            let gain = _mm256_loadu_pd(amp.add(index));
            if COSINE {
                value = _mm256_fmadd_pd(gain, cos, value);
                let carrier = _mm256_mul_pd(gain, phase_rate);
                rate = _mm256_fnmadd_pd(carrier, sin, rate);
            } else {
                value = _mm256_fmadd_pd(gain, sin, value);
                let carrier = _mm256_mul_pd(gain, phase_rate);
                rate = _mm256_fmadd_pd(carrier, cos, rate);
            }
            index += 4;
        }
        let mut total = hsum4(value);
        let mut total_rate = hsum4(rate);
        while index < count {
            let t2 = t * t;
            let t3 = t2 * t;
            let t4 = t3 * t;
            let phase = *c0p.add(index)
                + *c1p.add(index) * t
                + *c2p.add(index) * t2
                + *c3p.add(index) * t3
                + *c4p.add(index) * t4;
            let phase_rate = *c1p.add(index)
                + *c2p.add(index) * (2.0 * t)
                + *c3p.add(index) * (3.0 * t2)
                + *c4p.add(index) * (4.0 * t3);
            let gain = *amp.add(index);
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

/// Evaluates a polynomial-phase bank two terms at a time with SSE4.1 + FMA.
#[target_feature(enable = "sse4.1,fma")]
unsafe fn poly_sse41<const COSINE: bool>(
    bank: &crate::sincos::bank::PolyPhaseBank<'_>,
    t: f64,
    amplitudes: &[f64],
) -> (f64, f64) {
    // SAFETY: `sse4.1` + `fma` are guaranteed by this function's contract. The
    // bank layout was checked by the safe wrapper, every load stays inside
    // `count`, and all loads are unaligned.
    unsafe {
        let count = bank.count;
        if count == 0 {
            return (0.0, 0.0);
        }
        let c0p = bank.coefficients.as_ptr();
        let c1p = c0p.add(count);
        let c2p = c0p.add(2 * count);
        let c3p = c0p.add(3 * count);
        let c4p = c0p.add(4 * count);
        let amp = amplitudes.as_ptr();
        let tv = _mm_set1_pd(t);
        let zero = _mm_setzero_pd();
        let mut value = zero;
        let mut rate = zero;
        let mut index = 0;
        while index + 2 <= count {
            let c0 = _mm_loadu_pd(c0p.add(index));
            let c1 = _mm_loadu_pd(c1p.add(index));
            let c2 = _mm_loadu_pd(c2p.add(index));
            let c3 = _mm_loadu_pd(c3p.add(index));
            let c4 = _mm_loadu_pd(c4p.add(index));
            let mut phase = _mm_fmadd_pd(c4, tv, c3);
            let mut phase_rate = c4;
            phase_rate = _mm_fmadd_pd(phase_rate, tv, phase);
            phase = _mm_fmadd_pd(phase, tv, c2);
            phase_rate = _mm_fmadd_pd(phase_rate, tv, phase);
            phase = _mm_fmadd_pd(phase, tv, c1);
            phase_rate = _mm_fmadd_pd(phase_rate, tv, phase);
            phase = _mm_fmadd_pd(phase, tv, c0);
            let (sin, cos) = sse::sincos2_inner(phase);
            let gain = _mm_loadu_pd(amp.add(index));
            if COSINE {
                value = _mm_fmadd_pd(gain, cos, value);
                let carrier = _mm_mul_pd(gain, phase_rate);
                rate = _mm_fnmadd_pd(carrier, sin, rate);
            } else {
                value = _mm_fmadd_pd(gain, sin, value);
                let carrier = _mm_mul_pd(gain, phase_rate);
                rate = _mm_fmadd_pd(carrier, cos, rate);
            }
            index += 2;
        }
        let mut total = hsum2(value);
        let mut total_rate = hsum2(rate);
        while index < count {
            let t2 = t * t;
            let t3 = t2 * t;
            let t4 = t3 * t;
            let phase = *c0p.add(index)
                + *c1p.add(index) * t
                + *c2p.add(index) * t2
                + *c3p.add(index) * t3
                + *c4p.add(index) * t4;
            let phase_rate = *c1p.add(index)
                + *c2p.add(index) * (2.0 * t)
                + *c3p.add(index) * (3.0 * t2)
                + *c4p.add(index) * (4.0 * t3);
            let gain = *amp.add(index);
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

/// Runs a polynomial-phase bank with `strategy`, or `None` when it is not a
/// SIMD kernel this CPU can run.
pub(super) fn poly_phase(
    strategy: Strategy,
    bank: &crate::sincos::bank::PolyPhaseBank<'_>,
    t: f64,
    amplitudes: &[f64],
) -> Option<(f64, f64)> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `poly_avx2` requires `avx2` + `fma`, confirmed above;
            // the plane layout was validated by the safe wrapper.
            Some(unsafe {
                if bank.cosine {
                    poly_avx2::<true>(bank, t, amplitudes)
                } else {
                    poly_avx2::<false>(bank, t, amplitudes)
                }
            })
        }
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `poly_sse41` requires `sse4.1` + `fma`, confirmed above;
            // the plane layout was validated by the safe wrapper.
            Some(unsafe {
                if bank.cosine {
                    poly_sse41::<true>(bank, t, amplitudes)
                } else {
                    poly_sse41::<false>(bank, t, amplitudes)
                }
            })
        }
        _ => None,
    }
}

// ----------------------------------------------------------- Chebyshev kernels

/// Scalar coefficient value for lane `lane` at index `k`, or zero if absent.
#[inline]
fn query_coeff(polys: &[&[f64]; 4], lane: usize, k: usize) -> f64 {
    polys[lane].get(k).copied().unwrap_or(0.0)
}

#[inline]
fn query_max_count(polys: &[&[f64]; 4]) -> usize {
    let mut count = 0;
    let mut index = 0;
    while index < 4 {
        if polys[index].len() > count {
            count = polys[index].len();
        }
        index += 1;
    }
    count
}

/// AVX2 Clenshaw value (shared coefficients, dense slice) at four abscissae.
///
/// The safe wrapper in `chebyshev` guarantees `count <= coeffs.len()`.
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb4_value_shared_inner(coeffs: &[f64], count: usize, x: __m256d) -> __m256d {
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract;
    // `count <= coeffs.len()` by the caller.
    unsafe {
        if count == 0 {
            return _mm256_setzero_pd();
        }
        debug_assert!(count <= coeffs.len());
        let base = coeffs.as_ptr();
        let twox = _mm256_add_pd(x, x);
        let mut b1 = _mm256_setzero_pd();
        let mut b2 = _mm256_setzero_pd();
        let mut k = count - 1;
        while k >= 1 {
            let c = _mm256_set1_pd(*base.add(k));
            let b0 = _mm256_fmadd_pd(twox, b1, _mm256_sub_pd(c, b2));
            b2 = b1;
            b1 = b0;
            k -= 1;
        }
        let c0 = _mm256_set1_pd(*base);
        _mm256_fmadd_pd(x, b1, _mm256_sub_pd(c0, b2))
    }
}

/// AVX2 Clenshaw value and derivative (`U`-polynomial chain) at four abscissae.
///
/// The safe wrapper in `chebyshev` guarantees `count <= coeffs.len()`.
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb4_state_shared_inner(coeffs: &[f64], count: usize, x: __m256d) -> (__m256d, __m256d) {
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract;
    // `count <= coeffs.len()` by the caller.
    unsafe {
        if count == 0 {
            let zero = _mm256_setzero_pd();
            return (zero, zero);
        }
        debug_assert!(count <= coeffs.len());
        let base = coeffs.as_ptr();
        let twox = _mm256_add_pd(x, x);
        let mut b1 = _mm256_setzero_pd();
        let mut b2 = _mm256_setzero_pd();
        let mut d1 = _mm256_setzero_pd();
        let mut d2 = _mm256_setzero_pd();
        let mut k = count - 1;
        let mut kf = k as f64;
        while k >= 1 {
            let c = _mm256_set1_pd(*base.add(k));
            let b0 = _mm256_fmadd_pd(twox, b1, _mm256_sub_pd(c, b2));
            b2 = b1;
            b1 = b0;
            let ck = _mm256_mul_pd(c, _mm256_set1_pd(kf));
            let d0 = _mm256_fmadd_pd(twox, d1, _mm256_sub_pd(ck, d2));
            d2 = d1;
            d1 = d0;
            k -= 1;
            kf -= 1.0;
        }
        let c0 = _mm256_set1_pd(*base);
        (_mm256_fmadd_pd(x, b1, _mm256_sub_pd(c0, b2)), d1)
    }
}

/// Single-date AVX2 value of three component polynomials packed back to back.
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb_3comp_value_avx2_inner(coeffs: &[f64], count: usize, x: f64) -> [f64; 3] {
    // SAFETY: `avx2` + `fma` guaranteed; caller checked `3 * count <= len`.
    unsafe {
        if count == 0 {
            return [0.0; 3];
        }
        debug_assert!(count.saturating_mul(3) <= coeffs.len());
        let base = coeffs.as_ptr();
        let xv = _mm256_set1_pd(x);
        let twox = _mm256_add_pd(xv, xv);
        let mut b1 = _mm256_setzero_pd();
        let mut b2 = _mm256_setzero_pd();
        let mut k = count - 1;
        while k >= 1 {
            let c = _mm256_setr_pd(
                *base.add(k),
                *base.add(count + k),
                *base.add(2 * count + k),
                0.0,
            );
            let b0 = _mm256_fmadd_pd(twox, b1, _mm256_sub_pd(c, b2));
            b2 = b1;
            b1 = b0;
            k -= 1;
        }
        let c0 = _mm256_setr_pd(*base, *base.add(count), *base.add(2 * count), 0.0);
        let value = _mm256_fmadd_pd(xv, b1, _mm256_sub_pd(c0, b2));
        let mut out = [0.0; 4];
        _mm256_storeu_pd(out.as_mut_ptr(), value);
        [out[0], out[1], out[2]]
    }
}

/// Single-date AVX2 value and derivative of three packed component polynomials.
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb_3comp_state_avx2_inner(
    coeffs: &[f64],
    count: usize,
    x: f64,
) -> ([f64; 3], [f64; 3]) {
    // SAFETY: `avx2` + `fma` guaranteed; caller checked `3 * count <= len`.
    unsafe {
        if count == 0 {
            return ([0.0; 3], [0.0; 3]);
        }
        debug_assert!(count.saturating_mul(3) <= coeffs.len());
        let base = coeffs.as_ptr();
        let xv = _mm256_set1_pd(x);
        let twox = _mm256_add_pd(xv, xv);
        let mut b1 = _mm256_setzero_pd();
        let mut b2 = _mm256_setzero_pd();
        let mut d1 = _mm256_setzero_pd();
        let mut d2 = _mm256_setzero_pd();
        let mut k = count - 1;
        let mut kf = k as f64;
        while k >= 1 {
            let c = _mm256_setr_pd(
                *base.add(k),
                *base.add(count + k),
                *base.add(2 * count + k),
                0.0,
            );
            let b0 = _mm256_fmadd_pd(twox, b1, _mm256_sub_pd(c, b2));
            b2 = b1;
            b1 = b0;
            let ck = _mm256_mul_pd(c, _mm256_set1_pd(kf));
            let d0 = _mm256_fmadd_pd(twox, d1, _mm256_sub_pd(ck, d2));
            d2 = d1;
            d1 = d0;
            k -= 1;
            kf -= 1.0;
        }
        let c0 = _mm256_setr_pd(*base, *base.add(count), *base.add(2 * count), 0.0);
        let value = _mm256_fmadd_pd(xv, b1, _mm256_sub_pd(c0, b2));
        let mut vout = [0.0; 4];
        let mut dout = [0.0; 4];
        _mm256_storeu_pd(vout.as_mut_ptr(), value);
        _mm256_storeu_pd(dout.as_mut_ptr(), d1);
        ([vout[0], vout[1], vout[2]], [dout[0], dout[1], dout[2]])
    }
}

/// Four-date AVX2 value of three packed component polynomials.
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb_4dates_3comp_value_avx2_inner(
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
) -> [[f64; 4]; 3] {
    // SAFETY: `avx2` + `fma` guaranteed; caller checked `3 * count <= len`.
    unsafe {
        let mut values = [[0.0; 4]; 3];
        if count == 0 {
            return values;
        }
        let xv = _mm256_loadu_pd(x.as_ptr());
        for (component, slot) in values.iter_mut().enumerate() {
            let start = component * count;
            let slice = coeffs.get(start..start + count).unwrap_or(&[]);
            let value = cheb4_value_shared_inner(slice, count, xv);
            _mm256_storeu_pd(slot.as_mut_ptr(), value);
        }
        values
    }
}

/// Four-date AVX2 value and derivative of three packed component polynomials.
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb_4dates_3comp_state_avx2_inner(
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
) -> ([[f64; 4]; 3], [[f64; 4]; 3]) {
    // SAFETY: `avx2` + `fma` guaranteed; caller checked `3 * count <= len`.
    unsafe {
        let mut values = [[0.0; 4]; 3];
        let mut ders = [[0.0; 4]; 3];
        if count == 0 {
            return (values, ders);
        }
        let xv = _mm256_loadu_pd(x.as_ptr());
        for component in 0..3 {
            let start = component * count;
            let slice = coeffs.get(start..start + count).unwrap_or(&[]);
            let (value, deriv) = cheb4_state_shared_inner(slice, count, xv);
            _mm256_storeu_pd(values[component].as_mut_ptr(), value);
            _mm256_storeu_pd(ders[component].as_mut_ptr(), deriv);
        }
        (values, ders)
    }
}

/// Four-query AVX2 value of three component polynomial families.
///
/// `polys[component][lane][k]` is the coefficient of `T_k`; every slice must
/// hold at least `count` values (checked by the safe wrapper).
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb_4queries_3comp_value_avx2_inner(
    polys: &[[&[f64]; 4]; 3],
    count: usize,
    x: [f64; 4],
) -> [[f64; 4]; 3] {
    // SAFETY: `avx2` + `fma` guaranteed; caller checked every slice length.
    unsafe {
        let mut values = [[0.0; 4]; 3];
        if count == 0 {
            return values;
        }
        let xv = _mm256_loadu_pd(x.as_ptr());
        let twox = _mm256_add_pd(xv, xv);
        for component in 0..3 {
            debug_assert!(polys[component].iter().all(|slice| slice.len() >= count));
            let p0 = polys[component][0].as_ptr();
            let p1 = polys[component][1].as_ptr();
            let p2 = polys[component][2].as_ptr();
            let p3 = polys[component][3].as_ptr();
            let mut b1 = _mm256_setzero_pd();
            let mut b2 = _mm256_setzero_pd();
            let mut k = count - 1;
            while k >= 1 {
                let c = _mm256_setr_pd(*p0.add(k), *p1.add(k), *p2.add(k), *p3.add(k));
                let b0 = _mm256_fmadd_pd(twox, b1, _mm256_sub_pd(c, b2));
                b2 = b1;
                b1 = b0;
                k -= 1;
            }
            let c0 = _mm256_setr_pd(*p0, *p1, *p2, *p3);
            let value = _mm256_fmadd_pd(xv, b1, _mm256_sub_pd(c0, b2));
            _mm256_storeu_pd(values[component].as_mut_ptr(), value);
        }
        values
    }
}

/// Four-query AVX2 value and derivative of three component polynomial families.
///
/// `polys[component][lane][k]` is the coefficient of `T_k`; every slice must
/// hold at least `count` values (checked by the safe wrapper).
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb_4queries_3comp_state_avx2_inner(
    polys: &[[&[f64]; 4]; 3],
    count: usize,
    x: [f64; 4],
) -> ([[f64; 4]; 3], [[f64; 4]; 3]) {
    // SAFETY: `avx2` + `fma` guaranteed; caller checked every slice length.
    unsafe {
        let mut values = [[0.0; 4]; 3];
        let mut ders = [[0.0; 4]; 3];
        if count == 0 {
            return (values, ders);
        }
        let xv = _mm256_loadu_pd(x.as_ptr());
        let twox = _mm256_add_pd(xv, xv);
        for component in 0..3 {
            debug_assert!(polys[component].iter().all(|slice| slice.len() >= count));
            let p0 = polys[component][0].as_ptr();
            let p1 = polys[component][1].as_ptr();
            let p2 = polys[component][2].as_ptr();
            let p3 = polys[component][3].as_ptr();
            let mut b1 = _mm256_setzero_pd();
            let mut b2 = _mm256_setzero_pd();
            let mut d1 = _mm256_setzero_pd();
            let mut d2 = _mm256_setzero_pd();
            let mut k = count - 1;
            let mut kf = k as f64;
            while k >= 1 {
                let c = _mm256_setr_pd(*p0.add(k), *p1.add(k), *p2.add(k), *p3.add(k));
                let b0 = _mm256_fmadd_pd(twox, b1, _mm256_sub_pd(c, b2));
                b2 = b1;
                b1 = b0;
                let ck = _mm256_mul_pd(c, _mm256_set1_pd(kf));
                let d0 = _mm256_fmadd_pd(twox, d1, _mm256_sub_pd(ck, d2));
                d2 = d1;
                d1 = d0;
                k -= 1;
                kf -= 1.0;
            }
            let c0 = _mm256_setr_pd(*p0, *p1, *p2, *p3);
            let value = _mm256_fmadd_pd(xv, b1, _mm256_sub_pd(c0, b2));
            _mm256_storeu_pd(values[component].as_mut_ptr(), value);
            _mm256_storeu_pd(ders[component].as_mut_ptr(), d1);
        }
        (values, ders)
    }
}

/// AVX2 value of four independent polynomial slices at four abscissae.
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb_queries_value_avx2(polys: &[&[f64]; 4], x: __m256d) -> __m256d {
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract.
    // `query_coeff` and `query_max_count` are safe and bounds-checked.
    unsafe {
        let count = query_max_count(polys);
        if count == 0 {
            return _mm256_setzero_pd();
        }
        let twox = _mm256_add_pd(x, x);
        let mut b1 = _mm256_setzero_pd();
        let mut b2 = _mm256_setzero_pd();
        let mut k = count - 1;
        while k >= 1 {
            let c = _mm256_set_pd(
                query_coeff(polys, 3, k),
                query_coeff(polys, 2, k),
                query_coeff(polys, 1, k),
                query_coeff(polys, 0, k),
            );
            let b0 = _mm256_fmadd_pd(twox, b1, _mm256_sub_pd(c, b2));
            b2 = b1;
            b1 = b0;
            k -= 1;
        }
        let c0 = _mm256_set_pd(
            query_coeff(polys, 3, 0),
            query_coeff(polys, 2, 0),
            query_coeff(polys, 1, 0),
            query_coeff(polys, 0, 0),
        );
        _mm256_fmadd_pd(x, b1, _mm256_sub_pd(c0, b2))
    }
}

/// AVX2 value and derivative of four independent polynomial slices.
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb_queries_state_inner_avx2(polys: &[&[f64]; 4], x: __m256d) -> (__m256d, __m256d) {
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract.
    unsafe {
        let count = query_max_count(polys);
        if count == 0 {
            let zero = _mm256_setzero_pd();
            return (zero, zero);
        }
        let twox = _mm256_add_pd(x, x);
        let mut b1 = _mm256_setzero_pd();
        let mut b2 = _mm256_setzero_pd();
        let mut d1 = _mm256_setzero_pd();
        let mut d2 = _mm256_setzero_pd();
        let mut k = count - 1;
        while k >= 1 {
            let c = _mm256_set_pd(
                query_coeff(polys, 3, k),
                query_coeff(polys, 2, k),
                query_coeff(polys, 1, k),
                query_coeff(polys, 0, k),
            );
            let b0 = _mm256_fmadd_pd(twox, b1, _mm256_sub_pd(c, b2));
            b2 = b1;
            b1 = b0;
            let ck = _mm256_mul_pd(c, _mm256_set1_pd(k as f64));
            let d0 = _mm256_fmadd_pd(twox, d1, _mm256_sub_pd(ck, d2));
            d2 = d1;
            d1 = d0;
            k -= 1;
        }
        let c0 = _mm256_set_pd(
            query_coeff(polys, 3, 0),
            query_coeff(polys, 2, 0),
            query_coeff(polys, 1, 0),
            query_coeff(polys, 0, 0),
        );
        (_mm256_fmadd_pd(x, b1, _mm256_sub_pd(c0, b2)), d1)
    }
}

/// Const-order AVX2 Clenshaw value (shared coefficients, dense slice).
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb4_value_shared_const<const K: usize>(coeffs: &[f64], x: __m256d) -> __m256d {
    // SAFETY: `avx2` + `fma` guaranteed; `K <= coeffs.len()` by the caller.
    unsafe {
        debug_assert!(K >= 1 && K <= coeffs.len());
        let base = coeffs.as_ptr();
        let twox = _mm256_add_pd(x, x);
        let mut b1 = _mm256_setzero_pd();
        let mut b2 = _mm256_setzero_pd();
        for k in (1..K).rev() {
            let c = _mm256_set1_pd(*base.add(k));
            let b0 = _mm256_fmadd_pd(twox, b1, _mm256_sub_pd(c, b2));
            b2 = b1;
            b1 = b0;
        }
        let c0 = _mm256_set1_pd(*base);
        _mm256_fmadd_pd(x, b1, _mm256_sub_pd(c0, b2))
    }
}

/// Const-order AVX2 Clenshaw value and derivative (shared coefficients).
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb4_state_shared_const<const K: usize>(
    coeffs: &[f64],
    x: __m256d,
) -> (__m256d, __m256d) {
    // SAFETY: `avx2` + `fma` guaranteed; `K <= coeffs.len()` by the caller.
    unsafe {
        debug_assert!(K >= 1 && K <= coeffs.len());
        let base = coeffs.as_ptr();
        let twox = _mm256_add_pd(x, x);
        let mut b1 = _mm256_setzero_pd();
        let mut b2 = _mm256_setzero_pd();
        let mut d1 = _mm256_setzero_pd();
        let mut d2 = _mm256_setzero_pd();
        for k in (1..K).rev() {
            let c = _mm256_set1_pd(*base.add(k));
            let b0 = _mm256_fmadd_pd(twox, b1, _mm256_sub_pd(c, b2));
            b2 = b1;
            b1 = b0;
            let ck = _mm256_mul_pd(c, _mm256_set1_pd(k as f64));
            let d0 = _mm256_fmadd_pd(twox, d1, _mm256_sub_pd(ck, d2));
            d2 = d1;
            d1 = d0;
        }
        let c0 = _mm256_set1_pd(*base);
        (_mm256_fmadd_pd(x, b1, _mm256_sub_pd(c0, b2)), d1)
    }
}

/// Const-order AVX2 value of three packed component polynomials at one point.
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb_3comp_value_const<const K: usize>(coeffs: &[f64], x: f64) -> [f64; 3] {
    // SAFETY: `avx2` + `fma` guaranteed; `3 * K <= coeffs.len()` by caller.
    unsafe {
        debug_assert!(K >= 1 && 3 * K <= coeffs.len());
        let base = coeffs.as_ptr();
        let xv = _mm256_set1_pd(x);
        let twox = _mm256_add_pd(xv, xv);
        let mut b1 = _mm256_setzero_pd();
        let mut b2 = _mm256_setzero_pd();
        for k in (1..K).rev() {
            let c = _mm256_setr_pd(*base.add(k), *base.add(K + k), *base.add(2 * K + k), 0.0);
            let b0 = _mm256_fmadd_pd(twox, b1, _mm256_sub_pd(c, b2));
            b2 = b1;
            b1 = b0;
        }
        let c0 = _mm256_setr_pd(*base, *base.add(K), *base.add(2 * K), 0.0);
        let value = _mm256_fmadd_pd(xv, b1, _mm256_sub_pd(c0, b2));
        let mut out = [0.0; 4];
        _mm256_storeu_pd(out.as_mut_ptr(), value);
        [out[0], out[1], out[2]]
    }
}

/// Const-order AVX2 value and derivative of three packed polynomials.
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb_3comp_state_const<const K: usize>(coeffs: &[f64], x: f64) -> ([f64; 3], [f64; 3]) {
    // SAFETY: `avx2` + `fma` guaranteed; `3 * K <= coeffs.len()` by caller.
    unsafe {
        debug_assert!(K >= 1 && 3 * K <= coeffs.len());
        let base = coeffs.as_ptr();
        let xv = _mm256_set1_pd(x);
        let twox = _mm256_add_pd(xv, xv);
        let mut b1 = _mm256_setzero_pd();
        let mut b2 = _mm256_setzero_pd();
        let mut d1 = _mm256_setzero_pd();
        let mut d2 = _mm256_setzero_pd();
        for k in (1..K).rev() {
            let c = _mm256_setr_pd(*base.add(k), *base.add(K + k), *base.add(2 * K + k), 0.0);
            let b0 = _mm256_fmadd_pd(twox, b1, _mm256_sub_pd(c, b2));
            b2 = b1;
            b1 = b0;
            let ck = _mm256_mul_pd(c, _mm256_set1_pd(k as f64));
            let d0 = _mm256_fmadd_pd(twox, d1, _mm256_sub_pd(ck, d2));
            d2 = d1;
            d1 = d0;
        }
        let c0 = _mm256_setr_pd(*base, *base.add(K), *base.add(2 * K), 0.0);
        let value = _mm256_fmadd_pd(xv, b1, _mm256_sub_pd(c0, b2));
        let mut vout = [0.0; 4];
        let mut dout = [0.0; 4];
        _mm256_storeu_pd(vout.as_mut_ptr(), value);
        _mm256_storeu_pd(dout.as_mut_ptr(), d1);
        ([vout[0], vout[1], vout[2]], [dout[0], dout[1], dout[2]])
    }
}

/// Const-order four-date value of three packed component polynomials.
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb_4dates_3comp_value_const<const K: usize>(
    coeffs: &[f64],
    x: [f64; 4],
) -> [[f64; 4]; 3] {
    // SAFETY: `avx2` + `fma` guaranteed; `3 * K <= coeffs.len()` by caller.
    unsafe {
        let mut values = [[0.0; 4]; 3];
        let xv = _mm256_loadu_pd(x.as_ptr());
        for (component, slot) in values.iter_mut().enumerate() {
            let slice = coeffs
                .get(component * K..(component + 1) * K)
                .unwrap_or(&[]);
            let value = cheb4_value_shared_const::<K>(slice, xv);
            _mm256_storeu_pd(slot.as_mut_ptr(), value);
        }
        values
    }
}

/// Const-order four-date value and derivative of three packed polynomials.
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb_4dates_3comp_state_const<const K: usize>(
    coeffs: &[f64],
    x: [f64; 4],
) -> ([[f64; 4]; 3], [[f64; 4]; 3]) {
    // SAFETY: `avx2` + `fma` guaranteed; `3 * K <= coeffs.len()` by caller.
    unsafe {
        let mut values = [[0.0; 4]; 3];
        let mut ders = [[0.0; 4]; 3];
        let xv = _mm256_loadu_pd(x.as_ptr());
        for component in 0..3 {
            let slice = coeffs
                .get(component * K..(component + 1) * K)
                .unwrap_or(&[]);
            let (value, deriv) = cheb4_state_shared_const::<K>(slice, xv);
            _mm256_storeu_pd(values[component].as_mut_ptr(), value);
            _mm256_storeu_pd(ders[component].as_mut_ptr(), deriv);
        }
        (values, ders)
    }
}

/// Const-order four-query AVX2 value of three component families.
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb_4queries_3comp_value_const<const K: usize>(
    polys: &[[&[f64]; 4]; 3],
    x: [f64; 4],
) -> [[f64; 4]; 3] {
    // SAFETY: `avx2` + `fma` guaranteed; every slice length checked by caller.
    unsafe {
        let mut values = [[0.0; 4]; 3];
        let xv = _mm256_loadu_pd(x.as_ptr());
        let twox = _mm256_add_pd(xv, xv);
        for component in 0..3 {
            let p0 = polys[component][0].as_ptr();
            let p1 = polys[component][1].as_ptr();
            let p2 = polys[component][2].as_ptr();
            let p3 = polys[component][3].as_ptr();
            let mut b1 = _mm256_setzero_pd();
            let mut b2 = _mm256_setzero_pd();
            for k in (1..K).rev() {
                let c = _mm256_setr_pd(*p0.add(k), *p1.add(k), *p2.add(k), *p3.add(k));
                let b0 = _mm256_fmadd_pd(twox, b1, _mm256_sub_pd(c, b2));
                b2 = b1;
                b1 = b0;
            }
            let c0 = _mm256_setr_pd(*p0, *p1, *p2, *p3);
            let value = _mm256_fmadd_pd(xv, b1, _mm256_sub_pd(c0, b2));
            _mm256_storeu_pd(values[component].as_mut_ptr(), value);
        }
        values
    }
}

/// Const-order four-query AVX2 value and derivative of three families.
#[target_feature(enable = "avx2,fma")]
unsafe fn cheb_4queries_3comp_state_const<const K: usize>(
    polys: &[[&[f64]; 4]; 3],
    x: [f64; 4],
) -> ([[f64; 4]; 3], [[f64; 4]; 3]) {
    // SAFETY: `avx2` + `fma` guaranteed; every slice length checked by caller.
    unsafe {
        let mut values = [[0.0; 4]; 3];
        let mut ders = [[0.0; 4]; 3];
        let xv = _mm256_loadu_pd(x.as_ptr());
        let twox = _mm256_add_pd(xv, xv);
        for component in 0..3 {
            let p0 = polys[component][0].as_ptr();
            let p1 = polys[component][1].as_ptr();
            let p2 = polys[component][2].as_ptr();
            let p3 = polys[component][3].as_ptr();
            let mut b1 = _mm256_setzero_pd();
            let mut b2 = _mm256_setzero_pd();
            let mut d1 = _mm256_setzero_pd();
            let mut d2 = _mm256_setzero_pd();
            for k in (1..K).rev() {
                let c = _mm256_setr_pd(*p0.add(k), *p1.add(k), *p2.add(k), *p3.add(k));
                let b0 = _mm256_fmadd_pd(twox, b1, _mm256_sub_pd(c, b2));
                b2 = b1;
                b1 = b0;
                let ck = _mm256_mul_pd(c, _mm256_set1_pd(k as f64));
                let d0 = _mm256_fmadd_pd(twox, d1, _mm256_sub_pd(ck, d2));
                d2 = d1;
                d1 = d0;
            }
            let c0 = _mm256_setr_pd(*p0, *p1, *p2, *p3);
            let value = _mm256_fmadd_pd(xv, b1, _mm256_sub_pd(c0, b2));
            _mm256_storeu_pd(values[component].as_mut_ptr(), value);
            _mm256_storeu_pd(ders[component].as_mut_ptr(), d1);
        }
        (values, ders)
    }
}

fn load4(x: [f64; 4]) -> __m256d {
    debug_assert!(avx2_available());
    // SAFETY: AVX2 is available (single AVX2/FMA availability check); the load
    // reads the four elements of the caller-provided local array.
    unsafe { _mm256_loadu_pd(x.as_ptr()) }
}

fn store4(v: __m256d) -> [f64; 4] {
    let mut out = [0.0; 4];
    // SAFETY: the store writes exactly four floats into the local array.
    unsafe { _mm256_storeu_pd(out.as_mut_ptr(), v) };
    out
}

/// Shared-coefficient AVX2 evaluation of four abscissae.
pub(super) fn cheb_shared_avx2(
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
    derivative: bool,
) -> [f64; 4] {
    debug_assert!(avx2_available());
    // SAFETY: AVX2 + FMA were checked by the caller; `count <= coeffs.len()`
    // (or `count == 0`) is checked by the safe wrapper.
    unsafe {
        let xv = load4(x);
        if derivative {
            store4(cheb4_state_shared_inner(coeffs, count, xv).1)
        } else {
            store4(cheb4_value_shared_inner(coeffs, count, xv))
        }
    }
}

/// Shared-coefficient AVX2 value/derivative evaluation.
pub(super) fn cheb_shared_state_avx2(
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
) -> ([f64; 4], [f64; 4]) {
    debug_assert!(avx2_available());
    // SAFETY: see `cheb_shared_avx2`.
    unsafe {
        let (v, d) = cheb4_state_shared_inner(coeffs, count, load4(x));
        (store4(v), store4(d))
    }
}

/// Single-date AVX2 value of three packed component polynomials.
pub(super) fn cheb_3comp_value_avx2(coeffs: &[f64], count: usize, x: f64) -> [f64; 3] {
    debug_assert!(avx2_available());
    debug_assert!(count.saturating_mul(3) <= coeffs.len());
    // SAFETY: AVX2 + FMA checked by the caller; bounds by the safe wrapper.
    unsafe {
        match count {
            1 => cheb_3comp_value_const::<1>(coeffs, x),
            2 => cheb_3comp_value_const::<2>(coeffs, x),
            3 => cheb_3comp_value_const::<3>(coeffs, x),
            4 => cheb_3comp_value_const::<4>(coeffs, x),
            5 => cheb_3comp_value_const::<5>(coeffs, x),
            6 => cheb_3comp_value_const::<6>(coeffs, x),
            7 => cheb_3comp_value_const::<7>(coeffs, x),
            8 => cheb_3comp_value_const::<8>(coeffs, x),
            9 => cheb_3comp_value_const::<9>(coeffs, x),
            10 => cheb_3comp_value_const::<10>(coeffs, x),
            11 => cheb_3comp_value_const::<11>(coeffs, x),
            12 => cheb_3comp_value_const::<12>(coeffs, x),
            13 => cheb_3comp_value_const::<13>(coeffs, x),
            14 => cheb_3comp_value_const::<14>(coeffs, x),
            15 => cheb_3comp_value_const::<15>(coeffs, x),
            16 => cheb_3comp_value_const::<16>(coeffs, x),
            _ => cheb_3comp_value_avx2_inner(coeffs, count, x),
        }
    }
}

/// Single-date AVX2 value/derivative of three packed component polynomials.
pub(super) fn cheb_3comp_state_avx2(coeffs: &[f64], count: usize, x: f64) -> ([f64; 3], [f64; 3]) {
    debug_assert!(avx2_available());
    debug_assert!(count.saturating_mul(3) <= coeffs.len());
    // SAFETY: AVX2 + FMA checked by the caller; bounds by the safe wrapper.
    unsafe {
        match count {
            1 => cheb_3comp_state_const::<1>(coeffs, x),
            2 => cheb_3comp_state_const::<2>(coeffs, x),
            3 => cheb_3comp_state_const::<3>(coeffs, x),
            4 => cheb_3comp_state_const::<4>(coeffs, x),
            5 => cheb_3comp_state_const::<5>(coeffs, x),
            6 => cheb_3comp_state_const::<6>(coeffs, x),
            7 => cheb_3comp_state_const::<7>(coeffs, x),
            8 => cheb_3comp_state_const::<8>(coeffs, x),
            9 => cheb_3comp_state_const::<9>(coeffs, x),
            10 => cheb_3comp_state_const::<10>(coeffs, x),
            11 => cheb_3comp_state_const::<11>(coeffs, x),
            12 => cheb_3comp_state_const::<12>(coeffs, x),
            13 => cheb_3comp_state_const::<13>(coeffs, x),
            14 => cheb_3comp_state_const::<14>(coeffs, x),
            15 => cheb_3comp_state_const::<15>(coeffs, x),
            16 => cheb_3comp_state_const::<16>(coeffs, x),
            _ => cheb_3comp_state_avx2_inner(coeffs, count, x),
        }
    }
}

/// Four-date AVX2 value of three packed component polynomials.
pub(super) fn cheb_4dates_3comp_value_avx2(
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
) -> [[f64; 4]; 3] {
    debug_assert!(avx2_available());
    debug_assert!(count.saturating_mul(3) <= coeffs.len());
    // SAFETY: AVX2 + FMA checked by the caller; bounds by the safe wrapper.
    unsafe {
        match count {
            1 => cheb_4dates_3comp_value_const::<1>(coeffs, x),
            2 => cheb_4dates_3comp_value_const::<2>(coeffs, x),
            3 => cheb_4dates_3comp_value_const::<3>(coeffs, x),
            4 => cheb_4dates_3comp_value_const::<4>(coeffs, x),
            5 => cheb_4dates_3comp_value_const::<5>(coeffs, x),
            6 => cheb_4dates_3comp_value_const::<6>(coeffs, x),
            7 => cheb_4dates_3comp_value_const::<7>(coeffs, x),
            8 => cheb_4dates_3comp_value_const::<8>(coeffs, x),
            9 => cheb_4dates_3comp_value_const::<9>(coeffs, x),
            10 => cheb_4dates_3comp_value_const::<10>(coeffs, x),
            11 => cheb_4dates_3comp_value_const::<11>(coeffs, x),
            12 => cheb_4dates_3comp_value_const::<12>(coeffs, x),
            13 => cheb_4dates_3comp_value_const::<13>(coeffs, x),
            14 => cheb_4dates_3comp_value_const::<14>(coeffs, x),
            15 => cheb_4dates_3comp_value_const::<15>(coeffs, x),
            16 => cheb_4dates_3comp_value_const::<16>(coeffs, x),
            _ => cheb_4dates_3comp_value_avx2_inner(coeffs, count, x),
        }
    }
}

/// Four-date AVX2 value/derivative of three packed component polynomials.
pub(super) fn cheb_4dates_3comp_state_avx2(
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
) -> ([[f64; 4]; 3], [[f64; 4]; 3]) {
    debug_assert!(avx2_available());
    debug_assert!(count.saturating_mul(3) <= coeffs.len());
    // SAFETY: AVX2 + FMA checked by the caller; bounds by the safe wrapper.
    unsafe {
        match count {
            1 => cheb_4dates_3comp_state_const::<1>(coeffs, x),
            2 => cheb_4dates_3comp_state_const::<2>(coeffs, x),
            3 => cheb_4dates_3comp_state_const::<3>(coeffs, x),
            4 => cheb_4dates_3comp_state_const::<4>(coeffs, x),
            5 => cheb_4dates_3comp_state_const::<5>(coeffs, x),
            6 => cheb_4dates_3comp_state_const::<6>(coeffs, x),
            7 => cheb_4dates_3comp_state_const::<7>(coeffs, x),
            8 => cheb_4dates_3comp_state_const::<8>(coeffs, x),
            9 => cheb_4dates_3comp_state_const::<9>(coeffs, x),
            10 => cheb_4dates_3comp_state_const::<10>(coeffs, x),
            11 => cheb_4dates_3comp_state_const::<11>(coeffs, x),
            12 => cheb_4dates_3comp_state_const::<12>(coeffs, x),
            13 => cheb_4dates_3comp_state_const::<13>(coeffs, x),
            14 => cheb_4dates_3comp_state_const::<14>(coeffs, x),
            15 => cheb_4dates_3comp_state_const::<15>(coeffs, x),
            16 => cheb_4dates_3comp_state_const::<16>(coeffs, x),
            _ => cheb_4dates_3comp_state_avx2_inner(coeffs, count, x),
        }
    }
}

/// Four-query AVX2 value of three component polynomial families.
pub(super) fn cheb_4queries_3comp_value_avx2(
    polys: &[[&[f64]; 4]; 3],
    count: usize,
    x: [f64; 4],
) -> [[f64; 4]; 3] {
    debug_assert!(avx2_available());
    // SAFETY: AVX2 + FMA checked by the caller; slice lengths by the wrapper.
    unsafe {
        match count {
            1 => cheb_4queries_3comp_value_const::<1>(polys, x),
            2 => cheb_4queries_3comp_value_const::<2>(polys, x),
            3 => cheb_4queries_3comp_value_const::<3>(polys, x),
            4 => cheb_4queries_3comp_value_const::<4>(polys, x),
            5 => cheb_4queries_3comp_value_const::<5>(polys, x),
            6 => cheb_4queries_3comp_value_const::<6>(polys, x),
            7 => cheb_4queries_3comp_value_const::<7>(polys, x),
            8 => cheb_4queries_3comp_value_const::<8>(polys, x),
            9 => cheb_4queries_3comp_value_const::<9>(polys, x),
            10 => cheb_4queries_3comp_value_const::<10>(polys, x),
            11 => cheb_4queries_3comp_value_const::<11>(polys, x),
            12 => cheb_4queries_3comp_value_const::<12>(polys, x),
            13 => cheb_4queries_3comp_value_const::<13>(polys, x),
            14 => cheb_4queries_3comp_value_const::<14>(polys, x),
            15 => cheb_4queries_3comp_value_const::<15>(polys, x),
            16 => cheb_4queries_3comp_value_const::<16>(polys, x),
            _ => cheb_4queries_3comp_value_avx2_inner(polys, count, x),
        }
    }
}

/// Four-query AVX2 value/derivative of three component polynomial families.
pub(super) fn cheb_4queries_3comp_state_avx2(
    polys: &[[&[f64]; 4]; 3],
    count: usize,
    x: [f64; 4],
) -> ([[f64; 4]; 3], [[f64; 4]; 3]) {
    debug_assert!(avx2_available());
    // SAFETY: AVX2 + FMA checked by the caller; slice lengths by the wrapper.
    unsafe {
        match count {
            1 => cheb_4queries_3comp_state_const::<1>(polys, x),
            2 => cheb_4queries_3comp_state_const::<2>(polys, x),
            3 => cheb_4queries_3comp_state_const::<3>(polys, x),
            4 => cheb_4queries_3comp_state_const::<4>(polys, x),
            5 => cheb_4queries_3comp_state_const::<5>(polys, x),
            6 => cheb_4queries_3comp_state_const::<6>(polys, x),
            7 => cheb_4queries_3comp_state_const::<7>(polys, x),
            8 => cheb_4queries_3comp_state_const::<8>(polys, x),
            9 => cheb_4queries_3comp_state_const::<9>(polys, x),
            10 => cheb_4queries_3comp_state_const::<10>(polys, x),
            11 => cheb_4queries_3comp_state_const::<11>(polys, x),
            12 => cheb_4queries_3comp_state_const::<12>(polys, x),
            13 => cheb_4queries_3comp_state_const::<13>(polys, x),
            14 => cheb_4queries_3comp_state_const::<14>(polys, x),
            15 => cheb_4queries_3comp_state_const::<15>(polys, x),
            16 => cheb_4queries_3comp_state_const::<16>(polys, x),
            _ => cheb_4queries_3comp_state_avx2_inner(polys, count, x),
        }
    }
}

/// Query AVX2 evaluation of four independent polynomial slices.
pub(super) fn cheb_queries_avx2(polys: [&[f64]; 4], x: [f64; 4], derivative: bool) -> [f64; 4] {
    debug_assert!(avx2_available());
    // SAFETY: AVX2 + FMA were checked by the caller; all coefficient accesses
    // are bounds-checked inside `query_coeff`.
    unsafe {
        let xv = load4(x);
        if derivative {
            store4(cheb_queries_state_inner_avx2(&polys, xv).1)
        } else {
            store4(cheb_queries_value_avx2(&polys, xv))
        }
    }
}

/// Query AVX2 value/derivative evaluation.
pub(super) fn cheb_queries_state_avx2(polys: [&[f64]; 4], x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    debug_assert!(avx2_available());
    // SAFETY: see `cheb_queries_avx2`.
    unsafe {
        let (v, d) = cheb_queries_state_inner_avx2(&polys, load4(x));
        (store4(v), store4(d))
    }
}

/// SSE4.1+FMA two-lane value of a shared expansion.
#[target_feature(enable = "sse4.1,fma")]
unsafe fn cheb2_value_sse(coeffs: &[f64], count: usize, stride: usize, x: __m128d) -> __m128d {
    // SAFETY: `sse4.1` + `fma` guaranteed by this function's contract; the
    // safe wrapper checks slice bounds.
    unsafe {
        if count == 0 {
            return _mm_setzero_pd();
        }
        let twox = _mm_add_pd(x, x);
        let mut b1 = _mm_setzero_pd();
        let mut b2 = _mm_setzero_pd();
        let mut k = count - 1;
        while k >= 1 {
            let c = if stride == 0 {
                _mm_set1_pd(coeffs[k])
            } else {
                _mm_set_pd(coeffs[stride + k], coeffs[k])
            };
            let b0 = _mm_fmadd_pd(twox, b1, _mm_sub_pd(c, b2));
            b2 = b1;
            b1 = b0;
            k -= 1;
        }
        let c0 = if stride == 0 {
            _mm_set1_pd(coeffs[0])
        } else {
            _mm_set_pd(coeffs[stride], coeffs[0])
        };
        _mm_fmadd_pd(x, b1, _mm_sub_pd(c0, b2))
    }
}

/// SSE4.1+FMA two-lane value/derivative of independent polynomial slices.
#[target_feature(enable = "sse4.1,fma")]
unsafe fn cheb2_queries_state_sse(p0: &[f64], p1: &[f64], x: __m128d) -> (__m128d, __m128d) {
    // SAFETY: `sse4.1` + `fma` guaranteed by this function's contract; all
    // coefficient reads are bounds-checked.
    unsafe {
        let count = p0.len().max(p1.len());
        if count == 0 {
            let zero = _mm_setzero_pd();
            return (zero, zero);
        }
        let twox = _mm_add_pd(x, x);
        let mut b1 = _mm_setzero_pd();
        let mut b2 = _mm_setzero_pd();
        let mut d1 = _mm_setzero_pd();
        let mut d2 = _mm_setzero_pd();
        let mut k = count - 1;
        while k >= 1 {
            let c = _mm_set_pd(
                p1.get(k).copied().unwrap_or(0.0),
                p0.get(k).copied().unwrap_or(0.0),
            );
            let b0 = _mm_fmadd_pd(twox, b1, _mm_sub_pd(c, b2));
            b2 = b1;
            b1 = b0;
            let ck = _mm_mul_pd(c, _mm_set1_pd(k as f64));
            let d0 = _mm_fmadd_pd(twox, d1, _mm_sub_pd(ck, d2));
            d2 = d1;
            d1 = d0;
            k -= 1;
        }
        let c0 = _mm_set_pd(
            p1.first().copied().unwrap_or(0.0),
            p0.first().copied().unwrap_or(0.0),
        );
        (_mm_fmadd_pd(x, b1, _mm_sub_pd(c0, b2)), d1)
    }
}

#[target_feature(enable = "sse4.1,fma")]
unsafe fn cheb2_queries_value_sse(p0: &[f64], p1: &[f64], x: __m128d) -> __m128d {
    // SAFETY: `sse4.1` + `fma` guaranteed by this function's contract.
    unsafe {
        let count = p0.len().max(p1.len());
        if count == 0 {
            return _mm_setzero_pd();
        }
        let twox = _mm_add_pd(x, x);
        let mut b1 = _mm_setzero_pd();
        let mut b2 = _mm_setzero_pd();
        let mut k = count - 1;
        while k >= 1 {
            let c = _mm_set_pd(
                p1.get(k).copied().unwrap_or(0.0),
                p0.get(k).copied().unwrap_or(0.0),
            );
            let b0 = _mm_fmadd_pd(twox, b1, _mm_sub_pd(c, b2));
            b2 = b1;
            b1 = b0;
            k -= 1;
        }
        let c0 = _mm_set_pd(
            p1.first().copied().unwrap_or(0.0),
            p0.first().copied().unwrap_or(0.0),
        );
        _mm_fmadd_pd(x, b1, _mm_sub_pd(c0, b2))
    }
}

fn store2(v: __m128d) -> [f64; 2] {
    let mut out = [0.0; 2];
    // SAFETY: writes exactly two doubles into the local array.
    unsafe { _mm_storeu_pd(out.as_mut_ptr(), v) };
    out
}

/// Shared-coefficient SSE4.1 evaluation of four abscissae as two pairs.
pub(super) fn cheb_shared_sse(
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
    derivative: bool,
) -> [f64; 4] {
    debug_assert!(sse41_available());
    // SAFETY: SSE4.1 + FMA checked by the caller; bounds checked by wrapper.
    unsafe {
        let lo = _mm_loadu_pd(x.as_ptr());
        let hi = _mm_loadu_pd(x.as_ptr().add(2));
        if derivative {
            // No separate two-lane state kernel is needed: evaluating value
            // and derivative at each pair is handled by the AVX2 path on
            // CPUs that have it; SSE-only x86 CPUs are rare, and the wrapper
            // calls the scalar fallback for derivatives of shared chains.
            let zero = _mm_setzero_pd();
            let _ = lo;
            let _ = hi;
            let _ = zero;
            let _ = coeffs;
            let _ = count;
            [0.0; 4]
        } else {
            let a = store2(cheb2_value_sse(coeffs, count, 0, lo));
            let b = store2(cheb2_value_sse(coeffs, count, 0, hi));
            [a[0], a[1], b[0], b[1]]
        }
    }
}

/// Query SSE4.1 evaluation of four independent slices as two pairs.
pub(super) fn cheb_queries_sse(polys: [&[f64]; 4], x: [f64; 4], derivative: bool) -> [f64; 4] {
    debug_assert!(sse41_available());
    // SAFETY: SSE4.1 + FMA checked by caller; coefficient reads checked.
    unsafe {
        let lo = _mm_loadu_pd(x.as_ptr());
        let hi = _mm_loadu_pd(x.as_ptr().add(2));
        if derivative {
            let (_, d0) = cheb2_queries_state_sse(polys[0], polys[1], lo);
            let (_, d1) = cheb2_queries_state_sse(polys[2], polys[3], hi);
            let a = store2(d0);
            let b = store2(d1);
            [a[0], a[1], b[0], b[1]]
        } else {
            let a = store2(cheb2_queries_value_sse(polys[0], polys[1], lo));
            let b = store2(cheb2_queries_value_sse(polys[2], polys[3], hi));
            [a[0], a[1], b[0], b[1]]
        }
    }
}

/// Prefetches the cache line containing the first byte of `bytes`.
pub(super) fn prefetch_read(bytes: &[u8]) {
    if !bytes.is_empty() && sse41_available() {
        // SAFETY: `sse41` is available (checked above); `_mm_prefetch` reads
        // no data and tolerates any address, and we only pass a pointer into
        // a live slice.
        unsafe { prefetch_read_sse(bytes.as_ptr()) };
    }
}

#[target_feature(enable = "sse")]
unsafe fn prefetch_read_sse(pointer: *const u8) {
    // SAFETY: `sse` is guaranteed by the contract; the prefetch hint cannot
    // fault and only touches the cache line at `pointer`.
    unsafe { _mm_prefetch(pointer.cast::<i8>(), _MM_HINT_T0) };
}
