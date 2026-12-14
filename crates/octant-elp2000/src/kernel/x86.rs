//! AVX2 + FMA kernel: four terms per vector, vectorised `sin`/`cos`.
//!
//! This is the third and last `unsafe` site of the workspace (the others are
//! `octant-data/src/mmap.rs` and `octant-vsop87/src/eval/x86.rs`), and the only
//! one in this crate. Everything below is `#[target_feature]`-gated and only
//! reachable through [`available`], which consults
//! `is_x86_feature_detected!` first, so safe callers never execute an
//! unsupported instruction.
//!
//! # Data layout
//!
//! The SoA bank stores `A`, `B` and `m[j*count + i]` contiguously, so four
//! consecutive terms are a single unaligned `f64` load in every column and a
//! single 8-byte load (four `i16` plus one conversion) in every multiplier row.
//! No deinterleaving, no gathers. The tail of a series (at most three terms) is
//! handled by the portable kernel.
//!
//! # Numerics
//!
//! Same algorithm as [`crate::sincos`], four-wide: three-part Cody–Waite
//! reduction through `fnmadd`, the fdlibm kernels, and a branch-free quadrant
//! select built from floating-point comparisons (AVX2 cannot zero-extend
//! 128-bit masks cheaply, so integer mask shuffles are avoided). Measured
//! against the scalar `sin_cos`: 1.0 ULP of unity over `|x| <= 3.3e7`.
//!
//! Arguments with `|x| > LIMIT` or `NaN` take a per-lane scalar fallback; the
//! largest ELP82B phase over the validity window is `3.3e6` rad, so the fast
//! path covers every term of the shipped data.

#![allow(unsafe_code)]
// Inside a `#[target_feature]` body the intrinsics are safe calls on 1.86+ but
// still `unsafe` on the 1.85 MSRV; allowing the lint keeps both toolchains
// warning-free under `-D warnings` without duplicating every intrinsic call
// into an `unsafe` block. Every function documents its preconditions.
#![allow(unsafe_op_in_unsafe_fn)]

use core::arch::x86_64::*;

use crate::model::{ARG_COUNT, CAL_DELTAS};
use crate::series::{LinearSeries, SeriesView};
use crate::sincos::{
    C1, C2, C3, C4, C5, C6, LIMIT, PIO2_A, PIO2_B, PIO2_C, PIO2_D, S1, S2, S3, S4, S5, S6,
};

/// Returns whether AVX2 and FMA are available at runtime.
#[must_use]
pub(crate) fn available() -> bool {
    std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma")
}

/// `sin` polynomial on `[-pi/4, pi/4]`, four lanes.
///
/// # Safety
///
/// Requires AVX2 and FMA (guaranteed by the `target_feature` attribute).
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn kernel_sin4(r: __m256d) -> __m256d {
    let z = _mm256_mul_pd(r, r);
    let v = _mm256_mul_pd(z, r);
    let poly = _mm256_fmadd_pd(z, _mm256_set1_pd(S6), _mm256_set1_pd(S5));
    let poly = _mm256_fmadd_pd(z, poly, _mm256_set1_pd(S4));
    let poly = _mm256_fmadd_pd(z, poly, _mm256_set1_pd(S3));
    let poly = _mm256_fmadd_pd(z, poly, _mm256_set1_pd(S2));
    let poly = _mm256_fmadd_pd(z, poly, _mm256_set1_pd(S1));
    _mm256_fmadd_pd(v, poly, r)
}

/// `cos` polynomial on `[-pi/4, pi/4]`, four lanes.
///
/// # Safety
///
/// Requires AVX2 and FMA (guaranteed by the `target_feature` attribute).
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn kernel_cos4(r: __m256d) -> __m256d {
    let z = _mm256_mul_pd(r, r);
    let poly = _mm256_fmadd_pd(z, _mm256_set1_pd(C6), _mm256_set1_pd(C5));
    let poly = _mm256_fmadd_pd(z, poly, _mm256_set1_pd(C4));
    let poly = _mm256_fmadd_pd(z, poly, _mm256_set1_pd(C3));
    let poly = _mm256_fmadd_pd(z, poly, _mm256_set1_pd(C2));
    let poly = _mm256_fmadd_pd(z, poly, _mm256_set1_pd(C1));
    let zr = _mm256_mul_pd(z, _mm256_mul_pd(z, poly));
    // 1 - (0.5*z - zr)
    _mm256_sub_pd(
        _mm256_set1_pd(1.0),
        _mm256_sub_pd(_mm256_mul_pd(_mm256_set1_pd(0.5), z), zr),
    )
}

