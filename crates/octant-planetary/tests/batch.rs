//! Batch evaluation: length checks, date-major matrices, validation order.

mod support;

use octant_core::{Cartesian, JulianDate, State, Tdb};
#[cfg(feature = "parallel")]
use octant_planetary::PARALLEL_MIN_DATES;
use octant_planetary::{Body, EvalError, Planetary, Workspace};

fn jd(value: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(value).expect("finite date")
}

fn zero() -> State<Cartesian> {
    State::new(Cartesian::new(0.0, 0.0, 0.0), Cartesian::new(0.0, 0.0, 0.0))
}

/// A state no evaluation can produce, so "`out` was not touched" is checkable.
fn sentinel() -> State<Cartesian> {
    State::new(
        Cartesian::new(-1.0e100, -2.0e100, -3.0e100),
        Cartesian::new(-4.0e100, -5.0e100, -6.0e100),
    )
}

/// Asserts that every slot still holds [`sentinel`] bit for bit.
fn assert_untouched(out: &[State<Cartesian>]) {
    let expected = sentinel();
    for (index, slot) in out.iter().enumerate() {
        for (name, actual, reference) in [
            ("x", slot.position.x, expected.position.x),
            ("y", slot.position.y, expected.position.y),
            ("z", slot.position.z, expected.position.z),
            ("vx", slot.velocity.x, expected.velocity.x),
            ("vy", slot.velocity.y, expected.velocity.y),
            ("vz", slot.velocity.z, expected.velocity.z),
        ] {
            assert_eq!(
                actual.to_bits(),
                reference.to_bits(),
                "slot {index} {name} was modified"
            );
        }
    }
}

fn dataset() -> Planetary<'static> {
    let bytes: &'static [u8] =
        Box::leak(support::all_bodies(7, &[1, 2, 4, 5, 6, 7, 8, 9, 11]).into_boxed_slice());
    Planetary::from_bytes(bytes).expect("parse")
}

/// Mercury, Mars and Jupiter, each with its own semi-major axis and its own
/// mean-longitude rate, so a swapped or duplicated slot cannot pass a
/// comparison by accident.
fn mixed_dataset() -> Planetary<'static> {
    let (theory_id, arg_set_id, param_set_id) = support::vsop2013();
    let (start, end) = support::window();
    let mut sections = Vec::new();
    for (body_id, axis, rate) in [(1_u16, 0.39_f64, 0.7_f64), (4, 1.52, 1.9), (5, 5.20, 3.4)] {
        let mut body = support::orbit(body_id, start, end);
        body[0].terms[0].c = axis; // coordinate 1: a, au
        body[1].terms[0].phase1 = rate; // coordinate 2: l, rad per millennium
        sections.extend(body);
    }
    let bytes: &'static [u8] = Box::leak(
        support::build(theory_id, arg_set_id, param_set_id, &sections).into_boxed_slice(),
    );
    Planetary::from_bytes(bytes).expect("parse")
}

#[test]
fn batch_requires_matching_lengths() {
    let dataset = dataset();
    let times = [jd(2_451_545.0), jd(2_451_546.0)];
    let mut out = [zero()];
    match dataset.state_batch(Body::Mercury, &times, &mut out) {
        Err(EvalError::LengthMismatch { expected, found }) => {
            assert_eq!(expected, 2);
            assert_eq!(found, 1);
        }
        other => panic!("expected LengthMismatch, got {other:?}"),
    }
}

#[test]
fn batch_writes_one_state_per_date() {
    let dataset = dataset();
    let times: Vec<JulianDate<Tdb>> = (0..8)
        .map(|index| jd(2_411_545.0 + index as f64 * 4000.0))
        .collect();
    let mut out = vec![zero(); times.len()];
    dataset
        .state_batch(Body::Mars, &times, &mut out)
        .expect("batch");
    for (index, state) in out.iter().enumerate() {
        let expected = dataset.state(Body::Mars, times[index]).expect("state");
        assert_eq!(state.position.x.to_bits(), expected.position.x.to_bits());
    }
    // The whole batch is repeatable.
    let mut again = vec![zero(); times.len()];
    dataset
        .state_batch(Body::Mars, &times, &mut again)
        .expect("batch");
    for (left, right) in out.iter().zip(again.iter()) {
        assert_eq!(left.position.x.to_bits(), right.position.x.to_bits());
    }
}

