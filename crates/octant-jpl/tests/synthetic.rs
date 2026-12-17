//! Synthetic schema-7 containers: Chebyshev accuracy, velocity modes, derived
//! states, coverage, batches, errors and hostile bytes.

mod support;

use octant_core::{AU_KM, Cartesian, JD_J2000, JulianDate, State, Tdb};
use octant_data::DataError;
use octant_jpl::{Body, Ephemeris, EvalError};
use support::{TestGroup, TestRecord, build_container, et_to_jd, jd_to_et};

fn constant(value: f64) -> [Vec<f64>; 3] {
    [vec![value], vec![0.0], vec![0.0]]
}

#[test]
fn chebyshev_position_and_derivative_velocity() {
    let record = TestRecord::position(
        0.0,
        1000.0,
        [
            vec![1.0, 2.0, 3.0],
            vec![0.0, 1.0, 0.0],
            vec![5.0, 0.0, 0.0],
        ],
    );
    let bytes = build_container(&[TestGroup::new(1, 0, 1, 0, vec![record])]);
    support::assert_valid(&bytes);
    let ephemeris = Ephemeris::from_bytes(&bytes).expect("valid container");
    assert_eq!(ephemeris.segment_count(), 1);

    let at_zero = ephemeris.state_km_et(Body::MercuryBarycenter, 0.0).unwrap();
    assert!((at_zero.position.x - (-2.0)).abs() < 1e-12);
    assert!((at_zero.position.y).abs() < 1e-12);
    assert_eq!(at_zero.position.z, 5.0);
    assert!((at_zero.velocity.x - 0.002).abs() < 1e-12);
    assert!((at_zero.velocity.y - 0.001).abs() < 1e-12);
    assert_eq!(at_zero.velocity.z, 0.0);

    // x = (1500 - 0) / 1000 = 0.5.
    let at_half = ephemeris
        .state_km_et(Body::MercuryBarycenter, 500.0)
        .unwrap();
    assert!((at_half.position.x - 0.5).abs() < 1e-12);
    assert!((at_half.position.y - 0.5).abs() < 1e-12);
    assert!((at_half.velocity.x - 0.008).abs() < 1e-12);
    assert!((at_half.velocity.y - 0.001).abs() < 1e-12);

    // AU / AU-day conversion matches the km state.
    let au = ephemeris.state_et(Body::MercuryBarycenter, 500.0).unwrap();
    assert!((au.position.x - 0.5 / AU_KM).abs() < 1e-15);
    assert!((au.velocity.x - 0.008 * 86_400.0 / AU_KM).abs() < 1e-15);

    // JulianDate<Tdb> path agrees with state_et through JD conversion.
    let jd = JulianDate::<Tdb>::from_jd(et_to_jd(500.0)).unwrap();
    let by_jd = ephemeris.state(Body::MercuryBarycenter, jd).unwrap();
    assert!((by_jd.position.x - au.position.x).abs() < 1e-13);
}

#[test]
fn stored_velocity_is_used_verbatim() {
    let record = TestRecord::position_velocity(
        100.0,
        50.0,
        [vec![3.0, 4.0], vec![2.0, 0.0], vec![1.0, 0.0]],
        [vec![-7.0, 0.5], vec![9.0, 0.0], vec![-1.0, 0.0]],
    );
    let bytes = build_container(&[TestGroup::new(1, 0, 1, 0, vec![record])]);
    support::assert_valid(&bytes);
    let ephemeris = Ephemeris::from_bytes(&bytes).unwrap();
    let state = ephemeris
        .state_km_et(Body::MercuryBarycenter, 100.0)
        .unwrap();
    assert_eq!(state.position.x, 3.0);
    assert_eq!(state.velocity.x, -7.0);
    assert_eq!(state.velocity.y, 9.0);
    assert_eq!(state.velocity.z, -1.0);
    let bank = ephemeris.bank(1, 0).unwrap();
    assert!(bank.record(0).unwrap().has_stored_velocity());
    assert_eq!(bank.record(0).unwrap().velocity_coefficients(), 2);
}

