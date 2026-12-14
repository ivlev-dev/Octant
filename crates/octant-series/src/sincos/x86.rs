//! SSE4.1 and AVX2 `sin`/`cos` kernels.
//!
//! This is one of the two `unsafe` sites of the workspace (the other is
//! `octant-data/src/mmap.rs`). Everything below is `#[target_feature]`-gated and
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
use super::portable::{FRAC_2_PI, MAGIC, PIO2_HI, PIO2_LO};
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
        let magic = _mm256_set1_pd(MAGIC);
        let scaled = _mm256_mul_pd(x, _mm256_set1_pd(FRAC_2_PI));
        let k = _mm256_sub_pd(_mm256_add_pd(scaled, magic), magic);
        let mut r = _mm256_fnmadd_pd(k, _mm256_set1_pd(PIO2_HI), x);
        r = _mm256_fnmadd_pd(k, _mm256_set1_pd(PIO2_LO), r);
        let quadrant = _mm256_cvtepi32_epi64(_mm256_cvttpd_epi32(k));
        (r, _mm256_mul_pd(r, r), quadrant)
    }
}

/// `sin(r)` for `|r| <= pi/4`.
#[target_feature(enable = "avx2,fma")]
unsafe fn sin_poly4(r: __m256d, u: __m256d) -> __m256d {
    // SAFETY: `avx2` and `fma` are guaranteed by this function's contract.
    unsafe {
        let mut p = _mm256_set1_pd(SIN_5);
        p = _mm256_fmadd_pd(p, u, _mm256_set1_pd(SIN_4));
        p = _mm256_fmadd_pd(p, u, _mm256_set1_pd(SIN_3));
        p = _mm256_fmadd_pd(p, u, _mm256_set1_pd(SIN_2));
        p = _mm256_fmadd_pd(p, u, _mm256_set1_pd(SIN_1));
        p = _mm256_fmadd_pd(p, u, _mm256_set1_pd(SIN_0));
        _mm256_fmadd_pd(_mm256_mul_pd(r, u), p, r)
    }
}

