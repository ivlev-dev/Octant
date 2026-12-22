//! Universal v6 analytical banks (`term_schema = 9`, `OCTBANK5`): layout,
//! shared-table bookkeeping and evaluation.
//!
//! The planetary containers use the unified format-v6 `OCTBANK5` bank: a
//! 192-byte header (`bank_version = 5`), one `(φ0, φ1)` table per body, a
//! `u16` argument index per term, interleaved `[S, C]` pair planes or separate
//! planes with optional logical zero flags. The loader reads the planes
//! zero-copy when possible and evaluates `sin`/`cos` once per distinct
//! argument, so the shared and dense strategies (and every layout) must be
//! bit-identical.
//!
//! The synthetic container is always available. The last test also inspects
//! the real VSOP2013/TOP2013 containers when the scratch directory is present;
//! it is a no-op otherwise.

mod support;

use std::collections::BTreeSet;
use std::path::PathBuf;

use octant_core::{JulianDate, Tdb};
use octant_data::ids::{BankMode, TermSchema, TimeUnit};
use octant_data::{FORMAT_VERSION_V6, SCHEMA6_BANK_VERSION, Schema6View};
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
    std::env::var_os("OCTANT_PLANETARY_DIR")
        .map_or_else(|| PathBuf::from("/tmp/octant-planetary-out"), Into::into)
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
fn every_section_is_revision_three_linear_shared() {
    let dataset = dataset();
    assert_eq!(
        dataset.container().header().format_version,
        FORMAT_VERSION_V6
    );
    assert_eq!(dataset.time_unit(), TimeUnit::Millennium);
    let mut sections = 0_usize;
    for section in dataset.container().sections() {
        sections += 1;
        assert_eq!(section.term_schema, TermSchema::UniversalV6.id());
        assert_eq!(section.time_unit(), Some(TimeUnit::Millennium));
        assert_eq!(section.bank_mode(), Some(BankMode::LinearShared));
        let bank = section.schema6_bank().expect("v6 analytical bank");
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
fn real_revision_three_containers_are_structurally_current() {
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
        let dataset = Planetary::from_bytes(bytes).expect("v6 container");
        assert_eq!(dataset.time_unit(), TimeUnit::Millennium);
        for section in dataset.container().sections() {
            assert_eq!(
                section.schema6_bank().expect("bank").revision(),
                SCHEMA6_BANK_VERSION,
                "{}: section {:?} is not bank revision 5",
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
        skip_or_fail("no real v6 containers present; nothing compared");
    }
}

/// A six-coordinate Jupiter series whose sections all carry both `S` and `C`.
fn layout_sections() -> Vec<support::Section> {
    let body = Body::Jupiter.id();
    let (start, end) = Theory::Vsop2013.validity_jd(Body::Jupiter);
    let axes = [5.203, 0.65, 0.0479, -0.0467, 0.0113, 0.0040];
    let mut out = Vec::new();
    for coordinate in 1..=6_u8 {
        let mut terms = vec![support::Term {
            phase0: 0.0,
            phase1: 0.0,
            s: 0.0,
            c: axes[usize::from(coordinate) - 1],
        }];
        for k in 0..4_u8 {
            terms.push(support::Term {
                phase0: 0.3 + f64::from(k) * 0.7 + f64::from(coordinate) * 0.11,
                phase1: 2.0 - f64::from(k) * 0.37 + f64::from(coordinate) * 0.05,
                s: 1.0e-4 * f64::from(k + 1),
                c: 5.0e-5 * f64::from(k + 2),
            });
        }
        out.push(support::Section {
            body_id: body,
            coordinate,
            alpha: 0,
            validity_start: start,
            validity_end: end,
            terms,
        });
    }
    out
}

fn layout_container(layout: support::Layout) -> Planetary<'static> {
    let (theory_id, arg_set_id, param_set_id) = support::vsop2013();
    let bytes: &'static [u8] = Box::leak(
        support::build_with_layout(
            theory_id,
            arg_set_id,
            param_set_id,
            &layout_sections(),
            layout,
            |_| {},
        )
        .into_boxed_slice(),
    );
    Planetary::from_bytes(bytes).expect("parse layout container")
}

fn assert_layouts_agree(left: &Planetary<'_>, right: &Planetary<'_>) {
    let times: Vec<JulianDate<Tdb>> = [
        2_411_545.0,
        2_451_545.0,
        2_500_000.0,
        2_908_107.5,
        2_600_000.0,
    ]
    .iter()
    .map(|&jd| date(jd))
    .collect();
    for &time in &times {
        let left_elements = left.elements(Body::Jupiter, time).expect("left elements");
        let right_elements = right.elements(Body::Jupiter, time).expect("right elements");
        for (index, (&a, &b)) in left_elements.iter().zip(&right_elements).enumerate() {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "element {index} differs: {a:.17e} vs {b:.17e}"
            );
        }
        let left_state = left.state(Body::Jupiter, time).expect("left state");
        let right_state = right.state(Body::Jupiter, time).expect("right state");
        for (name, (a, b)) in [
            ("x", (left_state.position.x, right_state.position.x)),
            ("y", (left_state.position.y, right_state.position.y)),
            ("z", (left_state.position.z, right_state.position.z)),
            ("vx", (left_state.velocity.x, right_state.velocity.x)),
            ("vy", (left_state.velocity.y, right_state.velocity.y)),
            ("vz", (left_state.velocity.z, right_state.velocity.z)),
        ] {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "{name} differs: {a:.17e} vs {b:.17e}"
            );
        }
    }

    let batch_times: Vec<JulianDate<Tdb>> = (0..9)
        .map(|i| date(2_411_545.0 + f64::from(i) * 4_000.0))
        .collect();
    let zero = octant_core::State::new(
        octant_core::Cartesian::new(0.0, 0.0, 0.0),
        octant_core::Cartesian::new(0.0, 0.0, 0.0),
    );
    let mut left_batch = vec![zero; batch_times.len()];
    let mut right_batch = vec![zero; batch_times.len()];
    left.state_batch(Body::Jupiter, &batch_times, &mut left_batch)
        .expect("left batch");
    right
        .state_batch(Body::Jupiter, &batch_times, &mut right_batch)
        .expect("right batch");
    for (index, (a, b)) in left_batch.iter().zip(&right_batch).enumerate() {
        assert_eq!(
            a.position.x.to_bits(),
            b.position.x.to_bits(),
            "batch {index} x"
        );
        assert_eq!(
            a.position.y.to_bits(),
            b.position.y.to_bits(),
            "batch {index} y"
        );
        assert_eq!(
            a.position.z.to_bits(),
            b.position.z.to_bits(),
            "batch {index} z"
        );
        assert_eq!(
            a.velocity.x.to_bits(),
            b.velocity.x.to_bits(),
            "batch {index} vx"
        );
        assert_eq!(
            a.velocity.y.to_bits(),
            b.velocity.y.to_bits(),
            "batch {index} vy"
        );
        assert_eq!(
            a.velocity.z.to_bits(),
            b.velocity.z.to_bits(),
            "batch {index} vz"
        );
    }
}

