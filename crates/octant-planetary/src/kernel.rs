//! Kernel selection and the `sin`/`cos` entry points.
//!
//! The kernels, the polynomial, the range reduction and the SIMD dispatch live
//! in [`octant_series`], which also owns the workspace's `unsafe` boundary. What
//! stays here is the public [`KernelKind`] vocabulary: the theory exposes which
//! tier a dataset evaluates with, and maps it onto a shared [`KernelSet`].
//!
//! # Invariant
//!
//! [`KernelKind::sin_cos`] is lane 0 of [`KernelKind::sin_cos4`] for every
//! kernel, so four-lane and single-value evaluation return bit-identical
//! results. The dense and shared strategies rely on this to agree exactly.

use octant_series::{KernelSet, Strategy};

/// The `sin`/`cos` implementation a dataset evaluates with.
///
/// The enum is `#[non_exhaustive]`: a future kernel tier can be added without a
/// breaking release. Match with a wildcard arm.
///
/// # Examples
///
/// ```
/// use octant_planetary::KernelKind;
///
/// let kernel = KernelKind::Scalar;
/// assert_eq!(kernel.name(), "scalar");
/// assert_eq!(kernel.width(), 1);
/// let (sin, cos) = kernel.sin_cos(0.0);
/// assert!(sin.abs() < 1e-15);
/// assert!((cos - 1.0).abs() < 1e-15);
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelKind {
    /// Portable polynomial kernel, one argument at a time.
    Scalar,
    /// The widest SIMD kernel this CPU supports (AVX2 + FMA when available,
    /// SSE4.1 + FMA otherwise).
    #[cfg_attr(not(feature = "bench-kernels"), allow(dead_code))]
    Avx2,
    /// Platform (or `libm`) implementation, for arguments beyond the range of
    /// the polynomial reduction.
    #[cfg_attr(not(feature = "bench-kernels"), allow(dead_code))]
    Libm,
}

impl KernelKind {
    /// Picks the kernel for the largest argument the dataset can produce.
    #[must_use]
    pub(crate) fn select(max_argument: f64) -> Self {
        match Strategy::select(max_argument) {
            Strategy::Reference => Self::Libm,
            Strategy::Scalar | Strategy::Auto => Self::Scalar,
            // `Strategy::select` only returns these when the CPU has the
            // instructions and the build enables them.
            Strategy::Sse41 | Strategy::Avx2 => Self::Avx2,
            // `Strategy` is non-exhaustive; keep an unknown future variant on
            // the portable kernel.
            _ => Self::Scalar,
        }
    }

