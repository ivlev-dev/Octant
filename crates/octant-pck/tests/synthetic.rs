//! Synthetic PCK orientation tests: lookup, Clenshaw evaluation, boundaries,
//! segments, workspace/batching, errors and the `std` file loader.

mod support;

use std::panic::{AssertUnwindSafe, catch_unwind};

use octant_data::{AUX_FIELD_PCK_COEFF_PHI, AUX_KIND_PCK_ORIENTATION, DataError, Verify};
use octant_frames::Rot3;
use octant_pck::{
    FrameInfo, J2000_BASE_FRAME_ID, LunarOrientation, MOON_BODY_ID, Orientation, Pck, PckError,
    Workspace,
};
use octant_time::{Epoch, Tdb};
use support::{
    FIRST_RECORDS_OFFSET, SegmentSpec, build_container, jd_from_et, max_abs_diff,
    reference_chebyshev, reference_euler_matrix, reference_euler_rate,
};

const MOON_CLASS_A: i32 = 1_800_304;
const MOON_CLASS_B: i32 = 1_900_301;
const OTHER_CLASS: i32 = 31_006;

fn linear_segment(
    body_id: i32,
    class_id: i32,
    base_frame_id: i32,
    start_et: f64,
    interval_et: f64,
    record_count: u32,
) -> SegmentSpec {
    let mut segment = SegmentSpec::new(
        body_id,
        class_id,
        base_frame_id,
        start_et,
        interval_et,
        record_count,
        1,
    );
    for record in 0..record_count {
        let base = f64::from(record);
        segment.set(record, 0, 0, 0.1 + 0.01 * base);
        segment.set(record, 0, 1, 0.02);
        segment.set(record, 1, 0, 0.3 + 0.02 * base);
        segment.set(record, 1, 1, -0.01);
        segment.set(record, 2, 0, 10.0 + 0.5 * base);
        segment.set(record, 2, 1, 0.25);
    }
    segment
}

fn check_rotation(orientation: &Orientation, tol: f64) {
    let rows = orientation.rotation.matrix.rows();
    assert!(rows.iter().flatten().all(|value| value.is_finite()));
    assert!(
        orientation
            .rotation
            .rate
            .rows()
            .iter()
            .flatten()
            .all(|value| value.is_finite())
    );
    assert!(orientation.rotation.matrix.is_orthonormal(tol));
    assert!((orientation.rotation.matrix.det() - 1.0).abs() <= tol);
    let reference = reference_euler_matrix(
        orientation.angles[0],
        orientation.angles[1],
        orientation.angles[2],
    );
    assert!(max_abs_diff(rows, reference) <= 1e-12);
    let reference_rate = reference_euler_rate(
        orientation.angles[0],
        orientation.angles[1],
        orientation.angles[2],
        orientation.angle_rates_per_day[0],
        orientation.angle_rates_per_day[1],
        orientation.angle_rates_per_day[2],
    );
    assert!(max_abs_diff(orientation.rotation.rate.rows(), reference_rate) <= 1e-11);
}

#[test]
fn frames_lookup_and_coverage() {
    let segments = [
        SegmentSpec::new(399, OTHER_CLASS, 1, -1_000.0, 500.0, 2, 0),
        linear_segment(301, MOON_CLASS_A, 1, 0.0, 1_000.0, 2),
        linear_segment(301, MOON_CLASS_A, 1, 3_000.0, 1_000.0, 1),
        SegmentSpec::new(301, MOON_CLASS_B, 1, 0.0, 86_400.0, 1, 0),
    ];
    let bytes = build_container(&segments);
    let pck = Pck::from_bytes(&bytes).expect("valid pck");
    let pck_verify = Pck::from_bytes_with_verify(&bytes, Verify::Payload).expect("verified");
    assert_eq!(pck.pck().segment_count(), 4);
    assert_eq!(pck.pck().total_records(), 6);
    assert_eq!(pck.aux_bank().row_count(), 6);
    assert_eq!(pck.bytes().len(), bytes.len());
    assert_eq!(pck.container().bytes().len(), bytes.len());
    assert_eq!(pck.pck_bank(), *pck.pck());
    assert_eq!(pck_verify.pck().segment_count(), 4);
    let from_store = Pck::from_store(bytes.as_slice()).expect("from store");
    assert_eq!(from_store.pck().total_records(), 6);
    let from_store_verify =
        Pck::from_store_with_verify(bytes.as_slice(), Verify::HeaderOnly).expect("from store hdr");
    assert_eq!(from_store_verify.pck().total_records(), 6);
    pck.verify_payload().expect("payload verifies");

    let frames: Vec<FrameInfo> = pck.frames().collect();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0].frame_class_id, OTHER_CLASS);
    assert_eq!(frames[0].body_id, 399);
    assert_eq!(frames[0].segments, 1);
    assert_eq!(frames[0].records, 2);
    assert_eq!(
        frames[0].coverage_jd_tdb,
        (jd_from_et(-1_000.0), jd_from_et(0.0))
    );
    assert_eq!(frames[1].frame_class_id, MOON_CLASS_A);
    assert_eq!(frames[1].body_id, MOON_BODY_ID);
    assert_eq!(frames[1].segments, 2);
    assert_eq!(frames[1].records, 3);
    assert_eq!(
        frames[1].coverage_jd_tdb,
        (jd_from_et(0.0), jd_from_et(4_000.0))
    );
    assert_eq!(frames[2].frame_class_id, MOON_CLASS_B);
    assert_eq!(frames[2].segments, 1);

    assert_eq!(pck.frame(301, MOON_CLASS_A), Some(frames[1]));
    assert_eq!(pck.frame(399, OTHER_CLASS), Some(frames[0]));
    assert_eq!(pck.frame(399, MOON_CLASS_A), None);
    assert_eq!(pck.frame(301, 12345), None);
    assert_eq!(
        pck.coverage(301, MOON_CLASS_A),
        Some((jd_from_et(0.0), jd_from_et(4_000.0)))
    );
    assert_eq!(pck.coverage(399, MOON_CLASS_B), None);
}