fn assert_strategies_agree(dataset: &Planetary<'_>) {
    let mut dense = dataset.clone();
    dense.set_strategy(Strategy::Dense);
    assert_layouts_agree(dataset, &dense);
}

#[test]
fn interleaved_pairs_match_soa_and_dense_bit_for_bit() {
    let canonical = layout_container(support::Layout::Canonical);
    let soa = layout_container(support::Layout::SoA);
    let explicit = layout_container(support::Layout::ExplicitZeros);

    let mut interleaved_sections = 0_usize;
    let mut soa_sections = 0_usize;
    for section in canonical.container().sections() {
        let bank = section.schema6_bank().expect("bank");
        let Schema6View::Linear(view) = bank.view() else {
            panic!("linear bank");
        };
        assert!(view.has_sine_plane() && view.has_cosine_plane());
        if view.is_interleaved_sc() {
            interleaved_sections += 1;
            assert!(view.pair_plane().is_some());
        }
    }
    for section in soa.container().sections() {
        let bank = section.schema6_bank().expect("bank");
        let Schema6View::Linear(view) = bank.view() else {
            panic!("linear bank");
        };
        if !view.is_interleaved_sc() {
            soa_sections += 1;
            assert!(view.pair_plane().is_none());
        }
    }
    assert_eq!(interleaved_sections, 6);
    assert_eq!(soa_sections, 6);

    assert_layouts_agree(&canonical, &soa);
    assert_layouts_agree(&canonical, &explicit);
    assert_strategies_agree(&canonical);
    assert_strategies_agree(&soa);
    assert_strategies_agree(&explicit);
}

