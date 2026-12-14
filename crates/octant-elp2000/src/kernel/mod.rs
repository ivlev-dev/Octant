//! Term kernels over the SoA bank.
//!
//! Three implementations of the same sums are kept:
//!
//! * [`KernelKind::Avx2`] — AVX2 + FMA, four terms per vector, vectorised
//!   `sin_cos` (see `kernel/x86.rs`; the crate's only `unsafe` module);
//! * [`KernelKind::Lanes4`] — portable four-term lanes. The compiler vectorises
//!   the arithmetic (SSE2/SSE4.1 on x86-64, NEON on aarch64) but not the
//!   transcendental; this is the default `no_std`, non-x86 and `force-scalar`
//!   path;
//! * [`KernelKind::Scalar`] — one term at a time with the same arithmetic. It is
//!   the correctness reference of the tests and is never selected automatically.
//!
//! All kernels read the same columns (`A`, `B`, `m`, `cal.b`, `cal.partials`)
//! and return `(sum, sum_rate)`, where `sum_rate` is the derivative of the sum
//! with respect to Julian centuries, including the `trig'(y) * y'` factor.
//!
//! The linear-phase kernels ([`accumulate_linear`]) do the same for the
//! derived cache, where the phase is `phi0 + phi1*t` and the phase rate is
//! `phi1`.

use crate::bytes::{f64_at, i16_at};
use crate::model::ARG_COUNT;
use crate::series::{LinearSeries, SeriesView};
use crate::sincos;

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
#[path = "x86.rs"]
pub(crate) mod x86;

/// Which term kernel a dataset evaluates with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KernelKind {
    /// Portable scalar loop.
    #[cfg_attr(not(feature = "bench-kernels"), allow(dead_code))]
    Scalar,
    /// Portable four-term lanes.
    Lanes4,
    /// AVX2 + FMA four-term lanes with a vector `sin_cos`.
    #[cfg_attr(not(all(feature = "simd", target_arch = "x86_64")), allow(dead_code))]
    Avx2,
}

impl KernelKind {
    /// Picks the fastest kernel this build and CPU support.
    pub(crate) fn select() -> Self {
        #[cfg(all(
            feature = "simd",
            target_arch = "x86_64",
            not(feature = "force-scalar")
        ))]
        {
            if x86::available() {
                return Self::Avx2;
            }
        }
        Self::Lanes4
    }

    /// Human-readable name, for diagnostics and the benchmark hooks.
    #[must_use]
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Scalar => "scalar",
            Self::Lanes4 => "lanes4",
            Self::Avx2 => "avx2",
        }
    }

    /// Builds a kind from the benchmark selector.
    #[cfg(feature = "bench-kernels")]
    pub(crate) fn from_bench(kernel: crate::bench::Kernel) -> Option<Self> {
        match kernel {
            crate::bench::Kernel::Auto => None,
            crate::bench::Kernel::Scalar => Some(Self::Scalar),
            crate::bench::Kernel::Lanes4 => Some(Self::Lanes4),
            crate::bench::Kernel::Avx2 => {
                #[cfg(all(feature = "simd", target_arch = "x86_64"))]
                {
                    if x86::available() {
                        return Some(Self::Avx2);
                    }
                }
                None
            }
        }
    }
}

/// Returns whether the AVX2 kernel is compiled in and supported by the CPU.
#[must_use]
#[cfg_attr(not(feature = "bench-kernels"), allow(dead_code))]
pub(crate) fn avx2_available() -> bool {
    #[cfg(all(feature = "simd", target_arch = "x86_64"))]
    {
        x86::available()
    }
    #[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
    {
        false
    }
}

/// Effective amplitude of term `index` for the fixed DE200/LE200 deltas.
#[inline(always)]
pub(crate) fn effective_amplitude(series: &SeriesView<'_>, index: usize) -> f64 {
    series.effective_amplitude(index)
}

/// Accumulates one series with `kind`.
#[must_use]
pub(crate) fn accumulate(
    series: &SeriesView<'_>,
    args: &[f64; ARG_COUNT],
    rates: &[f64; ARG_COUNT],
    kind: KernelKind,
) -> (f64, f64) {
    match kind {
        KernelKind::Scalar => scalar::accumulate(series, args, rates),
        KernelKind::Lanes4 => lanes::accumulate(series, args, rates),
        KernelKind::Avx2 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                if let Some(result) = x86::accumulate(series, args, rates) {
                    return result;
                }
            }
            lanes::accumulate(series, args, rates)
        }
    }
}

