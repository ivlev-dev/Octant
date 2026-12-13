//! New containers store `coordinate_system` and `coordinate` explicitly.
//!
//! The v0.1 reader can infer a missing coordinate index from the section
//! layout, but the regenerated containers must not rely on that fallback:
//! offset 3 (`coordinate_system`) and offset 11 (`coordinate`) are populated
//! and offset 15 (the legacy alternate slot) stays zero. This test inspects
//! the raw section records, not the decoded `Section`, so an accidental
//! fallback cannot hide.

use octant_data::{Container, HEADER_LEN, SECTION_LEN, TERM_SIZE, Verify};
use octant_tests::{Variant, a, b, c, d, e, load_bytes};

struct Expected {
    variant: Variant,
    theory_id: u16,
    frame: u8,
    coordinate_system: u8,
    section_count: usize,
    term_count: u64,
    body_count: usize,
}

const EXPECTED: [Expected; 5] = [
    Expected {
        variant: Variant::A,
        theory_id: 1,
        frame: 1,
        coordinate_system: 1,
        section_count: 154,
        term_count: 42_520,
        body_count: 9,
    },
    Expected {
        variant: Variant::B,
        theory_id: 2,
        frame: 1,
        coordinate_system: 2,
        section_count: 135,
        term_count: 35_080,
        body_count: 8,
    },
    Expected {
        variant: Variant::C,
        theory_id: 3,
        frame: 2,
        coordinate_system: 1,
        section_count: 143,
        term_count: 47_766,
        body_count: 8,
    },
    Expected {
        variant: Variant::D,
        theory_id: 4,
        frame: 2,
        coordinate_system: 2,
        section_count: 140,
        term_count: 31_577,
        body_count: 8,
    },
    Expected {
        variant: Variant::E,
        theory_id: 5,
        frame: 3,
        coordinate_system: 1,
        section_count: 154,
        term_count: 51_880,
        body_count: 9,
    },
];

#[test]
fn section_metadata_is_explicit_and_consistent() {
    for expected in EXPECTED {
        let bytes = load_bytes(expected.variant);
        let container =
            Container::parse(&bytes, Verify::Payload).expect("container parses with checksum");
        assert_eq!(container.header().theory_id, expected.theory_id);
        assert_eq!(container.section_count(), expected.section_count);
        assert_eq!(container.header().total_len as usize, bytes.len());

        let mut total_terms = 0_u64;
        let mut bodies = Vec::new();
        for (index, section) in container.sections().enumerate() {
            let base = HEADER_LEN + index * SECTION_LEN;
            let raw = &bytes[base..base + SECTION_LEN];

            assert_ne!(
                raw[3],
                0,
                "VSOP87{} section {index} has no explicit coordinate_system",
                expected.variant.letter()
            );
            assert_eq!(raw[3], expected.coordinate_system);
            assert_ne!(
                raw[11],
                0,
                "VSOP87{} section {index} has no explicit coordinate index",
                expected.variant.letter()
            );
            assert!(
                (1..=3).contains(&raw[11]),
                "VSOP87{} section {index} coordinate {} is out of range",
                expected.variant.letter(),
                raw[11]
            );
            assert_eq!(
                raw[15],
                0,
                "VSOP87{} section {index} uses the legacy alternate coordinate slot",
                expected.variant.letter()
            );

            // The decoded view must come from the explicit bytes.
            assert_eq!(section.coordinate_system, raw[3]);
            assert_eq!(section.coordinate, raw[11]);
            assert_eq!(section.frame, expected.frame);
            assert_eq!(section.units, 1);
            assert_eq!(section.time_scale, 1);
            assert_eq!(section.kind, 1);
            assert_eq!(section.term_schema, 1);
            assert_eq!(usize::from(section.term_size), TERM_SIZE);
            assert_eq!(section.term_len, section.term_count * TERM_SIZE as u64);

            total_terms += section.term_count;
            if !bodies.contains(&section.body_id) {
                bodies.push(section.body_id);
            }
        }

        assert_eq!(
            total_terms,
            expected.term_count,
            "VSOP87{} term total",
            expected.variant.letter()
        );
        assert_eq!(
            bodies.len(),
            expected.body_count,
            "VSOP87{} body count",
            expected.variant.letter()
        );
    }
}

#[test]
fn every_regenerated_container_loads_and_evaluates() {
    macro_rules! check {
        ($module:ident, $variant:expr) => {{
            let bytes = load_bytes($variant);
            let dataset = $module::Dataset::from_bytes(&bytes)
                .unwrap_or_else(|error| panic!("{}: {error}", $variant.file_name()));
            let body_count = $module::Body::ALL.len();
            assert_eq!(body_count, $variant.body_count());
            for &body in &$module::Body::ALL {
                let state = dataset
                    .state(body, octant_core::JulianDate::J2000)
                    .unwrap_or_else(|error| {
                        panic!("{} {}: {error}", $variant.letter(), body.name())
                    });
                assert!(state.position.to_array().iter().all(|v| v.is_finite()));
                assert!(state.velocity.to_array().iter().all(|v| v.is_finite()));
            }
        }};
    }

    check!(a, Variant::A);
    check!(b, Variant::B);
    check!(c, Variant::C);
    check!(d, Variant::D);
    check!(e, Variant::E);
}
