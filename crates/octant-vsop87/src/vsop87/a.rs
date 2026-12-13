//! VSOP87A: heliocentric ecliptic J2000 coordinates, Cartesian.
//!
//! Bodies: Mercury, Venus, Earth, Earth–Moon barycentre, Mars, Jupiter,
//! Saturn, Uranus and Neptune. The file `vsop87a.octant` has theory id `1`.

define_vsop87_variant! {
    theory: 1,
        file: "vsop87a.octant",
        env: "OCTANT_VSOP87A_FILE",
        frame: Frame::HeliocentricEclipticJ2000,
        coordinates: CoordinateSystem::Xyz,
        position: octant_core::Cartesian,
        body_count: 9,
        bodies: {
            Mercury => ("Mercury", 1),
            Venus => ("Venus", 2),
            Earth => ("Earth", 3),
            Emb => ("EMB", 9),
            Mars => ("Mars", 4),
            Jupiter => ("Jupiter", 5),
            Saturn => ("Saturn", 6),
            Uranus => ("Uranus", 7),
            Neptune => ("Neptune", 8),
        }
}
