//! Term kernels over the SoA bank.
//!
//! The arithmetic that is specific to ELP2000 lives here: the phase is
//! `B + sum m_j * arg_j`, the amplitude comes from the calibration columns, and
//! the rate is the derivative with respect to Julian centuries, carrying the
//! `trig'(y) * y'` factor. The `sin`/`cos` calls themselves come from
//! [`octant_series`], which also owns the `unsafe` SIMD boundary.
//!
//! Three kernels are kept:
//!
//! * [`KernelKind::Avx2`] — four-term lanes with the AVX2 `sin_cos` kernel;
//! * [`KernelKind::Lanes4`] — the same loop with the portable kernel. The
//!   compiler vectorises the arithmetic (SSE2 on x86-64, NEON on aarch64) but
//!   not the transcendental; this is the `no_std`, non-x86 and `force-scalar`
//!   path;
//! * [`KernelKind::Scalar`] — one term at a time. It is the correctness
//!   reference of the tests and is never selected automatically.
//!
//! Arguments that could exceed [`octant_series::LIMIT`] (the derived
//! linear-phase cache can, in principle, extrapolate far) fall back to the
//! platform `sin`/`cos` for the affected batch.

use octant_series::{KernelSet, MultiArgBank, Strategy};

use crate::bytes::{f64_at, i16_at};
use crate::model::ARG_COUNT;
use crate::series::{LinearSeries, SeriesView};

/// Which term kernel a dataset evaluates with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KernelKind {
    /// Portable scalar loop.
    #[cfg_attr(not(feature = "bench-kernels"), allow(dead_code))]
    Scalar,
    /// Portable four-term lanes.
    Lanes4,
    /// AVX2 + FMA four-term lanes.
    #[cfg_attr(not(all(feature = "simd", target_arch = "x86_64")), allow(dead_code))]
    Avx2,
}

impl KernelKind {
    /// Picks the fastest kernel this build and CPU support.
    ///
    /// The 256-bit AVX2+FMA kernel is the primary path: it is chosen whenever
    /// `octant-series` compiled it and the CPU has `avx2` + `fma`. The
    /// `force-scalar` feature overrides that so CI (and users) can exercise the
    /// portable path even on an AVX2 machine.
    pub(crate) fn select() -> Self {
        #[cfg(feature = "force-scalar")]
        {
            Self::Lanes4
        }
        #[cfg(not(feature = "force-scalar"))]
        {
            if avx2_available() {
                Self::Avx2
            } else {
                Self::Lanes4
            }
        }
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

    /// The `sin`/`cos` implementation this kind evaluates with.
    ///
    /// `Avx2` falls back to the portable set when the CPU cannot run it, so the
    /// loop code never has to know.
    pub(crate) fn kernel(self) -> KernelSet {
        let strategy = match self {
            Self::Scalar | Self::Lanes4 => Strategy::Scalar,
            Self::Avx2 => Strategy::Avx2,
        };
        KernelSet::of(strategy).unwrap_or_else(|| {
            KernelSet::of(Strategy::Scalar).expect("the scalar kernel is always available")
        })
    }

    /// Builds a kind from the benchmark selector.
    #[cfg(feature = "bench-kernels")]
    pub(crate) fn from_bench(kernel: crate::bench::Kernel) -> Option<Self> {
        match kernel {
            crate::bench::Kernel::Auto => None,
            crate::bench::Kernel::Scalar => Some(Self::Scalar),
            crate::bench::Kernel::Lanes4 => Some(Self::Lanes4),
            crate::bench::Kernel::Avx2 => avx2_available().then_some(Self::Avx2),
        }
    }
}

/// Returns whether the AVX2 kernel is compiled in and supported by the CPU.
#[must_use]
pub(crate) fn avx2_available() -> bool {
    KernelSet::of(Strategy::Avx2).is_some()
}

/// Accumulates one series with `kind`.
///
/// `amplitudes` are the effective (calibrated) amplitudes of the series, one per
/// term; they do not depend on the date, so the dataset derives them once.
/// `kernel` is the dataset's resolved `sin`/`cos` implementation: resolving it
/// once per dataset instead of once per series keeps the run-time CPU probe out
/// of the hot path and guarantees that every series uses the same 256-bit
/// kernel.
#[must_use]
pub(crate) fn accumulate(
    series: &SeriesView<'_>,
    amplitudes: &[f64],
    args: &[f64; ARG_COUNT],
    rates: &[f64; ARG_COUNT],
    kind: KernelKind,
    kernel: KernelSet,
) -> (f64, f64) {
    if kind == KernelKind::Scalar {
        scalar::accumulate(kernel, series, args, rates)
    } else {
        lanes::accumulate(kernel, series, amplitudes, args, rates)
    }
}

/// Accumulates one linear-phase series with `kind`.
#[must_use]
pub(crate) fn accumulate_linear(
    series: &LinearSeries,
    t: f64,
    kind: KernelKind,
    kernel: KernelSet,
) -> (f64, f64) {
    if kind == KernelKind::Scalar {
        scalar::accumulate_linear(kernel, series, t)
    } else {
        lanes::accumulate_linear(kernel, series, t)
    }
}

/// One-term-at-a-time reference kernel.
pub(crate) mod scalar {
    use super::*;

