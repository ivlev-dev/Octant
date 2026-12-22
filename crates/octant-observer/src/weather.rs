//! Surface weather parameters for atmospheric refraction.

use octant_apparent::ObserverError;

/// Surface weather at the observer used by the refraction model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    /// Atmospheric pressure in hPa (= mbar); zero disables refraction.
    pub pressure_hpa: f64,
    /// Ambient temperature in degrees Celsius.
    pub temperature_c: f64,
    /// Relative humidity in `0..=1`.
    pub humidity: f64,
    /// Observing wavelength in micrometres (`<= 100` optical/IR, `> 100`
    /// radio).
    pub wavelength_um: f64,
}

impl Weather {
    /// Creates validated weather parameters.
    ///
    /// Accepted domains: finite values, `pressure_hpa in [0, 1200]`,
    /// `temperature_c in [-100, 60]`, `humidity in [0, 1]`,
    /// `wavelength_um in [0.1, 1e6]`.
    ///
    /// # Errors
    ///
    /// Returns [`ObserverError::InvalidWeather`] when any value is
    /// non-finite or outside these ranges.
    pub fn new(
        pressure_hpa: f64,
        temperature_c: f64,
        humidity: f64,
        wavelength_um: f64,
    ) -> Result<Self, ObserverError> {
        let weather = Self {
            pressure_hpa,
            temperature_c,
            humidity,
            wavelength_um,
        };
        weather.validate()?;
        Ok(weather)
    }

    /// Standard optical conditions: `1013.25 hPa`, `10 °C`, `0.5` humidity,
    /// `0.55 µm` wavelength.
    #[must_use]
    pub const fn standard_optical() -> Self {
        Self {
            pressure_hpa: 1013.25,
            temperature_c: 10.0,
            humidity: 0.5,
            wavelength_um: 0.55,
        }
    }

    pub(crate) fn validate(self) -> Result<(), ObserverError> {
        if !(self.pressure_hpa.is_finite()
            && self.temperature_c.is_finite()
            && self.humidity.is_finite()
            && self.wavelength_um.is_finite())
        {
            return Err(ObserverError::InvalidWeather);
        }
        if !(0.0..=1200.0).contains(&self.pressure_hpa)
            || !(-100.0..=60.0).contains(&self.temperature_c)
            || !(0.0..=1.0).contains(&self.humidity)
            || !(0.1..=1.0e6).contains(&self.wavelength_um)
        {
            return Err(ObserverError::InvalidWeather);
        }
        Ok(())
    }
}
