//! AVX2+FMA (4 lanes) and SSE4.1+FMA (2 lanes) kernels.
//!
//! This is one of the two `unsafe` sites of the workspace (the other is
//! `octant-data/src/mmap.rs`). Everything below is `#[target_feature]`-gated and
//! only reachable through [`detect`]/[`for_kind`], which consult
//! `is_x86_feature_detected!` first, so safe callers never execute an
//! unsupported instruction.
//!
//! # Data layout
//!
//! Sections keep the container's array-of-structs layout: `A`, `B`, `C` as three
//! consecutive little-endian `f64`. Four terms are therefore 96 bytes and are
//! transposed into `A`, `B`, `C` vectors with three 128-bit loads and six
//! `unpck`/`shuf` pairs per group ([`load4`]); `vgather` is deliberately not used
//! because it is microcoded on Zen and slower than the shuffle network.
//!
//! The batch-by-date kernel ([`state4`]) needs no transpose at all: `A`, `B` and
//! `C` are broadcast and the four time arguments live in the lanes.
//!
//! # Numerics
//!
//! Both ISAs run the same algorithm as `eval::sincos`: a two-constant
//! `pi/2` reduction through FMA, then the Remez polynomial. The vector code is
//! bit-comparable with the scalar kernel up to the summation order (four partial
//! sums folded at the end), which the kernel-equivalence tests pin at `1e-13`.
//!
//! On Zen the 256-bit path splits into two 128-bit micro-ops, so AVX2 and SSE
//! deliver the same per-element throughput; AVX2 still wins on instruction
//! count, and both are far ahead of the scalar loop. See `docs/benchmarks.md`.

#![allow(unsafe_code)]
// The `unsafe` blocks below are explicit on purpose: every function documents
// its target-feature and memory-layout preconditions. Rust 1.86+ treats
// intrinsics whose features are already enabled as safe calls, which makes those
// blocks redundant *there*, while MSRV 1.85 still requires them; allowing
// `unused_unsafe` keeps both toolchains warning-free under `-D warnings`.
#![allow(unused_unsafe)]

use core::arch::x86_64::*;

use super::coeffs::{COS_0, COS_1, COS_2, COS_3, COS_4, COS_5};
use super::coeffs::{SIN_0, SIN_1, SIN_2, SIN_3, SIN_4, SIN_5};
use super::scalar::read_term;
use super::{KernelKind, Kernels, TERM_SIZE};

/// `1.5 * 2^52`; see `eval::sincos` for why it is not `2^52`.
const MAGIC: f64 = 6_755_399_441_055_744.0;
/// `2/pi`, correctly rounded to `f64`.
const FRAC_2_PI: f64 = 0.636_619_772_367_581_3;
/// `pi/2` to 53 bits.
const PIO2_HI: f64 = core::f64::consts::FRAC_PI_2;
/// The next 53 bits of `pi/2`.
const PIO2_LO: f64 = 6.123_233_995_736_766e-17;

// ---------------------------------------------------------------- feature gates

fn avx2_supported() -> bool {
    std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma")
}

fn sse41_supported() -> bool {
    std::is_x86_feature_detected!("sse4.1") && std::is_x86_feature_detected!("fma")
}

/// Best kernel this CPU can run, or `None` when neither ISA is available.
pub(crate) fn detect() -> Option<Kernels> {
    if avx2_supported() {
        Some(AVX2)
    } else if sse41_supported() {
        Some(SSE4_1)
    } else {
        None
    }
}

/// Kernel of an explicitly requested kind, if the CPU supports it.
#[cfg(any(test, feature = "bench-kernels"))]
pub(crate) fn for_kind(kind: KernelKind) -> Option<Kernels> {
    match kind {
        KernelKind::Avx2 if avx2_supported() => Some(AVX2),
        KernelKind::Sse41 if sse41_supported() => Some(SSE4_1),
        _ => None,
    }
}

// ---------------------------------------------------------------- avx2 helpers

