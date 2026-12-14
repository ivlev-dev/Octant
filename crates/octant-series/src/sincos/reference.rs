//! Reference kernels: the platform `sin`/`cos`, `libm` outside `std`, or the
//! portable kernel when neither is available.
//!
//! Used for datasets whose arguments can exceed [`LIMIT`](super::LIMIT) and as
//! the numerical oracle of the tests. With `std` or `libm` this is the only path
//! that accepts any finite argument; without either it falls back to the
//! portable polynomial, which is accurate up to [`LIMIT`](super::LIMIT).

use super::{FourDateTrig, KernelSet, Strategy};

/// The reference kernel set.
pub(crate) const KERNELS: KernelSet = KernelSet::new(
    Strategy::Reference,
    sin_cos,
    sin_cos2,
    sin_cos4,
    batch,
    batch4,
);

/// Evaluates every argument in `arguments`.
pub(crate) fn batch(arguments: &[f64], sin: &mut [f64], cos: &mut [f64]) {
    for (index, &x) in arguments.iter().enumerate() {
        let (s, c) = sin_cos(x);
        sin[index] = s;
        cos[index] = c;
    }
}

/// Evaluates four dates per argument with platform calls.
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

/// Platform sine and cosine.
///
/// Uses `std` when available, `libm` in `no_std` builds with that feature, and
/// the portable polynomial when neither is enabled.
#[inline]
pub(crate) fn sin_cos(x: f64) -> (f64, f64) {
    #[cfg(feature = "std")]
    {
        x.sin_cos()
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::sincos(x)
    }
    #[cfg(not(any(feature = "std", feature = "libm")))]
    {
        super::portable::sin_cos(x)
    }
}

/// Two arguments, two platform calls.
#[inline]
#[must_use]
pub(crate) fn sin_cos2(x: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    let (s0, c0) = sin_cos(x[0]);
    let (s1, c1) = sin_cos(x[1]);
    ([s0, s1], [c0, c1])
}

/// Four arguments, four platform calls.
#[inline]
#[must_use]
pub(crate) fn sin_cos4(x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    let (s0, c0) = sin_cos(x[0]);
    let (s1, c1) = sin_cos(x[1]);
    let (s2, c2) = sin_cos(x[2]);
    let (s3, c3) = sin_cos(x[3]);
    ([s0, s1, s2, s3], [c0, c1, c2, c3])
}
