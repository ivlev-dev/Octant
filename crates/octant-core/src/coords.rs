//! Cartesian and spherical coordinates and state vectors.

/// A Cartesian vector in astronomical units (AU).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cartesian {
    /// X component in AU.
    pub x: f64,
    /// Y component in AU.
    pub y: f64,
    /// Z component in AU.
    pub z: f64,
}

impl Cartesian {
    /// Creates a Cartesian vector.
    #[must_use]
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    /// Returns the components as `[x, y, z]`.
    #[must_use]
    pub const fn to_array(self) -> [f64; 3] {
        [self.x, self.y, self.z]
    }
}

impl From<Cartesian> for [f64; 3] {
    fn from(value: Cartesian) -> Self {
        value.to_array()
    }
}

/// Spherical coordinates: longitude and latitude in radians, radius in AU.
///
/// The longitude is not normalised automatically; use
/// [`Spherical::normalized_longitude`] when a value in `[0, 2π)` is needed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spherical {
    /// Longitude in radians.
    pub longitude: f64,
    /// Latitude in radians.
    pub latitude: f64,
    /// Radius in AU.
    pub radius: f64,
}

impl Spherical {
    /// Creates a spherical coordinate triple.
    #[must_use]
    pub const fn new(longitude: f64, latitude: f64, radius: f64) -> Self {
        Self {
            longitude,
            latitude,
            radius,
        }
    }

    /// Returns the components as `[longitude, latitude, radius]`.
    #[must_use]
    pub const fn to_array(self) -> [f64; 3] {
        [self.longitude, self.latitude, self.radius]
    }

    /// Returns the longitude reduced to the half-open interval `[0, 2π)`.
    ///
    /// `NaN` is returned unchanged.
    #[must_use]
    pub fn normalized_longitude(self) -> f64 {
        const TAU: f64 = core::f64::consts::TAU;
        let value = self.longitude % TAU;
        if value < 0.0 { value + TAU } else { value }
    }
}

impl From<Spherical> for [f64; 3] {
    fn from(value: Spherical) -> Self {
        value.to_array()
    }
}

/// A position and velocity pair with identical coordinate types.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State<C> {
    /// Position vector.
    pub position: C,
    /// Velocity vector.
    pub velocity: C,
}

impl<C> State<C> {
    /// Creates a state from a position and a velocity.
    #[must_use]
    pub const fn new(position: C, velocity: C) -> Self {
        Self { position, velocity }
    }
}

impl<C> State<C>
where
    C: Copy + Into<[f64; 3]>,
{
    /// Returns the position components as an array.
    #[must_use]
    pub fn position_array(self) -> [f64; 3] {
        self.position.into()
    }

    /// Returns the velocity components as an array.
    #[must_use]
    pub fn velocity_array(self) -> [f64; 3] {
        self.velocity.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cartesian_array_roundtrip() {
        let value = Cartesian::new(1.0, -2.0, 3.5);
        assert_eq!(value.to_array(), [1.0, -2.0, 3.5]);
    }

    #[test]
    fn spherical_normalizes_longitude() {
        let value = Spherical::new(-core::f64::consts::FRAC_PI_2, 0.0, 1.0);
        let normalized = value.normalized_longitude();
        assert!((0.0..core::f64::consts::TAU).contains(&normalized));
        assert!((normalized - 1.5 * core::f64::consts::PI).abs() < 1e-15);
    }

    #[test]
    fn state_arrays() {
        let state = State::new(Spherical::new(0.1, 0.2, 3.0), Spherical::new(0.4, 0.5, 0.6));
        assert_eq!(state.position_array(), [0.1, 0.2, 3.0]);
        assert_eq!(state.velocity_array(), [0.4, 0.5, 0.6]);
    }
}