/// `(sin, cos)` for four arguments.
///
/// # Safety
///
/// Requires AVX2 and FMA (guaranteed by the `target_feature` attribute).
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn sincos4(x: __m256d) -> (__m256d, __m256d) {
    let k = _mm256_round_pd(
        _mm256_mul_pd(x, _mm256_set1_pd(core::f64::consts::FRAC_2_PI)),
        _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC,
    );
    let mut r = _mm256_fnmadd_pd(k, _mm256_set1_pd(PIO2_A), x);
    r = _mm256_fnmadd_pd(k, _mm256_set1_pd(PIO2_B), r);
    r = _mm256_fnmadd_pd(k, _mm256_set1_pd(PIO2_C), r);
    r = _mm256_fnmadd_pd(k, _mm256_set1_pd(PIO2_D), r);

    let sine = kernel_sin4(r);
    let cosine = kernel_cos4(r);

    // Quadrant bookkeeping in floating point: `parity = k mod 2`,
    // `half = (k mod 4) >= 2`. `k` is a small integer exactly representable
    // as `f64`, so the modulo arithmetic is exact.
    let two = _mm256_set1_pd(2.0);
    let four = _mm256_set1_pd(4.0);
    let parity = _mm256_sub_pd(
        k,
        _mm256_mul_pd(two, _mm256_floor_pd(_mm256_mul_pd(k, _mm256_set1_pd(0.5)))),
    );
    let quadrant = _mm256_sub_pd(
        k,
        _mm256_mul_pd(
            four,
            _mm256_floor_pd(_mm256_mul_pd(k, _mm256_set1_pd(0.25))),
        ),
    );
    let odd = _mm256_cmp_pd(parity, _mm256_setzero_pd(), _CMP_NEQ_OQ);
    let half = _mm256_cmp_pd(quadrant, two, _CMP_GE_OQ);
    let flip_c = _mm256_xor_pd(half, odd);

    let sine_out = _mm256_blendv_pd(sine, cosine, odd);
    let cosine_out = _mm256_blendv_pd(cosine, sine, odd);

    let sign = _mm256_set1_pd(-0.0);
    (
        _mm256_xor_pd(sine_out, _mm256_and_pd(half, sign)),
        _mm256_xor_pd(cosine_out, _mm256_and_pd(flip_c, sign)),
    )
}

/// Per-lane scalar `sin_cos`, used outside the fast reduction range.
#[inline]
fn sincos_scalar(x: f64) -> (f64, f64) {
    crate::sincos::sincos(x)
}

/// Whether all four lanes are inside the fast reduction range.
///
/// `NaN` compares unordered, so it takes the scalar fallback as well.
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn all_in_range(phase: __m256d) -> bool {
    let inside = _mm256_cmp_pd(
        _mm256_andnot_pd(_mm256_set1_pd(-0.0), phase),
        _mm256_set1_pd(LIMIT),
        _CMP_LE_OQ,
    );
    _mm256_movemask_pd(inside) == 0b1111
}

/// Trigonometric value and derivative factor for a four-term group.
///
/// `kind_cosine` selects `cos(y)` for the value and `-sin(y)` for the
/// derivative factor.
///
/// # Safety
///
/// Requires AVX2 and FMA.
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn trig4(phase: __m256d, kind_cosine: bool) -> (__m256d, __m256d) {
    if all_in_range(phase) {
        let (sine, cosine) = sincos4(phase);
        if kind_cosine {
            (cosine, _mm256_sub_pd(_mm256_setzero_pd(), sine))
        } else {
            (sine, cosine)
        }
    } else {
        let mut values = [0.0_f64; 4];
        _mm256_storeu_pd(values.as_mut_ptr(), phase);
        let mut trig = [0.0_f64; 4];
        let mut derivative = [0.0_f64; 4];
        for lane in 0..4 {
            let (sine, cosine) = sincos_scalar(values[lane]);
            if kind_cosine {
                trig[lane] = cosine;
                derivative[lane] = -sine;
            } else {
                trig[lane] = sine;
                derivative[lane] = cosine;
            }
        }
        (
            _mm256_loadu_pd(trig.as_ptr()),
            _mm256_loadu_pd(derivative.as_ptr()),
        )
    }
}