/// Accumulates one linear-phase series with `kind`.
#[must_use]
pub(crate) fn accumulate_linear(series: &LinearSeries, t: f64, kind: KernelKind) -> (f64, f64) {
    match kind {
        KernelKind::Scalar => linear_scalar(series, t),
        KernelKind::Lanes4 => linear_lanes(series, t),
        KernelKind::Avx2 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                if let Some(result) = x86::accumulate_linear(series, t) {
                    return result;
                }
            }
            linear_lanes(series, t)
        }
    }
}

/// One-term-at-a-time reference kernel.
pub(crate) mod scalar {
    use super::*;

    /// `(sum, sum_rate)` for one series.
    pub(crate) fn accumulate(
        series: &SeriesView<'_>,
        args: &[f64; ARG_COUNT],
        rates: &[f64; ARG_COUNT],
    ) -> (f64, f64) {
        let count = series.count;
        let ids = &series.arg_ids[..series.arg_count];
        let phases = series.phase_bytes();
        let multipliers = series.multiplier_bytes();
        let cosine = series.cosine;
        let mut sum = 0.0;
        let mut rate = 0.0;

        for index in 0..count {
            let mut phase = f64_at(phases, index);
            let mut phase_rate = 0.0;
            for (position, &argument) in ids.iter().enumerate() {
                let multiplier = f64::from(i16_at(multipliers, position * count + index));
                phase += multiplier * args[usize::from(argument)];
                phase_rate += multiplier * rates[usize::from(argument)];
            }
            let amplitude = effective_amplitude(series, index);
            let (sine, cosine_value) = sincos::sincos(phase);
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
}

/// Portable four-term-lane kernel.
pub(crate) mod lanes {
    use super::*;

    /// `(sum, sum_rate)` for one series.
    pub(crate) fn accumulate(
        series: &SeriesView<'_>,
        args: &[f64; ARG_COUNT],
        rates: &[f64; ARG_COUNT],
    ) -> (f64, f64) {
        let count = series.count;
        let ids = &series.arg_ids[..series.arg_count];
        let phases = series.phase_bytes();
        let multipliers = series.multiplier_bytes();
        let cosine = series.cosine;
        let mut accumulator = [0.0_f64; 4];
        let mut rate_accumulator = [0.0_f64; 4];

        let mut base = 0;
        while base + 4 <= count {
            let mut phase = [
                f64_at(phases, base),
                f64_at(phases, base + 1),
                f64_at(phases, base + 2),
                f64_at(phases, base + 3),
            ];
            let mut phase_rate = [0.0_f64; 4];
            for (position, &argument) in ids.iter().enumerate() {
                let row = position * count + base;
                let multiplier = [
                    f64::from(i16_at(multipliers, row)),
                    f64::from(i16_at(multipliers, row + 1)),
                    f64::from(i16_at(multipliers, row + 2)),
                    f64::from(i16_at(multipliers, row + 3)),
                ];
                let value = args[usize::from(argument)];
                let rate = rates[usize::from(argument)];
                for lane in 0..4 {
                    phase[lane] += multiplier[lane] * value;
                    phase_rate[lane] += multiplier[lane] * rate;
                }
            }
            for lane in 0..4 {
                let amplitude = effective_amplitude(series, base + lane);
                let (sine, cosine_value) = sincos::sincos(phase[lane]);
                if cosine {
                    accumulator[lane] += amplitude * cosine_value;
                    rate_accumulator[lane] -= amplitude * phase_rate[lane] * sine;
                } else {
                    accumulator[lane] += amplitude * sine;
                    rate_accumulator[lane] += amplitude * phase_rate[lane] * cosine_value;
                }
            }
            base += 4;
        }

        // Tail: at most three terms.
        let mut tail = (0.0, 0.0);
        for index in base..count {
            let mut phase = f64_at(phases, index);
            let mut phase_rate = 0.0;
            for (position, &argument) in ids.iter().enumerate() {
                let multiplier = f64::from(i16_at(multipliers, position * count + index));
                phase += multiplier * args[usize::from(argument)];
                phase_rate += multiplier * rates[usize::from(argument)];
            }
            let amplitude = effective_amplitude(series, index);
            let (sine, cosine_value) = sincos::sincos(phase);
            if cosine {
                tail.0 += amplitude * cosine_value;
                tail.1 -= amplitude * phase_rate * sine;
            } else {
                tail.0 += amplitude * sine;
                tail.1 += amplitude * phase_rate * cosine_value;
            }
        }

        (
            accumulator[0] + accumulator[1] + accumulator[2] + accumulator[3] + tail.0,
            rate_accumulator[0]
                + rate_accumulator[1]
                + rate_accumulator[2]
                + rate_accumulator[3]
                + tail.1,
        )
    }
}

/// Scalar linear-phase kernel.
pub(crate) fn linear_scalar(series: &LinearSeries, t: f64) -> (f64, f64) {
    let mut sum = 0.0;
    let mut rate = 0.0;
    for index in 0..series.phi0.len() {
        let phase = series.phi0[index] + series.phi1[index] * t;
        let amplitude = series.amplitude[index];
        let (sine, cosine_value) = sincos::sincos(phase);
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

/// Portable four-lane linear-phase kernel.
pub(crate) fn linear_lanes(series: &LinearSeries, t: f64) -> (f64, f64) {
    let count = series.phi0.len();
    let mut accumulator = [0.0_f64; 4];
    let mut rate_accumulator = [0.0_f64; 4];
    let mut base = 0;
    while base + 4 <= count {
        for lane in 0..4 {
            let index = base + lane;
            let phase = series.phi0[index] + series.phi1[index] * t;
            let amplitude = series.amplitude[index];
            let (sine, cosine_value) = sincos::sincos(phase);
            if series.cosine {
                accumulator[lane] += amplitude * cosine_value;
                rate_accumulator[lane] -= amplitude * series.phi1[index] * sine;
            } else {
                accumulator[lane] += amplitude * sine;
                rate_accumulator[lane] += amplitude * series.phi1[index] * cosine_value;
            }
        }
        base += 4;
    }
    let mut tail = (0.0, 0.0);
    for index in base..count {
        let phase = series.phi0[index] + series.phi1[index] * t;
        let amplitude = series.amplitude[index];
        let (sine, cosine_value) = sincos::sincos(phase);
        if series.cosine {
            tail.0 += amplitude * cosine_value;
            tail.1 -= amplitude * series.phi1[index] * sine;
        } else {
            tail.0 += amplitude * sine;
            tail.1 += amplitude * series.phi1[index] * cosine_value;
        }
    }
    (
        accumulator[0] + accumulator[1] + accumulator[2] + accumulator[3] + tail.0,
        rate_accumulator[0]
            + rate_accumulator[1]
            + rate_accumulator[2]
            + rate_accumulator[3]
            + tail.1,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::Elp82b;

    fn dataset_bytes() -> Option<Vec<u8>> {
        std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/elp82b/octant/elp82b.octant"
        ))
        .ok()
    }

    #[test]
    fn kernels_agree_on_every_series() {
        let Some(bytes) = dataset_bytes() else {
            return;
        };
        let dataset = Elp82b::from_bytes(&bytes).expect("container");
        for t in [-1.5, 0.0, 0.37, 1.9] {
            let args = crate::args::Args::new(t);
            for series in dataset.views() {
                let (values, rates) = args.for_max_power(series.arg_max_power);
                let reference = scalar::accumulate(series, values, rates);
                let lanes = lanes::accumulate(series, values, rates);
                let scale = reference.0.abs().max(reference.1.abs()).max(1.0);
                assert!(
                    (lanes.0 - reference.0).abs() < 1e-12 * scale,
                    "ELP{} value {} vs {}",
                    series.series_id,
                    lanes.0,
                    reference.0
                );
                assert!(
                    (lanes.1 - reference.1).abs() < 1e-12 * scale,
                    "ELP{} rate {} vs {}",
                    series.series_id,
                    lanes.1,
                    reference.1
                );
            }
        }
    }

    #[test]
    fn linear_kernels_agree() {
        let Some(bytes) = dataset_bytes() else {
            return;
        };
        let dataset = Elp82b::from_bytes(&bytes).expect("container");
        let cache = dataset.linear();
        let Some(cache) = cache else {
            return;
        };
        for t in [-2.0, 0.0, 1.4] {
            for series in &cache.series {
                let reference = linear_scalar(series, t);
                let lanes = linear_lanes(series, t);
                let scale = reference.0.abs().max(reference.1.abs()).max(1.0);
                assert!((lanes.0 - reference.0).abs() < 1e-12 * scale);
                assert!((lanes.1 - reference.1).abs() < 1e-12 * scale);
            }
        }
    }
}
