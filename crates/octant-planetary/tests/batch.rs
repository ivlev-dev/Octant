//! Batch evaluation: length checks, date-major matrices, validation order.

mod support;

use octant_core::{Cartesian, JulianDate, State, Tdb};
use octant_planetary::{Body, EvalError, PARALLEL_MIN_DATES, Planetary};

fn jd(value: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(value).expect("finite date")
}

fn zero() -> State<Cartesian> {
    State::new(Cartesian::new(0.0, 0.0, 0.0), Cartesian::new(0.0, 0.0, 0.0))
}

fn dataset() -> Planetary<'static> {
    let bytes: &'static [u8] =
        Box::leak(support::all_bodies(7, &[1, 2, 4, 5, 6, 7, 8, 9, 11]).into_boxed_slice());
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