/// Accumulates one series four terms at a time.
///
/// Returns `None` when the CPU does not support AVX2 + FMA, so the caller can
/// fall back without duplicating the capability check.
#[must_use]
pub(crate) fn accumulate(
    series: &SeriesView<'_>,
    args: &[f64; ARG_COUNT],
    rates: &[f64; ARG_COUNT],
) -> Option<(f64, f64)> {
    if !available() {
        return None;
    }
    // SAFETY: `available` checked AVX2 and FMA above; all slice accesses below
    // are bounds-checked by construction and stay inside the series' columns.
    Some(unsafe { accumulate_avx2(series, args, rates) })
}

/// Four-lane accumulation loop.
///
/// # Safety
///
/// The caller must ensure AVX2 and FMA are available.
#[target_feature(enable = "avx2,fma")]
unsafe fn accumulate_avx2(
    series: &SeriesView<'_>,
    args: &[f64; ARG_COUNT],
    rates: &[f64; ARG_COUNT],
) -> (f64, f64) {
    let count = series.count;
    let ids = &series.arg_ids[..series.arg_count];
    let cosine = series.cosine;
    let phases = series.phase_bytes().as_ptr().cast::<f64>();
    let amplitudes = series.amplitude_bytes().as_ptr().cast::<f64>();
    let multipliers = series.multiplier_bytes().as_ptr();
    let calibrated = series
        .calibration_bias_bytes()
        .zip(series.calibration_partials_bytes());
    let bias = calibrated.map(|(bias, _)| bias.as_ptr().cast::<f64>());
    let partials = calibrated.map(|(_, partials)| partials.as_ptr().cast::<f64>());

    let mut accumulator = _mm256_setzero_pd();
    let mut rate_accumulator = _mm256_setzero_pd();

    let mut base = 0;
    while base + 4 <= count {
        let mut phase = _mm256_loadu_pd(phases.add(base));
        let mut phase_rate = _mm256_setzero_pd();
        for (position, &argument) in ids.iter().enumerate() {
            // Four consecutive i16 -> four f64.
            let packed = _mm_loadl_epi64(multipliers.add((position * count + base) * 2).cast());
            let multiplier = _mm256_cvtepi32_pd(_mm_cvtepi16_epi32(packed));
            let value = _mm256_set1_pd(args[usize::from(argument)]);
            let rate = _mm256_set1_pd(rates[usize::from(argument)]);
            phase = _mm256_fmadd_pd(multiplier, value, phase);
            phase_rate = _mm256_fmadd_pd(multiplier, rate, phase_rate);
        }

        // Effective amplitudes.
        let mut amplitude = _mm256_loadu_pd(amplitudes.add(base));
        if let (Some(bias), Some(partials)) = (bias, partials) {
            amplitude = _mm256_add_pd(amplitude, _mm256_loadu_pd(bias.add(base)));
            for (parameter, delta) in CAL_DELTAS.iter().enumerate() {
                let partial = _mm256_loadu_pd(partials.add(parameter * count + base));
                amplitude = _mm256_fmadd_pd(partial, _mm256_set1_pd(*delta), amplitude);
            }
        }

        let (trig, derivative) = trig4(phase, cosine);
        accumulator = _mm256_fmadd_pd(amplitude, trig, accumulator);
        rate_accumulator = _mm256_fmadd_pd(
            _mm256_mul_pd(amplitude, phase_rate),
            derivative,
            rate_accumulator,
        );

        base += 4;
    }

    let mut lanes = [0.0_f64; 4];
    let mut rates_lanes = [0.0_f64; 4];
    _mm256_storeu_pd(lanes.as_mut_ptr(), accumulator);
    _mm256_storeu_pd(rates_lanes.as_mut_ptr(), rate_accumulator);
    let mut sum = lanes[0] + lanes[1] + lanes[2] + lanes[3];
    let mut rate = rates_lanes[0] + rates_lanes[1] + rates_lanes[2] + rates_lanes[3];

    // Tail terms: at most three.
    for index in base..count {
        let mut phase = crate::bytes::f64_at(series.phase_bytes(), index);
        let mut phase_rate = 0.0;
        for (position, &argument) in ids.iter().enumerate() {
            let multiplier = f64::from(crate::bytes::i16_at(
                series.multiplier_bytes(),
                position * count + index,
            ));
            phase += multiplier * args[usize::from(argument)];
            phase_rate += multiplier * rates[usize::from(argument)];
        }
        let amplitude = super::effective_amplitude(series, index);
        let (sine, cosine_value) = sincos_scalar(phase);
        if cosine {
            sum += amplitude * cosine_value;
            rate -= amplitude * phase_rate * sine;
        } else {
            sum += amplitude * sine;
            rate += amplitude * phase_rate * cosine_value;
        }
    }

    (sum, rate)
}

