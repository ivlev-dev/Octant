//! Cartesian states used by the ephemeris-independent contract.
//!
//! All states use BCRS/ICRS axes and TDB time. Positions are in astronomical
//! units and velocities in astronomical units per day. State constructors
//! validate finiteness and reject overflow; they do not impose a speed limit
//! because geometric states may be supplied in other unit conventions by
//! mistake and the `|v| < c` check belongs where `bm1` is formed.

use octant_core::AU_KM;

use crate::error::ApparentError;

/// Seconds in a nominal day.
pub const SECONDS_PER_DAY: f64 = 86_400.0;

/// Metres in one astronomical unit.
pub const AU_M: f64 = AU_KM * 1_000.0;

/// Speed of light in AU per TDB day (`86400 * c / AU`).
///
/// Matches ERFA v2.0.1 `ERFA_DC` (`DAYSEC / AULT`, with
/// `AULT = DAU / CMPS`): `173.14463267424034`.
pub const C_AU_PER_DAY: f64 = SECONDS_PER_DAY * 299_792_458.0 / AU_M;

/// Barycentric position and velocity (SSB → body), BCRS/ICRS axes.
///
/// Epoch is not stored implicitly: the caller passes the TDB epoch to the
/// closure or function that consumes the state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarycentricState {
    /// Position in AU.
    pub position_au: [f64; 3],
    /// Velocity in AU per TDB day.
    pub velocity_au_per_day: [f64; 3],
}

/// Topocentric geometric state (observer → body), same axes and units as
/// [`BarycentricState`], without light time, aberration or light deflection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeometricState {
    /// Position in AU.
    pub position_au: [f64; 3],
    /// Velocity in AU per TDB day.
    pub velocity_au_per_day: [f64; 3],
}

/// Barycentric states of the Earth and the Sun at one TDB epoch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EarthSunState {
    /// SSB → Earth (geocentre), AU and AU/day.
    pub earth: BarycentricState,
    /// SSB → Sun, AU and AU/day.
    pub sun: BarycentricState,
}

fn finite3(v: [f64; 3]) -> bool {
    v[0].is_finite() && v[1].is_finite() && v[2].is_finite()
}

fn scaled_position(items: [f64; 3]) -> Result<[f64; 3], ApparentError> {
    if !finite3(items) {
        return Err(ApparentError::InvalidState);
    }
    let mut out = [0.0; 3];
    for (dst, value) in out.iter_mut().zip(items) {
        let converted = value / AU_KM;
        if !converted.is_finite() {
            return Err(ApparentError::InvalidState);
        }
        *dst = converted;
    }
    Ok(out)
}

fn scaled_velocity_km_per_s(items: [f64; 3]) -> Result<[f64; 3], ApparentError> {
    if !finite3(items) {
        return Err(ApparentError::InvalidState);
    }
    let factor = SECONDS_PER_DAY / AU_KM;
    let mut out = [0.0; 3];
    for (dst, value) in out.iter_mut().zip(items) {
        let converted = value * factor;
        if !converted.is_finite() {
            return Err(ApparentError::InvalidState);
        }
        *dst = converted;
    }
    Ok(out)
}

fn validate_au_per_day(
    position_au: [f64; 3],
    velocity_au_per_day: [f64; 3],
) -> Result<(), ApparentError> {
    if finite3(position_au) && finite3(velocity_au_per_day) {
        Ok(())
    } else {
        Err(ApparentError::InvalidState)
    }
}

impl BarycentricState {
    /// Creates a state from AU and AU/day vectors.
    ///
    /// # Errors
    ///
    /// Returns [`ApparentError::InvalidState`] when any component is not
    /// finite.
    pub fn new(
        position_au: [f64; 3],
        velocity_au_per_day: [f64; 3],
    ) -> Result<Self, ApparentError> {
        validate_au_per_day(position_au, velocity_au_per_day)?;
        Ok(Self {
            position_au,
            velocity_au_per_day,
        })
    }

    /// Alias for [`BarycentricState::new`] emphasizing the units.
    ///
    /// # Errors
    ///
    /// Returns [`ApparentError::InvalidState`] for non-finite components.
    pub fn from_au_per_day(
        position_au: [f64; 3],
        velocity_au_per_day: [f64; 3],
    ) -> Result<Self, ApparentError> {
        Self::new(position_au, velocity_au_per_day)
    }

