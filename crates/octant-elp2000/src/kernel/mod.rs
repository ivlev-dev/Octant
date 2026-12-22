//! Term kernels over the universal v6 analytical (`OCTBANK5`) banks.
//!
//! The arithmetic that is specific to ELP2000 lives here. The main problem is a
//! multi-argument bank (`B + Σ m_j·arg_j`) whose `ZERO_B` phase plane is passed
//! to `octant_series` as an empty byte slice, and the perturbations are linear
//! per-term banks (`phi0 + phi1·t`) whose `ZERO_C` cosine plane is skipped
//! entirely; the rate is the derivative with respect to
//! Julian centuries. The `sin`/`cos` calls themselves come from
//! [`octant_series`], which also owns the `unsafe` SIMD boundary.
//!
//! Three loop kernels plus the argument-range fallback are kept:
//!
//! * [`KernelKind::Avx2`] — four-term lanes with the AVX2 `sin_cos` kernel;
//! * [`KernelKind::Lanes4`] — the same loop with the portable kernel. The
//!   compiler vectorises the arithmetic (SSE2 on x86-64, NEON on aarch64) but
//!   not the transcendental; this is the `no_std`, non-x86 and `force-scalar`
//!   path;
//! * [`KernelKind::Scalar`] — one term at a time. It is the correctness
//!   reference of the tests and is never selected automatically;
//! * [`KernelKind::Reference`] — the scalar loop with the platform (or `libm`)
//!   `sin`/`cos` kernel, selected when the argument bound is `NaN` or exceeds
//!   [`octant_series::LIMIT`] (the dataset also re-checks the bound per state
//!   when `extrapolate()` is used).

use octant_series::{KernelSet, LIMIT, MultiArgBank, Strategy};

use crate::model::ARG_COUNT;
use crate::series::{LinearSeries, MainSeries};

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
    /// Platform (or `libm`) `sin`/`cos`, for arguments beyond [`LIMIT`].
    #[cfg_attr(not(feature = "bench-kernels"), allow(dead_code))]
    Reference,
}