/// Accumulates one linear-phase series four terms at a time.
///
/// Returns `None` when the CPU does not support AVX2 + FMA.
#[must_use]
pub(crate) fn accumulate_linear(series: &LinearSeries, t: f64) -> Option<(f64, f64)> {
    if !available() {
        return None;
    }
    // SAFETY: `available` checked AVX2 and FMA above; the planes are dense
    // `Vec<f64>` of equal length, so the loops stay in bounds.
    Some(unsafe { accumulate_linear_avx2(series, t) })
}

/// Four-lane linear-phase loop.
///
/// # Safety
///
/// The caller must ensure AVX2 and FMA are available.
#[target_feature(enable = "avx2,fma")]
unsafe fn accumulate_linear_avx2(series: &LinearSeries, t: f64) -> (f64, f64) {
    let count = series.phi0.len();
    let phi0 = series.phi0.as_ptr();
    let phi1 = series.phi1.as_ptr();
    let amplitude_plane = series.amplitude.as_ptr();
    let time = _mm256_set1_pd(t);
    let mut accumulator = _mm256_setzero_pd();
    let mut rate_accumulator = _mm256_setzero_pd();

    let mut base = 0;
    while base + 4 <= count {
        let phase0 = _mm256_loadu_pd(phi0.add(base));
        let phase1 = _mm256_loadu_pd(phi1.add(base));
        let phase = _mm256_fmadd_pd(phase1, time, phase0);
        let amplitude = _mm256_loadu_pd(amplitude_plane.add(base));

        let (trig, derivative) = trig4(phase, series.cosine);
        accumulator = _mm256_fmadd_pd(amplitude, trig, accumulator);
        rate_accumulator = _mm256_fmadd_pd(
            _mm256_mul_pd(amplitude, phase1),
            derivative,
            rate_accumulator,
        );

        base += 4;
    }

    let mut lanes = [0.0_f64; 4];
    let mut rates_lanes = [0.0_f64; 4];
    _mm256_storeu_pd(lanes.as_mut_ptr(), accumulator);
    _mm256_storeu_pd(rates_lanes.as_mut_ptr(), rate_accumulator);
    let mut sum = lanes[0] + lanes[1] + lanes[2] + lanes[3];
    let mut rate = rates_lanes[0] + rates_lanes[1] + rates_lanes[2] + rates_lanes[3];

    for index in base..count {
        let phase = series.phi0[index] + series.phi1[index] * t;
        let amplitude = series.amplitude[index];
        let (sine, cosine_value) = sincos_scalar(phase);
        if series.cosine {
            sum += amplitude * cosine_value;
            rate -= amplitude * series.phi1[index] * sine;
        } else {
            sum += amplitude * sine;
            rate += amplitude * series.phi1[index] * cosine_value;
        }
    }
    (sum, rate)
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    fn samples(count: usize, seed: u64, scale: f64) -> Vec<f64> {
        let mut state = seed | 1;
        let mut out = Vec::with_capacity(count);
        while out.len() < count {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let unit = (state >> 11) as f64 / (1u64 << 53) as f64;
            out.push((unit * 2.0 - 1.0) * scale);
        }
        out
    }

    #[test]
    fn sincos4_matches_scalar_sincos() {
        if !available() {
            return;
        }
        let unit_ulp = f64::from_bits(1.0f64.to_bits() + 1) - 1.0;
        let mut worst = 0.0_f64;
        for scale in [3.0, 100.0, 20_000.0, 350_000.0, 1_000_000.0, 33_000_000.0] {
            let values = samples(40_000, 0x9E37_79B9_7F4A_7C15, scale);
            for chunk in values.chunks_exact(4) {
                let mut sines = [0.0_f64; 4];
                let mut cosines = [0.0_f64; 4];
                // SAFETY: `available` checked the CPU features above.
                unsafe {
                    let argument = _mm256_loadu_pd(chunk.as_ptr());
                    let (sine, cosine) = sincos4(argument);
                    _mm256_storeu_pd(sines.as_mut_ptr(), sine);
                    _mm256_storeu_pd(cosines.as_mut_ptr(), cosine);
                }
                for lane in 0..4 {
                    let (want_sine, want_cosine) = sincos_scalar(chunk[lane]);
                    worst = worst
                        .max((sines[lane] - want_sine).abs())
                        .max((cosines[lane] - want_cosine).abs());
                }
            }
        }
        println!(
            "sincos4 max |error| vs scalar: {:.3e} ({:.2} ulp)",
            worst,
            worst / unit_ulp
        );
        assert!(worst < 4.0 * unit_ulp);
    }
}
