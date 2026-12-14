//! Platform math shims.
//!
//! `sin`/`cos` come from [`octant_series`], which owns the polynomial kernels,
//! the SIMD dispatch and the crate's `unsafe` boundary. What remains here are
//! the two platform functions the orbital-element conversion needs; both are
//! evaluated a handful of times per state, never per term.

/// `(sin x, cos x)` from the platform (or `libm`), for any finite argument.
///
/// The kernel keeps its own fast `sin`/`cos` for arguments it can reduce; this
/// is the path for the elliptic-element and frame conversions, which must accept
/// any angle.
#[inline]
pub(crate) fn platform_sin_cos(x: f64) -> (f64, f64) {
    octant_series::reference_sin_cos(x)
}

/// `sqrt` from the platform (or `libm` outside `std`).
#[inline]
pub(crate) fn sqrt(x: f64) -> f64 {
    #[cfg(feature = "std")]
    {
        x.sqrt()
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::sqrt(x)
    }
    #[cfg(all(not(feature = "std"), not(feature = "libm")))]
    {
        let _ = x;
        f64::NAN
    }
}

/// `atan2(y, x)` from the platform (or `libm` outside `std`).
#[inline]
pub(crate) fn atan2(y: f64, x: f64) -> f64 {
    #[cfg(feature = "std")]
    {
        y.atan2(x)
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::atan2(y, x)
    }
    #[cfg(all(not(feature = "std"), not(feature = "libm")))]
    {
        let _ = (y, x);
        f64::NAN
    }
}

/// `hypot(x, y)` from the platform (or `libm` outside `std`).
#[inline]
pub(crate) fn hypot(x: f64, y: f64) -> f64 {
    #[cfg(feature = "std")]
    {
        x.hypot(y)
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::hypot(x, y)
    }
    #[cfg(all(not(feature = "std"), not(feature = "libm")))]
    {
        let _ = (x, y);
        f64::NAN
    }
}

/// `x^y` from the platform (or `libm` outside `std`).
#[inline]
pub(crate) fn powf(x: f64, y: f64) -> f64 {
    #[cfg(feature = "std")]
    {
        x.powf(y)
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::pow(x, y)
    }
    #[cfg(all(not(feature = "std"), not(feature = "libm")))]
    {
        let _ = (x, y);
        f64::NAN
    }
}