    /// Creates a state from position in kilometres and velocity in km/s.
    ///
    /// Position is divided by [`AU_KM`] and velocity is multiplied by
    /// `86400 / AU_KM` to obtain AU and AU/day.
    ///
    /// # Errors
    ///
    /// Returns [`ApparentError::InvalidState`] for non-finite inputs or
    /// overflow in the unit conversion.
    pub fn from_km(
        position_km: [f64; 3],
        velocity_km_per_s: [f64; 3],
    ) -> Result<Self, ApparentError> {
        let position_au = scaled_position(position_km)?;
        let velocity_au_per_day = scaled_velocity_km_per_s(velocity_km_per_s)?;
        Ok(Self {
            position_au,
            velocity_au_per_day,
        })
    }

    /// Creates a state from position already in AU and velocity in km/s.
    ///
    /// # Errors
    ///
    /// Returns [`ApparentError::InvalidState`] for non-finite inputs or
    /// overflow in the velocity conversion.
    pub fn from_km_per_s(
        position_au: [f64; 3],
        velocity_km_per_s: [f64; 3],
    ) -> Result<Self, ApparentError> {
        validate_au_per_day(position_au, [0.0; 3])?;
        let velocity_au_per_day = scaled_velocity_km_per_s(velocity_km_per_s)?;
        Ok(Self {
            position_au,
            velocity_au_per_day,
        })
    }

    /// Position in AU.
    #[must_use]
    pub const fn position_au(&self) -> [f64; 3] {
        self.position_au
    }

    /// Velocity in AU/day.
    #[must_use]
    pub const fn velocity_au_per_day(&self) -> [f64; 3] {
        self.velocity_au_per_day
    }
}

impl GeometricState {
    /// Creates a geometric state from AU and AU/day vectors.
    ///
    /// # Errors
    ///
    /// Returns [`ApparentError::InvalidState`] when any component is not
    /// finite.
    pub fn new(
        position_au: [f64; 3],
        velocity_au_per_day: [f64; 3],
    ) -> Result<Self, ApparentError> {
        validate_au_per_day(position_au, velocity_au_per_day)?;
        Ok(Self {
            position_au,
            velocity_au_per_day,
        })
    }

    /// Alias for [`GeometricState::new`] emphasizing the units.
    ///
    /// # Errors
    ///
    /// Returns [`ApparentError::InvalidState`] for non-finite components.
    pub fn from_au_per_day(
        position_au: [f64; 3],
        velocity_au_per_day: [f64; 3],
    ) -> Result<Self, ApparentError> {
        Self::new(position_au, velocity_au_per_day)
    }

    /// Creates a geometric state from position in kilometres and velocity in
    /// km/s.
    ///
    /// # Errors
    ///
    /// Returns [`ApparentError::InvalidState`] for non-finite inputs or
    /// overflow in the unit conversion.
    pub fn from_km(
        position_km: [f64; 3],
        velocity_km_per_s: [f64; 3],
    ) -> Result<Self, ApparentError> {
        let position_au = scaled_position(position_km)?;
        let velocity_au_per_day = scaled_velocity_km_per_s(velocity_km_per_s)?;
        Ok(Self {
            position_au,
            velocity_au_per_day,
        })
    }

    /// Creates a geometric state from position already in AU and velocity in
    /// km/s.
    ///
    /// # Errors
    ///
    /// Returns [`ApparentError::InvalidState`] for non-finite inputs or
    /// overflow in the velocity conversion.
    pub fn from_km_per_s(
        position_au: [f64; 3],
        velocity_km_per_s: [f64; 3],
    ) -> Result<Self, ApparentError> {
        validate_au_per_day(position_au, [0.0; 3])?;
        let velocity_au_per_day = scaled_velocity_km_per_s(velocity_km_per_s)?;
        Ok(Self {
            position_au,
            velocity_au_per_day,
        })
    }

    /// Position in AU.
    #[must_use]
    pub const fn position_au(&self) -> [f64; 3] {
        self.position_au
    }

    /// Velocity in AU/day.
    #[must_use]
    pub const fn velocity_au_per_day(&self) -> [f64; 3] {
        self.velocity_au_per_day
    }
}

impl EarthSunState {
    /// Validates and wraps Earth and Sun barycentric states.
    ///
    /// # Errors
    ///
    /// Returns [`ApparentError::InvalidState`] when any component of either
    /// state is non-finite.
    pub fn new(earth: BarycentricState, sun: BarycentricState) -> Result<Self, ApparentError> {
        validate_au_per_day(earth.position_au, earth.velocity_au_per_day)?;
        validate_au_per_day(sun.position_au, sun.velocity_au_per_day)?;
        Ok(Self { earth, sun })
    }

    /// Earth state (SSB → geocentre).
    #[must_use]
    pub const fn earth(&self) -> BarycentricState {
        self.earth
    }

    /// Sun state (SSB → Sun).
    #[must_use]
    pub const fn sun(&self) -> BarycentricState {
        self.sun
    }
}
