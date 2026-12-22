//! Property-style deterministic tests and malformed-input panic safety.

mod support;

use std::panic::{AssertUnwindSafe, catch_unwind};

use octant_data::Verify;
use octant_pck::{FrameInfo, Orientation, Pck, PckError, Workspace};
use octant_time::{Epoch, Tdb};
use support::{
    SegmentSpec, build_container, et_from_jd, jd_from_et, max_abs_diff, reference_chebyshev,
    reference_euler_matrix, reference_euler_rate,
};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(6364136223846793005).wrapping_add(1))
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0
    }

    fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / 9_007_199_254_740_992.0)
    }

    fn range(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.next_f64()
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next_u64() % bound
    }
}

fn random_coefficients(rng: &mut Rng, degree: u16, records: u32, scale: f64) -> Vec<f64> {
    let values_per_record = 3 * (usize::from(degree) + 1);
    (0..records as usize * values_per_record)
        .map(|_| rng.range(-scale, scale))
        .collect()
}

#[test]
fn random_segments_match_independent_math() {
    let mut rng = Rng::new(0x5eed_1234);
    for case in 0..12_u64 {
        let degree = rng.below(15) as u16;
        let record_count = 1 + rng.below(4) as u32;
        let interval = rng.range(100.0, 200_000.0);
        let start_et = rng.range(-2_000_000.0, 2_000_000.0);
        let class_id = 30_000 + case as i32;
        let body_id = if case % 2 == 0 { 301 } else { 399 };
        let scale = if case % 3 == 0 { 1000.0 } else { 2.0 };
        let records = random_coefficients(&mut rng, degree, record_count, scale);
        let segment = SegmentSpec::new(
            body_id,
            class_id,
            1,
            start_et,
            interval,
            record_count,
            degree,
        )
        .with_records(records);
        let end_et = segment.end_et();
        let bytes = build_container(std::slice::from_ref(&segment));
        let pck = Pck::from_bytes(&bytes).expect("random pck");
        assert_eq!(
            pck.frame(body_id, class_id),
            Some(FrameInfo {
                body_id,
                frame_class_id: class_id,
                base_frame_id: 1,
                coverage_jd_tdb: (jd_from_et(start_et), jd_from_et(end_et)),
                segments: 1,
                records: record_count,
            })
        );

        let mut workspace = Workspace::default();
        for sample in 0..10_u64 {
            let et = if sample == 0 {
                start_et
            } else if sample == 1 {
                end_et
            } else {
                rng.range(start_et, end_et)
            };
            let orientation = pck
                .orientation_et(body_id, class_id, et)
                .expect("random sample covered");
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
                let coefficients = (0..=usize::from(degree))
                    .map(|k| {
                        let index = segment.coefficient_index(record, angle, k);
                        segment.records[index]
                    })
                    .collect::<Vec<_>>();
                let (value, derivative) = reference_chebyshev(&coefficients, u);
                expected_angles[angle] = value;
                expected_rates[angle] = derivative * (2.0 / interval) * 86_400.0;
            }
            for angle in 0..3 {
                assert!((orientation.angles[angle] - expected_angles[angle]).abs() <= 1e-9);
                assert!(
                    (orientation.angle_rates_per_day[angle] - expected_rates[angle]).abs() <= 1e-8
                );
            }
            assert!(
                max_abs_diff(
                    orientation.rotation.matrix.rows(),
                    reference_euler_matrix(
                        orientation.angles[0],
                        orientation.angles[1],
                        orientation.angles[2]
                    )
                ) <= 1e-12
            );
            assert!(
                max_abs_diff(
                    orientation.rotation.rate.rows(),
                    reference_euler_rate(
                        orientation.angles[0],
                        orientation.angles[1],
                        orientation.angles[2],
                        orientation.angle_rates_per_day[0],
                        orientation.angle_rates_per_day[1],
                        orientation.angle_rates_per_day[2]
                    )
                ) <= 1e-9
            );
            assert!(orientation.rotation.matrix.is_orthonormal(1e-12));
            assert!((orientation.rotation.matrix.det() - 1.0).abs() <= 1e-12);

            // A single-epoch batch with a workspace matches the direct call.
            let epoch = Epoch::<Tdb>::from_j2000_seconds(et).expect("epoch");
            let mut out = [orientation; 1];
            pck.orientation_batch(body_id, class_id, &[epoch], &mut workspace, &mut out)
                .expect("batch single");
            assert_eq!(out[0], orientation);
        }
    }
}