#[test]
fn degree_zero_and_one_edges() {
    let mut constant = SegmentSpec::new(301, MOON_CLASS_A, 1, -1_000.0, 500.0, 2, 0);
    constant.set_constant(0, [0.2, -0.3, 1.5]);
    constant.set_constant(1, [0.4, -0.5, 2.5]);
    let bytes = build_container(&[constant]);
    let pck = Pck::from_bytes(&bytes).expect("constant pck");
    for (et, expected_angles) in [
        (-1_000.0, [0.2, -0.3, 1.5]),
        (-500.001, [0.2, -0.3, 1.5]),
        (-500.0, [0.4, -0.5, 2.5]),
        (-0.001, [0.4, -0.5, 2.5]),
        (0.0, [0.4, -0.5, 2.5]),
    ] {
        let orientation = pck.orientation_et(301, MOON_CLASS_A, et).expect("covered");
        assert_eq!(orientation.et, et);
        assert_eq!(orientation.base_frame_id, J2000_BASE_FRAME_ID);
        assert_eq!(orientation.body_id, 301);
        assert_eq!(orientation.frame_class_id, MOON_CLASS_A);
        assert_eq!(orientation.angles, expected_angles);
        assert_eq!(orientation.angle_rates_per_day, [0.0, 0.0, 0.0]);
        assert_eq!(orientation.rotation.rate.rows(), [[0.0; 3]; 3]);
        check_rotation(&orientation, 1e-12);
    }
    let linear = linear_segment(301, MOON_CLASS_A, 1, 0.0, 86_400.0, 2);
    let bytes = build_container(&[linear]);
    let pck = Pck::from_bytes(&bytes).expect("linear pck");
    for et in [
        -0.0, 1.0, 43_200.0, 86_400.0, 86_401.0, 129_600.0, 172_800.0,
    ] {
        let orientation = pck.orientation_et(301, MOON_CLASS_A, et).expect("covered");
        let rel = et / 86_400.0;
        let record = if rel >= 2.0 { 1 } else { rel.floor() as u32 };
        let base = f64::from(record);
        let u = 2.0 * (et - (f64::from(record) + 0.5) * 86_400.0) / 86_400.0;
        let u = u.clamp(-1.0, 1.0);
        let expected = [
            0.1 + 0.01 * base + 0.02 * u,
            0.3 + 0.02 * base - 0.01 * u,
            10.0 + 0.5 * base + 0.25 * u,
        ];
        assert_eq!(orientation.angles, expected);
        assert_eq!(
            orientation.angle_rates_per_day,
            [0.02 * 2.0, -0.01 * 2.0, 0.25 * 2.0]
        );
        check_rotation(&orientation, 1e-12);
    }
    for et in [-1e-9, 172_800.0 + 1e-6, 1.0e15] {
        assert!(matches!(
            pck.orientation_et(301, MOON_CLASS_A, et),
            Err(PckError::OutOfRange { .. })
        ));
    }
}