/// `cos(r)` for `|r| <= pi/4`.
#[target_feature(enable = "avx2,fma")]
unsafe fn cos_poly4(u: __m256d) -> __m256d {
    // SAFETY: `avx2` and `fma` are guaranteed by this function's contract.
    unsafe {
        let mut p = _mm256_set1_pd(COS_5);
        p = _mm256_fmadd_pd(p, u, _mm256_set1_pd(COS_4));
        p = _mm256_fmadd_pd(p, u, _mm256_set1_pd(COS_3));
        p = _mm256_fmadd_pd(p, u, _mm256_set1_pd(COS_2));
        p = _mm256_fmadd_pd(p, u, _mm256_set1_pd(COS_1));
        p = _mm256_fmadd_pd(p, u, _mm256_set1_pd(COS_0));
        _mm256_fmadd_pd(
            _mm256_mul_pd(u, u),
            p,
            _mm256_fmadd_pd(_mm256_set1_pd(-0.5), u, _mm256_set1_pd(1.0)),
        )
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
#[target_feature(enable = "avx2,fma")]
unsafe fn sincos4(x: __m256d) -> (__m256d, __m256d) {
    // SAFETY: the helpers it calls require exactly `avx2` and `fma`, which this
    // function's contract provides.
    unsafe {
        let (r, u, quadrant) = reduce4(x);
        quadrant4(sin_poly4(r, u), cos_poly4(u), quadrant)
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
        let mut index = 0;
        while index + 4 <= count {
            let x = _mm256_loadu_pd(arguments.as_ptr().add(index));
            let (s, c) = sincos4(x);
            _mm256_storeu_pd(sin.as_mut_ptr().add(index), s);
            _mm256_storeu_pd(cos.as_mut_ptr().add(index), c);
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
    let (sin, cos) = four([x, 0.0, 0.0, 0.0]);
    (sin[0], cos[0])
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
            let magic = _mm_set1_pd(MAGIC);
            let scaled = _mm_mul_pd(x, _mm_set1_pd(FRAC_2_PI));
            let k = {
                let biased = _mm_add_pd(scaled, magic);
                _mm_sub_pd(biased, magic)
            };
            let mut r = _mm_fnmadd_pd(k, _mm_set1_pd(PIO2_HI), x);
            r = _mm_fnmadd_pd(k, _mm_set1_pd(PIO2_LO), r);
            // PMOVSXDQ: the low two i32 lanes become the two i64 lanes.
            let quadrant = _mm_cvtepi32_epi64(_mm_cvttpd_epi32(k));
            (r, _mm_mul_pd(r, r), quadrant)
        }
    }

    /// `sin(r)` for `|r| <= pi/4`, two lanes.
    #[target_feature(enable = "sse4.1,fma")]
    unsafe fn sin_poly2(r: __m128d, u: __m128d) -> __m128d {
        // SAFETY: `sse4.1` and `fma` are guaranteed by this function's contract.
        unsafe {
            let mut p = _mm_set1_pd(SIN_5);
            p = _mm_fmadd_pd(p, u, _mm_set1_pd(SIN_4));
            p = _mm_fmadd_pd(p, u, _mm_set1_pd(SIN_3));
            p = _mm_fmadd_pd(p, u, _mm_set1_pd(SIN_2));
            p = _mm_fmadd_pd(p, u, _mm_set1_pd(SIN_1));
            p = _mm_fmadd_pd(p, u, _mm_set1_pd(SIN_0));
            _mm_fmadd_pd(_mm_mul_pd(r, u), p, r)
        }
    }

    /// `cos(r)` for `|r| <= pi/4`, two lanes.
    #[target_feature(enable = "sse4.1,fma")]
    unsafe fn cos_poly2(u: __m128d) -> __m128d {
        // SAFETY: `sse4.1` and `fma` are guaranteed by this function's contract.
        unsafe {
            let mut p = _mm_set1_pd(COS_5);
            p = _mm_fmadd_pd(p, u, _mm_set1_pd(COS_4));
            p = _mm_fmadd_pd(p, u, _mm_set1_pd(COS_3));
            p = _mm_fmadd_pd(p, u, _mm_set1_pd(COS_2));
            p = _mm_fmadd_pd(p, u, _mm_set1_pd(COS_1));
            p = _mm_fmadd_pd(p, u, _mm_set1_pd(COS_0));
            _mm_fmadd_pd(
                _mm_mul_pd(u, u),
                p,
                _mm_fmadd_pd(_mm_set1_pd(-0.5), u, _mm_set1_pd(1.0)),
            )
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
            quadrant2(sin_poly2(r, u), cos_poly2(u), quadrant)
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
unsafe fn linear_phase_avx2(
    phi0: &[f64],
    phi1: &[f64],
    amplitude: &[f64],
    cosine: bool,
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
        while index + 4 <= count {
            let base = phi0.as_ptr().add(index);
            let p0 = _mm256_loadu_pd(base);
            let p1 = _mm256_loadu_pd(phi1.as_ptr().add(index));
            let gain = _mm256_loadu_pd(amplitude.as_ptr().add(index));
            let phase = _mm256_fmadd_pd(p1, time, p0);
            let (sin, cos) = sincos4(phase);
            let carrier = _mm256_mul_pd(gain, p1);
            if cosine {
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
            let phase = phi0[index] + phi1[index] * t;
            let gain = amplitude[index];
            let freq = phi1[index];
            let (sin, cos) = crate::sincos::portable::sin_cos(phase);
            if cosine {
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
unsafe fn linear_phase_sse41(
    phi0: &[f64],
    phi1: &[f64],
    amplitude: &[f64],
    cosine: bool,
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
            if cosine {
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
            let phase = phi0[index] + phi1[index] * t;
            let gain = amplitude[index];
            let freq = phi1[index];
            let (sin, cos) = crate::sincos::portable::sin_cos(phase);
            if cosine {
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
            Some(unsafe { linear_phase_avx2(phi0, phi1, amplitude, cosine, t) })
        }
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `linear_phase_sse41` requires `sse4.1` + `fma`, confirmed
            // above; the slices are equal length.
            Some(unsafe { linear_phase_sse41(phi0, phi1, amplitude, cosine, t) })
        }
        _ => None,
    }
}

// ------------------------------------------------------- multi-argument banks

/// `sum A*trig(phase0 + sum m*v)` and its rate, four terms at a time.
#[target_feature(enable = "avx2,fma")]
unsafe fn multi_arg_avx2(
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
        while index + 4 <= count {
            let mut phase = _mm256_loadu_pd(phases.add(index));
            let mut phase_rate = _mm256_setzero_pd();
            for argument in 0..bank.arg_count {
                // Four little-endian i16 -> four f64, exactly as the scalar
                // column reader would decode them.
                let row = multipliers.add(argument * count + index);
                let packed = _mm_loadl_epi64(row.cast());
                let wide = _mm_cvtepi16_epi32(packed);
                let multiplier = _mm256_cvtepi32_pd(wide);
                phase = _mm256_fmadd_pd(multiplier, _mm256_set1_pd(values[argument]), phase);
                phase_rate = _mm256_fmadd_pd(
                    multiplier,
                    _mm256_set1_pd(value_rates[argument]),
                    phase_rate,
                );
            }
            let (sin, cos) = sincos4(phase);
            let gain = _mm256_loadu_pd(amplitudes.as_ptr().add(index));
            let carrier = _mm256_mul_pd(gain, phase_rate);
            if bank.cosine {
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
            if bank.cosine {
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
            Some(unsafe { multi_arg_avx2(bank, values, value_rates, amplitudes) })
        }
        _ => None,
    }
}

// ---------------------------------------------------------- triple banks

/// Per-epoch sums of a `term_schema` 1 bank, one term per vector.
#[target_feature(enable = "avx2,fma")]
unsafe fn triple_epochs4_avx2(
    bank: &crate::sincos::bank::TripleBank<'_>,
    epochs: [f64; 4],
) -> ([f64; 4], [f64; 4]) {
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract. The
    // payload is whole 24-byte records (`count = len / 24`), every read stays
    // inside it, and all accesses are unaligned.
    unsafe {
        let count = bank.count();
        let base = bank.terms.as_ptr().cast::<f64>();
        let time = _mm256_loadu_pd(epochs.as_ptr());
        let mut cosine = _mm256_setzero_pd();
        let mut sine = _mm256_setzero_pd();
        for index in 0..count {
            let term = base.add(index * 3);
            let amplitude = _mm256_set1_pd(core::ptr::read_unaligned(term));
            let phase0 = _mm256_set1_pd(core::ptr::read_unaligned(term.add(1)));
            let frequency = _mm256_set1_pd(core::ptr::read_unaligned(term.add(2)));
            let phase = _mm256_fmadd_pd(frequency, time, phase0);
            let (sin, cos) = sincos4(phase);
            cosine = _mm256_fmadd_pd(amplitude, cos, cosine);
            sine = _mm256_fmadd_pd(_mm256_mul_pd(amplitude, frequency), sin, sine);
        }
        let mut out_cosine = [0.0; 4];
        let mut out_sine = [0.0; 4];
        _mm256_storeu_pd(out_cosine.as_mut_ptr(), cosine);
        _mm256_storeu_pd(out_sine.as_mut_ptr(), sine);
        (out_cosine, out_sine)
    }
}

/// Runs the four-epoch triple bank with `strategy`, or `None` when it is not a
/// SIMD kernel this CPU can run.
pub(super) fn triple_epochs4(
    strategy: Strategy,
    bank: &crate::sincos::bank::TripleBank<'_>,
    epochs: [f64; 4],
) -> Option<([f64; 4], [f64; 4])> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `triple_epochs4_avx2` requires `avx2` + `fma`, confirmed
            // above; the payload is whole 24-byte records.
            Some(unsafe { triple_epochs4_avx2(bank, epochs) })
        }
        _ => None,
    }
}

/// Transposes four `A, B, C` term records into three vectors.
///
/// `p` points at 12 consecutive `f64` values (96 bytes) and may be unaligned.
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn load_triples4(p: *const f64) -> (__m256d, __m256d, __m256d) {
    // SAFETY: `avx2` is guaranteed by the caller; `p` points at 12 `f64`s and
    // `_mm_loadu_pd` accepts unaligned addresses, so the reads stay in bounds.
    unsafe {
        let x0 = _mm_loadu_pd(p); // a0 b0
        let x1 = _mm_loadu_pd(p.add(2)); // c0 a1
        let x2 = _mm_loadu_pd(p.add(4)); // b1 c1
        let x3 = _mm_loadu_pd(p.add(6)); // a2 b2
        let x4 = _mm_loadu_pd(p.add(8)); // c2 a3
        let x5 = _mm_loadu_pd(p.add(10)); // b3 c3

        // `_mm_shuffle_pd(a, b, imm)`: res[0] = a[imm & 1], res[1] = b[imm >> 1].
        let a_lo = _mm_shuffle_pd(x0, x1, 0b10); // a0 a1
        let a_hi = _mm_shuffle_pd(x3, x4, 0b10); // a2 a3
        let b_lo = _mm_shuffle_pd(x0, x2, 0b01); // b0 b1
        let b_hi = _mm_shuffle_pd(x3, x5, 0b01); // b2 b3
        let c_lo = _mm_shuffle_pd(x1, x2, 0b10); // c0 c1
        let c_hi = _mm_shuffle_pd(x4, x5, 0b10); // c2 c3

        (
            _mm256_set_m128d(a_hi, a_lo),
            _mm256_set_m128d(b_hi, b_lo),
            _mm256_set_m128d(c_hi, c_lo),
        )
    }
}

/// `(sum A*cos, sum A*C*sin)` for a `term_schema` 1 bank, four terms per vector.
#[target_feature(enable = "avx2,fma")]
unsafe fn triple_sums_avx2(terms: &[u8], t: f64, with_sine: bool) -> (f64, f64) {
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract. The
    // payload is whole 24-byte records, every 96-byte group is inside it and the
    // loads are unaligned.
    unsafe {
        let count = terms.len() / 24;
        let base = terms.as_ptr().cast::<f64>();
        let time = _mm256_set1_pd(t);
        let mut cosine = _mm256_setzero_pd();
        let mut sine = _mm256_setzero_pd();
        let mut index = 0;
        while index + 4 <= count {
            let (a, b, c) = load_triples4(base.add(index * 3));
            let phase = _mm256_fmadd_pd(c, time, b);
            let (sin, cos) = sincos4(phase);
            cosine = _mm256_fmadd_pd(a, cos, cosine);
            if with_sine {
                sine = _mm256_fmadd_pd(_mm256_mul_pd(a, c), sin, sine);
            }
            index += 4;
        }
        let mut total = hsum4(cosine);
        let mut total_sine = hsum4(sine);
        while index < count {
            let term = index * 24;
            let amplitude = crate::sincos::bank::triple_value(terms, term);
            let phase0 = crate::sincos::bank::triple_value(terms, term + 8);
            let frequency = crate::sincos::bank::triple_value(terms, term + 16);
            let (sin, cos) = crate::sincos::portable::sin_cos(phase0 + frequency * t);
            total += amplitude * cos;
            total_sine += amplitude * frequency * sin;
            index += 1;
        }
        (total, total_sine)
    }
}

/// Runs the one-epoch triple bank with `strategy`, or `None` when it is not a
/// SIMD kernel this CPU can run.
pub(super) fn triple_epochs1(
    strategy: Strategy,
    bank: &crate::sincos::bank::TripleBank<'_>,
    t: f64,
    with_sine: bool,
) -> Option<(f64, f64)> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `triple_sums_avx2` requires `avx2` + `fma`, confirmed
            // above; the payload is whole 24-byte records.
            Some(unsafe { triple_sums_avx2(bank.terms, t, with_sine) })
        }
        _ => None,
    }
}

// ------------------------------------------------------ triple SoA banks

/// `(sum A*cos, sum A*C*sin)` for a SoA triple bank, four terms per vector.
#[target_feature(enable = "avx2,fma")]
unsafe fn triple_soa_sums_avx2(
    a: &[f64],
    b: &[f64],
    c: &[f64],
    t: f64,
    with_sine: bool,
) -> (f64, f64) {
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract. The
    // caller checked that the three columns have equal length, the loop keeps
    // every 4-lane load inside them, and all accesses are unaligned.
    unsafe {
        let count = a.len();
        let time = _mm256_set1_pd(t);
        let mut cosine = _mm256_setzero_pd();
        let mut sine = _mm256_setzero_pd();
        let mut index = 0;
        while index + 4 <= count {
            let amplitude = _mm256_loadu_pd(a.as_ptr().add(index));
            let phase0 = _mm256_loadu_pd(b.as_ptr().add(index));
            let frequency = _mm256_loadu_pd(c.as_ptr().add(index));
            let phase = _mm256_fmadd_pd(frequency, time, phase0);
            let (sin, cos) = sincos4(phase);
            cosine = _mm256_fmadd_pd(amplitude, cos, cosine);
            if with_sine {
                sine = _mm256_fmadd_pd(_mm256_mul_pd(amplitude, frequency), sin, sine);
            }
            index += 4;
        }
        let mut total = hsum4(cosine);
        let mut total_sine = hsum4(sine);
        while index < count {
            let amplitude = a[index];
            let frequency = c[index];
            let (sin, cos) = crate::sincos::portable::sin_cos(b[index] + frequency * t);
            total += amplitude * cos;
            total_sine += amplitude * frequency * sin;
            index += 1;
        }
        (total, total_sine)
    }
}

/// Per-epoch sums of a SoA triple bank, four terms per vector per epoch.
#[target_feature(enable = "avx2,fma")]
unsafe fn triple_soa_epochs4_avx2(
    a: &[f64],
    b: &[f64],
    c: &[f64],
    epochs: [f64; 4],
) -> ([f64; 4], [f64; 4]) {
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract; the
    // columns have equal length (checked by the caller) and every 4-lane load
    // stays inside them.
    unsafe {
        let count = a.len();
        let mut cosine = [_mm256_setzero_pd(); 4];
        let mut sine = [_mm256_setzero_pd(); 4];
        let mut index = 0;
        while index + 4 <= count {
            let amplitude = _mm256_loadu_pd(a.as_ptr().add(index));
            let phase0 = _mm256_loadu_pd(b.as_ptr().add(index));
            let frequency = _mm256_loadu_pd(c.as_ptr().add(index));
            let carrier = _mm256_mul_pd(amplitude, frequency);
            let mut lane = 0;
            while lane < 4 {
                let time = _mm256_set1_pd(epochs[lane]);
                let phase = _mm256_fmadd_pd(frequency, time, phase0);
                let (sin, cos) = sincos4(phase);
                cosine[lane] = _mm256_fmadd_pd(amplitude, cos, cosine[lane]);
                sine[lane] = _mm256_fmadd_pd(carrier, sin, sine[lane]);
                lane += 1;
            }
            index += 4;
        }
        let mut out_cosine = [0.0; 4];
        let mut out_sine = [0.0; 4];
        let mut lane = 0;
        while lane < 4 {
            out_cosine[lane] = hsum4(cosine[lane]);
            out_sine[lane] = hsum4(sine[lane]);
            lane += 1;
        }
        while index < count {
            // At most three leftover terms. They go through the same fused
            // phase and the same `sincos4` as the vector body, so the lane
            // matches the AoS four-epoch kernel up to the summation order.
            let amplitude = a[index];
            let phase0 = b[index];
            let frequency = c[index];
            let carrier = amplitude * frequency;
            let time = _mm256_set1_pd(frequency);
            let base = _mm256_set1_pd(phase0);
            let mut lane = 0;
            while lane < 4 {
                let phase = _mm256_fmadd_pd(time, _mm256_set1_pd(epochs[lane]), base);
                let (sin, cos) = sincos4(phase);
                let cos = _mm_cvtsd_f64(_mm256_castpd256_pd128(cos));
                let sin = _mm_cvtsd_f64(_mm256_castpd256_pd128(sin));
                out_cosine[lane] += amplitude * cos;
                out_sine[lane] += carrier * sin;
                lane += 1;
            }
            index += 1;
        }
        (out_cosine, out_sine)
    }
}

/// `(sum A*cos, sum A*C*sin)` for a SoA triple bank, two terms per vector.
#[target_feature(enable = "sse4.1,fma")]
unsafe fn triple_soa_sums_sse41(
    a: &[f64],
    b: &[f64],
    c: &[f64],
    t: f64,
    with_sine: bool,
) -> (f64, f64) {
    // SAFETY: `sse4.1` + `fma` are guaranteed by this function's contract. The
    // caller checked that the three columns have equal length, the loop keeps
    // every 2-lane load inside them, and all accesses are unaligned.
    unsafe {
        let count = a.len();
        let time = _mm_set1_pd(t);
        let mut cosine = _mm_setzero_pd();
        let mut sine = _mm_setzero_pd();
        let mut index = 0;
        while index + 2 <= count {
            let amplitude = _mm_loadu_pd(a.as_ptr().add(index));
            let phase0 = _mm_loadu_pd(b.as_ptr().add(index));
            let frequency = _mm_loadu_pd(c.as_ptr().add(index));
            let phase = _mm_fmadd_pd(frequency, time, phase0);
            let (sin, cos) = sse::sincos2_inner(phase);
            cosine = _mm_fmadd_pd(amplitude, cos, cosine);
            if with_sine {
                sine = _mm_fmadd_pd(_mm_mul_pd(amplitude, frequency), sin, sine);
            }
            index += 2;
        }
        let mut total = hsum2(cosine);
        let mut total_sine = hsum2(sine);
        while index < count {
            let amplitude = a[index];
            let frequency = c[index];
            let (sin, cos) = crate::sincos::portable::sin_cos(b[index] + frequency * t);
            total += amplitude * cos;
            total_sine += amplitude * frequency * sin;
            index += 1;
        }
        (total, total_sine)
    }
}

/// Runs the one-epoch triple SoA bank with `strategy`, or `None` when it is not
/// a SIMD kernel this CPU can run.
pub(super) fn triple_soa_epochs1(
    strategy: Strategy,
    bank: &crate::sincos::bank::TripleSoa<'_>,
    t: f64,
    with_sine: bool,
) -> Option<(f64, f64)> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `triple_soa_sums_avx2` requires `avx2` + `fma`, confirmed
            // above; the caller checked the column lengths.
            Some(unsafe { triple_soa_sums_avx2(bank.a, bank.b, bank.c, t, with_sine) })
        }
        Strategy::Sse41 if sse41_available() => {
            // SAFETY: `triple_soa_sums_sse41` requires `sse4.1` + `fma`,
            // confirmed above; the caller checked the column lengths.
            Some(unsafe { triple_soa_sums_sse41(bank.a, bank.b, bank.c, t, with_sine) })
        }
        _ => None,
    }
}

