//! Composite `octant::system` tests.
//!
//! The unit tests need no data. The integration tests read the ELP2000-82B
//! container from the repository and the VSOP2013/TOP2013 containers from
//! `OCTANT_PLANETARY_DIR` (default `/tmp/opencode/planetary-out`); when either
//! side is missing they print a skip line and return, so the suite stays green
//! on a checkout without the fetch-only IMCCE data.
//!
//! ```text
//! cargo test -p octant --test system --all-features -- --nocapture
//! ```

#![cfg(feature = "system")]

use std::path::PathBuf;

use octant::elp2000::{self, Elp82b};
use octant::planetary::{Body, Planetary, Theory};
use octant::system::{Parallelism, System, SystemError, SystemState, Target};
use octant::{Cartesian, JulianDate, State, Tdb};

fn jd(value: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(value).expect("finite date")
}

/// A state no evaluation can produce, so "`out` was not touched" is checkable.
fn sentinel() -> SystemState {
    SystemState::Planet(State::new(
        Cartesian::new(-1.0e100, -2.0e100, -3.0e100),
        Cartesian::new(-4.0e100, -5.0e100, -6.0e100),
    ))
}

fn planetary_dir() -> PathBuf {
    std::env::var_os("OCTANT_PLANETARY_DIR").map_or_else(
        || PathBuf::from("/tmp/opencode/planetary-out"),
        PathBuf::from,
    )
}

fn elp_path() -> PathBuf {
    std::env::var_os("OCTANT_ELP82B_FILE").map_or_else(
        || {
            PathBuf::from(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../data/elp82b/octant/elp82b.octant"
            ))
        },
        PathBuf::from,
    )
}

/// Loads a container and leaks it so the dataset borrows `'static`.
fn load_planetary(theory: Theory) -> Option<Planetary<'static>> {
    let bytes: &'static [u8] = Box::leak(
        std::fs::read(planetary_dir().join(theory.file_name()))
            .ok()?
            .into_boxed_slice(),
    );
    Planetary::from_bytes(bytes).ok()
}

fn load_moon() -> Option<Elp82b<'static>> {
    let bytes: &'static [u8] = Box::leak(std::fs::read(elp_path()).ok()?.into_boxed_slice());
    Elp82b::from_bytes(bytes).ok()
}

/// Mixed planetary + lunar targets: two bodies from VSOP2013, two from TOP2013
/// and the Moon.
fn targets() -> [Target; 5] {
    [
        Target::planet(Theory::Vsop2013, Body::Emb),
        Target::planet(Theory::Vsop2013, Body::Mars),
        Target::planet(Theory::Top2013, Body::Uranus),
        Target::planet(Theory::Top2013, Body::Neptune),
        Target::moon(),
    ]
}

fn dates() -> [JulianDate<Tdb>; 3] {
    [jd(2_451_545.0), jd(2_451_745.0), jd(2_451_145.0)]
}

/// Reference matrix built from the individual `state` calls, date-major.
fn reference(
    targets: &[Target],
    dates: &[JulianDate<Tdb>],
    vsop: &Planetary<'_>,
    top: &Planetary<'_>,
    moon: &Elp82b<'_>,
) -> Vec<SystemState> {
    let mut out = Vec::with_capacity(targets.len() * dates.len());
    for &time in dates {
        for &target in targets {
            out.push(match target {
                Target::Planet { theory, body } => {
                    let dataset = match theory {
                        Theory::Vsop2013 => vsop,
                        Theory::Top2013 => top,
                        other => panic!("no reference dataset for {}", other.name()),
                    };
                    SystemState::Planet(dataset.state(body, time).expect("reference planet"))
                }
                Target::Moon => SystemState::Moon(moon.state(time).expect("reference moon")),
            });
        }
    }
    out
}

#[test]
fn length_mismatch_leaves_output_untouched() {
    let system = System::new();
    let targets = [Target::moon()];
    let times = [JulianDate::<Tdb>::J2000, JulianDate::<Tdb>::J2000];
    let mut out = [sentinel()];
    match system.states_batch(&targets, &times, &mut out, Parallelism::Auto) {
        Err(SystemError::LengthMismatch { expected, found }) => {
            assert_eq!((expected, found), (2, 1));
        }
        other => panic!("expected LengthMismatch, got {other:?}"),
    }
    assert_eq!(out[0], sentinel());
}

