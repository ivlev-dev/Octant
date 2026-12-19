//! Portable polynomial `sin`/`cos`: no intrinsics, no `libm`, `no_std` ready.
//!
//! # Algorithm
//!
//! ```text
//! k = rint(x * 2/pi)            the magic-number rounding is exact for |x| <= 1e8
//! r = fma(-k, pi/2_hi, x)       correctly rounded: x and k*pi/2_hi cancel exactly
//! r = fma(-k, pi/2_lo, r)       adds the next 53 bits of pi/2
//! sin(x), cos(x)                from the minimax series on |r| <= pi/4
//! ```
//!
//! `fma` rounds the *whole* `x - k*pi/2_hi` once, so the error is half an ULP of
//! `r` (bounded by `pi/4`), not of `x`: that is why two constants suffice where
//! a non-fused implementation needs three.
//!
//! # Targets without hardware FMA
//!
//! Without a fused multiply-add the product `k * pi/2` rounds and the reduction
//! loses up to half an ULP of `x`. The kernel therefore switches to a
//! three-constant reduction whose *first* product is exact by construction:
//!
//! ```text
//! r = x - k*PIO2_1     PIO2_1 is pi/2 truncated to 24 significant bits, so
//!                      k*PIO2_1 needs at most 24+29 bits and is exact
//! r = r - k*PIO2_2     PIO2_2 = fl(pi/2 - PIO2_1)
//! r = r - k*PIO2_3     PIO2_3 = fl(pi/2 - PIO2_1 - PIO2_2)
//! ```
//!
//! What is left of `pi/2` after the three constants is below `1.6e-40`. The two
//! correction subtractions each cost half an ULP of their operand, which grows
//! with the argument: `8.5e-18` at the `2.8e6` the shipped theories reach and
//! `4.4e-16` (2 ULP of unity) at [`LIMIT`](super::LIMIT).
//!
//! # Branch-free quadrant
//!
//! The quadrant is applied by blending the sign bits, never by a jump, so the
//! cost of a call does not depend on the phase it happens to evaluate.

use super::coeffs::{COS_0, COS_1, COS_2, COS_3, COS_4, COS_5};
use super::coeffs::{SIN_0, SIN_1, SIN_2, SIN_3, SIN_4, SIN_5};
use super::{FourDateTrig, KernelSet, Strategy};

/// `2/pi`, correctly rounded to `f64`.
pub(crate) const FRAC_2_PI: f64 = 0.636_619_772_367_581_3;
/// `pi/2` to 53 bits (fused reduction).
#[allow(dead_code)]
pub(crate) const PIO2_HI: f64 = core::f64::consts::FRAC_PI_2;
/// The next 53 bits of `pi/2` (fused reduction).
#[allow(dead_code)]
pub(crate) const PIO2_LO: f64 = 6.123_233_995_736_766e-17;
/// `pi/2` truncated to 24 significant bits (non-fused reduction).
#[allow(dead_code)]
pub(crate) const PIO2_1: f64 = 1.570_796_251_296_997;
/// `fl(pi/2 - PIO2_1)`.
#[allow(dead_code)]
pub(crate) const PIO2_2: f64 = 7.549_789_954_891_882e-8;
/// `fl(pi/2 - PIO2_1 - PIO2_2)`.
#[allow(dead_code)]
pub(crate) const PIO2_3: f64 = -2.671_890_733_861_015_5e-24;
/// `1.5 * 2^52`.
///
/// Not `2^52`: adding `2^52` to a negative value lands below `2^52`, where the
/// ULP is `0.5` and the rounded value keeps a fractional part, which corrupts
/// the quadrant. `1.5 * 2^52` keeps `v + MAGIC` inside `[2^52, 2^53)` for
/// `|v| < 2^51`.
pub(crate) const MAGIC: f64 = 6_755_399_441_055_744.0;

/// Fused multiply-add when the target has it, plain arithmetic otherwise.
///
/// `f64::mul_add` is *not* used unconditionally on purpose: without
/// `target_feature = "fma"` it compiles to a correctly rounded software FMA
/// (`compiler_builtins::...::fma_fallback`), which costs an order of magnitude
/// more than a multiply and an add. Outside `std` the method does not exist, and
/// `libm::fma` is software as well, so `no_std` takes the plain path; the
/// three-constant reduction keeps the argument accurate without it.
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