#[test]
fn clenshaw_degrees_9_and_14_match_independent_recurrence() {
    for degree in [9_u16, 14_u16] {
        let record_count = 3_u32;
        let interval = 1_000.0;
        let start_et = -500.0;
        let mut segment = SegmentSpec::new(
            301,
            MOON_CLASS_A,
            1,
            start_et,
            interval,
            record_count,
            degree,
        );
        for record in 0..record_count {
            for angle in 0..3 {
                for k in 0..=usize::from(degree) {
                    let value = (((record as f64 + 1.0) * 0.7
                        + (angle as f64 + 1.0) * 0.31
                        + (k as f64 + 1.0) * 0.19)
                        .sin())
                        / (k as f64 + 2.0);
                    segment.set(record, angle, k, value);
                }
            }
        }
        let bytes = build_container(&[segment.clone()]);
        let pck = Pck::from_bytes(&bytes).expect("high-degree pck");
        let end_et = segment.end_et();
        let sample_ets = [
            start_et,
            start_et + 0.25 * interval,
            start_et + 0.5 * interval,
            start_et + interval,
            start_et + 1.5 * interval,
            start_et + 2.0 * interval,
            start_et + 2.5 * interval,
            end_et - 1e-6,
            end_et,
        ];
        for et in sample_ets {
            let orientation = pck
                .orientation_et(301, MOON_CLASS_A, et)
                .expect("covered sample");
            let rel = (et - start_et) / interval;
            let record = if rel >= f64::from(record_count) {
                record_count - 1
            } else {
                rel.floor() as u32
            };
            let mid = start_et + (f64::from(record) + 0.5) * interval;
            let u = (2.0 * (et - mid) / interval).clamp(-1.0, 1.0);
            let mut expected_angles = [0.0; 3];
            let mut expected_rates = [0.0; 3];
            for angle in 0..3 {
                let coefficients: Vec<f64> = (0..=usize::from(degree))
                    .map(|k| {
                        let index = ((record as usize * 3 + angle) * (usize::from(degree) + 1)) + k;
                        segment.records[index]
                    })
                    .collect();
                let (value, derivative) = reference_chebyshev(&coefficients, u);
                expected_angles[angle] = value;
                expected_rates[angle] = derivative * (2.0 / interval) * 86_400.0;
            }
            for angle in 0..3 {
                assert!(
                    (orientation.angles[angle] - expected_angles[angle]).abs() <= 1e-10,
                    "degree {degree} angle {angle} at {et}"
                );
                assert!(
                    (orientation.angle_rates_per_day[angle] - expected_rates[angle]).abs() <= 1e-9,
                    "degree {degree} rate {angle} at {et}"
                );
            }
            check_rotation(&orientation, 1e-12);
        }
    }
}

#[test]
fn boundary_record_selection_at_grid_points() {
    let mut segment = SegmentSpec::new(301, MOON_CLASS_A, 1, 0.0, 1_000.0, 3, 0);
    segment.set_constant(0, [1.0, 2.0, 3.0]);
    segment.set_constant(1, [4.0, 5.0, 6.0]);
    segment.set_constant(2, [7.0, 8.0, 9.0]);
    let bytes = build_container(&[segment]);
    let pck = Pck::from_bytes(&bytes).expect("grid pck");
    assert_eq!(
        pck.orientation_et(301, MOON_CLASS_A, 0.0)
            .expect("start")
            .angles,
        [1.0, 2.0, 3.0]
    );
    assert_eq!(
        pck.orientation_et(301, MOON_CLASS_A, 999.999)
            .expect("before grid")
            .angles,
        [1.0, 2.0, 3.0]
    );
    assert_eq!(
        pck.orientation_et(301, MOON_CLASS_A, 1_000.0)
            .expect("grid 1")
            .angles,
        [4.0, 5.0, 6.0]
    );
    assert_eq!(
        pck.orientation_et(301, MOON_CLASS_A, 2_000.0)
            .expect("grid 2")
            .angles,
        [7.0, 8.0, 9.0]
    );
    assert_eq!(
        pck.orientation_et(301, MOON_CLASS_A, 3_000.0)
            .expect("end")
            .angles,
        [7.0, 8.0, 9.0]
    );
    assert!(matches!(
        pck.orientation_et(301, MOON_CLASS_A, 3_000.000_1),
        Err(PckError::OutOfRange { .. })
    ));
}

