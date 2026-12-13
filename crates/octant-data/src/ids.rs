//! Stable numeric identifiers used by the container format.

/// Theory identifiers.
pub mod theory_id {
    /// VSOP87 variant A (heliocentric ecliptic J2000, XYZ, includes EMB).
    pub const VSOP87A: u16 = 1;
    /// VSOP87 variant B (heliocentric ecliptic J2000, LBR).
    pub const VSOP87B: u16 = 2;
    /// VSOP87 variant C (heliocentric ecliptic of date, XYZ).
    pub const VSOP87C: u16 = 3;
    /// VSOP87 variant D (heliocentric ecliptic of date, LBR).
    pub const VSOP87D: u16 = 4;
    /// VSOP87 variant E (barycentric ecliptic J2000, XYZ, includes Sun).
    pub const VSOP87E: u16 = 5;
    /// VSOP2010 (future).
    pub const VSOP2010: u16 = 6;
    /// VSOP2013 (future).
    pub const VSOP2013: u16 = 7;
    /// TOP2010 (future).
    pub const TOP2010: u16 = 8;
    /// TOP2013 (future).
    pub const TOP2013: u16 = 9;
    /// ELP2000-82B lunar theory (future, container v2).
    pub const ELP2000_82B: u16 = 10;
    /// ELP/MPP02 lunar theory (future, container v2).
    pub const ELP_MPP02: u16 = 11;
    /// JPL DE kernels (future).
    pub const JPL_DE: u16 = 12;
}

/// Global body identifiers.
pub mod body_id {
    /// Mercury.
    pub const MERCURY: u16 = 1;
    /// Venus.
    pub const VENUS: u16 = 2;
    /// Earth.
    pub const EARTH: u16 = 3;
    /// Mars.
    pub const MARS: u16 = 4;
    /// Jupiter.
    pub const JUPITER: u16 = 5;
    /// Saturn.
    pub const SATURN: u16 = 6;
    /// Uranus.
    pub const URANUS: u16 = 7;
    /// Neptune.
    pub const NEPTUNE: u16 = 8;
    /// Earth-Moon barycentre.
    pub const EMB: u16 = 9;
    /// Sun.
    pub const SUN: u16 = 10;
    /// Pluto.
    pub const PLUTO: u16 = 11;
    /// Moon.
    pub const MOON: u16 = 12;
    // Identifiers 100 and above are reserved for satellites and other bodies.
}

/// Coordinate system stored in a section.
#[repr(u8)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CoordinateSystem {
    /// Cartesian `x`, `y`, `z`.
    Xyz = 1,
    /// Spherical `longitude`, `latitude`, `radius`.
    Lbr = 2,
    /// Elliptic elements (future).
    Elements = 3,
}

impl CoordinateSystem {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            1 => Some(Self::Xyz),
            2 => Some(Self::Lbr),
            3 => Some(Self::Elements),
            _ => None,
        }
    }

    /// Number of coordinate components in this system.
    #[must_use]
    pub const fn dimensions(self) -> u8 {
        match self {
            Self::Xyz | Self::Lbr => 3,
            Self::Elements => 6,
        }
    }
}

/// Units of a section.
#[repr(u16)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Units {
    /// Astronomical units and radians.
    AuRad = 1,
    /// Astronomical units, radians and dimensionless elliptic elements.
    AuRadElements = 2,
    /// Kilometres and radians.
    KmRad = 3,
    /// Arcseconds and kilometres (ELP lunar theories, future).
    ArcsecKm = 4,
}

impl Units {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u16 {
        self as u16
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u16) -> Option<Self> {
        match id {
            1 => Some(Self::AuRad),
            2 => Some(Self::AuRadElements),
            3 => Some(Self::KmRad),
            4 => Some(Self::ArcsecKm),
            _ => None,
        }
    }
}

/// Time scale of a section's validity interval and series.
#[repr(u8)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimeScale {
    /// Barycentric dynamical time.
    Tdb = 1,
    /// Terrestrial time.
    Tt = 2,
    /// Coordinated universal time.
    Utc = 3,
}

impl TimeScale {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            1 => Some(Self::Tdb),
            2 => Some(Self::Tt),
            3 => Some(Self::Utc),
            _ => None,
        }
    }
}

/// Kind of series stored in a section.
#[repr(u8)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SeriesKind {
    /// Cosine series `A * cos(B + C*T) * T^alpha`.
    Cosine = 1,
}

impl SeriesKind {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            1 => Some(Self::Cosine),
            _ => None,
        }
    }
}

/// Term record schema.
#[repr(u16)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TermSchema {
    /// Version 1: three little-endian `f64` values `A`, `B`, `C`.
    V1 = 1,
}

impl TermSchema {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u16 {
        self as u16
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u16) -> Option<Self> {
        match id {
            1 => Some(Self::V1),
            _ => None,
        }
    }
}

/// Converts a container frame identifier into an [`octant_core::Frame`].
#[must_use]
pub const fn frame_from_id(id: u8) -> Option<octant_core::Frame> {
    octant_core::Frame::from_id(id)
}

/// Returns the container frame identifier for a [`octant_core::Frame`].
#[must_use]
pub const fn frame_id(frame: octant_core::Frame) -> u8 {
    frame.id()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_ids_roundtrip() {
        for id in 1..=3 {
            let system = CoordinateSystem::from_id(id).expect("known coordinate system");
            assert_eq!(system.id(), id);
            let scale = TimeScale::from_id(id).expect("known time scale");
            assert_eq!(scale.id(), id);
        }
        for id in 1..=4 {
            let units = Units::from_id(id).expect("known units");
            assert_eq!(units.id(), id);
        }
        assert_eq!(Units::from_id(4), Some(Units::ArcsecKm));
        assert_eq!(theory_id::ELP2000_82B, 10);
        assert_eq!(theory_id::ELP_MPP02, 11);
        assert_eq!(theory_id::JPL_DE, 12);
        assert_eq!(body_id::MOON, 12);
        assert_eq!(CoordinateSystem::from_id(0), None);
        assert_eq!(Units::from_id(0), None);
        assert_eq!(TimeScale::from_id(0), None);
        assert_eq!(SeriesKind::from_id(2), None);
        assert_eq!(TermSchema::from_id(2), None);
    }

    #[test]
    fn frame_ids_roundtrip() {
        for id in 1..=3 {
            let frame = frame_from_id(id).expect("known frame");
            assert_eq!(frame_id(frame), id);
        }
        assert_eq!(frame_from_id(9), None);
    }
}