    /// Stable name of the **resolved** kernel, for diagnostics.
    ///
    /// `KernelKind::Avx2` is the SIMD tier, not a promise of 256-bit code: on a
    /// CPU without AVX2 the tier resolves to the 2-lane SSE4.1 kernel and this
    /// returns `"sse4.1"`. Use [`KernelKind::strategy`] for the exact answer.
    #[must_use]
    pub fn name(self) -> &'static str {
        self.kernels().name()
    }

    /// The shared kernel this tier resolves to.
    ///
    /// [`octant_series::Strategy::Avx2`] (4 × `f64`, `__m256d`) is the primary
    /// path; SSE4.1 (2 lanes) is the fallback when the CPU lacks AVX2+FMA, and
    /// the portable polynomial is the last resort.
    #[must_use]
    pub fn strategy(self) -> Strategy {
        self.kernels().strategy()
    }

    /// Number of arguments one `sin_cos4` call evaluates (4 for AVX2).
    #[must_use]
    pub fn width(self) -> usize {
        self.strategy().width()
    }

    /// The shared kernel set this tier resolves to.
    ///
    /// Falls back to the widest kernel the CPU really supports, then to the
    /// portable one, so the enum can never name a kernel that would fault.
    pub(crate) fn kernels(self) -> KernelSet {
        let resolved = match self {
            Self::Scalar => KernelSet::of(Strategy::Scalar),
            Self::Avx2 => KernelSet::of(Strategy::Avx2).or_else(|| KernelSet::of(Strategy::Sse41)),
            Self::Libm => KernelSet::of(Strategy::Reference),
        };
        resolved.unwrap_or_else(|| {
            KernelSet::of(Strategy::Scalar).expect("the scalar kernel is always available")
        })
    }

    /// `(sin x, cos x)` of one argument.
    #[inline]
    #[must_use]
    pub fn sin_cos(self, x: f64) -> (f64, f64) {
        self.kernels().sin_cos(x)
    }

    /// `(sin x, cos x)` of four arguments.
    #[inline]
    #[must_use]
    pub fn sin_cos4(self, x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
        self.kernels().sin_cos4(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use octant_series::LIMIT;

    const ARGUMENTS: [f64; 6] = [0.0, 0.7, -2.1, 1.0e3, -4.0e5, 1.2e6];

    #[test]
    fn single_value_is_lane_zero() {
        for kernel in [KernelKind::Scalar, KernelKind::Libm, KernelKind::Avx2] {
            for &x in &ARGUMENTS {
                let (sin, cos) = kernel.sin_cos(x);
                let (sin4, cos4) = kernel.sin_cos4([x, 0.0, 0.0, 0.0]);
                assert_eq!(
                    sin.to_bits(),
                    sin4[0].to_bits(),
                    "{} sin {x}",
                    kernel.name()
                );
                assert_eq!(
                    cos.to_bits(),
                    cos4[0].to_bits(),
                    "{} cos {x}",
                    kernel.name()
                );
            }
        }
    }

    #[test]
    fn simd_tier_agrees_with_the_scalar_kernel() {
        if KernelKind::select(0.0) != KernelKind::Avx2 {
            return;
        }
        let kernel = KernelKind::select(0.0);
        for window in ARGUMENTS.chunks(4) {
            let mut lanes = [0.0; 4];
            lanes[..window.len()].copy_from_slice(window);
            let (sin4, cos4) = kernel.sin_cos4(lanes);
            for (index, &x) in window.iter().enumerate() {
                let (sin, cos) = KernelKind::Scalar.sin_cos(x);
                assert!((sin4[index] - sin).abs() <= 1e-15, "sin {x}");
                assert!((cos4[index] - cos).abs() <= 1e-15, "cos {x}");
            }
        }
    }

    #[test]
    fn avx2_is_the_primary_simd_tier() {
        if cfg!(feature = "force-scalar") || !Strategy::Avx2.available() {
            // 256-bit code is unavailable in this build or on this CPU; the
            // fallback assertions below cover that case.
            assert_ne!(KernelKind::select(0.0), KernelKind::Libm);
            return;
        }
        let tier = KernelKind::select(0.0);
        assert_eq!(tier, KernelKind::Avx2, "AVX2 must be the SIMD tier");
        assert_eq!(
            tier.strategy(),
            Strategy::Avx2,
            "256-bit must win over SSE4.1"
        );
        assert_eq!(tier.width(), 4);
        assert_eq!(tier.name(), "avx2");
    }

    #[test]
    fn sse41_is_only_a_fallback() {
        if !Strategy::Avx2.available() {
            return;
        }
        // With AVX2 present the tier must never resolve to the 2-lane kernel.
        assert_ne!(KernelKind::Avx2.strategy(), Strategy::Sse41);
        assert_ne!(KernelKind::select(0.0).strategy(), Strategy::Sse41);
    }

    #[test]
    fn scalar_tier_never_reports_simd() {
        assert_eq!(KernelKind::Scalar.strategy(), Strategy::Scalar);
        assert_eq!(KernelKind::Scalar.width(), 1);
        assert_eq!(KernelKind::Scalar.name(), "scalar");
        assert_eq!(KernelKind::Libm.strategy(), Strategy::Reference);
    }

    #[test]
    fn selection_is_driven_by_the_argument_range() {
        assert_eq!(KernelKind::select(f64::NAN), KernelKind::Libm);
        assert_eq!(KernelKind::select(2.0 * LIMIT), KernelKind::Libm);
        assert_ne!(KernelKind::select(1.0), KernelKind::Libm);
    }
}
