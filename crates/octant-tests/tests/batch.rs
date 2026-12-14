//! Batch entry points: correctness, error handling and determinism.
//!
//! `states_into` evaluates four epochs per pass on x86-64, so the interesting
//! cases are the lane widths (1, 2, 3, 4, 5, … results), the order of writes and
//! the promise that a rejected batch leaves the output untouched.
//! `states_for_bodies_into` must be bit-identical to per-body calls because each
//! output element depends on exactly one body.

use octant_core::{JD_J2000, JulianDate};
use octant_tests::{Variant, load_bytes};

/// Position tolerance between a batched and a single evaluation, in AU.
///
/// Both use the same kernel; only the summation order differs (the batch kernel
/// keeps four independent accumulators and folds them at the end).
const BATCH_POSITION_TOLERANCE: f64 = 1e-12;
/// Velocity tolerance, in AU/day.
const BATCH_VELOCITY_TOLERANCE: f64 = 1e-14;

fn dates(count: usize) -> Vec<JulianDate<octant_core::Tdb>> {
    (0..count)
        .map(|index| {
            let jd = JD_J2000 + f64::from(index as u32) * 17.5;
            JulianDate::from_jd(jd).expect("finite date")
        })
        .collect()
}

macro_rules! batch_tests {
    ($module:ident, $variant:expr) => {
        mod $module {
            use super::*;
            use octant_tests::$module;

            /// Leaks the container bytes: they must outlive the dataset, and a
            /// test process is short-lived.
            fn dataset() -> $module::Dataset<'static> {
                let bytes: &'static [u8] = Box::leak(load_bytes($variant).into_boxed_slice());
                $module::Dataset::from_bytes(bytes).expect("dataset")
            }

            #[test]
            fn date_batch_matches_single_evaluations() {
                let dataset = dataset();
                let body = $module::Body::Earth;
                // 1..=9 covers every 4-lane residue and the scalar tail.
                for count in 1_usize..=9 {
                    let times = dates(count);
                    let mut out = vec![dataset.state(body, times[0]).expect("seed"); count];
                    dataset.states_into(body, &times, &mut out).expect("batch");
                    for (index, time) in times.iter().enumerate() {
                        let single = dataset.state(body, *time).expect("single");
                        let position = out[index]
                            .position
                            .to_array()
                            .iter()
                            .zip(single.position.to_array())
                            .map(|(a, b)| (a - b).abs())
                            .fold(0.0_f64, f64::max);
                        let velocity = out[index]
                            .velocity
                            .to_array()
                            .iter()
                            .zip(single.velocity.to_array())
                            .map(|(a, b)| (a - b).abs())
                            .fold(0.0_f64, f64::max);
                        assert!(
                            position <= BATCH_POSITION_TOLERANCE,
                            "count={count} index={index}: position off by {position:.3e}"
                        );
                        assert!(
                            velocity <= BATCH_VELOCITY_TOLERANCE,
                            "count={count} index={index}: velocity off by {velocity:.3e}"
                        );
                    }
                }
            }

            #[test]
            fn body_batch_is_bit_identical_to_single_calls() {
                let dataset = dataset();
                let time = JulianDate::J2000;
                let bodies = $module::Body::ALL;
                let mut out = vec![dataset.state(bodies[0], time).expect("seed"); bodies.len()];
                dataset
                    .states_for_bodies_into(&bodies, time, &mut out)
                    .expect("batch");
                for (index, body) in bodies.iter().enumerate() {
                    let single = dataset.state(*body, time).expect("single");
                    assert_eq!(out[index], single, "{body:?} differs from a single call");
                }
            }

            #[test]
            fn batch_rejects_length_mismatch() {
                let dataset = dataset();
                let body = $module::Body::Earth;
                let times = dates(3);
                let mut out = vec![dataset.state(body, times[0]).expect("seed"); 2];
                assert!(matches!(
                    dataset.states_into(body, &times, &mut out),
                    Err(octant_vsop87::EvalError::LengthMismatch {
                        expected: 3,
                        found: 2
                    })
                ));

                let bodies = $module::Body::ALL;
                let mut small = vec![dataset.state(bodies[0], JulianDate::J2000).expect("seed"); 1];
                assert!(matches!(
                    dataset.states_for_bodies_into(&bodies, JulianDate::J2000, &mut small),
                    Err(octant_vsop87::EvalError::LengthMismatch { .. })
                ));
            }

            #[test]
            fn rejected_batch_leaves_output_untouched() {
                let dataset = dataset();
                let body = $module::Body::Earth;
                // The last date is far outside the validity interval.
                let mut times = dates(5);
                times.push(JulianDate::from_jd(JD_J2000 + 4.0e6).expect("finite"));
                let seed = dataset.state(body, times[0]).expect("seed");
                let mut out = vec![seed; times.len()];
                assert!(matches!(
                    dataset.states_into(body, &times, &mut out),
                    Err(octant_vsop87::EvalError::OutOfRange { .. })
                ));
                assert!(
                    out.iter().all(|state| *state == seed),
                    "a rejected batch must not write partial results"
                );
            }

            /// The container bytes may live at any address (a subslice of a
            /// larger buffer, say). The kernels must work there: they read the
            /// term records with unaligned loads.
            #[test]
            fn unaligned_container_matches_aligned() {
                let bytes = load_bytes($variant);
                let aligned = $module::Dataset::from_bytes(&bytes).expect("aligned");

                let mut storage = vec![0_u8; bytes.len() + 2];
                let base = storage.as_ptr() as usize % 8;
                let offset = if base == 7 { 2 } else { 1 };
                storage[offset..offset + bytes.len()].copy_from_slice(&bytes);
                let shifted = &storage[offset..offset + bytes.len()];
                assert_ne!(shifted.as_ptr() as usize % 8, 0, "needs an unaligned base");
                let unaligned = $module::Dataset::from_bytes(shifted).expect("unaligned");

                for body in $module::Body::ALL {
                    let expected = aligned.state(body, JulianDate::J2000).expect("state");
                    let actual = unaligned.state(body, JulianDate::J2000).expect("state");
                    // The aligned fast path reads native `f64` planes; the
                    // unaligned path decodes chunks onto the stack, so the
                    // summation groups differ in the last bits.
                    for (got, want) in actual
                        .position
                        .to_array()
                        .iter()
                        .zip(expected.position.to_array())
                    {
                        assert!(
                            (got - want).abs() <= BATCH_POSITION_TOLERANCE,
                            "{body:?}: unaligned position differs by {:.3e}",
                            (got - want).abs()
                        );
                    }
                    for (got, want) in actual
                        .velocity
                        .to_array()
                        .iter()
                        .zip(expected.velocity.to_array())
                    {
                        assert!(
                            (got - want).abs() <= BATCH_VELOCITY_TOLERANCE,
                            "{body:?}: unaligned velocity differs by {:.3e}",
                            (got - want).abs()
                        );
                    }
                }

                // The batch-by-date kernel is the one that used to assume alignment.
                let times = dates(7);
                let seed = aligned.state($module::Body::Earth, times[0]).expect("seed");
                let mut expected = vec![seed; times.len()];
                let mut actual = vec![seed; times.len()];
                aligned
                    .states_into($module::Body::Earth, &times, &mut expected)
                    .expect("batch");
                unaligned
                    .states_into($module::Body::Earth, &times, &mut actual)
                    .expect("batch");
                for (lane, (got, want)) in actual.iter().zip(&expected).enumerate() {
                    for (got, want) in got.position.to_array().iter().zip(want.position.to_array())
                    {
                        assert!(
                            (got - want).abs() <= BATCH_POSITION_TOLERANCE,
                            "lane {lane}: unaligned batch position differs by {:.3e}",
                            (got - want).abs()
                        );
                    }
                    for (got, want) in got.velocity.to_array().iter().zip(want.velocity.to_array())
                    {
                        assert!(
                            (got - want).abs() <= BATCH_VELOCITY_TOLERANCE,
                            "lane {lane}: unaligned batch velocity differs by {:.3e}",
                            (got - want).abs()
                        );
                    }
                }
            }

            #[test]
            fn empty_batches_are_accepted() {
                let dataset = dataset();
                let seed = dataset
                    .state($module::Body::Earth, JulianDate::J2000)
                    .expect("seed");
                let mut out = vec![seed; 0];
                dataset
                    .states_into($module::Body::Earth, &[], &mut out)
                    .expect("empty dates");
                dataset
                    .states_for_bodies_into(&[], JulianDate::J2000, &mut out)
                    .expect("empty bodies");
            }
        }
    };
}

batch_tests!(a, Variant::A);
batch_tests!(b, Variant::B);
batch_tests!(c, Variant::C);
batch_tests!(d, Variant::D);
batch_tests!(e, Variant::E);