#[test]
fn sticks_gaps_workspace_and_batch() {
    let mut first = SegmentSpec::new(301, MOON_CLASS_A, 1, 0.0, 1_000.0, 2, 0);
    first.set_constant(0, [1.0, 2.0, 3.0]);
    first.set_constant(1, [1.5, 2.5, 3.5]);
    let mut second = SegmentSpec::new(301, MOON_CLASS_A, 1, 2_000.0, 1_000.0, 1, 0);
    second.set_constant(0, [4.0, 5.0, 6.0]);
    let mut third = SegmentSpec::new(301, MOON_CLASS_A, 1, 4_000.0, 1_000.0, 1, 0);
    third.set_constant(0, [7.0, 8.0, 9.0]);
    let bytes = build_container(&[first, second, third]);
    let pck = Pck::from_bytes(&bytes).expect("stick/gap pck");

    assert_eq!(
        pck.orientation_et(301, MOON_CLASS_A, 1_999.999)
            .expect("left of stick")
            .angles,
        [1.5, 2.5, 3.5]
    );
    assert_eq!(
        pck.orientation_et(301, MOON_CLASS_A, 2_000.0)
            .expect("stick selects right")
            .angles,
        [4.0, 5.0, 6.0]
    );
    assert_eq!(
        pck.orientation_et(301, MOON_CLASS_A, 3_000.0)
            .expect("right end inclusive")
            .angles,
        [4.0, 5.0, 6.0]
    );
    for gap_et in [3_000.001, 3_500.0, 3_999.999] {
        match pck.orientation_et(301, MOON_CLASS_A, gap_et) {
            Err(PckError::OutOfRange {
                body_id,
                frame_class_id,
                coverage_start_jd,
                coverage_end_jd,
                jd,
            }) => {
                assert_eq!(body_id, 301);
                assert_eq!(frame_class_id, MOON_CLASS_A);
                assert_eq!(coverage_start_jd, jd_from_et(0.0));
                assert_eq!(coverage_end_jd, jd_from_et(5_000.0));
                assert_eq!(jd, jd_from_et(gap_et));
            }
            other => panic!("expected OutOfRange in gap, got {other:?}"),
        }
    }
    assert_eq!(
        pck.orientation_et(301, MOON_CLASS_A, 4_000.0)
            .expect("after gap")
            .angles,
        [7.0, 8.0, 9.0]
    );
    assert_eq!(
        pck.orientation_et(301, MOON_CLASS_A, 5_000.0)
            .expect("last end")
            .angles,
        [7.0, 8.0, 9.0]
    );
    assert!(matches!(
        pck.orientation_et(301, MOON_CLASS_A, -1e-9),
        Err(PckError::OutOfRange { .. })
    ));
    assert!(matches!(
        pck.orientation_et(301, MOON_CLASS_A, 5_000.001),
        Err(PckError::OutOfRange { .. })
    ));

    // Workspace cache: hit on segment 0, then query exactly the stick point.
    let mut workspace = Workspace::default();
    let epochs = [1_900.0_f64, 2_000.0, 2_900.0, 3_500.0];
    let mut out: Vec<Orientation> = epochs
        .iter()
        .map(|_| {
            pck.orientation_et(301, MOON_CLASS_A, 1_900.0)
                .expect("template")
        })
        .collect();
    // First epoch succeeds, second succeeds, third succeeds, fourth is in gap.
    let error = pck
        .orientation_batch(
            301,
            MOON_CLASS_A,
            &epoch_epochs(&epochs),
            &mut workspace,
            &mut out,
        )
        .expect_err("gap in batch");
    assert!(matches!(error, PckError::OutOfRange { jd, .. } if jd == jd_from_et(3_500.0)));
    assert_eq!(out[0].angles, [1.5, 2.5, 3.5]);

    let mut workspace = Workspace::default();
    let epochs = [1_900.0_f64, 2_000.0, 2_900.0, 4_000.0, 5_000.0];
    let epoch_values = epoch_epochs(&epochs);
    let mut out = vec![
        pck.orientation_et(301, MOON_CLASS_A, 4_000.0)
            .expect("template");
        5
    ];
    pck.orientation_batch(301, MOON_CLASS_A, &epoch_values, &mut workspace, &mut out)
        .expect("batch");
    let expected_angles = [
        [1.5, 2.5, 3.5],
        [4.0, 5.0, 6.0],
        [4.0, 5.0, 6.0],
        [7.0, 8.0, 9.0],
        [7.0, 8.0, 9.0],
    ];
    for (orientation, angles) in out.iter().zip(expected_angles) {
        assert_eq!(orientation.angles, angles);
    }
    for (orientation, et) in out.iter().zip(epochs) {
        let single = pck.orientation_et(301, MOON_CLASS_A, et).expect("single");
        assert_eq!(orientation.angles, single.angles);
        assert_eq!(orientation.rotation, single.rotation);
    }

    // Reuse the same workspace for a second batch and for a different frame.
    let mut out_single = vec![out[0]; 1];
    pck.orientation_batch(
        301,
        MOON_CLASS_A,
        &[epoch_values[1]],
        &mut workspace,
        &mut out_single,
    )
    .expect("reused workspace");
    assert_eq!(out_single[0].angles, [4.0, 5.0, 6.0]);

    let mismatch = pck.orientation_batch(
        301,
        MOON_CLASS_A,
        &epoch_values[..2],
        &mut workspace,
        &mut out,
    );
    assert_eq!(
        mismatch,
        Err(PckError::LengthMismatch {
            expected: 2,
            found: 5
        })
    );
}