#[test]
fn batch_validates_before_writing() {
    let dataset = dataset();
    let times = [jd(2_411_545.0), jd(1.0)]; // second date is far outside
    let mut out = vec![zero(); times.len()];
    let before = out[0].position.x.to_bits();
    match dataset.state_batch(Body::Mercury, &times, &mut out) {
        Err(EvalError::OutOfRange { .. }) => {}
        other => panic!("expected OutOfRange, got {other:?}"),
    }
    assert_eq!(out[0].position.x.to_bits(), before, "output was modified");
}

#[test]
fn matrix_is_date_major() {
    let dataset = dataset();
    let bodies = dataset.bodies();
    let times = [jd(2_451_545.0), jd(2_451_546.0), jd(2_451_547.0)];
    let mut out = vec![zero(); times.len() * bodies.len()];
    dataset.states_batch(&times, &mut out).expect("matrix");
    for (date, &time) in times.iter().enumerate() {
        for (index, &body) in bodies.iter().enumerate() {
            let expected = dataset.state(body, time).expect("state");
            let slot = &out[date * bodies.len() + index];
            assert_eq!(slot.position.y.to_bits(), expected.position.y.to_bits());
        }
    }
}

#[test]
fn matrix_length_is_checked() {
    let dataset = dataset();
    let times = [jd(2_451_545.0)];
    let mut too_short = vec![zero(); 1];
    match dataset.states_batch(&times, &mut too_short) {
        Err(EvalError::LengthMismatch { expected, found }) => {
            assert_eq!(expected, dataset.bodies().len());
            assert_eq!(found, 1);
        }
        other => panic!("expected LengthMismatch, got {other:?}"),
    }
}

#[cfg(feature = "parallel")]
#[test]
fn parallel_batch_matches_the_sequential_one() {
    let dataset = dataset();
    let count = PARALLEL_MIN_DATES + 3;
    let times: Vec<JulianDate<Tdb>> = (0..count)
        .map(|index| jd(2_411_545.0 + index as f64 * 40.0))
        .collect();
    let mut sequential = vec![zero(); count];
    // The same call is sequential below `PARALLEL_MIN_DATES`; compare against a
    // per-date loop instead.
    for (index, &time) in times.iter().enumerate() {
        sequential[index] = dataset.state(Body::Jupiter, time).expect("state");
    }
    let mut batch = vec![zero(); count];
    dataset
        .state_batch(Body::Jupiter, &times, &mut batch)
        .expect("batch");
    for (left, right) in sequential.iter().zip(batch.iter()) {
        assert_eq!(left.position.x.to_bits(), right.position.x.to_bits());
    }
}

#[cfg(feature = "parallel")]
#[test]
fn parallel_matrix_matches_the_sequential_one() {
    let dataset = dataset();
    let bodies = dataset.bodies();
    let count = PARALLEL_MIN_DATES + 5;
    let times: Vec<JulianDate<Tdb>> = (0..count)
        .map(|index| jd(2_411_545.0 + index as f64 * 40.0))
        .collect();

    let mut expected = vec![zero(); count * bodies.len()];
    for (date, &time) in times.iter().enumerate() {
        for (index, &body) in bodies.iter().enumerate() {
            expected[date * bodies.len() + index] = dataset.state(body, time).expect("state");
        }
    }

    let mut batch = vec![zero(); count * bodies.len()];
    dataset.states_batch(&times, &mut batch).expect("matrix");
    for (left, right) in expected.iter().zip(batch.iter()) {
        assert_eq!(left.position.x.to_bits(), right.position.x.to_bits());
        assert_eq!(left.velocity.z.to_bits(), right.velocity.z.to_bits());
    }
}

#[test]
fn unsupported_body_is_reported() {
    let bytes = support::all_bodies(9, &[5, 6, 7, 8, 11]);
    let dataset = Planetary::from_bytes(&bytes).expect("parse");
    match dataset.state(Body::Mercury, jd(2_451_545.0)) {
        Err(EvalError::UnsupportedBody { body_id }) => assert_eq!(body_id, Body::Mercury.id()),
        other => panic!("expected UnsupportedBody, got {other:?}"),
    }
    assert!(!dataset.has(Body::Mercury));
    assert!(dataset.has(Body::Pluto));
}

