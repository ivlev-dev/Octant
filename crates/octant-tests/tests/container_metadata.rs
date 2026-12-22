//! Shipped containers use the explicit format-6 layout.
//!
//! Every section is a linear per-term analytical bank (`term_schema = 9`,
//! `bank_kind = 1`, `bank_mode = 2`, `time_unit = millennium`, `S = 0`, `C = A`,
//! `phi0 = B`, `phi1 = C`). The checks inspect the raw section records as well
//! as the decoded bank so that an accidental fallback to the v1 AoS layout
//! cannot hide.

use octant_data::{
    Container, FORMAT_VERSION_V6, HEADER_LEN, SCHEMA6_BANK_HEADER_LEN, SCHEMA6_BANK_VERSION,
    SECTION_LEN, Schema6View, TERM_SCHEMA_V6, Verify,
};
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
        assert_eq!(container.header().format_version, FORMAT_VERSION_V6);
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
            assert_eq!(raw[2], 0, "frame_scheme is the Octant legacy id");
            assert_eq!(raw[10], 1, "bank_kind is analytical");
            assert_eq!(
                i32::from_le_bytes(raw[12..16].try_into().expect("frame_id")),
                i32::from(expected.frame),
                "VSOP87{} section {index} frame_id",
                expected.variant.letter()
            );
            assert_eq!(raw[64..68], [0; 4], "series_id is zero");
            assert_eq!(
                u16::from_le_bytes(raw[68..70].try_into().expect("bank_mode")),
                2,
                "bank_mode is linear per-term"
            );
            assert!(raw[70] <= 5, "alpha is within the VSOP87 range");
            assert_eq!(raw[71], 1, "time_unit is millennium");

            assert_eq!(section.coordinate_system, raw[3]);
            assert_eq!(section.coordinate, raw[11]);
            assert_eq!(section.frame, expected.frame);
            assert_eq!(section.units, 1);
            assert_eq!(section.time_scale, 1);
            assert_eq!(section.kind, 2);
            assert_eq!(section.term_schema, TERM_SCHEMA_V6);
            assert_eq!(section.bank_kind, 1);
            assert_eq!(section.target, 0);
            assert_eq!(section.center, 0);
            assert_eq!(section.series_id, 0);
            let plane_len = (section.term_count as usize * 8).next_multiple_of(64);
            assert_eq!(
                section.term_len,
                (SCHEMA6_BANK_HEADER_LEN + 3 * plane_len) as u64,
                "VSOP87{} section {index} bank length",
                expected.variant.letter()
            );

            let bank = section.schema6_bank().expect("schema-6 bank");
            assert_eq!(bank.revision(), SCHEMA6_BANK_VERSION);
            let Schema6View::Linear(view) = bank.view() else {
                panic!(
                    "VSOP87{} section {index} is not linear",
                    expected.variant.letter()
                );
            };
            assert!(view.has_per_term_phases());
            assert!(!view.has_shared_table());
            assert_eq!(view.len() as u64, section.term_count);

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
