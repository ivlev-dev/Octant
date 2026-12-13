//! VSOP87D: heliocentric ecliptic coordinates of date, spherical.
//!
//! Bodies: Mercury through Neptune. The file `vsop87d.octant` has theory id
//! `4`.

define_vsop87_variant! {
    theory: 4,
        file: "vsop87d.octant",
        env: "OCTANT_VSOP87D_FILE",
        frame: Frame::HeliocentricEclipticOfDate,
        coordinates: CoordinateSystem::Lbr,
        position: octant_core::Spherical,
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
