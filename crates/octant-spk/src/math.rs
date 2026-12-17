//! Small `no_std`-friendly math facade.
//!
//! With `std` (or `libm`) every function forwards to the platform math
//! library. Without either, only the functions needed by encodings 1..=6 are
//! provided: `sqrt`, `sin`/`cos`, and the `exp`/`log`/`sinh`/`cosh` helpers
//! used by the two-body propagator's overflow bound. Encoding 7 (elements)
//! requires `std` or `libm` and is compiled out otherwise.

#[cfg(feature = "std")]
pub(crate) fn floor(x: f64) -> f64 {
    x.floor()
}

#[cfg(all(not(feature = "std"), feature = "libm"))]
pub(crate) fn floor(x: f64) -> f64 {
    libm::floor(x)
}

#[cfg(all(not(feature = "std"), not(feature = "libm")))]
pub(crate) fn floor(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 || x.abs() >= 4_503_599_627_370_496.0 {
        return x;
    }
    let truncated = x as i64 as f64;
    if truncated > x {
        truncated - 1.0
    } else {
        truncated
    }
}

#[cfg(feature = "std")]
pub(crate) fn round(x: f64) -> f64 {
    x.round()
}

#[cfg(all(not(feature = "std"), feature = "libm"))]
pub(crate) fn round(x: f64) -> f64 {
    libm::round(x)
}

#[cfg(all(not(feature = "std"), not(feature = "libm")))]
pub(crate) fn round(x: f64) -> f64 {
    if x >= 0.0 {
        floor(x + 0.5)
    } else {
        -floor(-x + 0.5)
    }
}

#[cfg(feature = "std")]
pub(crate) fn sqrt(x: f64) -> f64 {
    x.sqrt()
}

#[cfg(all(not(feature = "std"), feature = "libm"))]
pub(crate) fn sqrt(x: f64) -> f64 {
    libm::sqrt(x)
}

#[cfg(all(not(feature = "std"), not(feature = "libm")))]
pub(crate) fn sqrt(x: f64) -> f64 {
    if x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    // Scale to avoid overflow/underflow in the initial bit seed.
    let mut y = f64::from_bits((x.to_bits() >> 1) + (1023_u64 << 51));
    for _ in 0..8 {
        y = 0.5 * (y + x / y);
    }
    y
}

#[cfg(any(feature = "std", feature = "libm"))]
pub(crate) fn sin_cos(x: f64) -> (f64, f64) {
    #[cfg(feature = "std")]
    {
        x.sin_cos()
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        (libm::sin(x), libm::cos(x))
    }
}

#[cfg(all(not(feature = "std"), not(feature = "libm")))]
pub(crate) fn sin_cos(x: f64) -> (f64, f64) {
    octant_series::sin_cos(x)
}

#[cfg(any(feature = "std", feature = "libm"))]
pub(crate) fn exp(x: f64) -> f64 {
    #[cfg(feature = "std")]
    {
        x.exp()
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::exp(x)
    }
}

#[cfg(all(not(feature = "std"), not(feature = "libm")))]
pub(crate) fn exp(x: f64) -> f64 {
    // Range reduction x = k*ln(2) + r, |r| <= ln(2)/2, then a Taylor series.
    if x > 709.78 {
        return f64::INFINITY;
    }
    if x < -745.13 {
        return 0.0;
    }
    const LN2: f64 = core::f64::consts::LN_2;
    let k = round(x / LN2);
    let r = x - k * LN2;
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    let mut n = 1_u32;
    while n < 20 {
        term *= r / f64::from(n);
        sum += term;
        n += 1;
    }
    let ki = k as i32;
    if (-1022..=1023).contains(&ki) {
        let scale = f64::from_bits(((ki + 1023) as u64) << 52);
        sum * scale
    } else if ki > 1023 {
        f64::INFINITY
    } else {
        0.0
    }
}

#[cfg(any(feature = "std", feature = "libm"))]
pub(crate) fn log(x: f64) -> f64 {
    #[cfg(feature = "std")]
    {
        x.ln()
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::log(x)
    }
}

#[cfg(all(not(feature = "std"), not(feature = "libm")))]
pub(crate) fn log(x: f64) -> f64 {
    if x <= 0.0 {
        return if x == 0.0 {
            f64::NEG_INFINITY
        } else {
            f64::NAN
        };
    }
    let bits = x.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32 - 1023;
    let mantissa = f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | (1023_u64 << 52));
    // ln(m) = 2 * atanh((m-1)/(m+1)) with m in [1,2).
    let t = (mantissa - 1.0) / (mantissa + 1.0);
    let t2 = t * t;
    let mut term = t;
    let mut sum = t;
    let mut k = 3_u32;
    while k < 40 {
        term *= t2;
        sum += term / f64::from(k);
        k += 2;
    }
    f64::from(exponent) * core::f64::consts::LN_2 + 2.0 * sum
}

#[cfg(any(feature = "std", feature = "libm"))]
pub(crate) fn sinh(x: f64) -> f64 {
    #[cfg(feature = "std")]
    {
        x.sinh()
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::sinh(x)
    }
}

#[cfg(all(not(feature = "std"), not(feature = "libm")))]
pub(crate) fn sinh(x: f64) -> f64 {
    if x.abs() < 0.5 {
        let mut term = x;
        let mut sum = x;
        let x2 = x * x;
        let mut n = 3_u32;
        while n < 19 {
            term *= x2 / f64::from((n - 1) * n);
            sum += term;
            n += 2;
        }
        sum
    } else {
        let e = exp(x);
        let inv = exp(-x);
        0.5 * (e - inv)
    }
}

#[cfg(any(feature = "std", feature = "libm"))]
pub(crate) fn cosh(x: f64) -> f64 {
    #[cfg(feature = "std")]
    {
        x.cosh()
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::cosh(x)
    }
}

#[cfg(all(not(feature = "std"), not(feature = "libm")))]
pub(crate) fn cosh(x: f64) -> f64 {
    if x.abs() < 0.5 {
        let mut term = 1.0;
        let mut sum = 1.0;
        let x2 = x * x;
        let mut n = 2_u32;
        while n < 20 {
            term *= x2 / f64::from((n - 1) * n);
            sum += term;
            n += 2;
        }
        sum
    } else {
        0.5 * (exp(x) + exp(-x))
    }
}

#[cfg(any(feature = "std", feature = "libm"))]
pub(crate) fn acos(x: f64) -> f64 {
    #[cfg(feature = "std")]
    {
        x.acos()
    }
    #[cfg(all(not(feature = "std"), feature = "libm"))]
    {
        libm::acos(x)
    }
}