#[test]
fn workspace_is_bound_to_bank_and_reusable() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Workspace>();

    let mut moon_a = SegmentSpec::new(301, MOON_CLASS_A, 1, 0.0, 1_000.0, 2, 0);
    moon_a.set_constant(0, [0.1, 0.2, 0.3]);
    moon_a.set_constant(1, [0.4, 0.5, 0.6]);
    let mut moon_b = SegmentSpec::new(301, MOON_CLASS_A, 1, 0.0, 1_000.0, 2, 0);
    moon_b.set_constant(0, [1.1, 1.2, 1.3]);
    moon_b.set_constant(1, [1.4, 1.5, 1.6]);
    let mut other_first = SegmentSpec::new(399, OTHER_CLASS, 1, 0.0, 1_000.0, 1, 0);
    other_first.set_constant(0, [2.0, 2.1, 2.2]);
    let mut other_high = SegmentSpec::new(399, 2_000_000, 1, 0.0, 1_000.0, 1, 0);
    other_high.set_constant(0, [3.0, 3.1, 3.2]);

    // Same (301, MOON_CLASS_A) pair at a different segment index and with
    // different coefficients in each bank.
    let bytes_a = build_container(&[moon_a, other_high]);
    let bytes_b = build_container(&[other_first, moon_b]);
    let pck_a = Pck::from_bytes(&bytes_a).expect("bank a");
    let pck_b = Pck::from_bytes(&bytes_b).expect("bank b");

    let epochs = epoch_epochs(&[100.0, 1_500.0]);
    let mut workspace = Workspace::default();
    let mut out_a = vec![
        pck_a
            .orientation_et(301, MOON_CLASS_A, 100.0)
            .expect("template a");
        2
    ];
    pck_a
        .orientation_batch(301, MOON_CLASS_A, &epochs, &mut workspace, &mut out_a)
        .expect("batch a");
    assert_eq!(out_a[0].angles, [0.1, 0.2, 0.3]);
    assert_eq!(out_a[1].angles, [0.4, 0.5, 0.6]);

    // Reusing the populated workspace with a different bank must not return
    // the cached segment index/group from bank A.
    let mut out_b = out_a.clone();
    pck_b
        .orientation_batch(301, MOON_CLASS_A, &epochs, &mut workspace, &mut out_b)
        .expect("batch b");
    assert_eq!(out_b[0].angles, [1.1, 1.2, 1.3]);
    assert_eq!(out_b[1].angles, [1.4, 1.5, 1.6]);
    for (orientation, et) in out_b.iter().zip([100.0, 1_500.0]) {
        let direct = pck_b
            .orientation_et(301, MOON_CLASS_A, et)
            .expect("direct b");
        assert_eq!(orientation.rotation, direct.rotation);
    }

    // Same-bank reuse keeps working and matches direct evaluation.
    let mut out_a_again = out_a.clone();
    pck_a
        .orientation_batch(301, MOON_CLASS_A, &epochs, &mut workspace, &mut out_a_again)
        .expect("batch a again");
    assert_eq!(out_a_again[0].angles, [0.1, 0.2, 0.3]);
    assert_eq!(out_a_again[1].angles, [0.4, 0.5, 0.6]);
    for (orientation, et) in out_a_again.iter().zip([100.0, 1_500.0]) {
        let direct = pck_a
            .orientation_et(301, MOON_CLASS_A, et)
            .expect("direct a");
        assert_eq!(orientation.rotation, direct.rotation);
    }
}

fn epoch_epochs(ets: &[f64]) -> Vec<Epoch<Tdb>> {
    ets.iter()
        .map(|et| Epoch::<Tdb>::from_j2000_seconds(*et).expect("epoch"))
        .collect()
}

#[test]
fn epoch_conversion_and_j2000() {
    let mut segment = SegmentSpec::new(301, MOON_CLASS_A, 1, 0.0, 86_400.0, 2, 0);
    segment.set_constant(0, [0.1, 0.2, 0.3]);
    segment.set_constant(1, [0.4, 0.5, 0.6]);
    let bytes = build_container(&[segment]);
    let pck = Pck::from_bytes(&bytes).expect("epoch pck");

    let j2000 = Epoch::<Tdb>::J2000;
    let orientation = pck.orientation(301, MOON_CLASS_A, j2000).expect("J2000");
    assert_eq!(orientation.et, 0.0);
    let direct = pck
        .orientation_et(301, MOON_CLASS_A, 0.0)
        .expect("direct et 0");
    assert_eq!(orientation, direct);

    let one_day = Epoch::<Tdb>::from_j2000_seconds(86_400.0).expect("one day");
    let orientation = pck
        .orientation(301, MOON_CLASS_A, one_day)
        .expect("et 86400");
    assert_eq!(orientation.et, 86_400.0);
    assert_eq!(orientation.angles, [0.4, 0.5, 0.6]);

    let day_one_start = Epoch::<Tdb>::new(1, 0.0).expect("day 1 start");
    let orientation = pck
        .orientation(301, MOON_CLASS_A, day_one_start)
        .expect("day 1 start et");
    assert_eq!(orientation.et, 43_200.0);

    let rotation = pck.rotation(301, MOON_CLASS_A, j2000).expect("rotation");
    assert_eq!(rotation, direct.rotation);
    let icrs = pck
        .rotation_from_icrs(301, MOON_CLASS_A, j2000)
        .expect("icrs rotation");
    let bias = octant_frames::icrs_to_equator_j2000().matrix();
    let expected = Rot3::from_matrix(bias).then(direct.rotation).matrix;
    assert!(max_abs_diff(icrs.matrix.rows(), expected.rows()) <= 1e-15);
}

