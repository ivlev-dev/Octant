//! Schema 6 revision 2: layout, shared-table bookkeeping and evaluation.
//!
//! The planetary containers use the unified revision-2 `OCTBANK3` bank: a
//! 192-byte header (`bank_version = 2`), one `(φ0, φ1)` table per body, and a
//! `u32` argument index per term. The loader reads both planes zero-copy and
//! evaluates `sin`/`cos` once per distinct argument, so the shared and dense
//! strategies must be bit-identical.
//!
//! The synthetic container is always available. The last test also inspects
//! the real VSOP2013/TOP2013 containers when the scratch directory is present;
//! it is a no-op otherwise.

mod support;

use std::collections::BTreeSet;
use std::path::PathBuf;

use octant_core::{JulianDate, Tdb};
use octant_data::ids::{BankMode, TermSchema, TimeUnit};
use octant_data::{SCHEMA6_BANK_VERSION, Schema6View};
use octant_planetary::{Body, Planetary, Strategy, Theory};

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
/// per-body table is required and every section of a body must resolve to the
/// same table.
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

fn dataset() -> Planetary<'static> {
    let (theory_id, arg_set_id, param_set_id) = support::vsop2013();
    let bytes: &'static [u8] = Box::leak(
        support::build(theory_id, arg_set_id, param_set_id, &sections()).into_boxed_slice(),
    );
    Planetary::from_bytes(bytes).expect("parse")
}

fn real_dir() -> PathBuf {
    std::env::var_os("OCTANT_PLANETARY_DIR").map_or_else(
        || PathBuf::from("/tmp/opencode/planetary-schema6rv2"),
        Into::into,
    )
}

fn require_data() -> bool {
    std::env::var("OCTANT_REQUIRE_DATA").is_ok_and(|value| !value.is_empty() && value != "0")
}

fn skip_or_fail(message: impl AsRef<str>) {
    let message = message.as_ref();
    assert!(
        !require_data(),
        "required test data is missing: {message} (OCTANT_REQUIRE_DATA=1)"
    );
    eprintln!("skipping: {message}");
}

#[test]
fn every_section_is_revision_two_linear_shared() {
    let dataset = dataset();
    assert_eq!(dataset.time_unit(), TimeUnit::Millennium);
    let mut sections = 0_usize;
    for section in dataset.container().sections() {
        sections += 1;
        assert_eq!(section.term_schema, TermSchema::Schema6.id());
        assert_eq!(section.time_unit(), Some(TimeUnit::Millennium));
        assert_eq!(section.bank_mode(), Some(BankMode::LinearShared));
        let bank = section.schema6_bank().expect("revision-2 bank");
        assert_eq!(bank.revision(), SCHEMA6_BANK_VERSION);
        let Schema6View::Linear(view) = bank.view() else {
            panic!("planetary banks are linear");
        };
        assert!(view.has_shared_table());
        assert_eq!(view.len() as u64, section.term_count);
        assert_eq!(view.phase0_plane().len(), view.argument_count());
        assert_eq!(view.phase1_plane().len(), view.argument_count());
        assert!(view.index_plane().is_some());
    }
    assert!(sections > 0, "the synthetic container has no sections");
}

#[test]
fn metadata_matches_the_shared_terms() {
    let dataset = dataset();
    let per_body: std::collections::BTreeMap<u16, BTreeSet<usize>> = {
        let mut map = std::collections::BTreeMap::new();
        for &(body, _, _, argument, _, _) in &TERMS {
            map.entry(body)
                .or_insert_with(BTreeSet::new)
                .insert(argument);
        }
        map
    };
    let expected_arguments: usize = per_body.values().map(BTreeSet::len).sum();
    assert_eq!(dataset.term_count(), TERMS.len());
    assert_eq!(dataset.argument_count(), expected_arguments);
    assert_eq!(dataset.bodies(), vec![Body::Jupiter, Body::Saturn]);
    for &body in &[Body::Jupiter, Body::Saturn] {
        let expected: usize = TERMS.iter().filter(|term| term.0 == body.id()).count();
        assert_eq!(
            dataset.term_count_of(body),
            Some(expected),
            "{}",
            body.name()
        );
        assert_eq!(
            dataset.validity(body),
            Some(Theory::Vsop2013.validity_jd(body))
        );
    }
}

#[test]
fn shared_and_dense_strategies_are_bit_identical() {
    let shared = dataset();
    assert_eq!(shared.strategy(), Strategy::Shared);
    let mut dense = dataset();
    dense.set_strategy(Strategy::Dense);
    assert_eq!(dense.strategy(), Strategy::Dense);

    for &body in &[Body::Jupiter, Body::Saturn] {
        for &jd in &DATES {
            let left = shared.elements(body, date(jd)).expect("shared elements");
            let right = dense.elements(body, date(jd)).expect("dense elements");
            for (index, (&left, &right)) in left.iter().zip(&right).enumerate() {
                assert_eq!(
                    left.to_bits(),
                    right.to_bits(),
                    "{} element {index} at JD {jd}: {left:.17e} vs {right:.17e}",
                    body.name()
                );
            }

            let left = shared.state(body, date(jd)).expect("shared state");
            let right = dense.state(body, date(jd)).expect("dense state");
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
fn real_revision_two_containers_are_structurally_current() {
    let dir = real_dir();
    let jds = [2_451_545.0, 2_500_000.0, 2_700_000.0];
    let mut loaded = 0_usize;
    for theory in [Theory::Vsop2013, Theory::Top2013] {
        let Ok(bytes) = std::fs::read(dir.join(theory.file_name())) else {
            skip_or_fail(format!(
                "{}: container not present in {dir:?}",
                theory.name()
            ));
            continue;
        };
        let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        let dataset = Planetary::from_bytes(bytes).expect("revision-2 container");
        assert_eq!(dataset.time_unit(), TimeUnit::Millennium);
        for section in dataset.container().sections() {
            assert_eq!(
                section.schema6_bank().expect("bank").revision(),
                SCHEMA6_BANK_VERSION,
                "{}: section {:?} is not revision 2",
                theory.name(),
                section.key()
            );
            assert_eq!(section.time_unit(), Some(TimeUnit::Millennium));
            assert_eq!(section.bank_mode(), Some(BankMode::LinearShared));
        }
        let mut dense = dataset.clone();
        dense.set_strategy(Strategy::Dense);
        let body = dataset
            .bodies()
            .into_iter()
            .find(|&body| theory.bodies().contains(&body))
            .expect("a body");
        for &jd in &jds {
            let Some((start, end)) = dataset.validity(body) else {
                continue;
            };
            if jd < start || jd > end {
                continue;
            }
            let shared = dataset.elements(body, date(jd)).expect("shared");
            let other = dense.elements(body, date(jd)).expect("dense");
            for (index, (&left, &right)) in shared.iter().zip(&other).enumerate() {
                assert_eq!(
                    left.to_bits(),
                    right.to_bits(),
                    "{} {} element {index} at JD {jd}",
                    theory.name(),
                    body.name()
                );
            }
        }
        loaded += 1;
    }
    if loaded == 0 {
        skip_or_fail("no real revision-2 containers present; nothing compared");
    }
}