/// The portable kernel set.
pub(crate) const KERNELS: KernelSet =
    KernelSet::new(Strategy::Scalar, sin_cos, sin_cos2, sin_cos4, batch, batch4);

/// `sum A*trig(phi0 + phi1*t)` and its rate, one term at a time.
pub(crate) fn linear_phase(
    phi0: &[f64],
    phi1: &[f64],
    amplitude: &[f64],
    cosine: bool,
    t: f64,
) -> (f64, f64) {
    let mut value = 0.0;
    let mut rate = 0.0;
    for index in 0..phi0.len() {
        let phase = phi0[index] + phi1[index] * t;
        let gain = amplitude[index];
        let freq = phi1[index];
        let (sine, cosine_value) = sin_cos(phase);
        if cosine {
            value += gain * cosine_value;
            rate -= gain * freq * sine;
        } else {
            value += gain * sine;
            rate += gain * freq * cosine_value;
        }
    }
    (value, rate)
}

/// Evaluates every argument in `arguments`.
pub(crate) fn batch(arguments: &[f64], sin: &mut [f64], cos: &mut [f64]) {
    for (index, &x) in arguments.iter().enumerate() {
        let (s, c) = sin_cos(x);
        sin[index] = s;
        cos[index] = c;
    }
}

/// Evaluates four dates per argument into interleaved `(sin4, cos4)` rows.
pub(crate) fn batch4(arguments: &[f64], out: &mut [FourDateTrig]) {
    for (argument, row) in out.iter_mut().enumerate() {
        let base = argument * 4;
        for date in 0..4 {
            let (sin, cos) = sin_cos(arguments[base + date]);
            row.values[date] = sin;
            row.values[4 + date] = cos;
        }
    }
}

/// Sums a shared linear term bank for four dates with the scalar grouping.
pub(crate) fn sum_terms_4dates(
    sine: &[f64],
    cosine: &[f64],
    index: &[u32],
    trig: &[FourDateTrig],
) -> [f64; 4] {
    let mut acc = [[0.0_f64; 4]; 4];
    for term in 0..sine.len() {
        let row = &trig[index[term] as usize].values;
        let s = sine[term];
        let c = cosine[term];
        let lane = term & 3;
        for date in 0..4 {
            acc[lane][date] += s * row[date] + c * row[4 + date];
        }
    }
    let mut out = [0.0_f64; 4];
    for date in 0..4 {
        out[date] = (acc[0][date] + acc[1][date]) + (acc[2][date] + acc[3][date]);
    }
    out
}

/// Sums a single-date shared linear term bank with the scalar four-lane
/// grouping. `trig[arg]` holds `[sin, cos]` for argument `arg`.
pub(crate) fn sum_terms_1date_u16(
    sine: &[f64],
    cosine: &[f64],
    index: &[u16],
    trig: &[[f64; 2]],
) -> f64 {
    let mut acc = [0.0_f64; 4];
    let mut s_chunks = sine.chunks_exact(4);
    let mut c_chunks = cosine.chunks_exact(4);
    let mut i_chunks = index.chunks_exact(4);
    for ((s, c), indices) in s_chunks
        .by_ref()
        .zip(c_chunks.by_ref())
        .zip(i_chunks.by_ref())
    {
        let sc0 = trig[usize::from(indices[0])];
        let sc1 = trig[usize::from(indices[1])];
        let sc2 = trig[usize::from(indices[2])];
        let sc3 = trig[usize::from(indices[3])];
        acc[0] += s[0] * sc0[0] + c[0] * sc0[1];
        acc[1] += s[1] * sc1[0] + c[1] * sc1[1];
        acc[2] += s[2] * sc2[0] + c[2] * sc2[1];
        acc[3] += s[3] * sc3[0] + c[3] * sc3[1];
    }
    let s_tail = s_chunks.remainder();
    let c_tail = c_chunks.remainder();
    let i_tail = i_chunks.remainder();
    for lane in 0..s_tail.len().min(c_tail.len()).min(i_tail.len()) {
        let sc = trig[usize::from(i_tail[lane])];
        acc[lane] += s_tail[lane] * sc[0] + c_tail[lane] * sc[1];
    }
    fold1(acc)
}