#[test]
fn error_paths_are_typed_and_panic_free() {
    let mut segment = linear_segment(301, MOON_CLASS_A, 1, 0.0, 1_000.0, 2);
    segment.set(0, 0, 0, 0.25);
    let bytes = build_container(&[segment]);
    let pck = Pck::from_bytes(&bytes).expect("base pck");

    assert_eq!(
        pck.orientation_et(301, 12345, 0.0).unwrap_err(),
        PckError::MissingFrame {
            body_id: 301,
            frame_class_id: 12345
        }
    );
    assert_eq!(
        pck.orientation_et(999, MOON_CLASS_A, 0.0).unwrap_err(),
        PckError::MissingFrame {
            body_id: 999,
            frame_class_id: MOON_CLASS_A
        }
    );
    assert_eq!(
        pck.orientation_et(301, MOON_CLASS_A, f64::NAN).unwrap_err(),
        PckError::NonFiniteTime
    );
    assert_eq!(
        pck.orientation_et(301, MOON_CLASS_A, f64::INFINITY)
            .unwrap_err(),
        PckError::NonFiniteTime
    );
    assert!(matches!(
        pck.orientation_et(301, MOON_CLASS_A, 1.0e15),
        Err(PckError::OutOfRange { .. })
    ));

    // Unsupported base frame remains structurally valid in the bank.
    let bytes_17 = build_container(&[linear_segment(301, MOON_CLASS_A, 17, 0.0, 1_000.0, 2)]);
    let pck_17 = Pck::from_bytes(&bytes_17).expect("base 17 container is valid");
    assert_eq!(
        pck_17.frame(301, MOON_CLASS_A).map(|f| f.base_frame_id),
        Some(17)
    );
    assert_eq!(
        pck_17.orientation_et(301, MOON_CLASS_A, 0.0).unwrap_err(),
        PckError::UnsupportedBaseFrame { found: 17 }
    );
    assert_eq!(
        LunarOrientation::from_bytes(&bytes_17).unwrap_err(),
        PckError::UnsupportedBaseFrame { found: 17 }
    );

    // Non-finite coefficient is rejected by octant-data during parsing.
    let mut bad_coeff = SegmentSpec::new(301, MOON_CLASS_A, 1, 0.0, 1_000.0, 1, 0);
    bad_coeff.set(0, 0, 0, f64::NAN);
    let bad_bytes = build_container(&[bad_coeff]);
    assert_eq!(
        Pck::from_bytes(&bad_bytes).unwrap_err(),
        PckError::Container(DataError::NonFiniteAuxValue {
            aux_kind: AUX_KIND_PCK_ORIENTATION,
            row: 0,
            field: AUX_FIELD_PCK_COEFF_PHI,
        })
    );

    // Checksum mismatch with payload verification; header-only still opens.
    let mut bad_hash = bytes.clone();
    bad_hash[FIRST_RECORDS_OFFSET] ^= 1;
    assert!(matches!(
        Pck::from_bytes(&bad_hash).unwrap_err(),
        PckError::Container(DataError::ChecksumMismatch { .. })
    ));
    let header_only =
        Pck::from_bytes_with_verify(&bad_hash, Verify::HeaderOnly).expect("structure intact");
    assert!(matches!(
        header_only.verify_payload().unwrap_err(),
        DataError::ChecksumMismatch { .. }
    ));

    // Arbitrary/truncated bytes never panic.
    for bytes in [&[][..], &[0_u8; 64][..], &[0xff_u8; 256][..]] {
        let result = catch_unwind(AssertUnwindSafe(|| Pck::from_bytes(bytes)));
        assert!(result.is_ok(), "panic on malformed input");
        assert!(result.expect("no panic").is_err());
    }
}