/// Sections mixing `ZERO_S`, `ZERO_C`, both-zero and mixed planes.
fn zero_sections() -> Vec<support::Section> {
    let body = Body::Jupiter.id();
    let (start, end) = Theory::Vsop2013.validity_jd(Body::Jupiter);
    let periodic = |phase0_shift: f64, s: f64, c: f64| {
        (0..3_u8)
            .map(move |k| {
                let phase0 = 0.4 + f64::from(k) * 0.9 + phase0_shift;
                let phase1 = 1.7 - f64::from(k) * 0.31;
                support::Term {
                    phase0,
                    phase1,
                    s,
                    c,
                }
            })
            .collect::<Vec<_>>()
    };
    let mut sections = Vec::new();
    let mut push = |coordinate: u8, mut terms: Vec<support::Term>| {
        sections.push(support::Section {
            body_id: body,
            coordinate,
            alpha: 0,
            validity_start: start,
            validity_end: end,
            terms: {
                terms.shrink_to_fit();
                terms
            },
        });
    };

    // Coordinate 1: ZERO_S (cosine only).
    let mut a = vec![support::Term {
        phase0: 0.0,
        phase1: 0.0,
        s: 0.0,
        c: 5.203,
    }];
    a.extend(periodic(0.1, 0.0, 6.0e-5));
    push(1, a);

    // Coordinate 2: ZERO_C (sine only, constant at phase π/2).
    let mut l = vec![support::Term {
        phase0: std::f64::consts::FRAC_PI_2,
        phase1: 0.0,
        s: 0.65,
        c: 0.0,
    }];
    l.extend(periodic(0.2, 2.0e-2, 0.0));
    push(2, l);

    // Coordinate 3: ZERO_S with periodic cosine terms.
    let mut k = vec![support::Term {
        phase0: 0.0,
        phase1: 0.0,
        s: 0.0,
        c: 0.0479,
    }];
    k.extend(periodic(0.3, 0.0, 3.0e-4));
    push(3, k);

    // Coordinate 4: ZERO_C.
    let mut h = vec![support::Term {
        phase0: std::f64::consts::FRAC_PI_2,
        phase1: 0.0,
        s: -0.0467,
        c: 0.0,
    }];
    h.extend(periodic(0.4, 4.0e-4, 0.0));
    push(4, h);

    // Coordinate 5: both planes zero.
    let mut q = vec![support::Term {
        phase0: 0.5,
        phase1: 0.25,
        s: 0.0,
        c: 0.0,
    }];
    q.extend(periodic(0.5, 0.0, 0.0));
    push(5, q);

    // Coordinate 6: mixed planes (interleaved in the canonical layout).
    let mut p = vec![support::Term {
        phase0: 0.0,
        phase1: 0.0,
        s: 0.0,
        c: 0.004,
    }];
    p.extend(periodic(0.6, 2.0e-4, 3.0e-4));
    push(6, p);

    sections
}

fn zero_container(layout: support::Layout) -> Planetary<'static> {
    let (theory_id, arg_set_id, param_set_id) = support::vsop2013();
    let bytes: &'static [u8] = Box::leak(
        support::build_with_layout(
            theory_id,
            arg_set_id,
            param_set_id,
            &zero_sections(),
            layout,
            |_| {},
        )
        .into_boxed_slice(),
    );
    Planetary::from_bytes(bytes).expect("parse zero container")
}

#[test]
fn zero_planes_match_explicit_zeros_bit_for_bit() {
    let flagged = zero_container(support::Layout::Canonical);
    let explicit = zero_container(support::Layout::ExplicitZeros);

    let mut zero_s = 0;
    let mut zero_c = 0;
    let mut zero_both = 0;
    for section in flagged.container().sections() {
        let bank = section.schema6_bank().expect("bank");
        let Schema6View::Linear(view) = bank.view() else {
            panic!("linear bank");
        };
        match (view.has_sine_plane(), view.has_cosine_plane()) {
            (false, false) => zero_both += 1,
            (false, true) => zero_s += 1,
            (true, false) => zero_c += 1,
            (true, true) => {}
        }
        if !view.has_sine_plane() {
            assert!(view.sine_plane().is_zero());
            assert!(view.sine_plane().as_slice().is_none());
        }
        if !view.has_cosine_plane() {
            assert!(view.cosine_plane().is_zero());
            assert!(view.cosine_plane().as_slice().is_none());
        }
    }
    assert_eq!((zero_s, zero_c, zero_both), (2, 2, 1));
    for section in explicit.container().sections() {
        let bank = section.schema6_bank().expect("bank");
        let Schema6View::Linear(view) = bank.view() else {
            panic!("linear bank");
        };
        assert!(view.has_sine_plane() && view.has_cosine_plane());
    }

    assert_layouts_agree(&flagged, &explicit);
    assert_strategies_agree(&flagged);
    assert_strategies_agree(&explicit);
    assert_strategies_agree(&zero_container(support::Layout::SoA));
}

#[test]
fn unaligned_planes_fall_back_to_byte_decoding() {
    let (theory_id, arg_set_id, param_set_id) = support::vsop2013();
    for layout in [
        support::Layout::Canonical,
        support::Layout::SoA,
        support::Layout::ExplicitZeros,
    ] {
        let bytes = support::build_with_layout(
            theory_id,
            arg_set_id,
            param_set_id,
            &layout_sections(),
            layout,
            |_| {},
        );
        let aligned: &'static [u8] = Box::leak(bytes.clone().into_boxed_slice());
        let aligned = Planetary::from_bytes(aligned).expect("aligned parse");

        let mut storage = vec![0_u8; bytes.len() + 8];
        let base = storage.as_ptr() as usize;
        let offset = (1..8)
            .find(|offset| (base + offset) % 8 != 0)
            .expect("an unaligned offset exists");
        storage[offset..offset + bytes.len()].copy_from_slice(&bytes);
        let unaligned_bytes = &storage[offset..offset + bytes.len()];
        assert_ne!(
            unaligned_bytes.as_ptr() as usize % 8,
            0,
            "the fallback test must use an unaligned slice"
        );
        let unaligned = Planetary::from_bytes(unaligned_bytes).expect("unaligned parse");
        assert_layouts_agree(&aligned, &unaligned);
        assert_strategies_agree(&unaligned);
    }
}
