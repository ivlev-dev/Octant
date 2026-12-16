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

use octant::elp2000::Elp82b;
use octant::planetary::{Body, Planetary, Strategy, Theory, Workspace};
use octant::system::{
    Parallelism, System, SystemBatch, SystemError, SystemState, SystemUnits, Target,
};
use octant::{AU_KM, Cartesian, JulianDate, State, Tdb};

fn jd(value: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(value).expect("finite date")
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
                // `Target` is `#[non_exhaustive]`; only the two known variants
                // are used by this test.
                _ => panic!("unexpected target"),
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
        Err(SystemError::MissingTheory { target }) => assert_eq!(target, targets[0]),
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
        Err(SystemError::UnsupportedBody { target }) => assert_eq!(target, targets[0]),
        other => panic!("expected UnsupportedBody, got {other:?}"),
    }
    assert_eq!(out[0], sentinel());
}

#[test]
fn out_of_range_leaves_output_untouched() {
    let Some(moon) = load_moon() else {
        skip_or_fail("elp82b.octant not present");
        return;
    };
    let (start, _) = moon.validity().expect("Moon validity window");
    let system = System::new().with_moon(&moon);
    let targets = [Target::moon()];
    let times = [jd(start - 1.0)];
    let mut out = [sentinel()];
    match system.states_batch(&targets, &times, &mut out, Parallelism::Dates) {
        Err(SystemError::OutOfRange { target, .. }) => {
            assert_eq!(target, Target::moon());
            assert_eq!(target.body(), None);
        }
        other => panic!("expected OutOfRange, got {other:?}"),
    }
    assert_eq!(out[0], sentinel());
}

#[test]
fn planetary_out_of_range_leaves_output_untouched() {
    let Some(vsop) = load_planetary(Theory::Vsop2013) else {
        skip_or_fail("vsop2013.octant not present");
        return;
    };
    let (start, _) = vsop.validity(Body::Mars).expect("Mars is in VSOP2013");
    let system = System::new().with_planetary(&vsop);
    let targets = [
        Target::planet(Theory::Vsop2013, Body::Mars),
        Target::planet(Theory::Vsop2013, Body::Emb),
    ];
    // The second date is out of range, and the first target comes first in the
    // validation order: neither may reach `out`.
    let times = [JulianDate::<Tdb>::J2000, jd(start - 1.0)];
    let mut out = vec![sentinel(); targets.len() * times.len()];
    match system.states_batch(&targets, &times, &mut out, Parallelism::Dates) {
        Err(SystemError::OutOfRange { target, .. }) => {
            assert_eq!(target, targets[0]);
        }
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
        skip_or_fail("planetary containers or elp82b.octant not present");
        return;
    };
    let system = System::new()
        .with_planetary(&vsop)
        .with_planetary(&top)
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
        skip_or_fail("planetary containers or elp82b.octant not present");
        return;
    };
    let system = System::new()
        .with_planetary(&vsop)
        .with_planetary(&top)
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
        skip_or_fail("planetary containers or elp82b.octant not present");
        return;
    };
    let system = System::new()
        .with_planetary(&vsop)
        .with_planetary(&top)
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
        skip_or_fail("planetary containers or elp82b.octant not present");
        return;
    };
    let system = System::new()
        .with_planetary(&vsop)
        .with_planetary(&top)
        .with_moon(&moon);

    let targets = targets();
    let dates = dates();
    let expected = reference(&targets, &dates, &vsop, &top, &moon);

    let matrix = system
        .states_batch_vec(&targets, &dates, Parallelism::Both)
        .expect("matrix");
    assert_eq!(matrix.as_slice(), expected.as_slice());
    assert_eq!(matrix.date_count(), dates.len());
    assert_eq!(matrix.target_count(), targets.len());

    let one_date = system
        .states_vec(&targets, dates[0], Parallelism::Targets)
        .expect("one date");
    assert_eq!(one_date, expected[..targets.len()]);

    // The view indexes without manual arithmetic and matches the flat matrix.
    let mut flat = vec![SystemState::default(); targets.len() * dates.len()];
    system
        .states_batch(&targets, &dates, &mut flat, Parallelism::Both)
        .expect("flat");
    for (date, &time) in dates.iter().enumerate() {
        for (target, target_kind) in targets.iter().enumerate() {
            let view = matrix.get(date, target).expect("in range");
            assert_eq!(view, &flat[date * targets.len() + target]);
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
                // `Target` is `#[non_exhaustive]`; only the two known variants
                // are used by this test.
                _ => panic!("unexpected target"),
            };
            assert_eq!(view, &scalar, "date {date} target {target}");
        }
        assert_eq!(
            matrix.date_states(date),
            Some(&flat[date * targets.len()..(date + 1) * targets.len()])
        );
    }
    assert_eq!(matrix.get(dates.len(), 0), None);
    assert_eq!(matrix.get(0, targets.len()), None);
    assert_eq!(matrix.date_states(dates.len()), None);

    // The checked constructor accepts exactly the flat shape and rejects a
    // mismatched one.
    assert_eq!(
        SystemBatch::new(flat.clone(), targets.len(), dates.len())
            .expect("valid shape")
            .as_slice(),
        flat.as_slice()
    );
    assert!(SystemBatch::new(flat, targets.len() + 1, dates.len()).is_none());
}