#[test]
fn subset_at_matches_the_individual_states() {
    let dataset = mixed_dataset();
    // Deliberately not the canonical order: the output follows `bodies`.
    let bodies = [Body::Jupiter, Body::Mercury];
    let time = jd(2_451_545.0);
    let mut out = vec![zero(); bodies.len()];
    dataset
        .states_for_bodies_at(&bodies, time, &mut out)
        .expect("subset");
    for (slot, &body) in out.iter().zip(&bodies) {
        let expected = dataset.state(body, time).expect("state");
        assert_eq!(slot.position.x.to_bits(), expected.position.x.to_bits());
        assert_eq!(slot.velocity.y.to_bits(), expected.velocity.y.to_bits());
    }
    assert_ne!(
        out[0].position.x.to_bits(),
        out[1].position.x.to_bits(),
        "the two bodies must be distinguishable"
    );
}

#[test]
fn subset_at_with_reuses_one_workspace_across_dates() {
    let dataset = mixed_dataset();
    let bodies = [Body::Jupiter, Body::Mercury];
    let times: Vec<JulianDate<Tdb>> = (0..4)
        .map(|index| jd(2_411_545.0 + f64::from(index) * 700.0))
        .collect();
    let mut workspace = Workspace::new();
    let mut block = vec![zero(); bodies.len()];
    for &time in &times {
        dataset
            .states_for_bodies_at_with(&bodies, time, &mut block, &mut workspace)
            .expect("subset with a caller-owned workspace");
        for (slot, &body) in block.iter().zip(&bodies) {
            let expected = dataset.state(body, time).expect("state");
            assert_eq!(slot.position.x.to_bits(), expected.position.x.to_bits());
            assert_eq!(slot.position.z.to_bits(), expected.position.z.to_bits());
            assert_eq!(slot.velocity.z.to_bits(), expected.velocity.z.to_bits());
        }
    }
    assert!(
        workspace.capacity() > 0,
        "the reused workspace must be sized after the first date"
    );
}

#[test]
fn subset_at_requires_matching_lengths() {
    let dataset = mixed_dataset();
    let bodies = [Body::Mercury, Body::Mars];
    let mut out = [sentinel()];
    match dataset.states_for_bodies_at(&bodies, jd(2_451_545.0), &mut out) {
        Err(EvalError::LengthMismatch { expected, found }) => {
            assert_eq!(expected, 2);
            assert_eq!(found, 1);
        }
        other => panic!("expected LengthMismatch, got {other:?}"),
    }
    assert_untouched(&out);
}

#[test]
fn subset_at_rejects_an_unsupported_body_before_writing() {
    let dataset = mixed_dataset();
    let bodies = [Body::Mars, Body::Pluto];
    let mut out = vec![sentinel(); bodies.len()];
    match dataset.states_for_bodies_at(&bodies, jd(2_451_545.0), &mut out) {
        Err(EvalError::UnsupportedBody { body_id }) => assert_eq!(body_id, Body::Pluto.id()),
        other => panic!("expected UnsupportedBody, got {other:?}"),
    }
    assert_untouched(&out);
}

#[test]
fn subset_at_validates_the_date_before_writing() {
    let dataset = mixed_dataset();
    let bodies = [Body::Mercury, Body::Mars];
    let mut out = vec![sentinel(); bodies.len()];
    match dataset.states_for_bodies_at(&bodies, jd(1.0), &mut out) {
        Err(EvalError::OutOfRange { body_id, .. }) => assert_eq!(body_id, Body::Mercury.id()),
        other => panic!("expected OutOfRange, got {other:?}"),
    }
    assert_untouched(&out);
}