#[test]
fn adjacent_records_pick_earlier_at_shared_boundary() {
    let first = TestRecord::position(-500.0, 500.0, constant(1.0));
    let second = TestRecord::position(500.0, 500.0, constant(2.0));
    let bytes = build_container(&[TestGroup::new(1, 0, 1, 0, vec![first, second])]);
    support::assert_valid(&bytes);
    let ephemeris = Ephemeris::from_bytes(&bytes).unwrap();
    let bank = ephemeris.bank(1, 0).unwrap();
    assert_eq!(bank.len(), 2);
    assert_eq!(bank.find(-1000.0).unwrap().start_seconds(), -1000.0);
    assert_eq!(bank.find(0.0).unwrap().midpoint(), -500.0);
    assert_eq!(bank.find(1000.0).unwrap().midpoint(), 500.0);
    assert!(bank.find(1000.0001).is_none());
    assert_eq!(
        ephemeris
            .state_km_et(Body::MercuryBarycenter, 0.0)
            .unwrap()
            .position
            .x,
        1.0
    );
    assert_eq!(
        ephemeris
            .state_km_et(Body::MercuryBarycenter, 1.0)
            .unwrap()
            .position
            .x,
        2.0
    );
}

#[test]
fn derived_barycentric_heliocentric_and_geocentric_states() {
    let make = |body_id, series, target, center, x| {
        TestGroup::new(
            body_id,
            series,
            target,
            center,
            vec![TestRecord::position(
                0.0,
                1000.0,
                [vec![x], vec![0.0], vec![0.0]],
            )],
        )
    };
    let groups = vec![
        TestGroup::new(
            1,
            0,
            1,
            0,
            vec![TestRecord::position_velocity(
                0.0,
                1000.0,
                [vec![1.0], vec![0.0], vec![0.0]],
                [vec![0.1], vec![0.0], vec![0.0]],
            )],
        ),
        make(1, 1, 199, 1, 0.5),
        TestGroup::new(
            3,
            0,
            399,
            3,
            vec![TestRecord::position(
                0.0,
                1000.0,
                [vec![0.25], vec![0.0], vec![0.0]],
            )],
        ),
        TestGroup::new(
            9,
            0,
            3,
            0,
            vec![TestRecord::position(
                0.0,
                1000.0,
                [vec![10.0], vec![0.0], vec![0.0]],
            )],
        ),
        TestGroup::new(
            10,
            0,
            10,
            0,
            vec![TestRecord::position(
                0.0,
                1000.0,
                [vec![0.01], vec![0.0], vec![0.0]],
            )],
        ),
        TestGroup::new(
            12,
            0,
            301,
            3,
            vec![TestRecord::position(
                0.0,
                1000.0,
                [vec![0.125], vec![0.5], vec![0.0]],
            )],
        ),
    ];
    let bytes = build_container(&groups);
    support::assert_valid(&bytes);
    let ephemeris = Ephemeris::from_bytes(&bytes).unwrap();
    let time = JulianDate::<Tdb>::J2000;

    let mercury = ephemeris.state_km(Body::Mercury, time).unwrap();
    assert!((mercury.position.x - 1.5).abs() < 1e-12);
    assert!((mercury.velocity.x - 0.1).abs() < 1e-12);
    let bary = ephemeris.state_km(Body::MercuryBarycenter, time).unwrap();
    assert_eq!(bary.position.x, 1.0);
    let emb = ephemeris.state_km(Body::Emb, time).unwrap();
    assert_eq!(emb.position.x, 10.0);
    let earth = ephemeris.state_km(Body::Earth, time).unwrap();
    assert!((earth.position.x - 10.25).abs() < 1e-12);
    let moon = ephemeris.state_km(Body::Moon, time).unwrap();
    assert!((moon.position.x - 10.125).abs() < 1e-12);
    assert!((moon.position.y - 0.5).abs() < 1e-12);

    let helio = ephemeris.state_helio_km(Body::Mercury, time).unwrap();
    assert!((helio.position.x - 1.49).abs() < 1e-12);
    let geo_moon = ephemeris.state_geo_km(Body::Moon, time).unwrap();
    assert!((geo_moon.position.x - (-0.125)).abs() < 1e-12);
    assert!((geo_moon.position.y - 0.5).abs() < 1e-12);
    let geo_sun = ephemeris.state_geo_km(Body::Sun, time).unwrap();
    assert!((geo_sun.position.x - (-10.24)).abs() < 1e-12);
    assert_eq!(
        ephemeris
            .state_geo_km(Body::Earth, time)
            .unwrap()
            .position
            .x,
        0.0
    );
    assert_eq!(
        ephemeris
            .state_helio_km(Body::Sun, time)
            .unwrap()
            .position
            .x,
        0.0
    );

    assert_eq!(
        ephemeris.coverage(Body::Mercury),
        Some((et_to_jd(-1000.0), et_to_jd(1000.0)))
    );
    assert_eq!(
        ephemeris.validity(),
        Some((et_to_jd(-1000.0), et_to_jd(1000.0)))
    );
    let segments: Vec<_> = ephemeris.segments().collect();
    assert_eq!(segments.len(), 6);
    assert_eq!(segments[0].target, 1);
    assert_eq!(segments[1].target, 199);
}