/// Sums a single-date interleaved `[S, C]` pair bank with the scalar four-lane
/// grouping.
pub(crate) fn sum_terms_1date_pairs(pairs: &[f64], index: &[u16], trig: &[[f64; 2]]) -> f64 {
    let mut acc = [0.0_f64; 4];
    let mut p_chunks = pairs.chunks_exact(8);
    let mut i_chunks = index.chunks_exact(4);
    for (p, indices) in p_chunks.by_ref().zip(i_chunks.by_ref()) {
        let sc0 = trig[usize::from(indices[0])];
        let sc1 = trig[usize::from(indices[1])];
        let sc2 = trig[usize::from(indices[2])];
        let sc3 = trig[usize::from(indices[3])];
        acc[0] += p[0] * sc0[0] + p[1] * sc0[1];
        acc[1] += p[2] * sc1[0] + p[3] * sc1[1];
        acc[2] += p[4] * sc2[0] + p[5] * sc2[1];
        acc[3] += p[6] * sc3[0] + p[7] * sc3[1];
    }
    let p_tail = p_chunks.remainder();
    let i_tail = i_chunks.remainder();
    for lane in 0..i_tail.len().min(p_tail.len() / 2) {
        let sc = trig[usize::from(i_tail[lane])];
        acc[lane] += p_tail[lane * 2] * sc[0] + p_tail[lane * 2 + 1] * sc[1];
    }
    fold1(acc)
}

/// Sums a single-date cosine-only (`ZERO_S`) bank with the scalar four-lane
/// grouping.
pub(crate) fn sum_terms_1date_cosine(cosine: &[f64], index: &[u16], trig: &[[f64; 2]]) -> f64 {
    let mut acc = [0.0_f64; 4];
    let mut c_chunks = cosine.chunks_exact(4);
    let mut i_chunks = index.chunks_exact(4);
    for (c, indices) in c_chunks.by_ref().zip(i_chunks.by_ref()) {
        let sc0 = trig[usize::from(indices[0])];
        let sc1 = trig[usize::from(indices[1])];
        let sc2 = trig[usize::from(indices[2])];
        let sc3 = trig[usize::from(indices[3])];
        acc[0] += c[0] * sc0[1];
        acc[1] += c[1] * sc1[1];
        acc[2] += c[2] * sc2[1];
        acc[3] += c[3] * sc3[1];
    }
    let c_tail = c_chunks.remainder();
    let i_tail = i_chunks.remainder();
    for lane in 0..c_tail.len().min(i_tail.len()) {
        let sc = trig[usize::from(i_tail[lane])];
        acc[lane] += c_tail[lane] * sc[1];
    }
    fold1(acc)
}

/// Sums a single-date sine-only (`ZERO_C`) bank with the scalar four-lane
/// grouping.
pub(crate) fn sum_terms_1date_sine(sine: &[f64], index: &[u16], trig: &[[f64; 2]]) -> f64 {
    let mut acc = [0.0_f64; 4];
    let mut s_chunks = sine.chunks_exact(4);
    let mut i_chunks = index.chunks_exact(4);
    for (s, indices) in s_chunks.by_ref().zip(i_chunks.by_ref()) {
        let sc0 = trig[usize::from(indices[0])];
        let sc1 = trig[usize::from(indices[1])];
        let sc2 = trig[usize::from(indices[2])];
        let sc3 = trig[usize::from(indices[3])];
        acc[0] += s[0] * sc0[0];
        acc[1] += s[1] * sc1[0];
        acc[2] += s[2] * sc2[0];
        acc[3] += s[3] * sc3[0];
    }
    let s_tail = s_chunks.remainder();
    let i_tail = i_chunks.remainder();
    for lane in 0..s_tail.len().min(i_tail.len()) {
        let sc = trig[usize::from(i_tail[lane])];
        acc[lane] += s_tail[lane] * sc[0];
    }
    fold1(acc)
}

