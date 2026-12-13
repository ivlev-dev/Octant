//! VSOP87B: heliocentric ecliptic J2000 coordinates, spherical.
//!
//! Bodies: Mercury through Neptune. The file `vsop87b.octant` has theory id
//! `2`.

define_vsop87_variant! {
    theory: 2,
        file: "vsop87b.octant",
        env: "OCTANT_VSOP87B_FILE",
        frame: Frame::HeliocentricEclipticJ2000,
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