impl KernelKind {
    /// Picks the fastest kernel for the largest argument a dataset can produce.
    ///
    /// The 256-bit AVX2+FMA kernel is the primary path: it is chosen whenever
    /// `octant-series` compiled it and the CPU has `avx2` + `fma`. The
    /// `force-scalar` feature overrides that so CI (and users) can exercise the
    /// portable path even on an AVX2 machine. A bound beyond
    /// [`octant_series::LIMIT`] (or a NaN bound) always selects
    /// [`Self::Reference`], whose platform `sin`/`cos` accepts any finite
    /// argument.
    pub(crate) fn select(max_argument: f64) -> Self {
        if max_argument.is_nan() || max_argument > LIMIT {
            return Self::Reference;
        }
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
            Self::Reference => "reference",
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
            Self::Reference => Strategy::Reference,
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

/// Accumulates one main-problem series with `kind`.
///
/// `values` and `rates` are indexed by the series' `arg_ids`; `amplitudes` are
/// the effective (calibrated) amplitudes, one per term.
#[must_use]
pub(crate) fn accumulate_main(
    series: &MainSeries<'_>,
    values: &[f64; ARG_COUNT],
    rates: &[f64; ARG_COUNT],
    kind: KernelKind,
    kernel: KernelSet,
) -> (f64, f64) {
    if matches!(kind, KernelKind::Scalar | KernelKind::Reference) {
        scalar::accumulate_main(kernel, series, values, rates)
    } else {
        lanes::accumulate_main(kernel, series, values, rates)
    }
}

/// Accumulates one linear perturbation series with `kind`.
#[must_use]
pub(crate) fn accumulate_linear(
    series: &LinearSeries<'_>,
    t: f64,
    kind: KernelKind,
    kernel: KernelSet,
) -> (f64, f64) {
    if matches!(kind, KernelKind::Scalar | KernelKind::Reference) {
        scalar::accumulate_linear(kernel, series, t)
    } else {
        lanes::accumulate_linear(kernel, series, t)
    }
}

/// One-term-at-a-time reference kernel.
pub(crate) mod scalar {
    use super::*;

    /// `(sum, sum_rate)` for one main-problem series.
    pub(crate) fn accumulate_main(
        kernel: KernelSet,
        series: &MainSeries<'_>,
        values: &[f64; ARG_COUNT],
        rates: &[f64; ARG_COUNT],
    ) -> (f64, f64) {
        let view = series.view();
        let ids = &series.arg_ids[..series.arg_count];
        let amplitudes = series.amplitudes();
        let mut sum = 0.0;
        let mut rate = 0.0;

        for (index, &amplitude) in amplitudes.iter().enumerate() {
            let mut phase = view.phase(index).unwrap_or(0.0);
            let mut phase_rate = 0.0;
            for (position, &argument) in ids.iter().enumerate() {
                let multiplier = f64::from(view.multiplier(index, position).unwrap_or(0));
                phase += multiplier * values[usize::from(argument)];
                phase_rate += multiplier * rates[usize::from(argument)];
            }
            let (sine, cosine_value) = kernel.sin_cos(phase);
            if series.cosine {
                sum += amplitude * cosine_value;
                rate -= amplitude * phase_rate * sine;
            } else {
                sum += amplitude * sine;
                rate += amplitude * phase_rate * cosine_value;
            }
        }

        (sum, rate)
    }

    /// `(sum, sum_rate)` for one linear perturbation series.
    pub(crate) fn accumulate_linear(
        kernel: KernelSet,
        series: &LinearSeries<'_>,
        t: f64,
    ) -> (f64, f64) {
        if !series.has_sine && !series.has_cosine {
            return (0.0, 0.0);
        }
        let count = series.len();
        let phi0 = series.phase0();
        let phi1 = series.phase1();
        let mut sum = 0.0;
        let mut rate = 0.0;
        if series.has_sine {
            let s = series.sine();
            if series.has_cosine {
                let c = series.cosine_plane();
                for index in 0..count {
                    let phase = phi0[index] + phi1[index] * t;
                    let (sine, cosine_value) = kernel.sin_cos(phase);
                    sum += s[index] * sine + c[index] * cosine_value;
                    rate += (s[index] * cosine_value - c[index] * sine) * phi1[index];
                }
            } else {
                for index in 0..count {
                    let phase = phi0[index] + phi1[index] * t;
                    let (sine, cosine_value) = kernel.sin_cos(phase);
                    sum += s[index] * sine;
                    rate += s[index] * cosine_value * phi1[index];
                }
            }
        } else {
            let c = series.cosine_plane();
            for index in 0..count {
                let phase = phi0[index] + phi1[index] * t;
                let (sine, cosine_value) = kernel.sin_cos(phase);
                sum += c[index] * cosine_value;
                rate -= c[index] * sine * phi1[index];
            }
        }
        (sum, rate)
    }
}

/// Four-term-lane kernel over the container's planes.
pub(crate) mod lanes {
    use super::*;

    /// `(sum, sum_rate)` for one main-problem series.
    ///
    /// The phase is `B + Σ m_j·value_j`, so the whole series goes through the
    /// shared multi-argument bank kernel: four terms per AVX2 vector, with the
    /// `i16` multiplier rows decoded inside the loop.
    pub(crate) fn accumulate_main(
        kernel: KernelSet,
        series: &MainSeries<'_>,
        values: &[f64; ARG_COUNT],
        rates: &[f64; ARG_COUNT],
    ) -> (f64, f64) {
        let view = series.view();
        let arg_count = series.arg_count;
        let phases = view.phase_plane();
        // A `ZERO_B` plane has no backing bytes; the empty slice tells
        // `octant_series` that every stored phase offset is `0.0`.
        let bank = MultiArgBank {
            phases: if phases.is_zero() {
                &[]
            } else {
                phases.as_bytes()
            },
            multipliers: view.multiplier_plane().as_bytes(),
            count: series.len(),
            arg_count,
            cosine: series.cosine,
        };
        kernel.multi_arg_phase(
            &bank,
            &values[..arg_count],
            &rates[..arg_count],
            series.amplitudes(),
        )
    }

    /// `(sum, sum_rate)` for one linear perturbation series.
    ///
    /// The shipped banks use `ZERO_C`, so this is one `linear_phase` pass over
    /// the sine amplitudes and the cosine kernel is never invoked. A `ZERO_S`
    /// bank skips the sine pass; a present non-zero cosine plane adds the
    /// second pass.
    pub(crate) fn accumulate_linear(
        kernel: KernelSet,
        series: &LinearSeries<'_>,
        t: f64,
    ) -> (f64, f64) {
        let mut sum = 0.0;
        let mut rate = 0.0;
        if series.has_sine {
            let (sine_sum, sine_rate) =
                kernel.linear_phase(series.phase0(), series.phase1(), series.sine(), false, t);
            sum += sine_sum;
            rate += sine_rate;
        }
        if series.has_cosine {
            let (cosine_sum, cosine_rate) = kernel.linear_phase(
                series.phase0(),
                series.phase1(),
                series.cosine_plane(),
                true,
                t,
            );
            sum += cosine_sum;
            rate += cosine_rate;
        }
        (sum, rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::Elp82b;

    fn data_path() -> std::path::PathBuf {
        if let Some(path) = std::env::var_os("OCTANT_ELP82B_FILE") {
            return path.into();
        }
        if let Some(dir) = std::env::var_os("OCTANT_DATA_DIR") {
            return std::path::PathBuf::from(dir).join("elp82b.octant");
        }
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/elp82b/octant/elp82b.octant")
    }

    fn dataset_bytes() -> Option<Vec<u8>> {
        std::fs::read(data_path()).ok()
    }

    #[test]
    fn selection_is_driven_by_the_argument_bound() {
        assert_eq!(KernelKind::select(f64::NAN), KernelKind::Reference);
        assert_eq!(KernelKind::select(2.0 * LIMIT), KernelKind::Reference);
        assert_ne!(KernelKind::select(1.0), KernelKind::Reference);
        assert_eq!(KernelKind::Reference.name(), "reference");
        assert_eq!(
            KernelKind::Reference.kernel().strategy(),
            Strategy::Reference
        );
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
                for main in dataset.main_series() {
                    let reference =
                        scalar::accumulate_main(scalar_kernel, main, &args.full, &args.full_rate);
                    let lanes = lanes::accumulate_main(
                        kernel_kind.kernel(),
                        main,
                        &args.full,
                        &args.full_rate,
                    );
                    let scale = reference.0.abs().max(reference.1.abs()).max(1.0);
                    assert!(
                        (lanes.0 - reference.0).abs() < 1e-8 * scale,
                        "{} ELP{} value {} vs {}",
                        kernel_kind.name(),
                        main.series_id,
                        lanes.0,
                        reference.0
                    );
                    assert!(
                        (lanes.1 - reference.1).abs() < 1e-8 * scale,
                        "{} ELP{} rate {} vs {}",
                        kernel_kind.name(),
                        main.series_id,
                        lanes.1,
                        reference.1
                    );
                }
                for linear in dataset.linear_series() {
                    let reference =
                        scalar::accumulate_linear(KernelKind::Scalar.kernel(), linear, t);
                    let lanes = lanes::accumulate_linear(kernel_kind.kernel(), linear, t);
                    let scale = reference.0.abs().max(reference.1.abs()).max(1.0);
                    // A perturbation sum can cancel to zero (ELP15 at t=-1.5),
                    // so a pure relative bound is meaningless there: the
                    // absolute spread is then a few parts in 1e10 of the
                    // individual terms. `1e-8 * scale` is the same bound as the
                    // main-problem comparison below and still catches any
                    // order-of-magnitude error.
                    assert!((lanes.0 - reference.0).abs() < 1e-8 * scale);
                    assert!((lanes.1 - reference.1).abs() < 1e-8 * scale);
                }
            }
        }
    }
}