#[test]
fn random_epochs_batch_matches_single() {
    let mut rng = Rng::new(0xabcdef);
    let mut segment = SegmentSpec::new(301, 42_001, 1, 0.0, 3_600.0, 5, 3);
    let records = random_coefficients(&mut rng, 3, 5, 1.5);
    segment = segment.with_records(records);
    let bytes = build_container(&[segment]);
    let pck = Pck::from_bytes(&bytes).expect("batch pck");
    let epochs: Vec<Epoch<Tdb>> = (0..64)
        .map(|_| {
            let et = rng.range(0.0, 18_000.0);
            Epoch::<Tdb>::from_j2000_seconds(et).expect("epoch")
        })
        .collect();
    let template = pck.orientation_et(301, 42_001, 0.0).expect("template");
    let mut out = vec![template; epochs.len()];
    let mut workspace = Workspace::default();
    pck.orientation_batch(301, 42_001, &epochs, &mut workspace, &mut out)
        .expect("batch");
    for (epoch, batched) in epochs.iter().zip(out.iter()) {
        let single = pck.orientation(301, 42_001, *epoch).expect("single");
        assert_eq!(*batched, single);
    }
}

#[test]
fn mutations_prefixes_and_random_bytes_never_panic() {
    let mut segment = SegmentSpec::new(301, 1_800_304, 1, -1_000.0, 1_000.0, 2, 2);
    let mut rng = Rng::new(777);
    let records = random_coefficients(&mut rng, 2, 2, 1.0);
    segment = segment.with_records(records);
    let valid = build_container(&[segment]);
    let pck = Pck::from_bytes(&valid).expect("valid fixture");

    // Every prefix returns Ok or a typed error without panicking.
    for length in 0..=valid.len() {
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ = Pck::from_bytes(&valid[..length]);
        }));
        assert!(result.is_ok(), "panic on prefix {length}");
    }

    // Single-byte mutations under both verification modes.
    for index in (0..valid.len()).step_by(7) {
        let mut mutated = valid.clone();
        mutated[index] ^= 0x5a;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ = Pck::from_bytes(&mutated);
            let _ = Pck::from_bytes_with_verify(&mutated, Verify::HeaderOnly);
        }));
        assert!(result.is_ok(), "panic on mutation at byte {index}");
    }

    // Random bit flips on the container and on the payload only.
    for flip in 0..200 {
        let mut mutated = valid.clone();
        let index = rng.below(valid.len() as u64) as usize;
        let bit = 1_u8 << (rng.below(8) as u8);
        mutated[index] ^= bit;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ = Pck::from_bytes(&mutated);
            let _ = Pck::from_bytes_with_verify(&mutated, Verify::HeaderOnly);
        }));
        assert!(result.is_ok(), "panic on random flip {flip}");
    }

    // Random arbitrary bytes.
    for case in 0..100 {
        let length = rng.below(600) as usize;
        let garbage: Vec<u8> = (0..length).map(|_| rng.next_u64() as u8).collect();
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ = Pck::from_bytes(&garbage);
            let _ = Pck::from_bytes_with_verify(&garbage, Verify::HeaderOnly);
        }));
        assert!(result.is_ok(), "panic on random bytes case {case}");
    }

    // Valid container still evaluates after all mutation tests.
    let orientation = pck
        .orientation_et(301, 1_800_304, 0.0)
        .expect("original still valid");
    assert!(orientation.rotation.matrix.is_orthonormal(1e-12));
    assert!((et_from_jd(jd_from_et(123.0)) - 123.0).abs() < 1e-3);
}

#[test]
fn error_display_is_stable_and_non_empty() {
    let errors = [
        PckError::MissingPck,
        PckError::MultiplePck,
        PckError::MissingFrame {
            body_id: 301,
            frame_class_id: 1_800_304,
        },
        PckError::MissingBody { body_id: 301 },
        PckError::AmbiguousBodyFrame {
            body_id: 301,
            count: 2,
        },
        PckError::UnsupportedBaseFrame { found: 17 },
        PckError::UnsupportedFrameScheme { found: 2 },
        PckError::OutOfRange {
            body_id: 301,
            frame_class_id: 1_800_304,
            coverage_start_jd: 2_451_544.0,
            coverage_end_jd: 2_451_546.0,
            jd: 2_451_547.0,
        },
        PckError::NonFiniteTime,
        PckError::NonFiniteEvaluation,
        PckError::LengthMismatch {
            expected: 2,
            found: 1,
        },
        PckError::InvalidMatrix,
    ];
    for error in errors {
        assert!(!error.to_string().is_empty());
    }
    let orientation: Orientation = Pck::from_bytes(&build_container(&[SegmentSpec::new(
        301, 1, 1, 0.0, 1.0, 1, 0,
    )]))
    .expect("eval pck")
    .orientation_et(301, 1, 0.0)
    .expect("orientation");
    assert!(orientation.angles.iter().all(|value| value.is_finite()));
}