    /// `(sum, sum_rate)` for one series.
    pub(crate) fn accumulate(
        kernel: KernelSet,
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
            let amplitude = series.effective_amplitude(index);
            let (sine, cosine_value) = kernel.sin_cos(phase);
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

    /// `(sum, sum_rate)` for one linear-phase series, one term at a time.
    pub(crate) fn accumulate_linear(
        kernel: KernelSet,
        series: &LinearSeries,
        t: f64,
    ) -> (f64, f64) {
        let mut sum = 0.0;
        let mut rate = 0.0;
        for index in 0..series.phi0.len() {
            let phase = series.phi0[index] + series.phi1[index] * t;
            let amplitude = series.amplitude[index];
            let (sine, cosine_value) = kernel.sin_cos(phase);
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
}

/// Four-term-lane kernel for the container's multiplier columns.
pub(crate) mod lanes {
    use super::*;

    /// `(sum, sum_rate)` for one series.
    ///
    /// The phase is `phase0 + sum m_j * value_j`, so the whole series goes
    /// through the shared multi-argument bank kernel: four terms per AVX2
    /// vector, with the `i16` multiplier rows decoded inside the loop.
    pub(crate) fn accumulate(
        kernel: KernelSet,
        series: &SeriesView<'_>,
        amplitudes: &[f64],
        args: &[f64; ARG_COUNT],
        rates: &[f64; ARG_COUNT],
    ) -> (f64, f64) {
        let arg_count = series.arg_count;
        let mut values = [0.0_f64; ARG_COUNT];
        let mut value_rates = [0.0_f64; ARG_COUNT];
        for (position, &argument) in series.arg_ids[..arg_count].iter().enumerate() {
            values[position] = args[usize::from(argument)];
            value_rates[position] = rates[usize::from(argument)];
        }
        let bank = MultiArgBank {
            phases: series.phase_bytes(),
            multipliers: series.multiplier_bytes(),
            count: series.count,
            arg_count,
            cosine: series.cosine,
        };
        kernel.multi_arg_phase(
            &bank,
            &values[..arg_count],
            &value_rates[..arg_count],
            amplitudes,
        )
    }

    /// `(sum, sum_rate)` for one linear-phase series.
    ///
    /// The whole series is `sum A*trig(phi0 + phi1*t)`, so it goes through the
    /// shared linear-phase bank kernel, four terms per AVX2 vector. That is what
    /// keeps the derived perturbation cache (35 227 of the 37 872 terms) at full
    /// speed while the theory crate stays `forbid(unsafe_code)`.
    pub(crate) fn accumulate_linear(
        kernel: KernelSet,
        series: &LinearSeries,
        t: f64,
    ) -> (f64, f64) {
        kernel.linear_phase(
            &series.phi0,
            &series.phi1,
            &series.amplitude,
            series.cosine,
            t,
        )
    }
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
        let scalar_kernel = KernelKind::Scalar.kernel();
        for kernel_kind in [KernelKind::Lanes4, KernelKind::Avx2] {
            if kernel_kind == KernelKind::Avx2 && !avx2_available() {
                continue;
            }
            for t in [-1.5, 0.0, 0.37, 1.9] {
                let args = crate::args::Args::new(t);
                for (index, series) in dataset.views().iter().enumerate() {
                    let (values, rates) = args.for_max_power(series.arg_max_power);
                    let amplitudes = &dataset.amplitude_columns()[index];
                    let reference = scalar::accumulate(scalar_kernel, series, values, rates);
                    let lanes =
                        lanes::accumulate(kernel_kind.kernel(), series, amplitudes, values, rates);
                    // The vector path fuses the phase accumulation
                    // (`fma(m, value, phase)`) while the scalar reference does
                    // not; with phases of order `1e6` the last bit of the phase
                    // moves `trig'` by a few parts in `1e9`. Table H is the
                    // physical gate and is unaffected (1e-5 km).
                    let scale = reference.0.abs().max(reference.1.abs()).max(1.0);
                    assert!(
                        (lanes.0 - reference.0).abs() < 1e-8 * scale,
                        "{} ELP{} value {} vs {}",
                        kernel_kind.name(),
                        series.series_id,
                        lanes.0,
                        reference.0
                    );
                    assert!(
                        (lanes.1 - reference.1).abs() < 1e-8 * scale,
                        "{} ELP{} rate {} vs {}",
                        kernel_kind.name(),
                        series.series_id,
                        lanes.1,
                        reference.1
                    );
                }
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
        for kind in [KernelKind::Lanes4, KernelKind::Avx2] {
            if kind == KernelKind::Avx2 && !avx2_available() {
                continue;
            }
            for t in [-2.0, 0.0, 1.4] {
                for series in &cache.series {
                    let reference =
                        scalar::accumulate_linear(KernelKind::Scalar.kernel(), series, t);
                    let lanes = lanes::accumulate_linear(kind.kernel(), series, t);
                    // The rate sums `A*phi1*trig'`, so a fused, four-lane
                    // accumulation differs from the serial scalar one by a few
                    // parts in 1e11 of the sum. The physical gate is Table H
                    // (1e-5 km), far tighter in absolute terms.
                    let scale = reference.0.abs().max(reference.1.abs()).max(1.0);
                    assert!((lanes.0 - reference.0).abs() < 1e-10 * scale);
                    assert!((lanes.1 - reference.1).abs() < 1e-10 * scale);
                }
            }
        }
    }
}
