//! VSOP87E: barycentric ecliptic J2000 coordinates, Cartesian.
//!
//! Bodies: Sun, Mercury through Neptune. The file `vsop87e.octant` has theory
//! id `5`.

define_vsop87_variant! {
    theory: 5,
        file: "vsop87e.octant",
        env: "OCTANT_VSOP87E_FILE",
        frame: Frame::BarycentricEclipticJ2000,
        coordinates: CoordinateSystem::Xyz,
        position: octant_core::Cartesian,
        body_count: 9,
        bodies: {
            Sun => ("Sun", 10),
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
