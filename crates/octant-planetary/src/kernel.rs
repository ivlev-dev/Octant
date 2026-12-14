//! Kernel selection and the `sin`/`cos` entry points.
//!
//! Three implementations of the same `sin`/`cos` pair:
//!
//! * [`KernelKind::Avx2`] — AVX2 + FMA, four arguments per vector
//!   (`src/x86.rs`, the crate's only `unsafe` module);
//! * [`KernelKind::Scalar`] — the portable 1-ULP polynomial, also the `no_std`,
//!   non-x86 and `force-scalar` path;
//! * [`KernelKind::Libm`] — the platform (or `libm`) implementation, selected
//!   only when an argument could exceed [`crate::sincos::LIMIT`], where the
//!   polynomial reduction would lose accuracy.
//!
//! # Invariant
//!
//! [`KernelKind::sin_cos`] is lane 0 of [`KernelKind::sin_cos4`] for every
//! kernel, so four-lane and single-value evaluation return bit-identical
//! results. The dense and shared strategies rely on this to agree exactly.

use crate::sincos::{self, LIMIT};

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
use crate::x86;

/// The `sin`/`cos` implementation a dataset evaluates with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelKind {
    /// Portable polynomial, one argument at a time.
    Scalar,
    /// AVX2 + FMA, four arguments per vector.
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
        // `<=` is false for NaN, so an unknown magnitude also takes the safe
        // path; spell it out instead of negating the comparison.
        if max_argument > LIMIT || max_argument.is_nan() {
            return Self::Libm;
        }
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
        Self::Scalar
    }

    /// Stable name, for diagnostics and benchmark output.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Scalar => "scalar",
            Self::Avx2 => "avx2",
            Self::Libm => "libm",
        }
    }

    /// `(sin x, cos x)` of one argument.
    #[inline]
    #[must_use]
    pub fn sin_cos(self, x: f64) -> (f64, f64) {
        match self {
            Self::Scalar => sincos::sin_cos(x),
            Self::Libm => sincos::platform_sin_cos(x),
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            Self::Avx2 => {
                // `Avx2` is only produced by `select`, which checked that the
                // CPU supports the kernel; lane 0 is the single-value answer.
                let (sin, cos) = x86::sin_cos4([x; 4]);
                (sin[0], cos[0])
            }
            #[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
            Self::Avx2 => sincos::sin_cos(x),
        }
    }

    /// `(sin x, cos x)` of four arguments.
    #[inline]
    #[must_use]
    pub fn sin_cos4(self, x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
        match self {
            Self::Scalar => [
                sincos::sin_cos(x[0]),
                sincos::sin_cos(x[1]),
                sincos::sin_cos(x[2]),
                sincos::sin_cos(x[3]),
            ]
            .into_split(),
            Self::Libm => [
                sincos::platform_sin_cos(x[0]),
                sincos::platform_sin_cos(x[1]),
                sincos::platform_sin_cos(x[2]),
                sincos::platform_sin_cos(x[3]),
            ]
            .into_split(),
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            Self::Avx2 => x86::sin_cos4(x),
            #[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
            Self::Avx2 => [
                sincos::sin_cos(x[0]),
                sincos::sin_cos(x[1]),
                sincos::sin_cos(x[2]),
                sincos::sin_cos(x[3]),
            ]
            .into_split(),
        }
    }
}

/// Splits four `(sin, cos)` pairs into two arrays.
trait SplitLanes {
    /// `[(s0,c0), ..]` → `([s..], [c..])`.
    fn into_split(self) -> ([f64; 4], [f64; 4]);
}

impl SplitLanes for [(f64, f64); 4] {
    fn into_split(self) -> ([f64; 4], [f64; 4]) {
        (
            [self[0].0, self[1].0, self[2].0, self[3].0],
            [self[0].1, self[1].1, self[2].1, self[3].1],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARGUMENTS: [f64; 6] = [0.0, 0.7, -2.1, 1.0e3, -4.0e5, 1.2e6];

    #[test]
    fn single_value_is_lane_zero() {
        for kernel in [KernelKind::Scalar, KernelKind::Libm] {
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

    #[cfg(all(feature = "simd", target_arch = "x86_64"))]
    #[test]
    fn avx2_agrees_with_the_scalar_kernel() {
        if cfg!(feature = "force-scalar") || !x86::available() {
            return;
        }
        let kernel = KernelKind::select(0.0);
        assert_eq!(kernel, KernelKind::Avx2);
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
        // The single-value path must be bit-identical to lane 0.
        for &x in &ARGUMENTS {
            let (sin, cos) = kernel.sin_cos(x);
            let (sin4, cos4) = kernel.sin_cos4([x, 1.0, 2.0, 3.0]);
            assert_eq!(sin.to_bits(), sin4[0].to_bits());
            assert_eq!(cos.to_bits(), cos4[0].to_bits());
        }
    }

    #[test]
    fn selection_is_driven_by_the_argument_range() {
        assert_eq!(KernelKind::select(f64::NAN), KernelKind::Libm);
        assert_eq!(KernelKind::select(2.0 * LIMIT), KernelKind::Libm);
        assert_ne!(KernelKind::select(1.0), KernelKind::Libm);
    }
}