#[test]
fn lunar_helper_unique_and_ambiguous_frames() {
    let single = build_container(&[linear_segment(301, MOON_CLASS_A, 1, 0.0, 1_000.0, 2)]);
    let lunar = LunarOrientation::from_bytes(&single).expect("single lunar frame");
    assert_eq!(lunar.frame().body_id, MOON_BODY_ID);
    assert_eq!(lunar.frame().frame_class_id, MOON_CLASS_A);
    let epoch = Epoch::<Tdb>::J2000;
    let orientation = lunar.orientation(epoch).expect("lunar orientation");
    assert_eq!(orientation.frame_class_id, MOON_CLASS_A);
    let rotation = lunar.rotation(epoch).expect("lunar rotation");
    assert_eq!(rotation, orientation.rotation);
    let icrs = lunar.rotation_from_icrs(epoch).expect("lunar icrs");
    let bias = octant_frames::icrs_to_equator_j2000().matrix();
    assert!(
        max_abs_diff(
            icrs.matrix.rows(),
            Rot3::from_matrix(bias).then(rotation).matrix.rows()
        ) <= 1e-15
    );
    let lunar_hdr = LunarOrientation::from_bytes_with_verify(&single, Verify::HeaderOnly)
        .expect("header-only lunar");
    assert_eq!(lunar_hdr.frame(), lunar.frame());

    let two_lunar = build_container(&[
        linear_segment(301, MOON_CLASS_A, 1, 0.0, 1_000.0, 2),
        linear_segment(301, MOON_CLASS_B, 1, 0.0, 1_000.0, 2),
    ]);
    assert_eq!(
        LunarOrientation::from_bytes(&two_lunar).unwrap_err(),
        PckError::AmbiguousBodyFrame {
            body_id: 301,
            count: 2
        }
    );
    // The explicit Pck API still addresses both frames.
    let pck = Pck::from_bytes(&two_lunar).expect("two frames pck");
    assert!(pck.orientation_et(301, MOON_CLASS_A, 0.0).is_ok());
    assert!(pck.orientation_et(301, MOON_CLASS_B, 0.0).is_ok());

    let no_lunar = build_container(&[SegmentSpec::new(399, OTHER_CLASS, 1, 0.0, 1_000.0, 1, 0)]);
    assert_eq!(
        LunarOrientation::from_bytes(&no_lunar).unwrap_err(),
        PckError::MissingFrame {
            body_id: MOON_BODY_ID,
            frame_class_id: 0
        }
    );

    // Lunar frame at a different body id does not count.
    let wrong_body = build_container(&[linear_segment(399, MOON_CLASS_A, 1, 0.0, 1_000.0, 2)]);
    assert!(matches!(
        LunarOrientation::from_bytes(&wrong_body),
        Err(PckError::MissingFrame { .. })
    ));
}

#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
mod file_loader {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use octant_data::{DataRoot, LoadError};
    use octant_pck::{FILE_ENV, FILE_NAME, File, LUNAR_PCK_FILE_ENV};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct TempFixture {
        dir: PathBuf,
        bytes: Vec<u8>,
    }

