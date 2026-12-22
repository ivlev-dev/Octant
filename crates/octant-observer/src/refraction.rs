// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA

//! Atmospheric refraction constants and model selection.

use octant_apparent::ObserverError;

use crate::math::pow10;
use crate::weather::Weather;

/// Refraction mode used when observing a CIRS direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refraction {
    /// Geometric observed zenith distance, without atmospheric refraction.
    None,
    /// Standard `A tan Z + B tan^3 Z` refraction model with the given
    /// weather.
    Standard(Weather),
}

/// Computes the ERFA `eraRefco` refraction constants `(A, B)` in radians.
///
/// The model is `dZ = A tan Z + B tan^3 Z`, where `Z` is the observed
/// (refracted) zenith distance and `dZ` is added to `Z` to obtain the
/// topocentric vacuum zenith distance. In the MVP, weather values are
/// strictly validated instead of clamped; for `pressure_hpa == 0` the
/// constants are exactly zero.
///
/// # Errors
///
/// Returns [`ObserverError::InvalidWeather`] for out-of-domain weather and
/// [`ObserverError::OutOfRange`] if the saturation-vapour expression
/// becomes singular or non-finite inside the declared domain.
pub fn refco(weather: Weather) -> Result<(f64, f64), ObserverError> {
    weather.validate()?;
    let p = weather.pressure_hpa;
    if p == 0.0 {
        return Ok((0.0, 0.0));
    }
    let t = weather.temperature_c;
    let r = weather.humidity;
    let w = weather.wavelength_um;
    let optic = w <= 100.0;

    let exponent = (0.7859 + 0.03477 * t) / (1.0 + 0.00412 * t);
    if !exponent.is_finite() {
        return Err(ObserverError::OutOfRange);
    }
    let ps = pow10(exponent) * (1.0 + p * (4.5e-6 + 6.0e-10 * t * t));
    let denominator = 1.0 - (1.0 - r) * ps / p;
    if !ps.is_finite() || !denominator.is_finite() || denominator <= 0.0 {
        return Err(ObserverError::OutOfRange);
    }
    let pw = r * ps / denominator;
    if !pw.is_finite() {
        return Err(ObserverError::OutOfRange);
    }

    let tk = t + 273.15;
    if !(tk.is_finite() && tk > 0.0) {
        return Err(ObserverError::OutOfRange);
    }
    let gamma = if optic {
        let wlsq = w * w;
        ((77.53484e-6 + (4.39108e-7 + 3.666e-9 / wlsq) / wlsq) * p - 11.2684e-6 * pw) / tk
    } else {
        (77.6890e-6 * p - (6.3938e-6 - 0.375463 / tk) * pw) / tk
    };
    let mut beta = 4.4474e-6 * tk;
    if !optic {
        beta -= 0.0074 * pw * beta;
    }
    let refa = gamma * (1.0 - beta);
    let refb = -gamma * (beta - gamma / 2.0);
    if !(refa.is_finite() && refb.is_finite()) {
        return Err(ObserverError::NonFinite);
    }
    Ok((refa, refb))
}
