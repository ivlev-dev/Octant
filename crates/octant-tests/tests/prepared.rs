//! The opt-in SoA prepared dataset against the borrowed one.
//!
//! `Dataset::prepare` copies every `A`, `B`, `C` term into three `f64` columns
//! once. These tests pin what that copy must not change:
//!
//! * position, velocity, batch-of-dates and batch-of-bodies results;
//! * metadata, validity intervals and out-of-range errors;
//! * the `parallel` feature (the suite is meant to be run with and without it —
//!   `states_for_bodies_into` is compared against per-body calls either way).

#![cfg(feature = "prepared")]

use octant_core::{DAYS_PER_JULIAN_MILLENNIUM, JD_J2000, JulianDate, Tdb};
use octant_tests::{Variant, load_bytes};

/// Tolerance between the prepared and borrowed dataset.
///
/// Both use the same kernel and the same term order, so the expected difference
/// is zero; the bound leaves room for the last bits if a kernel changes.
const TOLERANCE: f64 = 1e-12;

fn leaks(bytes: Vec<u8>) -> &'static [u8] {
    Box::leak(bytes.into_boxed_slice())
}

/// Epochs covering `T = 0` and both sides, inside every body's window.
fn epochs() -> Vec<f64> {
    [-0.9, -0.35, 0.0, 0.25, 0.5, 0.9, 1.5, 1.9]
        .into_iter()
        .map(|t| JD_J2000 + t * DAYS_PER_JULIAN_MILLENNIUM)
        .collect()
}

fn date(jd: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(jd).expect("finite date")
}