/// Reduces four arguments to `(|r| <= pi/4, r*r, quadrant)`.
#[inline]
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
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn sin_poly4(r: __m256d, u: __m256d) -> __m256d {
    // SAFETY: `avx2` and `fma` are guaranteed by this function's contract;
    // every intrinsic below only touches SIMD registers.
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
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn cos_poly4(u: __m256d) -> __m256d {
    // SAFETY: `avx2` and `fma` are guaranteed by this function's contract;
    // every intrinsic below only touches SIMD registers.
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
#[inline]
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
unsafe fn sin_cos4(x: __m256d) -> (__m256d, __m256d) {
    // SAFETY: the three helpers it calls require exactly `avx2` and `fma`, which
    // this function's contract provides.
    unsafe {
        let (r, u, quadrant) = reduce4(x);
        quadrant4(sin_poly4(r, u), cos_poly4(u), quadrant)
    }
}

/// `cos` of four arguments (the `position`-only path).
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn cos4(x: __m256d) -> __m256d {
    // SAFETY: `reduce4`, `sin_poly4` and `cos_poly4` require exactly `avx2` and
    // `fma`, which this function's contract provides.
    unsafe {
        let (r, u, quadrant) = reduce4(x);
        let one = _mm256_set1_epi64x(1);
        let two = _mm256_set1_epi64x(2);
        let odd = _mm256_slli_epi64(_mm256_and_si256(quadrant, one), 63);
        let sign = _mm256_slli_epi64(_mm256_and_si256(_mm256_add_epi64(quadrant, one), two), 62);
        let selected = _mm256_blendv_pd(cos_poly4(u), sin_poly4(r, u), _mm256_castsi256_pd(odd));
        _mm256_xor_pd(selected, _mm256_castsi256_pd(sign))
    }
}

/// Transposes four `A, B, C` term records into three vectors.
///
/// `p` must point at 12 consecutive `f64` values (96 bytes, one term = 3 values)
/// and may be unaligned.
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn load4(p: *const f64) -> (__m256d, __m256d, __m256d) {
    // SAFETY: `p` points at 12 consecutive `f64` values (96 bytes) per this
    // function's contract, and `_mm_loadu_pd` accepts unaligned addresses, so the
    // reads stay in bounds and need no alignment.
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

/// Sums the four lanes of `v`.
#[inline]
#[target_feature(enable = "avx")]
unsafe fn hsum4(v: __m256d) -> f64 {
    // SAFETY: `avx` is implied by `avx2`; the intrinsics only touch SIMD registers.
    unsafe {
        let low = _mm256_castpd256_pd128(v);
        let high = _mm256_extractf128_pd(v, 1);
        let pair = _mm_add_pd(low, high);
        let total = _mm_add_sd(pair, _mm_unpackhi_pd(pair, pair));
        _mm_cvtsd_f64(total)
    }
}

// ---------------------------------------------------------------- avx2 kernels

/// `(sum A cos, sum A C sin)` over the terms, four at a time.
#[target_feature(enable = "avx2,fma")]
unsafe fn state_avx2(terms: &[u8], t: f64) -> (f64, f64) {
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract. Terms
    // are little-endian `f64` triples and x86-64 is little-endian, so the bytes
    // can be read in place; `terms.len()` is a multiple of `TERM_SIZE` because
    // the container parser rejects any other section length.
    // SAFETY: `avx2` + `fma` are guaranteed by this function's contract. Terms are
    // little-endian `f64` triples and x86-64 is little-endian, so the bytes can be
    // read in place; `count = len / 24` keeps every 96-byte group inside the slice,
    // and all loads are unaligned.
    unsafe {
        let base = terms.as_ptr().cast::<f64>();
        let count = terms.len() / TERM_SIZE;
        let t_vector = _mm256_set1_pd(t);
        let mut cosine = _mm256_setzero_pd();
        let mut sine = _mm256_setzero_pd();

        let mut index = 0;
        while index + 4 <= count {
            let (a, b, c) = load4(base.add(index * 3));
            let argument = _mm256_fmadd_pd(c, t_vector, b);
            let (sin, cos) = sin_cos4(argument);
            cosine = _mm256_fmadd_pd(a, cos, cosine);
            sine = _mm256_fmadd_pd(_mm256_mul_pd(a, c), sin, sine);
            index += 4;
        }

        let mut cosine_sum = hsum4(cosine);
        let mut sine_sum = hsum4(sine);
        while index < count {
            let term = index * TERM_SIZE;
            let a = read_term(terms, term);
            let b = read_term(terms, term + 8);
            let c = read_term(terms, term + 16);
            // Hardware FMA is enabled for this function, so the argument is
            // correctly rounded even though the portable kernel cannot promise
            // that on targets without `fma`.
            let (sin, cos) = super::sincos::sin_cos(c.mul_add(t, b));
            cosine_sum = a.mul_add(cos, cosine_sum);
            sine_sum = (a * c).mul_add(sin, sine_sum);
            index += 1;
        }
        (cosine_sum, sine_sum)
    }
}

/// `sum A cos` over the terms, four at a time.
#[target_feature(enable = "avx2,fma")]
unsafe fn position_avx2(terms: &[u8], t: f64) -> f64 {
    // SAFETY: see `state_avx2`.
    // SAFETY: see `state_avx2`; the same bounds and uint alignment argument applies.
    unsafe {
        let base = terms.as_ptr().cast::<f64>();
        let count = terms.len() / TERM_SIZE;
        let t_vector = _mm256_set1_pd(t);
        let mut cosine = _mm256_setzero_pd();

        let mut index = 0;
        while index + 4 <= count {
            let (a, b, c) = load4(base.add(index * 3));
            let argument = _mm256_fmadd_pd(c, t_vector, b);
            cosine = _mm256_fmadd_pd(a, cos4(argument), cosine);
            index += 4;
        }

        let mut cosine_sum = hsum4(cosine);
        while index < count {
            let term = index * TERM_SIZE;
            let a = read_term(terms, term);
            let b = read_term(terms, term + 8);
            let c = read_term(terms, term + 16);
            let (_, cos) = super::sincos::sin_cos(c.mul_add(t, b));
            cosine_sum = a.mul_add(cos, cosine_sum);
            index += 1;
        }
        cosine_sum
    }
}

/// Per-lane `(sum A cos, sum A C sin)` for four time arguments.
#[target_feature(enable = "avx2,fma")]
unsafe fn state4_avx2(terms: &[u8], ts: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    // SAFETY: see `state_avx2`; additionally `ts` is a local array of four
    // `f64`, so the unaligned load and the stores stay in bounds.
    // SAFETY: see `state_avx2`; additionally `ts` is a local array of four `f64`,
    // so the unaligned load and the stores stay in bounds.
    unsafe {
        let base = terms.as_ptr().cast::<f64>();
        let count = terms.len() / TERM_SIZE;
        let t_vector = _mm256_loadu_pd(ts.as_ptr());
        let mut cosine = _mm256_setzero_pd();
        let mut sine = _mm256_setzero_pd();

        for index in 0..count {
            let p = base.add(index * 3);
            // The term bytes come from an arbitrary `&[u8]` (a caller slice or a
            // memory map), so nothing here may assume 8-byte alignment.
            // `read_unaligned` has no alignment precondition, and LLVM folds the
            // load into the broadcast (`vbroadcastsd` accepts unaligned memory).
            let a = _mm256_set1_pd(core::ptr::read_unaligned(p));
            let b = _mm256_set1_pd(core::ptr::read_unaligned(p.add(1)));
            let c = _mm256_set1_pd(core::ptr::read_unaligned(p.add(2)));
            let argument = _mm256_fmadd_pd(c, t_vector, b);
            let (sin, cos) = sin_cos4(argument);
            cosine = _mm256_fmadd_pd(a, cos, cosine);
            sine = _mm256_fmadd_pd(_mm256_mul_pd(a, c), sin, sine);
        }

        let mut cosine_sums = [0.0; 4];
        let mut sine_sums = [0.0; 4];
        _mm256_storeu_pd(cosine_sums.as_mut_ptr(), cosine);
        _mm256_storeu_pd(sine_sums.as_mut_ptr(), sine);
        (cosine_sums, sine_sums)
    }
}

// ---------------------------------------------------------------- sse4.1 helpers

/// Reduces two arguments to `(|r| <= pi/4, r*r, quadrant)`.
#[inline]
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
#[inline]
#[target_feature(enable = "sse4.1,fma")]
unsafe fn sin_poly2(r: __m128d, u: __m128d) -> __m128d {
    // SAFETY: `sse4.1` and `fma` are guaranteed by this function's contract;
    // every intrinsic below only touches SIMD registers.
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
#[inline]
#[target_feature(enable = "sse4.1,fma")]
unsafe fn cos_poly2(u: __m128d) -> __m128d {
    // SAFETY: `sse4.1` and `fma` are guaranteed by this function's contract;
    // every intrinsic below only touches SIMD registers.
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
#[inline]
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

/// `sin`/`cos` of two arguments.
#[inline]
#[target_feature(enable = "sse4.1,fma")]
unsafe fn sin_cos2(x: __m128d) -> (__m128d, __m128d) {
    // SAFETY: `reduce2` and `quadrant2` require exactly `sse4.1` and `fma`, which
    // this function's contract provides.
    unsafe {
        let (r, u, quadrant) = reduce2(x);
        quadrant2(sin_poly2(r, u), cos_poly2(u), quadrant)
    }
}

/// `cos` of two arguments.
#[inline]
#[target_feature(enable = "sse4.1,fma")]
unsafe fn cos2(x: __m128d) -> __m128d {
    // SAFETY: `reduce2`, `sin_poly2` and `cos_poly2` require exactly `sse4.1` and
    // `fma`, which this function's contract provides.
    unsafe {
        let (r, u, quadrant) = reduce2(x);
        let one = _mm_set1_epi64x(1);
        let two = _mm_set1_epi64x(2);
        let odd = _mm_slli_epi64(_mm_and_si128(quadrant, one), 63);
        let sign = _mm_slli_epi64(_mm_and_si128(_mm_add_epi64(quadrant, one), two), 62);
        let selected = _mm_blendv_pd(cos_poly2(u), sin_poly2(r, u), _mm_castsi128_pd(odd));
        _mm_xor_pd(selected, _mm_castsi128_pd(sign))
    }
}

/// Transposes two `A, B, C` term records into two-lane vectors.
#[inline]
#[target_feature(enable = "sse4.1,fma")]
unsafe fn load2(p: *const f64) -> (__m128d, __m128d, __m128d) {
    // SAFETY: `p` points at six consecutive `f64` values (48 bytes) per this
    // function's contract, and `_mm_loadu_pd` accepts unaligned addresses.
    unsafe {
        let x0 = _mm_loadu_pd(p); // a0 b0
        let x1 = _mm_loadu_pd(p.add(2)); // c0 a1
        let x2 = _mm_loadu_pd(p.add(4)); // b1 c1
        (
            _mm_shuffle_pd(x0, x1, 0b10), // a0 a1
            _mm_shuffle_pd(x0, x2, 0b01), // b0 b1
            _mm_shuffle_pd(x1, x2, 0b10), // c0 c1
        )
    }
}

/// Sums the two lanes of `v`.
#[inline]
#[target_feature(enable = "sse4.1,fma")]
unsafe fn hsum2(v: __m128d) -> f64 {
    // SAFETY: `sse4.1` is guaranteed by this function's contract; the intrinsics
    // only touch SIMD registers.
    unsafe {
        let total = _mm_add_sd(v, _mm_unpackhi_pd(v, v));
        _mm_cvtsd_f64(total)
    }
}

// ---------------------------------------------------------------- sse4.1 kernels

/// `(sum A cos, sum A C sin)` over the terms, two at a time.
#[target_feature(enable = "sse4.1,fma")]
unsafe fn state_sse41(terms: &[u8], t: f64) -> (f64, f64) {
    // SAFETY: `sse4.1` + `fma` are guaranteed by this function's contract; see
    // `state_avx2` for the layout argument.
    // SAFETY: `sse4.1` + `fma` are guaranteed by this function's contract; see
    // `state_avx2` for the bounds and endianness argument. All loads are unaligned.
    unsafe {
        let base = terms.as_ptr().cast::<f64>();
        let count = terms.len() / TERM_SIZE;
        let t_vector = _mm_set1_pd(t);
        let mut cosine = _mm_setzero_pd();
        let mut sine = _mm_setzero_pd();

        let mut index = 0;
        while index + 2 <= count {
            let (a, b, c) = load2(base.add(index * 3));
            let argument = _mm_fmadd_pd(c, t_vector, b);
            let (sin, cos) = sin_cos2(argument);
            cosine = _mm_fmadd_pd(a, cos, cosine);
            sine = _mm_fmadd_pd(_mm_mul_pd(a, c), sin, sine);
            index += 2;
        }

        let mut cosine_sum = hsum2(cosine);
        let mut sine_sum = hsum2(sine);
        while index < count {
            let term = index * TERM_SIZE;
            let a = read_term(terms, term);
            let b = read_term(terms, term + 8);
            let c = read_term(terms, term + 16);
            // Hardware FMA is enabled for this function, so the argument is
            // correctly rounded even though the portable kernel cannot promise
            // that on targets without `fma`.
            let (sin, cos) = super::sincos::sin_cos(c.mul_add(t, b));
            cosine_sum = a.mul_add(cos, cosine_sum);
            sine_sum = (a * c).mul_add(sin, sine_sum);
            index += 1;
        }
        (cosine_sum, sine_sum)
    }
}

/// `sum A cos` over the terms, two at a time.
#[target_feature(enable = "sse4.1,fma")]
unsafe fn position_sse41(terms: &[u8], t: f64) -> f64 {
    // SAFETY: see `state_avx2`.
    // SAFETY: see `state_avx2`; the same bounds and alignment argument applies.
    unsafe {
        let base = terms.as_ptr().cast::<f64>();
        let count = terms.len() / TERM_SIZE;
        let t_vector = _mm_set1_pd(t);
        let mut cosine = _mm_setzero_pd();

        let mut index = 0;
        while index + 2 <= count {
            let (a, b, c) = load2(base.add(index * 3));
            let argument = _mm_fmadd_pd(c, t_vector, b);
            cosine = _mm_fmadd_pd(a, cos2(argument), cosine);
            index += 2;
        }

        let mut cosine_sum = hsum2(cosine);
        while index < count {
            let term = index * TERM_SIZE;
            let a = read_term(terms, term);
            let b = read_term(terms, term + 8);
            let c = read_term(terms, term + 16);
            let (_, cos) = super::sincos::sin_cos(c.mul_add(t, b));
            cosine_sum = a.mul_add(cos, cosine_sum);
            index += 1;
        }
        cosine_sum
    }
}

/// Per-lane sums for four time arguments, two lanes at a time.
#[target_feature(enable = "sse4.1,fma")]
unsafe fn state4_sse41(terms: &[u8], ts: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    // SAFETY: see `state_avx2`; `ts` is a local four-element array.
    // SAFETY: see `state_avx2`; `ts` is a local four-element array and every load is
    // unaligned.
    unsafe {
        let base = terms.as_ptr().cast::<f64>();
        let count = terms.len() / TERM_SIZE;
        let mut cosine_sums = [0.0; 4];
        let mut sine_sums = [0.0; 4];
        for pair in 0..2 {
            let t_vector = _mm_loadu_pd(ts.as_ptr().add(pair * 2));
            let mut cosine = _mm_setzero_pd();
            let mut sine = _mm_setzero_pd();
            for index in 0..count {
                let p = base.add(index * 3);
                // Unaligned reads: the section slice has no alignment guarantee.
                let (a, b, c) = (
                    core::ptr::read_unaligned(p),
                    core::ptr::read_unaligned(p.add(1)),
                    core::ptr::read_unaligned(p.add(2)),
                );
                let argument = _mm_fmadd_pd(_mm_set1_pd(c), t_vector, _mm_set1_pd(b));
                let (sin, cos) = sin_cos2(argument);
                cosine = _mm_fmadd_pd(_mm_set1_pd(a), cos, cosine);
                sine = _mm_fmadd_pd(_mm_set1_pd(a * c), sin, sine);
            }
            let mut pair_cosine = [0.0; 2];
            let mut pair_sine = [0.0; 2];
            _mm_storeu_pd(pair_cosine.as_mut_ptr(), cosine);
            _mm_storeu_pd(pair_sine.as_mut_ptr(), sine);
            cosine_sums[pair * 2..pair * 2 + 2].copy_from_slice(&pair_cosine);
            sine_sums[pair * 2..pair * 2 + 2].copy_from_slice(&pair_sine);
        }
        (cosine_sums, sine_sums)
    }
}

// ---------------------------------------------------------------- safe wrappers
//
// Each wrapper is a safe function whose body is a single `unsafe` call. The
// safety argument is identical for all of them and rests on the fact that the
// `Kernels` constants below are private to this module: the only way to obtain
// one is `detect()` or `for_kind()`, both of which check the CPU features.

/// Safe entry point for the AVX2 kernel set.
fn state(terms: &[u8], t: f64) -> (f64, f64) {
    debug_assert!(avx2_supported());
    // SAFETY: `AVX2` is only reachable through `detect`/`for_kind`, which check
    // `avx2` + `fma` before handing it out.
    unsafe { state_avx2(terms, t) }
}

fn position(terms: &[u8], t: f64) -> f64 {
    debug_assert!(avx2_supported());
    // SAFETY: as in `state`.
    unsafe { position_avx2(terms, t) }
}

fn state4(terms: &[u8], ts: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    debug_assert!(avx2_supported());
    // SAFETY: as in `state`.
    unsafe { state4_avx2(terms, ts) }
}

/// Safe entry point for the SSE4.1 kernel set.
fn state_2(terms: &[u8], t: f64) -> (f64, f64) {
    debug_assert!(sse41_supported());
    // SAFETY: `SSE4_1` is only reachable through `detect`/`for_kind`, which check
    // `sse4.1` + `fma` before handing it out.
    unsafe { state_sse41(terms, t) }
}

fn position_2(terms: &[u8], t: f64) -> f64 {
    debug_assert!(sse41_supported());
    // SAFETY: as in `state_2`.
    unsafe { position_sse41(terms, t) }
}

fn state4_2(terms: &[u8], ts: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    debug_assert!(sse41_supported());
    // SAFETY: as in `state_2`.
    unsafe { state4_sse41(terms, ts) }
}

/// The AVX2 kernel set.
pub(crate) const AVX2: Kernels = Kernels::new(KernelKind::Avx2, state, position, state4);

/// The SSE4.1 kernel set.
pub(crate) const SSE4_1: Kernels = Kernels::new(KernelKind::Sse41, state_2, position_2, state4_2);

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// Exposes the 3x4 transpose for the unit tests.
    pub(crate) fn decode4(values: &[f64; 12]) -> ([f64; 4], [f64; 4], [f64; 4]) {
        assert!(avx2_supported(), "transpose test needs avx2");
        // SAFETY: `values` is a 12-element array and we only read it; the CPU
        // check above guarantees `avx2` + `fma` (both are implied by `avx2`).
        unsafe {
            let (a, b, c) = load4(values.as_ptr());
            let mut out = ([0.0; 4], [0.0; 4], [0.0; 4]);
            _mm256_storeu_pd(out.0.as_mut_ptr(), a);
            _mm256_storeu_pd(out.1.as_mut_ptr(), b);
            _mm256_storeu_pd(out.2.as_mut_ptr(), c);
            out
        }
    }

    /// Exposes the 3x2 transpose for the unit tests.
    pub(crate) fn decode2(values: &[f64; 6]) -> ([f64; 2], [f64; 2], [f64; 2]) {
        assert!(sse41_supported(), "transpose test needs sse4.1");
        // SAFETY: `values` is a six-element array and we only read it.
        unsafe {
            let (a, b, c) = load2(values.as_ptr());
            let mut out = ([0.0; 2], [0.0; 2], [0.0; 2]);
            _mm_storeu_pd(out.0.as_mut_ptr(), a);
            _mm_storeu_pd(out.1.as_mut_ptr(), b);
            _mm_storeu_pd(out.2.as_mut_ptr(), c);
            out
        }
    }
}
