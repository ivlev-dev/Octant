//! Schema 6 (shared argument table) versus schema 5: bit-for-bit evaluation.
//!
//! Both schemas describe the same series. Schema 6 stores one `(φ0, φ1)` table
//! per body plus a `u32` index per term; the loader reads the table zero-copy
//! instead of rebuilding it. The evaluated elements and states must therefore
//! be **identical**, not merely close: a `u32` index or a table offset mistake
//! would show up as an ULP difference here.
//!
//! The synthetic container is always available. The last test also compares
//! the real VSOP2013/TOP2013 containers when both scratch directories are
//! present; it is a no-op otherwise.

mod support;

use octant_core::{JulianDate, Tdb};
use octant_planetary::{Body, Planetary, Strategy, Theory};

const TAU: f64 = std::f64::consts::TAU;

/// Dates covering the documented VSOP2013 window.
const DATES: [f64; 5] = [
    260_045.0,
    1_355_795.0,
    2_451_545.0,
    2_908_107.5,
    4_000_000.0,
];

/// `(phase0, phase1)` pairs; argument 0 is the constant term.
const ARGUMENTS: [(f64, f64); 5] = [
    (0.0, 0.0),
    (0.3, 2.0),
    (1.1, -0.7),
    (-0.4, 0.05),
    (3.0, 0.25),
];

/// `(body, coordinate, alpha, argument, S, C)`.
///
/// Arguments are reused across coordinates, time powers and bodies, so a
/// per-body table is required and the two schemas must deduplicate identically.
const TERMS: [(u16, u8, u8, usize, f64, f64); 24] = [
    (5, 1, 0, 0, 0.0, 5.2030),
    (5, 1, 0, 1, 4.0e-4, 0.0),
    (5, 1, 0, 2, -2.0e-4, 0.0),
    (5, 1, 1, 1, 1.0e-5, 3.0e-5),
    (5, 2, 0, 0, 0.0, 0.65),
    (5, 2, 0, 1, 0.31, 0.0),
    (5, 2, 0, 3, 0.19, 0.0),
    (5, 2, 1, 4, 1.2e-3, 8.0e-4),
    (5, 3, 0, 0, 0.0, 0.0479),
    (5, 3, 0, 2, 1.1e-3, 0.0),
    (5, 3, 0, 4, 2.1e-3, 0.0),
    (5, 4, 0, 0, 0.0, -0.0467),
    (5, 4, 0, 1, 1.3e-3, 0.0),
    (5, 4, 0, 3, -2.1e-3, 0.0),
    (5, 5, 0, 0, 0.0, 0.0113),
    (5, 5, 0, 2, 4.9e-3, 0.0),
    (5, 6, 0, 0, 0.0, 0.0040),
    (5, 6, 0, 4, -6.1e-3, 0.0),
    (6, 1, 0, 0, 0.0, 9.58),
    (6, 1, 0, 2, 5.0e-4, 0.0),
    (6, 2, 0, 0, 0.0, 0.055),
    (6, 2, 0, 3, -8.0e-4, 0.0),
    (6, 3, 0, 0, 0.0, 0.044),
    (6, 3, 0, 4, 6.0e-4, 0.0),
];

fn date(jd: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(jd).expect("finite date")
}

fn sections() -> Vec<support::Section> {
    let mut out = Vec::new();
    for &body_id in &[Body::Jupiter.id(), Body::Saturn.id()] {
        let body = Body::from_id(body_id).expect("known body");
        let (start, end) = Theory::Vsop2013.validity_jd(body);
        for coordinate in 1..=6_u8 {
            for alpha in 0..=1_u8 {
                let terms: Vec<support::Term> = TERMS
                    .iter()
                    .filter(|term| term.0 == body_id && term.1 == coordinate && term.2 == alpha)
                    .map(|&(_, _, _, argument, s, c)| {
                        let (phase0, phase1) = ARGUMENTS[argument];
                        support::Term {
                            phase0,
                            phase1,
                            s,
                            c,
                        }
                    })
                    .collect();
                if terms.is_empty() {
                    continue;
                }
                out.push(support::Section {
                    body_id,
                    coordinate,
                    alpha,
                    validity_start: start,
                    validity_end: end,
                    terms,
                });
            }
        }
    }
    out
}

fn dataset(section_bytes: Vec<u8>) -> Planetary<'static> {
    let bytes: &'static [u8] = Box::leak(section_bytes.into_boxed_slice());
    Planetary::from_bytes(bytes).expect("parse")
}

fn pair() -> (Planetary<'static>, Planetary<'static>) {
    let (theory_id, arg_set_id, param_set_id) = support::vsop2013();
    let sections = sections();
    let five = support::build(theory_id, arg_set_id, param_set_id, &sections);
    let six = support::build_schema6(theory_id, arg_set_id, param_set_id, &sections);
    (dataset(five), dataset(six))
}

/// ULP distance between two finite `f64` values (0 when identical).
fn ulp(left: f64, right: f64) -> u64 {
    if left.to_bits() == right.to_bits() {
        return 0;
    }
    let left = left.to_bits() as i64;
    let right = right.to_bits() as i64;
    left.abs_diff(right)
}

#[test]
fn schema6_metadata_matches_schema5() {
    let (five, six) = pair();
    let distinct: std::collections::BTreeSet<(u16, usize)> =
        TERMS.iter().map(|term| (term.0, term.3)).collect();
    assert_eq!(five.term_count(), six.term_count());
    assert_eq!(five.argument_count(), six.argument_count());
    assert_eq!(five.argument_count(), distinct.len());
    assert_eq!(five.bodies(), six.bodies());
    for &body in &[Body::Jupiter, Body::Saturn] {
        assert_eq!(
            five.term_count_of(body),
            six.term_count_of(body),
            "{}",
            body.name()
        );
        assert_eq!(five.validity(body), six.validity(body));
    }
}