#[test]
fn moon_converts_to_the_cartesian_au_state() {
    let (Some(vsop), Some(top), Some(moon)) = (
        load_planetary(Theory::Vsop2013),
        load_planetary(Theory::Top2013),
        load_moon(),
    ) else {
        skip_or_fail("planetary containers or elp82b.octant not present");
        return;
    };
    let system = System::new()
        .with_planetary(&vsop)
        .with_planetary(&top)
        .with_moon(&moon);

    for &time in &dates() {
        let targets = [Target::moon()];
        let batch = system
            .states_batch_vec(&targets, &[time], Parallelism::Sequential)
            .expect("moon");
        let slot = batch.get(0, 0).expect("in range");
        assert!(slot.is_moon());
        assert_eq!(slot.units(), SystemUnits::ArcsecondsKilometres);

        let cartesian = slot.to_cartesian_au().expect("the Moon converts");
        let reference = moon.state_cartesian(time).expect("reference moon");
        let expected = State::new(
            Cartesian::new(
                reference.x_km / AU_KM,
                reference.y_km / AU_KM,
                reference.z_km / AU_KM,
            ),
            Cartesian::new(
                reference.vx_km_per_day / AU_KM,
                reference.vy_km_per_day / AU_KM,
                reference.vz_km_per_day / AU_KM,
            ),
        );
        for (actual, expected) in [
            (cartesian.position.x, expected.position.x),
            (cartesian.position.y, expected.position.y),
            (cartesian.position.z, expected.position.z),
            (cartesian.velocity.x, expected.velocity.x),
            (cartesian.velocity.y, expected.velocity.y),
            (cartesian.velocity.z, expected.velocity.z),
        ] {
            assert!(
                (actual - expected).abs() < 1e-12,
                "moon conversion at {}: {actual} != {expected}",
                time.to_jd()
            );
        }
        assert!(
            cartesian
                .position
                .to_array()
                .iter()
                .all(|value| value.is_finite())
        );
    }

    // A planetary slot is already Cartesian au and is returned unchanged.
    let targets = [Target::planet(Theory::Vsop2013, Body::Mars)];
    let time = dates()[0];
    let batch = system
        .states_batch_vec(&targets, &[time], Parallelism::Sequential)
        .expect("mars");
    let slot = batch.get(0, 0).expect("in range");
    assert_eq!(slot.units(), SystemUnits::AstronomicalUnits);
    assert_eq!(
        slot.to_cartesian_au(),
        Some(vsop.state(Body::Mars, time).expect("mars"))
    );
}

#[test]
fn sequential_mode_matches_auto() {
    let (Some(vsop), Some(top), Some(moon)) = (
        load_planetary(Theory::Vsop2013),
        load_planetary(Theory::Top2013),
        load_moon(),
    ) else {
        skip_or_fail("planetary containers or elp82b.octant not present");
        return;
    };
    let system = System::new()
        .with_planetary(&vsop)
        .with_planetary(&top)
        .with_moon(&moon);

    let targets = targets();
    let dates = dates();
    let sequential = system
        .states_batch_vec(&targets, &dates, Parallelism::Sequential)
        .expect("sequential");
    let auto = system
        .states_batch_vec(&targets, &dates, Parallelism::Auto)
        .expect("auto");
    assert_eq!(sequential.as_slice(), auto.as_slice());

    // `Sequential` is explicitly single-threaded and deterministic: the same
    // call twice returns bit-identical states.
    let again = system
        .states_batch_vec(&targets, &dates, Parallelism::Sequential)
        .expect("sequential again");
    assert_eq!(sequential.as_slice(), again.as_slice());
}

#[test]
fn planetary_parallel_batch_with_matches_scalar_states() {
    let Some(vsop) = load_planetary(Theory::Vsop2013) else {
        skip_or_fail("vsop2013.octant not present");
        return;
    };
    let dates: Vec<JulianDate<Tdb>> = (0..9)
        .map(|index| jd(2_451_545.0 + index as f64 * 23.0))
        .collect();
    let expected: Vec<_> = dates
        .iter()
        .map(|&time| vsop.state(Body::Mars, time).expect("scalar state"))
        .collect();
    let zero = octant::State::new(Cartesian::new(0.0, 0.0, 0.0), Cartesian::new(0.0, 0.0, 0.0));

    let mut parallel = vec![zero; dates.len()];
    vsop.state_batch_parallel(Body::Mars, &dates, &mut parallel)
        .expect("parallel batch");
    assert_eq!(parallel, expected);

    let mut workspace = Workspace::new();
    let mut with_workspace = vec![zero; dates.len()];
    vsop.state_batch_parallel_with(Body::Mars, &dates, &mut with_workspace, &mut workspace)
        .expect("parallel batch with workspace");
    assert_eq!(with_workspace, expected);

    let mut dense = vsop.clone();
    dense.set_strategy(Strategy::Dense);
    let mut dense_out = vec![zero; dates.len()];
    dense
        .state_batch_parallel_with(Body::Mars, &dates, &mut dense_out, &mut workspace)
        .expect("dense parallel batch");
    assert_eq!(dense_out, expected);
}