macro_rules! prepared_tests {
    ($module:ident, $variant:expr) => {
        mod $module {
            use super::*;
            use octant_tests::$module;

            fn datasets() -> ($module::Dataset<'static>, $module::PreparedDataset<'static>) {
                let bytes = leaks(load_bytes($variant));
                let dataset = $module::Dataset::from_bytes(bytes).expect("dataset");
                let prepared = dataset.prepare();
                (dataset, prepared)
            }

            fn max_delta(got: [f64; 3], want: [f64; 3]) -> f64 {
                got.iter()
                    .zip(want)
                    .map(|(got, want)| (got - want).abs())
                    .fold(0.0_f64, f64::max)
            }

            #[test]
            fn single_point_matches_the_borrowed_dataset() {
                let (dataset, prepared) = datasets();
                let mut worst_position = 0.0_f64;
                let mut worst_velocity = 0.0_f64;
                for body in $module::Body::ALL {
                    for jd in epochs() {
                        let time = date(jd);
                        let Ok(want) = dataset.state(body, time) else {
                            continue;
                        };
                        let got = prepared.state(body, time).expect("prepared state");
                        let position = max_delta(got.position.to_array(), want.position.to_array());
                        let velocity = max_delta(got.velocity.to_array(), want.velocity.to_array());
                        assert!(
                            position <= TOLERANCE,
                            "{:?} {:?} jd={jd}: position off by {position:.3e}",
                            $variant,
                            body
                        );
                        assert!(
                            velocity <= TOLERANCE,
                            "{:?} {:?} jd={jd}: velocity off by {velocity:.3e}",
                            $variant,
                            body
                        );

                        let want_position = dataset
                            .position(body, time)
                            .expect("borrowed position")
                            .to_array();
                        let got_position = prepared
                            .position(body, time)
                            .expect("prepared position")
                            .to_array();
                        let position = max_delta(got_position, want_position);
                        assert!(
                            position <= TOLERANCE,
                            "{:?} {:?} jd={jd}: position-only off by {position:.3e}",
                            $variant,
                            body
                        );

                        worst_position = worst_position.max(position);
                        worst_velocity = worst_velocity.max(velocity);
                    }
                }
                eprintln!(
                    "{:?}: prepared vs borrowed worst position {worst_position:.3e} AU, \
                     velocity {worst_velocity:.3e} AU/day",
                    $variant
                );
            }

            #[test]
            fn metadata_and_validity_are_preserved() {
                let (dataset, prepared) = datasets();
                assert_eq!(
                    prepared.container().header().theory_id,
                    dataset.container().header().theory_id
                );
                assert_eq!(
                    prepared.container().metadata(),
                    dataset.container().metadata()
                );
                assert_eq!(prepared.kernel_name(), dataset.kernel_name());
                for body in $module::Body::ALL {
                    assert_eq!(
                        prepared.container().body_validity(body.body_id()),
                        dataset.container().body_validity(body.body_id()),
                        "validity of {body:?}"
                    );
                }

                // Every term is copied once: 24 bytes per term, three columns.
                let terms: usize = dataset
                    .container()
                    .sections()
                    .map(|section| usize::try_from(section.term_count).expect("term count"))
                    .sum();
                assert_eq!(prepared.term_count(), terms);
                assert_eq!(prepared.column_bytes(), terms * 24);
            }

            #[test]
            fn out_of_range_errors_match() {
                let (dataset, prepared) = datasets();
                let body = $module::Body::ALL[0];
                let (_, end) = dataset
                    .container()
                    .body_validity(body.body_id())
                    .expect("validity");
                let outside = date(end + 1.0);
                assert!(matches!(
                    dataset.position(body, outside),
                    Err(octant_vsop87::EvalError::OutOfRange { .. })
                ));
                assert!(matches!(
                    prepared.position(body, outside),
                    Err(octant_vsop87::EvalError::OutOfRange { .. })
                ));
                assert!(matches!(
                    prepared.state(body, outside),
                    Err(octant_vsop87::EvalError::OutOfRange { .. })
                ));
            }

            #[test]
            fn date_batches_match_single_predictions() {
                let (dataset, prepared) = datasets();
                let body = $module::Body::Earth;
                // 1..=9 covers every four-lane residue and the scalar tail.
                for count in 1_usize..=9 {
                    let times: Vec<JulianDate<Tdb>> = (0..count)
                        .map(|index| date(JD_J2000 + f64::from(index as u32) * 17.5))
                        .collect();
                    let seed = prepared.state(body, times[0]).expect("seed");
                    let mut out = vec![seed; count];
                    prepared.states_into(body, &times, &mut out).expect("batch");
                    for (index, time) in times.iter().enumerate() {
                        let single = prepared.state(body, *time).expect("single");
                        let position =
                            max_delta(out[index].position.to_array(), single.position.to_array());
                        let velocity =
                            max_delta(out[index].velocity.to_array(), single.velocity.to_array());
                        assert!(
                            position <= TOLERANCE,
                            "count={count} index={index}: position off by {position:.3e}"
                        );
                        assert!(
                            velocity <= TOLERANCE,
                            "count={count} index={index}: velocity off by {velocity:.3e}"
                        );
                    }

                    // The borrowed batch must agree lane by lane as well.
                    let mut borrowed = vec![seed; count];
                    dataset
                        .states_into(body, &times, &mut borrowed)
                        .expect("borrowed batch");
                    for (index, (got, want)) in out.iter().zip(&borrowed).enumerate() {
                        let position = max_delta(got.position.to_array(), want.position.to_array());
                        let velocity = max_delta(got.velocity.to_array(), want.velocity.to_array());
                        assert!(
                            position <= TOLERANCE,
                            "count={count} index={index}: batches differ by {position:.3e}"
                        );
                        assert!(
                            velocity <= TOLERANCE,
                            "count={count} index={index}: batches differ by {velocity:.3e}"
                        );
                    }
                }
            }

            #[test]
            fn body_batches_match_single_predictions() {
                let (dataset, prepared) = datasets();
                let all = &$module::Body::ALL;
                let time = date(JD_J2000 + 123.0);
                let seed = prepared.state(all[0], time).expect("seed");
                let mut out = vec![seed; all.len()];
                prepared
                    .states_for_bodies_into(all, time, &mut out)
                    .expect("body batch");
                for (index, body) in all.iter().enumerate() {
                    let single = prepared.state(*body, time).expect("single");
                    assert_eq!(
                        out[index].position.to_array().map(f64::to_bits),
                        single.position.to_array().map(f64::to_bits),
                        "prepared body batch is not bit-identical for {body:?}"
                    );

                    let want = dataset.state(*body, time).expect("borrowed");
                    let position =
                        max_delta(out[index].position.to_array(), want.position.to_array());
                    let velocity =
                        max_delta(out[index].velocity.to_array(), want.velocity.to_array());
                    assert!(
                        position <= TOLERANCE,
                        "{:?}: {body:?} batch position off by {position:.3e}",
                        $variant
                    );
                    assert!(
                        velocity <= TOLERANCE,
                        "{:?}: {body:?} batch velocity off by {velocity:.3e}",
                        $variant
                    );
                }
            }
        }
    };
}

prepared_tests!(a, Variant::A);
prepared_tests!(b, Variant::B);
prepared_tests!(c, Variant::C);
prepared_tests!(d, Variant::D);
prepared_tests!(e, Variant::E);