    impl TempFixture {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "octant-pck-file-{}-{}-{}",
                std::process::id(),
                label,
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).expect("create temp dir");
            let bytes = build_container(&[linear_segment(301, MOON_CLASS_A, 1, 0.0, 1_000.0, 2)]);
            fs::write(dir.join(FILE_NAME), &bytes).expect("write fixture");
            Self { dir, bytes }
        }
    }

    impl Drop for TempFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    fn assert_payload(pck: &Pck<'_>) {
        assert_eq!(pck.frame(301, MOON_CLASS_A).map(|f| f.records), Some(2));
        assert!(pck.orientation_et(301, MOON_CLASS_A, 0.0).is_ok());
    }

    #[cfg(feature = "mmap")]
    #[test]
    fn mmap_loader_roundtrip_and_deferred_verify() {
        let fixture = TempFixture::new("mmap");
        let root = DataRoot::new(&fixture.dir).expect("root");
        let file = File::open(&root).expect("open bundled");
        assert_eq!(File::NAME, "lunar.octant");
        assert_eq!(File::ENV, "OCTANT_PCK_FILE");
        assert_eq!(File::ALIAS_ENV, "OCTANT_LUNAR_PCK_FILE");
        assert_eq!(FILE_NAME, "lunar.octant");
        assert_eq!(FILE_ENV, "OCTANT_PCK_FILE");
        assert_eq!(LUNAR_PCK_FILE_ENV, "OCTANT_LUNAR_PCK_FILE");
        assert!(!file.payload_verified());
        let pck = file.pck().expect("pck");
        assert!(file.payload_verified());
        assert_payload(&pck);
        assert_eq!(file.bytes(), fixture.bytes.as_slice());
        assert_eq!(file.root(), root.root());
        assert_eq!(file.verify_mode(), Verify::Payload);
        let from_file = Pck::from_file(&file).expect("from_file");
        assert_payload(&from_file);
        file.verify_payload().expect("cached verification");

        let path = fixture.dir.join(FILE_NAME);
        let by_path = File::open_path(&root, &path).expect("open path");
        assert_payload(&by_path.pck().expect("pck path"));

        let lazy = File::open_with_verify(&root, Verify::HeaderOnly).expect("header only");
        assert!(!lazy.payload_verified());
        let lazy_pck = lazy.pck().expect("lazy pck");
        assert_payload(&lazy_pck);
        assert!(!lazy.payload_verified());
        lazy.verify_payload().expect("deferred");
        assert!(lazy.payload_verified());

        let mut bad = fixture.bytes.clone();
        bad[FIRST_RECORDS_OFFSET] ^= 1;
        fs::write(&path, &bad).expect("write corrupt");
        let corrupt = File::open(&root).expect("open corrupt map");
        assert!(corrupt.pck().is_err());
        assert!(corrupt.pck().is_err());
        assert!(!corrupt.payload_verified());
        let outside_dir = std::env::temp_dir().join(format!(
            "octant-pck-outside-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&outside_dir).expect("outside dir");
        let outside = outside_dir.join("outside.octant");
        fs::write(&outside, &fixture.bytes).expect("outside file");
        assert!(matches!(
            File::open_path(&root, &outside),
            Err(LoadError::PathNotAllowed { .. })
        ));
        fs::remove_dir_all(&outside_dir).expect("remove outside dir");
    }

    #[cfg(feature = "copy-fallback")]
    #[test]
    fn copy_loader_roundtrip() {
        let fixture = TempFixture::new("copy");
        let root = DataRoot::new(&fixture.dir).expect("root");
        let file = File::open_copy(&root).expect("open copy");
        let pck = file.pck().expect("pck copy");
        assert_payload(&pck);
        assert!(file.payload_verified());
        let path = fixture.dir.join(FILE_NAME);
        let by_path = File::open_path_copy(&root, &path).expect("open path copy");
        assert_payload(&by_path.pck().expect("pck path copy"));
        let lazy = File::open_copy_with_verify(&root, Verify::HeaderOnly).expect("copy header");
        assert_payload(&lazy.pck().expect("copy header pck"));
        assert!(!lazy.payload_verified());

        let mut bad = fixture.bytes.clone();
        bad[FIRST_RECORDS_OFFSET] ^= 1;
        fs::write(&path, &bad).expect("write corrupt");
        let corrupt = File::open_copy(&root).expect("open corrupt copy");
        assert!(corrupt.pck().is_err());
        assert!(!corrupt.payload_verified());
    }

    #[test]
    fn open_from_env_discovers_bundled_and_explicit_pck() {
        let mode = std::env::var_os("OCTANT_PCK_TEST_CHILD_MODE");
        if let Some(mode) = mode {
            let file = File::open_from_env().expect("child open_from_env");
            let pck = file.pck().expect("child pck");
            assert_payload(&pck);
            let dir = std::env::var_os("OCTANT_DATA_DIR").expect("child data dir");
            let canonical = fs::canonicalize(&dir).expect("canonical child dir");
            assert_eq!(file.root(), canonical.as_path());
            assert_eq!(mode, "bundled");
            return;
        }

        let fixture = TempFixture::new("env");
        let executable = std::env::current_exe().expect("test executable");
        let run = |mode: &str, explicit: Option<&str>, alias: Option<&str>| {
            let mut command = std::process::Command::new(&executable);
            command
                .args([
                    "--exact",
                    "file_loader::open_from_env_discovers_bundled_and_explicit_pck",
                    "--nocapture",
                ])
                .env("OCTANT_PCK_TEST_CHILD_MODE", mode)
                .env("OCTANT_DATA_DIR", &fixture.dir)
                .env_remove(FILE_ENV)
                .env_remove(LUNAR_PCK_FILE_ENV)
                .env_remove("OCTANT_MAX_FILE_SIZE");
            if let Some(path) = explicit {
                command.env(FILE_ENV, path);
            }
            if let Some(path) = alias {
                command.env(LUNAR_PCK_FILE_ENV, path);
            }
            let output = command.output().expect("spawn child test");
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                output.status.success(),
                "child open_from_env test failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
            );
            assert!(stdout.contains("1 passed"), "child ran no test:\n{stdout}");
        };
        run("bundled", None, None);
        let path = fixture.dir.join(FILE_NAME);
        let path_str = path.to_str().expect("utf8 path");
        run("bundled", Some(path_str), None);
        run("bundled", None, Some(path_str));

        // Explicit variable without OCTANT_DATA_DIR is rejected before I/O.
        let mut command = std::process::Command::new(&executable);
        command
            .args([
                "--exact",
                "file_loader::open_from_env_discovers_bundled_and_explicit_pck",
                "--nocapture",
            ])
            .env("OCTANT_PCK_TEST_CHILD_MODE", "bundled")
            .env_remove("OCTANT_DATA_DIR")
            .env(FILE_ENV, path_str);
        let output = command.output().expect("spawn child without data dir");
        assert!(!output.status.success());
    }
}