#[test]
fn subset_matrix_is_date_major() {
    let dataset = mixed_dataset();
    let bodies = [Body::Mars, Body::Jupiter];
    let times: Vec<JulianDate<Tdb>> = (0..4)
        .map(|index| jd(2_411_545.0 + f64::from(index) * 900.0))
        .collect();
    let mut out = vec![zero(); times.len() * bodies.len()];
    dataset
        .states_for_bodies_batch(&bodies, &times, &mut out)
        .expect("matrix");
    for (date, &time) in times.iter().enumerate() {
        for (index, &body) in bodies.iter().enumerate() {
            let expected = dataset.state(body, time).expect("state");
            let slot = &out[date * bodies.len() + index];
            assert_eq!(slot.position.x.to_bits(), expected.position.x.to_bits());
            assert_eq!(slot.position.z.to_bits(), expected.position.z.to_bits());
            assert_eq!(slot.velocity.z.to_bits(), expected.velocity.z.to_bits());
        }
    }
    // Neighbouring slots of one date belong to different bodies.
    assert_ne!(out[0].position.x.to_bits(), out[1].position.x.to_bits());
}

#[test]
fn subset_matrix_matches_the_single_date_blocks() {
    let dataset = mixed_dataset();
    let bodies = [Body::Jupiter, Body::Mars, Body::Mercury];
    let times: Vec<JulianDate<Tdb>> = (0..3)
        .map(|index| jd(2_451_545.0 + f64::from(index) * 365.0))
        .collect();
    let mut matrix = vec![zero(); times.len() * bodies.len()];
    dataset
        .states_for_bodies_batch(&bodies, &times, &mut matrix)
        .expect("matrix");
    for (date, &time) in times.iter().enumerate() {
        let mut block = vec![zero(); bodies.len()];
        dataset
            .states_for_bodies_at(&bodies, time, &mut block)
            .expect("subset");
        for (expected, actual) in block
            .iter()
            .zip(&matrix[date * bodies.len()..][..bodies.len()])
        {
            assert_eq!(actual.position.y.to_bits(), expected.position.y.to_bits());
            assert_eq!(actual.velocity.x.to_bits(), expected.velocity.x.to_bits());
        }
    }
}

#[test]
fn every_body_matches_states_batch() {
    let dataset = dataset();
    let bodies = dataset.bodies();
    let times: Vec<JulianDate<Tdb>> = (0..4)
        .map(|index| jd(2_411_545.0 + f64::from(index) * 4_000.0))
        .collect();

    let mut all = vec![zero(); times.len() * bodies.len()];
    dataset.states_batch(&times, &mut all).expect("all bodies");

    let mut subset = vec![zero(); times.len() * bodies.len()];
    dataset
        .states_for_bodies_batch(&bodies, &times, &mut subset)
        .expect("subset");

    for (left, right) in all.iter().zip(&subset) {
        assert_eq!(left.position.x.to_bits(), right.position.x.to_bits());
        assert_eq!(left.velocity.z.to_bits(), right.velocity.z.to_bits());
    }
}

#[test]
fn subset_matrix_length_is_checked() {
    let dataset = mixed_dataset();
    let bodies = [Body::Mercury, Body::Mars];
    let times = [jd(2_451_545.0)];
    let mut too_short = vec![sentinel(); bodies.len() - 1];
    match dataset.states_for_bodies_batch(&bodies, &times, &mut too_short) {
        Err(EvalError::LengthMismatch { expected, found }) => {
            assert_eq!(expected, bodies.len());
            assert_eq!(found, bodies.len() - 1);
        }
        other => panic!("expected LengthMismatch, got {other:?}"),
    }
    assert_untouched(&too_short);
}

#[test]
fn subset_matrix_validates_every_pair_before_writing() {
    let dataset = mixed_dataset();
    let bodies = [Body::Mercury, Body::Mars];
    let times = [jd(2_451_545.0), jd(2_451_546.0), jd(1.0)]; // last date is outside
    let mut out = vec![sentinel(); times.len() * bodies.len()];
    match dataset.states_for_bodies_batch(&bodies, &times, &mut out) {
        Err(EvalError::OutOfRange { body_id, .. }) => assert_eq!(body_id, Body::Mercury.id()),
        other => panic!("expected OutOfRange, got {other:?}"),
    }
    assert_untouched(&out);

    let mut mismatched = vec![sentinel(); times.len() * bodies.len()];
    match dataset.states_for_bodies_batch(&[Body::Mercury, Body::Pluto], &times, &mut mismatched) {
        Err(EvalError::UnsupportedBody { body_id }) => assert_eq!(body_id, Body::Pluto.id()),
        other => panic!("expected UnsupportedBody, got {other:?}"),
    }
    assert_untouched(&mismatched);
}

