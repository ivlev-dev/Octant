//! VSOP87C: heliocentric ecliptic coordinates of date, Cartesian.
//!
//! Bodies: Mercury through Neptune. The file `vsop87c.octant` has theory id
//! `3`.

define_vsop87_variant! {
    theory: 3,
        file: "vsop87c.octant",
        env: "OCTANT_VSOP87C_FILE",
        frame: Frame::HeliocentricEclipticOfDate,
        coordinates: CoordinateSystem::Xyz,
        position: octant_core::Cartesian,
        body_count: 8,
        bodies: {
            Mercury => ("Mercury", 1),
            Venus => ("Venus", 2),
            Earth => ("Earth", 3),
            Mars => ("Mars", 4),
            Jupiter => ("Jupiter", 5),
            Saturn => ("Saturn", 6),
            Uranus => ("Uranus", 7),
            Neptune => ("Neptune", 8),
        }
}