#[test]
fn missing_segments_are_reported() {
    let bytes = build_container(&[TestGroup::new(
        1,
        0,
        1,
        0,
        vec![TestRecord::position(0.0, 100.0, constant(1.5))],
    )]);
    let ephemeris = Ephemeris::from_bytes(&bytes).unwrap();
    assert_eq!(
        ephemeris.state_helio_km(Body::Mercury, JulianDate::J2000),
        Err(EvalError::MissingSegment {
            target: 10,
            center: 0,
            body_id: 1
        })
    );
    assert_eq!(
        ephemeris.state_km(Body::Earth, JulianDate::J2000),
        Err(EvalError::MissingSegment {
            target: 3,
            center: 0,
            body_id: 3
        })
    );
    assert_eq!(ephemeris.coverage(Body::Earth), None);
}

#[test]
fn out_of_range_includes_bounds_and_no_extrapolation() {
    let bytes = build_container(&[TestGroup::new(
        1,
        0,
        1,
        0,
        vec![TestRecord::position(0.0, 1000.0, constant(1.0))],
    )]);
    let ephemeris = Ephemeris::from_bytes(&bytes).unwrap();
    assert!(
        ephemeris
            .state_km_et(Body::MercuryBarycenter, 1000.0)
            .is_ok()
    );
    assert!(
        ephemeris
            .state_km_et(Body::MercuryBarycenter, -1000.0)
            .is_ok()
    );
    let error = ephemeris
        .state_km_et(Body::MercuryBarycenter, 1000.001)
        .unwrap_err();
    match error {
        EvalError::OutOfRange {
            body_id,
            start_jd,
            end_jd,
            jd,
        } => {
            assert_eq!(body_id, 1);
            assert_eq!(start_jd.to_bits(), et_to_jd(-1000.0).to_bits());
            assert_eq!(end_jd.to_bits(), et_to_jd(1000.0).to_bits());
            assert!((jd - et_to_jd(1000.001)).abs() < 1e-9);
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(
        ephemeris.state_km_et(Body::MercuryBarycenter, f64::NAN),
        Err(EvalError::NonFiniteTime)
    );
    assert_eq!(
        ephemeris.state_km(
            Body::MercuryBarycenter,
            JulianDate::<Tdb>::from_jd_unchecked(f64::NAN)
        ),
        Err(EvalError::NonFiniteTime)
    );
}

#[test]
fn batch_is_validated_before_writing() {
    let bytes = build_container(&[TestGroup::new(
        1,
        0,
        1,
        0,
        vec![TestRecord::position(0.0, 1000.0, constant(2.0))],
    )]);
    let ephemeris = Ephemeris::from_bytes(&bytes).unwrap();
    let good = [
        JulianDate::<Tdb>::J2000,
        JulianDate::<Tdb>::from_jd(JD_J2000 + 0.5 / 86_400.0).unwrap(),
    ];
    let mut out = [State::new(Cartesian::new(0.0, 0.0, 0.0), Cartesian::new(0.0, 0.0, 0.0)); 2];
    ephemeris
        .states_into(Body::MercuryBarycenter, &good, &mut out)
        .unwrap();
    assert!((out[0].position.x - 2.0 / AU_KM).abs() < 1e-15);
    assert!((out[1].position.x - 2.0 / AU_KM).abs() < 1e-15);

    let wrong = [State::new(Cartesian::new(0.0, 0.0, 0.0), Cartesian::new(0.0, 0.0, 0.0)); 1];
    let mut wrong = wrong;
    assert_eq!(
        ephemeris.state_batch(Body::MercuryBarycenter, &good, &mut wrong),
        Err(EvalError::LengthMismatch {
            expected: 2,
            found: 1
        })
    );
    let bad = [
        JulianDate::<Tdb>::J2000,
        JulianDate::<Tdb>::from_jd(JD_J2000 + 1.0).unwrap(),
    ];
    let mut untouched =
        [State::new(Cartesian::new(9.0, 9.0, 9.0), Cartesian::new(9.0, 9.0, 9.0)); 2];
    assert!(matches!(
        ephemeris.state_batch(Body::MercuryBarycenter, &bad, &mut untouched),
        Err(EvalError::OutOfRange { .. })
    ));
    assert_eq!(untouched[0].position.x, 9.0);
    let nan = [JulianDate::<Tdb>::from_jd_unchecked(f64::INFINITY)];
    let mut one = [State::new(Cartesian::new(9.0, 9.0, 9.0), Cartesian::new(9.0, 9.0, 9.0)); 1];
    assert_eq!(
        ephemeris.state_batch(Body::MercuryBarycenter, &nan, &mut one),
        Err(EvalError::NonFiniteTime)
    );
    assert_eq!(one[0].position.x, 9.0);
}

#[test]
fn corrupted_or_truncated_bytes_return_errors() {
    let bytes = build_container(&[TestGroup::new(
        1,
        0,
        1,
        0,
        vec![TestRecord::position(0.0, 1000.0, constant(1.0))],
    )]);
    assert!(matches!(
        Ephemeris::from_bytes(&[]),
        Err(DataError::Truncated { .. })
    ));
    for cut in [1, 127, 129, bytes.len() / 2, bytes.len() - 1] {
        assert!(Ephemeris::from_bytes(&bytes[..cut]).is_err());
    }
    let mut wrong_theory = bytes.clone();
    wrong_theory[20..22].copy_from_slice(&1_u16.to_le_bytes());
    assert!(matches!(
        Ephemeris::from_bytes(&wrong_theory),
        Err(DataError::MissingTheory { .. })
    ));
    let mut bad_checksum = bytes.clone();
    bad_checksum[56] ^= 0x01;
    assert!(matches!(
        Ephemeris::from_bytes(&bad_checksum),
        Err(DataError::ChecksumMismatch { .. })
    ));
}

#[test]
fn validity_is_union_hull_and_bank_views_are_zero_copy() {
    let bytes = build_container(&[
        TestGroup::new(
            1,
            0,
            1,
            0,
            vec![TestRecord::position(-1000.0, 500.0, constant(1.0))],
        ),
        TestGroup::new(
            2,
            0,
            2,
            0,
            vec![TestRecord::position(10_000.0, 500.0, constant(2.0))],
        ),
    ]);
    let ephemeris = Ephemeris::from_bytes(&bytes).unwrap();
    assert_eq!(
        ephemeris.validity(),
        Some((et_to_jd(-1500.0), et_to_jd(10_500.0)))
    );
    assert_eq!(
        ephemeris.coverage(Body::MercuryBarycenter),
        Some((et_to_jd(-1500.0), et_to_jd(-500.0)))
    );
    assert_eq!(
        ephemeris.coverage(Body::VenusBarycenter),
        Some((et_to_jd(9_500.0), et_to_jd(10_500.0)))
    );
    let bank = ephemeris.bank(2, 0).unwrap();
    let record = bank.find(10_000.0).unwrap();
    assert!(record.position().as_slice().is_some());
    assert_eq!(record.position().len(), 3);
    let _ = jd_to_et(et_to_jd(0.0));
}