#[test]
fn subset_matrix_handles_empty_inputs() {
    let dataset = mixed_dataset();
    let time = jd(2_451_545.0);
    let mut out: [State<Cartesian>; 0] = [];
    dataset
        .states_for_bodies_at(&[], time, &mut out)
        .expect("no bodies");
    dataset
        .states_for_bodies_batch(&[], &[time], &mut out)
        .expect("no bodies, one date");
    dataset
        .states_for_bodies_batch(&[Body::Mars], &[], &mut out)
        .expect("one body, no dates");
    dataset.states_batch(&[], &mut out).expect("empty matrix");
}

#[cfg(feature = "parallel")]
#[test]
fn parallel_subset_matrix_matches_the_sequential_one() {
    let dataset = mixed_dataset();
    let bodies = [Body::Mars, Body::Jupiter];
    let count = PARALLEL_MIN_DATES + 5;
    let times: Vec<JulianDate<Tdb>> = (0..count)
        .map(|index| jd(2_411_545.0 + index as f64 * 40.0))
        .collect();

    // `states_for_bodies_at` is always sequential, so it is the reference.
    let mut expected = vec![zero(); count * bodies.len()];
    for (date, &time) in times.iter().enumerate() {
        let mut block = vec![zero(); bodies.len()];
        dataset
            .states_for_bodies_at(&bodies, time, &mut block)
            .expect("subset");
        expected[date * bodies.len()..][..bodies.len()].copy_from_slice(&block);
    }

    let mut batch = vec![zero(); count * bodies.len()];
    dataset
        .states_for_bodies_batch(&bodies, &times, &mut batch)
        .expect("matrix");
    for (left, right) in expected.iter().zip(&batch) {
        assert_eq!(left.position.x.to_bits(), right.position.x.to_bits());
        assert_eq!(left.velocity.z.to_bits(), right.velocity.z.to_bits());
    }
}

#[test]
fn blocked_batches_match_individual_states_including_tails_and_repeats() {
    let dataset = mixed_dataset();
    let bodies = [Body::Jupiter, Body::Mercury, Body::Jupiter, Body::Mars];
    let times: Vec<JulianDate<Tdb>> = (0..9)
        .map(|index| jd(2_411_545.0 + f64::from(index) * 700.0))
        .collect();

    // Single body over blocks of 4 plus a tail.
    let mut single = vec![zero(); times.len()];
    dataset
        .state_batch(Body::Mercury, &times, &mut single)
        .expect("single body batch");
    for (slot, &time) in single.iter().zip(&times) {
        let expected = dataset.state(Body::Mercury, time).expect("state");
        assert_eq!(slot.position.x.to_bits(), expected.position.x.to_bits());
        assert_eq!(slot.velocity.z.to_bits(), expected.velocity.z.to_bits());
    }

    // Date-major matrix with repeated bodies, blocks of 4 plus a tail.
    let mut matrix = vec![zero(); times.len() * bodies.len()];
    dataset
        .states_for_bodies_batch(&bodies, &times, &mut matrix)
        .expect("matrix");
    for (date, &time) in times.iter().enumerate() {
        for (index, &body) in bodies.iter().enumerate() {
            let expected = dataset.state(body, time).expect("state");
            let slot = &matrix[date * bodies.len() + index];
            assert_eq!(slot.position.x.to_bits(), expected.position.x.to_bits());
            assert_eq!(slot.velocity.y.to_bits(), expected.velocity.y.to_bits());
        }
    }

    // The same matrix through the all-bodies entry point must agree bitwise.
    let all_bodies = dataset.bodies();
    let mut all = vec![zero(); times.len() * all_bodies.len()];
    dataset.states_batch(&times, &mut all).expect("all bodies");
    for (date, &time) in times.iter().enumerate() {
        for (index, &body) in all_bodies.iter().enumerate() {
            let expected = dataset.state(body, time).expect("state");
            assert_eq!(
                all[date * all_bodies.len() + index].position.x.to_bits(),
                expected.position.x.to_bits()
            );
        }
    }
}