#[test]
fn batch_long_series_matches_individual_states() {
    let (Some(vsop), Some(top), Some(moon)) = (
        load_planetary(Theory::Vsop2013),
        load_planetary(Theory::Top2013),
        load_moon(),
    ) else {
        skip_or_fail("planetary containers or elp82b.octant not present");
        return;
    };
    let system = System::new()
        .with_planetary(&vsop)
        .with_planetary(&top)
        .with_moon(&moon);
    let targets = targets();

    // 4 dates is one complete four-date block; 5 and 9 add partial tails and
    // test the long-series dispatch across the threshold.
    for count in [4usize, 5, 9] {
        let dates: Vec<JulianDate<Tdb>> = (0..count)
            .map(|index| jd(2_451_545.0 + index as f64 * 17.0))
            .collect();
        let expected = reference(&targets, &dates, &vsop, &top, &moon);
        for mode in [
            Parallelism::Auto,
            Parallelism::Sequential,
            Parallelism::Dates,
            Parallelism::Targets,
            Parallelism::Both,
        ] {
            let mut out = vec![sentinel(); targets.len() * dates.len()];
            system
                .states_batch(&targets, &dates, &mut out, mode)
                .unwrap_or_else(|error| panic!("{count} dates {mode:?} failed: {error}"));
            assert_eq!(out, expected, "{count} dates mode {mode:?}");
        }
    }
}

#[test]
fn batch_long_series_handles_repeated_and_interleaved_targets() {
    let (Some(vsop), Some(top), Some(moon)) = (
        load_planetary(Theory::Vsop2013),
        load_planetary(Theory::Top2013),
        load_moon(),
    ) else {
        skip_or_fail("planetary containers or elp82b.octant not present");
        return;
    };
    let system = System::new()
        .with_planetary(&vsop)
        .with_planetary(&top)
        .with_moon(&moon);
    let targets = [
        Target::planet(Theory::Vsop2013, Body::Mars),
        Target::moon(),
        Target::planet(Theory::Top2013, Body::Neptune),
        Target::planet(Theory::Vsop2013, Body::Mars),
        Target::planet(Theory::Top2013, Body::Uranus),
        Target::moon(),
    ];
    let dates: Vec<JulianDate<Tdb>> = (0..7)
        .map(|index| jd(2_451_545.0 + index as f64 * 11.0))
        .collect();
    let expected = reference(&targets, &dates, &vsop, &top, &moon);
    for mode in [
        Parallelism::Auto,
        Parallelism::Sequential,
        Parallelism::Dates,
        Parallelism::Targets,
        Parallelism::Both,
    ] {
        let mut out = vec![sentinel(); targets.len() * dates.len()];
        system
            .states_batch(&targets, &dates, &mut out, mode)
            .unwrap_or_else(|error| panic!("mode {mode:?} failed: {error}"));
        assert_eq!(out, expected, "mode {mode:?}");
    }
}

#[test]
fn batch_long_series_validation_errors_leave_output_untouched() {
    let Some(vsop) = load_planetary(Theory::Vsop2013) else {
        skip_or_fail("vsop2013.octant not present");
        return;
    };
    let Some(moon) = load_moon() else {
        skip_or_fail("elp82b.octant not present");
        return;
    };
    let system = System::new().with_planetary(&vsop).with_moon(&moon);
    let targets = [
        Target::planet(Theory::Vsop2013, Body::Mars),
        Target::planet(Theory::Vsop2013, Body::Emb),
        Target::moon(),
    ];
    let (start, _) = vsop.validity(Body::Mars).expect("Mars is in VSOP2013");
    let mut dates: Vec<JulianDate<Tdb>> = (0..4)
        .map(|index| jd(2_451_545.0 + index as f64 * 7.0))
        .collect();
    dates.push(jd(start - 1.0));
    for mode in [
        Parallelism::Auto,
        Parallelism::Sequential,
        Parallelism::Dates,
        Parallelism::Targets,
        Parallelism::Both,
    ] {
        let mut out = vec![sentinel(); targets.len() * dates.len()];
        match system.states_batch(&targets, &dates, &mut out, mode) {
            Err(SystemError::OutOfRange { target, .. }) => assert_eq!(target, targets[0]),
            other => panic!("mode {mode:?}: expected OutOfRange, got {other:?}"),
        }
        assert!(
            out.iter().all(|slot| *slot == sentinel()),
            "mode {mode:?} wrote output before validation failed"
        );
    }
}
