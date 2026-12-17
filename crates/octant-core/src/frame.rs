//! Reference frame identifiers.

/// Reference frame of a coordinate triple.
///
/// The enum is non-exhaustive because future Octant releases add frames
/// (equatorial and other geocentric frames are already planned). The numeric
/// values returned by [`Frame::id`] are the stable identifiers stored in
/// `.octant` section records; see `docs/container.md` in the repository.
///
/// # Example
///
/// ```
/// use octant_core::Frame;
///
/// let frame = Frame::HeliocentricEclipticJ2000;
/// assert_eq!(frame.id(), 1);
/// assert_eq!(Frame::from_id(1), Some(frame));
/// assert_eq!(Frame::from_id(0), None);
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Frame {
    /// Heliocentric ecliptic coordinates referred to the J2000.0 equinox.
    HeliocentricEclipticJ2000,
    /// Heliocentric ecliptic coordinates referred to the equinox of date.
    HeliocentricEclipticOfDate,
    /// Barycentric ecliptic coordinates referred to the J2000.0 equinox.
    BarycentricEclipticJ2000,
    /// Geocentric ecliptic coordinates referred to the J2000.0 equinox.
    ///
    /// Used by lunar theories such as ELP2000-82B and ELP/MPP02.
    GeocentricEclipticJ2000,
    /// ICRF / J2000 mean equator and equinox (equatorial J2000).
    ///
    /// Used by the numerical JPL DE Chebyshev ephemerides
    /// (`term_schema = 7`); their states are geometric, relative to the
    /// section's centre (SSB, EMB or the Sun), in km and km/s.
    IcrfEquatorialJ2000,
}

impl Frame {
    /// Returns the stable numeric identifier used by the `.octant` container.
    ///
    /// The mapping is fixed: `1` heliocentric ecliptic J2000, `2` heliocentric
    /// ecliptic of date, `3` barycentric ecliptic J2000, `4` geocentric
    /// ecliptic J2000 and `5` ICRF/J2000 equatorial.
    #[must_use]
    pub const fn id(self) -> u8 {
        match self {
            Self::HeliocentricEclipticJ2000 => 1,
            Self::HeliocentricEclipticOfDate => 2,
            Self::BarycentricEclipticJ2000 => 3,
            Self::GeocentricEclipticJ2000 => 4,
            Self::IcrfEquatorialJ2000 => 5,
        }
    }

    /// Converts a container frame identifier into a [`Frame`].
    ///
    /// Returns `None` for unknown identifiers. This is the inverse of
    /// [`Frame::id`].
    #[must_use]
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            1 => Some(Self::HeliocentricEclipticJ2000),
            2 => Some(Self::HeliocentricEclipticOfDate),
            3 => Some(Self::BarycentricEclipticJ2000),
            4 => Some(Self::GeocentricEclipticJ2000),
            5 => Some(Self::IcrfEquatorialJ2000),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_roundtrip() {
        for frame in [
            Frame::HeliocentricEclipticJ2000,
            Frame::HeliocentricEclipticOfDate,
            Frame::BarycentricEclipticJ2000,
            Frame::GeocentricEclipticJ2000,
            Frame::IcrfEquatorialJ2000,
        ] {
            assert_eq!(Frame::from_id(frame.id()), Some(frame));
        }
        assert_eq!(Frame::from_id(4), Some(Frame::GeocentricEclipticJ2000));
        assert_eq!(Frame::from_id(5), Some(Frame::IcrfEquatorialJ2000));
        assert_eq!(Frame::from_id(0), None);
        assert_eq!(Frame::from_id(6), None);
    }
}