/// Folds the four single-date term-lane accumulators.
#[inline]
fn fold1(acc: [f64; 4]) -> f64 {
    (acc[0] + acc[1]) + (acc[2] + acc[3])
}

/// Sums a shared linear term bank for four dates with the scalar grouping,
/// using `u16` argument indices.
pub(crate) fn sum_terms_4dates_u16(
    sine: &[f64],
    cosine: &[f64],
    index: &[u16],
    trig: &[FourDateTrig],
) -> [f64; 4] {
    let mut acc = [[0.0_f64; 4]; 4];
    for term in 0..sine.len() {
        let row = &trig[index[term] as usize].values;
        let s = sine[term];
        let c = cosine[term];
        let lane = term & 3;
        for date in 0..4 {
            acc[lane][date] += s * row[date] + c * row[4 + date];
        }
    }
    fold4(acc)
}

/// Sums a shared linear term bank for four dates from interleaved `[S, C]`
/// pairs with the scalar grouping.
pub(crate) fn sum_terms_4dates_pairs(
    pairs: &[f64],
    index: &[u16],
    trig: &[FourDateTrig],
) -> [f64; 4] {
    let mut acc = [[0.0_f64; 4]; 4];
    for (term, &argument) in index.iter().enumerate() {
        let row = &trig[argument as usize].values;
        let s = pairs[term * 2];
        let c = pairs[term * 2 + 1];
        let lane = term & 3;
        for date in 0..4 {
            acc[lane][date] += s * row[date] + c * row[4 + date];
        }
    }
    fold4(acc)
}

/// Folds the four term-lane accumulators as `(lane0 + lane1) + (lane2 + lane3)`.
#[inline]
fn fold4(acc: [[f64; 4]; 4]) -> [f64; 4] {
    let mut out = [0.0_f64; 4];
    for date in 0..4 {
        out[date] = (acc[0][date] + acc[1][date]) + (acc[2][date] + acc[3][date]);
    }
    out
}

/// Sine and cosine of `x`.
#[inline]
pub(crate) fn sin_cos(x: f64) -> (f64, f64) {
    let k = (x * FRAC_2_PI + MAGIC) - MAGIC;
    let r = reduce(x, k);
    let u = r * r;
    let sin = sin_poly(r, u);
    let cos = cos_poly(u);

    // Quadrant: sin(k*pi/2 + r), cos(k*pi/2 + r). Branch-free: blend the two
    // results with a sign-bit mask, then flip the signs with xor.
    let quadrant = (k as i64) & 3;
    let odd = ((quadrant & 1) as u64).wrapping_neg();
    let sin_bits = blend_bits(sin.to_bits(), cos.to_bits(), odd);
    let cos_bits = blend_bits(cos.to_bits(), sin.to_bits(), odd);
    let sin_bits = sin_bits ^ (((quadrant as u64) & 2) << 62);
    let cos_bits = cos_bits ^ ((((quadrant + 1) as u64) & 2) << 62);
    (f64::from_bits(sin_bits), f64::from_bits(cos_bits))
}

/// Sine and cosine of two arguments, two scalar calls.
#[inline]
#[must_use]
pub(crate) fn sin_cos2(x: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    let (s0, c0) = sin_cos(x[0]);
    let (s1, c1) = sin_cos(x[1]);
    ([s0, s1], [c0, c1])
}

/// Sine and cosine of four arguments, four scalar calls.
#[inline]
#[must_use]
pub(crate) fn sin_cos4(x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    let (s0, c0) = sin_cos(x[0]);
    let (s1, c1) = sin_cos(x[1]);
    let (s2, c2) = sin_cos(x[2]);
    let (s3, c3) = sin_cos(x[3]);
    ([s0, s1, s2, s3], [c0, c1, c2, c3])
}

/// `(a & !mask) | (b & mask)` over the bit patterns of two `f64`.
#[inline(always)]
fn blend_bits(a: u64, b: u64, mask: u64) -> u64 {
    a ^ ((a ^ b) & mask)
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