/// Runs the four-epoch triple SoA bank with `strategy`, or `None` when it is not
/// a SIMD kernel this CPU can run.
///
/// The SSE4.1 tier has no four-lane form and runs four one-epoch passes, which
/// keeps every lane identical to a single-epoch call.
pub(super) fn triple_soa_epochs4(
    strategy: Strategy,
    bank: &crate::sincos::bank::TripleSoa<'_>,
    epochs: [f64; 4],
) -> Option<([f64; 4], [f64; 4])> {
    match strategy {
        Strategy::Avx2 if avx2_available() => {
            // SAFETY: `triple_soa_epochs4_avx2` requires `avx2` + `fma`,
            // confirmed above; the columns are equal length.
            Some(unsafe { triple_soa_epochs4_avx2(bank.a, bank.b, bank.c, epochs) })
        }
        Strategy::Sse41 if sse41_available() => {
            let mut cosine = [0.0; 4];
            let mut sine = [0.0; 4];
            for lane in 0..4 {
                // SAFETY: `sse4.1` + `fma` confirmed above; same column check.
                let (cos, sin) =
                    unsafe { triple_soa_sums_sse41(bank.a, bank.b, bank.c, epochs[lane], true) };
                cosine[lane] = cos;
                sine[lane] = sin;
            }
            Some((cosine, sine))
        }
        _ => None,
    }
}