#[test]
fn schema6_elements_and_states_are_bit_identical() {
    let (five, six) = pair();
    for &body in &[Body::Jupiter, Body::Saturn] {
        for &jd in &DATES {
            let left = five.elements(body, date(jd)).expect("schema 5 elements");
            let right = six.elements(body, date(jd)).expect("schema 6 elements");
            for (index, (&left, &right)) in left.iter().zip(&right).enumerate() {
                assert_eq!(
                    left.to_bits(),
                    right.to_bits(),
                    "{} element {index} at JD {jd}: {left:.17e} vs {right:.17e} ({} ULP)",
                    body.name(),
                    ulp(left, right)
                );
            }

            let left = five.state(body, date(jd)).expect("schema 5 state");
            let right = six.state(body, date(jd)).expect("schema 6 state");
            let left = [left.position.x, left.position.y, left.position.z];
            let right = [right.position.x, right.position.y, right.position.z];
            for (index, (&left, &right)) in left.iter().zip(&right).enumerate() {
                assert_eq!(
                    left.to_bits(),
                    right.to_bits(),
                    "{} position {index} at JD {jd}: {left:.17e} vs {right:.17e}",
                    body.name()
                );
            }
        }
    }
}

#[test]
fn schema6_strategies_agree_with_each_other_and_schema5() {
    let (five, mut six_dense) = pair();
    six_dense.set_strategy(Strategy::Dense);
    assert_eq!(six_dense.strategy(), Strategy::Dense);
    let mut five_dense = five.clone();
    five_dense.set_strategy(Strategy::Dense);

    for &body in &[Body::Jupiter, Body::Saturn] {
        for &jd in &DATES {
            let shared = six_dense
                .with_extrapolation()
                .elements(body, date(jd))
                .expect("dense elements");
            let reference = five
                .with_extrapolation()
                .elements(body, date(jd))
                .expect("schema 5 elements");
            for (index, (&left, &right)) in shared.iter().zip(&reference).enumerate() {
                assert_eq!(
                    left.to_bits(),
                    right.to_bits(),
                    "{} element {index} at JD {jd}: dense {left:.17e} vs schema 5 {right:.17e}",
                    body.name()
                );
            }
        }
    }

    // Shared and dense must also agree within schema 6 itself.
    let mut six_shared = six_dense.clone();
    six_shared.set_strategy(Strategy::Shared);
    for &jd in &DATES {
        let shared = six_shared
            .elements(Body::Jupiter, date(jd))
            .expect("shared");
        let dense = six_dense.elements(Body::Jupiter, date(jd)).expect("dense");
        for (index, (&left, &right)) in shared.iter().zip(&dense).enumerate() {
            assert_eq!(
                left.to_bits(),
                right.to_bits(),
                "Jupiter element {index} at JD {jd}: shared vs dense"
            );
        }
    }
    assert!((five.elements(Body::Jupiter, date(DATES[2])).expect("s5")[1] % TAU).abs() < TAU);
}

#[test]
fn real_schema6_containers_match_schema5_when_present() {
    let five_dir = std::env::var_os("OCTANT_PLANETARY_DIR").map_or_else(
        || std::path::PathBuf::from("/tmp/opencode/planetary-out"),
        Into::into,
    );
    let six_dir = std::env::var_os("OCTANT_PLANETARY_DIR_SCHEMA6").map_or_else(
        || std::path::PathBuf::from("/tmp/opencode/planetary-schema6"),
        Into::into,
    );
    let jds = [
        2_411_545.0,
        2_451_545.0,
        2_500_000.0,
        2_700_000.0,
        2_816_795.0,
    ];
    let mut compared = 0_usize;
    for theory in [Theory::Vsop2013, Theory::Top2013] {
        let Ok(five_bytes) = std::fs::read(five_dir.join(theory.file_name())) else {
            return;
        };
        let Ok(six_bytes) = std::fs::read(six_dir.join(theory.file_name())) else {
            return;
        };
        let five: &'static [u8] = Box::leak(five_bytes.into_boxed_slice());
        let six: &'static [u8] = Box::leak(six_bytes.into_boxed_slice());
        let five = Planetary::from_bytes(five).expect("schema 5 container");
        let six = Planetary::from_bytes(six).expect("schema 6 container");
        assert_eq!(five.term_count(), six.term_count());
        assert_eq!(five.argument_count(), six.argument_count());
        for body in five.bodies() {
            for &jd in &jds {
                let (Some(left_window), Some(right_window)) =
                    (five.validity(body), six.validity(body))
                else {
                    continue;
                };
                let (start, end) = left_window;
                if jd < start || jd > end || jd < right_window.0 || jd > right_window.1 {
                    continue;
                }
                let left = five.elements(body, date(jd)).expect("schema 5");
                let right = six.elements(body, date(jd)).expect("schema 6");
                for (index, (&left, &right)) in left.iter().zip(&right).enumerate() {
                    assert_eq!(
                        left.to_bits(),
                        right.to_bits(),
                        "{} {} element {index} at JD {jd}: {} ULP",
                        theory.name(),
                        body.name(),
                        ulp(left, right)
                    );
                }
                compared += 1;
            }
        }
    }
    assert!(compared > 0, "no (theory, body, date) triple was compared");
    println!("schema 6 == schema 5 bit-for-bit on {compared} element vectors");
}
