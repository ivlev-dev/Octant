//! Structure and validation of the container: theory, schema, layout, bodies.

mod support;

use octant_data::{DataError, FORMAT_VERSION_V6};
use octant_planetary::{Body, Planetary, Theory};

#[test]
fn accepts_a_minimal_schema_six_revision_three_container() {
    let bytes = support::single_body(vec![support::Term {
        phase0: 0.0,
        phase1: 1.0,
        s: 0.0,
        c: 0.387_098_309_884,
    }]);
    let dataset = Planetary::from_bytes(&bytes).expect("parse");
    assert_eq!(dataset.theory(), Theory::Vsop2013);
    assert_eq!(dataset.bodies(), vec![Body::Mercury]);
    assert_eq!(dataset.term_count(), 1);
    assert_eq!(dataset.argument_count(), 1);
    assert!(dataset.validity(Body::Mercury).is_some());
}

#[test]
fn rejects_a_v5_container() {
    let mut bytes = support::single_body(vec![support::Term {
        phase0: 0.0,
        phase1: 1.0,
        s: 0.0,
        c: 0.387_098_309_884,
    }]);
    bytes[8..10].copy_from_slice(&5_u16.to_le_bytes());
    match Planetary::from_bytes(&bytes) {
        Err(DataError::UnsupportedVersion { found, supported }) => {
            assert_eq!(found, 5);
            assert_eq!(supported, FORMAT_VERSION_V6);
        }
        other => panic!("expected UnsupportedVersion, got {other:?}"),
    }
}

#[test]
fn rejects_another_theory() {
    let bytes = support::all_bodies(1, &[1, 2, 4, 5, 6, 7, 8, 9, 11]);
    match Planetary::from_bytes(&bytes) {
        Err(DataError::UnsupportedTheory { found }) => assert_eq!(found, 1),
        other => panic!("expected UnsupportedTheory, got {other:?}"),
    }
}

#[test]
fn rejects_a_body_outside_the_theory() {
    // TOP2013 holds Jupiter..Pluto only; Mercury is out of range.
    let (start, end) = support::window();
    let bytes = support::build(
        9,
        octant_data::ids::arg_set::TOP2013,
        octant_data::ids::param_set::INPOP10A,
        &[support::Section {
            body_id: 1,
            coordinate: 2,
            alpha: 0,
            validity_start: start,
            validity_end: end,
            terms: vec![support::Term {
                phase0: 0.0,
                phase1: 1.0,
                s: 1.0,
                c: 1.0,
            }],
        }],
    );
    match Planetary::from_bytes(&bytes) {
        Err(DataError::UnsupportedBody { found }) => assert_eq!(found, 1),
        other => panic!("expected UnsupportedBody, got {other:?}"),
    }
}

#[test]
fn rejects_a_mismatched_argument_set() {
    let (start, end) = support::window();
    let bytes = support::build(
        7,
        octant_data::ids::arg_set::TOP2013,
        octant_data::ids::param_set::INPOP10A,
        &[support::Section {
            body_id: 1,
            coordinate: 2,
            alpha: 0,
            validity_start: start,
            validity_end: end,
            terms: vec![support::Term {
                phase0: 0.0,
                phase1: 1.0,
                s: 1.0,
                c: 1.0,
            }],
        }],
    );
    assert!(matches!(
        Planetary::from_bytes(&bytes),
        Err(DataError::UnsupportedArgSet { .. })
    ));
}

#[test]
fn rejects_a_wrong_term_schema() {
    let bytes = support::build_with(
        7,
        octant_data::ids::arg_set::VSOP2013,
        octant_data::ids::param_set::INPOP10A,
        &[support::Section {
            body_id: 1,
            coordinate: 2,
            alpha: 0,
            validity_start: 0.0,
            validity_end: 1.0,
            terms: vec![support::Term {
                phase0: 0.0,
                phase1: 1.0,
                s: 1.0,
                c: 1.0,
            }],
        }],
        |record| record[8..10].copy_from_slice(&3_u16.to_le_bytes()),
    );
    // The generic reader validates the term schema first, so any parse error is
    // acceptable here; what matters is that a non-universal schema is rejected.
    assert!(Planetary::from_bytes(&bytes).is_err());
}

#[test]
fn rejects_the_legacy_schema_five_layout() {
    let bytes = support::build_with(
        7,
        octant_data::ids::arg_set::VSOP2013,
        octant_data::ids::param_set::INPOP10A,
        &[support::Section {
            body_id: 1,
            coordinate: 2,
            alpha: 0,
            validity_start: 0.0,
            validity_end: 1.0,
            terms: vec![support::Term {
                phase0: 0.0,
                phase1: 1.0,
                s: 1.0,
                c: 1.0,
            }],
        }],
        |record| record[8..10].copy_from_slice(&5_u16.to_le_bytes()),
    );
    // `term_schema = 5` is unsupported, so the generic reader rejects the
    // container before the planetary checks run.
    assert!(Planetary::from_bytes(&bytes).is_err());
}

#[test]
fn rejects_a_non_millennium_time_unit() {
    let bytes = support::build_with(
        7,
        octant_data::ids::arg_set::VSOP2013,
        octant_data::ids::param_set::INPOP10A,
        &[support::Section {
            body_id: 1,
            coordinate: 2,
            alpha: 0,
            validity_start: 0.0,
            validity_end: 1.0,
            terms: vec![support::Term {
                phase0: 0.0,
                phase1: 1.0,
                s: 1.0,
                c: 1.0,
            }],
        }],
        |record| record[71] = 2,
    );
    match Planetary::from_bytes(&bytes) {
        Err(DataError::BadTimeUnit { found }) => assert_eq!(found, 2),
        other => panic!("expected BadTimeUnit, got {other:?}"),
    }
}

#[test]
fn rejects_a_wrong_coordinate_system() {
    let bytes = support::build_with(
        7,
        octant_data::ids::arg_set::VSOP2013,
        octant_data::ids::param_set::INPOP10A,
        &[support::Section {
            body_id: 1,
            coordinate: 2,
            alpha: 0,
            validity_start: 0.0,
            validity_end: 1.0,
            terms: vec![support::Term {
                phase0: 0.0,
                phase1: 1.0,
                s: 1.0,
                c: 1.0,
            }],
        }],
        |record| record[3] = 1,
    );
    assert!(matches!(
        Planetary::from_bytes(&bytes),
        Err(DataError::UnsupportedCoordinateSystem { found: 1 })
    ));
}

#[test]
fn rejects_a_corrupt_payload() {
    let mut bytes = support::single_body(vec![support::Term {
        phase0: 0.0,
        phase1: 1.0,
        s: 1.0,
        c: 1.0,
    }]);
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    assert!(Planetary::from_bytes(&bytes).is_err());
}

#[test]
fn body_ids_are_stable() {
    assert_eq!(Body::Mercury.id(), 1);
    assert_eq!(Body::Emb.id(), 9);
    assert_eq!(Body::Pluto.id(), 11);
    assert_eq!(Body::from_id(11), Some(Body::Pluto));
    assert_eq!(Body::from_id(3), None);
}

#[test]
fn theory_ids_match_the_containers() {
    assert_eq!(Theory::Vsop2013.id(), 7);
    assert_eq!(Theory::Vsop2010.id(), 6);
    assert_eq!(Theory::Top2013.id(), 9);
    assert_eq!(Theory::Top2010.id(), 8);
    assert!(Theory::Top2013.is_top());
    assert!(!Theory::Vsop2013.is_top());
}