#[test]
fn missing_theory_is_reported_before_writing() {
    let system = System::new();
    let targets = [Target::planet(Theory::Vsop2013, Body::Mars)];
    let times = [JulianDate::<Tdb>::J2000];
    let mut out = [sentinel()];
    match system.states_batch(&targets, &times, &mut out, Parallelism::Auto) {
        Err(SystemError::MissingTheory { theory }) => assert_eq!(theory, Theory::Vsop2013),
        other => panic!("expected MissingTheory, got {other:?}"),
    }
    assert_eq!(out[0], sentinel());
}

#[test]
fn missing_moon_is_reported_before_writing() {
    let system = System::new();
    let targets = [Target::moon()];
    let times = [JulianDate::<Tdb>::J2000];
    let mut out = [sentinel()];
    match system.states_batch(&targets, &times, &mut out, Parallelism::Auto) {
        Err(SystemError::MissingMoon) => {}
        other => panic!("expected MissingMoon, got {other:?}"),
    }
    assert_eq!(out[0], sentinel());
}

#[test]
fn unsupported_body_is_structural() {
    // TOP2013 has Jupiter..Pluto only, so the Earth–Moon barycentre is rejected
    // by the theory's own body list: no dataset is needed to catch it.
    let system = System::new();
    let targets = [Target::planet(Theory::Top2013, Body::Emb)];
    let times = [JulianDate::<Tdb>::J2000];
    let mut out = [sentinel()];
    match system.states_batch(&targets, &times, &mut out, Parallelism::Auto) {
        Err(SystemError::UnsupportedBody { body_id }) => {
            assert_eq!(body_id, Body::Emb.id());
        }
        other => panic!("expected UnsupportedBody, got {other:?}"),
    }
    assert_eq!(out[0], sentinel());
}

#[test]
fn out_of_range_leaves_output_untouched() {
    let Some(moon) = load_moon() else {
        eprintln!("skipping: elp82b.octant not present");
        return;
    };
    let (start, _) = moon.validity();
    let system = System::new().with_moon(&moon);
    let targets = [Target::moon()];
    let times = [jd(start - 1.0)];
    let mut out = [sentinel()];
    match system.states_batch(&targets, &times, &mut out, Parallelism::Dates) {
        Err(SystemError::OutOfRange { body_id, .. }) => {
            assert_eq!(body_id, elp2000::BODY_ID);
        }
        other => panic!("expected OutOfRange, got {other:?}"),
    }
    assert_eq!(out[0], sentinel());
}

#[test]
fn planetary_out_of_range_leaves_output_untouched() {
    let Some(vsop) = load_planetary(Theory::Vsop2013) else {
        eprintln!("skipping: vsop2013.octant not present");
        return;
    };
    let (start, _) = vsop.validity(Body::Mars).expect("Mars is in VSOP2013");
    let system = System::new().with_planetary(Theory::Vsop2013, &vsop);
    let targets = [
        Target::planet(Theory::Vsop2013, Body::Mars),
        Target::planet(Theory::Vsop2013, Body::Emb),
    ];
    // The second date is out of range, and the first target comes first in the
    // validation order: neither may reach `out`.
    let times = [JulianDate::<Tdb>::J2000, jd(start - 1.0)];
    let mut out = vec![sentinel(); targets.len() * times.len()];
    match system.states_batch(&targets, &times, &mut out, Parallelism::Dates) {
        Err(SystemError::OutOfRange { body_id, .. }) => assert_eq!(body_id, Body::Mars.id()),
        other => panic!("expected OutOfRange, got {other:?}"),
    }
    assert!(out.iter().all(|slot| *slot == sentinel()));
}

#[test]
fn every_mode_matches_the_individual_states() {
    let (Some(vsop), Some(top), Some(moon)) = (
        load_planetary(Theory::Vsop2013),
        load_planetary(Theory::Top2013),
        load_moon(),
    ) else {
        eprintln!("skipping: planetary containers or elp82b.octant not present");
        return;
    };
    let system = System::new()
        .with_planetary(Theory::Vsop2013, &vsop)
        .with_planetary(Theory::Top2013, &top)
        .with_moon(&moon);

    let targets = targets();
    let dates = dates();
    let expected = reference(&targets, &dates, &vsop, &top, &moon);

    for mode in [
        Parallelism::Auto,
        Parallelism::Dates,
        Parallelism::Targets,
        Parallelism::Both,
    ] {
        let mut out = vec![SystemState::default(); targets.len() * dates.len()];
        system
            .states_batch(&targets, &dates, &mut out, mode)
            .unwrap_or_else(|error| panic!("{mode:?} failed: {error}"));
        assert_eq!(
            out, expected,
            "mode {mode:?} differs from the scalar states"
        );
    }

    let mut auto = vec![SystemState::default(); targets.len() * dates.len()];
    system
        .states_batch_auto(&targets, &dates, &mut auto)
        .expect("auto");
    assert_eq!(auto, expected);
}

