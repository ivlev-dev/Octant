//! Platform math shims.

/// `(sin x, cos x)` from the shared kernel.
#[inline(always)]
pub(crate) fn sincos(x: f64) -> (f64, f64) {
    octant_series::sin_cos(x)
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
