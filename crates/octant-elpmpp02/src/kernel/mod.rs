//! Term kernels over the universal v6 analytical (`OCTBANK5`) banks.
//!
//! All ELP/MPP02 sections are pre-expanded into degree-4 phase polynomials at
//! dataset construction, so evaluation goes through the shared
//! [`octant_series::KernelSet::poly_phase`] kernel: AVX2+FMA on supported
//! x86-64 hosts, SSE4.1, portable scalar otherwise, and the platform / `libm`
//! reference kernel when the argument bound exceeds [`octant_series::LIMIT`].
//! The `sin`/`cos` calls and the only `unsafe` SIMD boundary live in
//! `octant-series`.

use octant_series::{KernelSet, LIMIT, PolyPhaseBank, Strategy};

use crate::series::Series;

/// Which term kernel a dataset evaluates with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KernelKind {
    /// Portable scalar kernel.
    #[cfg_attr(not(feature = "bench-kernels"), allow(dead_code))]
    Scalar,
    /// Portable kernel used for the default loop (the shared kernel API).
    Lanes4,
    /// AVX2 + FMA shared kernel.
    #[allow(dead_code)]
    Avx2,
    /// Platform (or `libm`) `sin`/`cos`, for arguments beyond [`LIMIT`].
    #[cfg_attr(not(feature = "bench-kernels"), allow(dead_code))]
    Reference,
}

impl KernelKind {
    /// Picks the fastest kernel for the largest argument a dataset can produce.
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
#[allow(dead_code)]
pub(crate) fn avx2_available() -> bool {
    KernelSet::of(Strategy::Avx2).is_some()
}

/// Accumulates one expanded polynomial-phase bank at `t` Julian centuries.
///
/// Returns `(sum, sum_rate)` where `sum` is in the section's units (arcseconds
/// or km) and `sum_rate` is the derivative with respect to Julian centuries.
#[must_use]
pub(crate) fn accumulate(
    series: &Series<'_>,
    coefficients: &[f64],
    t: f64,
    kernel: KernelSet,
) -> (f64, f64) {
    if series.amplitudes_are_zero() {
        return (0.0, 0.0);
    }
    let bank = PolyPhaseBank {
        coefficients,
        count: series.len(),
        cosine: series.cosine,
    };
    kernel.poly_phase(&bank, t, series.amplitudes())
}