#[test]
fn parallel_dates_match_a_sequential_per_date_loop() {
    let (Some(vsop), Some(top), Some(moon)) = (
        load_planetary(Theory::Vsop2013),
        load_planetary(Theory::Top2013),
        load_moon(),
    ) else {
        eprintln!("skipping: planetary containers or elp82b.octant not present");
        return;
    };
    let system = System::new()
        .with_planetary(Theory::Vsop2013, &vsop)
        .with_planetary(Theory::Top2013, &top)
        .with_moon(&moon);

    let targets = targets();
    let dates = dates();

    // One date per call is below `PARALLEL_MIN_TASKS`, so this is the
    // sequential path; the three-date call above it uses the rayon pool.
    let mut sequential = Vec::with_capacity(targets.len() * dates.len());
    for date in dates {
        let mut block = vec![SystemState::default(); targets.len()];
        system
            .states_batch(&targets, &[date], &mut block, Parallelism::Dates)
            .expect("sequential date");
        sequential.extend(block);
    }

    let mut parallel = vec![SystemState::default(); targets.len() * dates.len()];
    system
        .states_batch(&targets, &dates, &mut parallel, Parallelism::Dates)
        .expect("parallel dates");
    assert_eq!(parallel, sequential);
}

#[test]
fn one_date_and_one_target_work() {
    let (Some(vsop), Some(top), Some(moon)) = (
        load_planetary(Theory::Vsop2013),
        load_planetary(Theory::Top2013),
        load_moon(),
    ) else {
        eprintln!("skipping: planetary containers or elp82b.octant not present");
        return;
    };
    let system = System::new()
        .with_planetary(Theory::Vsop2013, &vsop)
        .with_planetary(Theory::Top2013, &top)
        .with_moon(&moon);

    let targets = targets();
    let time = dates()[0];
    let expected = reference(&targets, &[time], &vsop, &top, &moon);

    // One date with several targets: `Auto` picks `Targets`.
    let mut one_date = vec![SystemState::default(); targets.len()];
    system
        .states_auto(&targets, time, &mut one_date)
        .expect("one date");
    assert_eq!(one_date, expected);

    // One target at one date: no axis is worth a pool, so this is sequential.
    let moon_only = [Target::moon()];
    let mut one = [SystemState::default()];
    system
        .states(&moon_only, time, &mut one, Parallelism::Both)
        .expect("one target");
    assert_eq!(one[0], expected[4]);
}

#[test]
fn vec_helpers_keep_the_date_major_layout() {
    let (Some(vsop), Some(top), Some(moon)) = (
        load_planetary(Theory::Vsop2013),
        load_planetary(Theory::Top2013),
        load_moon(),
    ) else {
        eprintln!("skipping: planetary containers or elp82b.octant not present");
        return;
    };
    let system = System::new()
        .with_planetary(Theory::Vsop2013, &vsop)
        .with_planetary(Theory::Top2013, &top)
        .with_moon(&moon);

    let targets = targets();
    let dates = dates();
    let expected = reference(&targets, &dates, &vsop, &top, &moon);

    let matrix = system
        .states_batch_vec(&targets, &dates, Parallelism::Both)
        .expect("matrix");
    assert_eq!(matrix, expected);

    let one_date = system
        .states_vec(&targets, dates[0], Parallelism::Targets)
        .expect("one date");
    assert_eq!(one_date, expected[..targets.len()]);

    // Date-major indexing, spelled out: `out[date * targets + target]`.
    for (date, &time) in dates.iter().enumerate() {
        for (target, target_kind) in targets.iter().enumerate() {
            let slot = &matrix[date * targets.len() + target];
            let scalar = match *target_kind {
                Target::Planet { theory, body } => {
                    let dataset = if theory == Theory::Vsop2013 {
                        &vsop
                    } else {
                        &top
                    };
                    SystemState::Planet(dataset.state(body, time).expect("state"))
                }
                Target::Moon => SystemState::Moon(moon.state(time).expect("moon")),
            };
            assert_eq!(slot, &scalar, "date {date} target {target}");
        }
    }
}
