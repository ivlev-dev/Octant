//! Unit tests for the VSOP87 term loop and the `T^alpha` bookkeeping.
//!
//! The kernels themselves are tested in `octant-series`; here we check that the
//! schema-6 bank decode, the section loops, the derivative and the
//! argument-range guard are right for every strategy the machine can run.

use super::*;
use crate::dataset::fixture::{self, SectionSpec};
use octant_core::JD_J2000;
use octant_data::{Container, Verify};
use octant_series::Strategy;

/// Deterministic pseudo-random generator (xorshift64*).
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `[-1, 1)`.
    fn next_signed(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1_u64 << 52) as f64 * 2.0 - 1.0
    }
}

/// Builds a one-section container and returns its bytes and the bank view.
fn container_bytes(terms: Vec<(f64, f64, f64)>, alpha: u8) -> Vec<u8> {
    fixture::build(
        1,
        1,
        1,
        vec![SectionSpec::new(
            1,
            1,
            alpha,
            (JD_J2000 - 1000.0, JD_J2000 + 1000.0),
            terms,
        )],
    )
}

fn view_of(bytes: &[u8]) -> LinearView<'_> {
    let container = Container::parse(bytes, Verify::HeaderOnly).expect("fixture container");
    let section = container.section(0).expect("one section");
    linear_view(&section).expect("linear schema-6 bank")
}

/// The portable kernel: deterministic and independent of the CPU.
fn scalar() -> KernelSet {
    KernelSet::of(Strategy::Scalar).expect("scalar is always available")
}

/// A representative mix: large and small amplitudes, phases up to `2*pi`, and
/// frequencies that reach the VSOP87 extremes at `|T| = 6`.
fn mixed_terms(count: usize, seed: u64) -> Vec<(f64, f64, f64)> {
    let mut rng = Rng(seed | 1);
    (0..count)
        .map(|index| {
            let amplitude = rng.next_signed() * 10f64.powi((index % 4) as i32);
            let phase = rng.next_signed() * 6.3;
            let frequency = rng.next_signed() * 1.0e5;
            (phase, frequency, amplitude)
        })
        .collect()
}

/// Every kernel this machine can run.
fn kernels() -> Vec<KernelSet> {
    let mut set = vec![
        scalar(),
        KernelSet::of(Strategy::Reference).expect("reference"),
    ];
    for strategy in [Strategy::Sse41, Strategy::Avx2] {
        if let Some(kernel) = KernelSet::of(strategy) {
            set.push(kernel);
        }
    }
    set
}

#[test]
fn constant_term_alpha_zero() {
    let bytes = container_bytes(vec![(0.0, 0.0, 2.0)], 0);
    let view = view_of(&bytes);
    let kernel = scalar();
    assert_eq!(position_terms(kernel, &view, 1.25, 0), 2.0);
    let (position, velocity) = state_terms(kernel, &view, 1.25, 0);
    assert_eq!(position, 2.0);
    assert_eq!(velocity, 0.0);
}

#[test]
fn alpha_zero_at_epoch_is_safe() {
    let bytes = container_bytes(vec![(0.0, 1.0, 1.0)], 0);
    let view = view_of(&bytes);
    let kernel = scalar();
    assert_eq!(state_terms(kernel, &view, 0.0, 0), (1.0, 0.0));
    assert_eq!(position_terms(kernel, &view, 0.0, 0), 1.0);
}

#[test]
fn linear_term_alpha_one() {
    let bytes = container_bytes(vec![(0.0, 0.0, 1.0)], 1);
    let view = view_of(&bytes);
    let kernel = scalar();
    let t = 0.5;
    let (position, velocity) = state_terms(kernel, &view, t, 1);
    assert!((position - t).abs() <= 1e-15);
    assert!((velocity - 1.0 / DAYS_PER_JULIAN_MILLENNIUM).abs() <= 1e-18);

    let (position, velocity) = state_terms(kernel, &view, 0.0, 1);
    assert_eq!(position, 0.0);
    assert!((velocity - 1.0 / DAYS_PER_JULIAN_MILLENNIUM).abs() <= 1e-18);
}

#[test]
fn cosine_series_and_derivative() {
    let bytes = container_bytes(vec![(0.0, 1.0, 1.0)], 0);
    let view = view_of(&bytes);
    let kernel = scalar();
    let t = 0.75;
    let (position, velocity) = state_terms(kernel, &view, t, 0);
    assert!((position - t.cos()).abs() <= 1e-15);
    assert!((velocity + t.sin() / DAYS_PER_JULIAN_MILLENNIUM).abs() <= 1e-18);
}

#[test]
fn sum_of_terms() {
    let bytes = container_bytes(vec![(0.0, 0.0, 1.0), (0.0, 0.0, 2.0), (0.0, 0.0, -0.5)], 2);
    let view = view_of(&bytes);
    let kernel = scalar();
    assert!((position_terms(kernel, &view, 3.0, 2) - 2.5 * 9.0).abs() <= 1e-14);
}

#[test]
fn derivative_matches_central_difference() {
    let bytes = container_bytes(
        vec![(0.1, 0.7, 0.3), (2.0, -0.4, -1.2), (-0.3, 2.1, 0.05)],
        0,
    );
    let view = view_of(&bytes);
    let kernel = scalar();
    for alpha in [0_u8, 1, 2, 5] {
        for t in [-0.5_f64, 0.0, 0.25] {
            let h = 1e-7;
            let plus = position_terms(kernel, &view, t + h, alpha);
            let minus = position_terms(kernel, &view, t - h, alpha);
            let numeric = (plus - minus) / (2.0 * h * DAYS_PER_JULIAN_MILLENNIUM);
            let (_, analytical) = state_terms(kernel, &view, t, alpha);
            let tolerance = 1e-6 * analytical.abs().max(1.0);
            assert!(
                (numeric - analytical).abs() <= tolerance,
                "alpha={alpha} t={t}: numeric={numeric} analytical={analytical}"
            );
        }
    }
}

/// Tolerance for comparing a kernel against the fused reference.
fn tolerance(kernel: KernelSet, max_argument: f64) -> f64 {
    match kernel.strategy() {
        Strategy::Sse41 | Strategy::Avx2 => 1e-9,
        _ => (2.0 * f64::EPSILON * max_argument).max(1e-13),
    }
}

#[test]
fn every_strategy_agrees_on_the_section_loop() {
    let kernels = kernels();
    assert!(kernels.len() >= 2);

    for count in [1_usize, 2, 3, 4, 5, 7, 8, 9, 16, 17, 63, 64, 65, 257] {
        let terms = mixed_terms(count, 0x9E37_79B9_7F4A_7C15 ^ count as u64);
        let bytes = container_bytes(terms.clone(), 0);
        let view = view_of(&bytes);
        for t in [0.0_f64, 0.37, -2.0, 6.0] {
            let max_argument = terms
                .iter()
                .map(|(phase, frequency, _)| (phase + frequency * t).abs())
                .fold(0.0_f64, f64::max);
            let (reference_cosine, reference_sine) = linear_sums(
                KernelSet::of(Strategy::Reference).expect("reference"),
                &view,
                t,
            );
            for kernel in &kernels {
                let allowed = tolerance(*kernel, max_argument);
                let (cosine, sine) = linear_sums(*kernel, &view, t);
                let scale = reference_cosine.abs().max(1.0);
                assert!(
                    (cosine - reference_cosine).abs() / scale <= allowed,
                    "{} n={count} t={t}: cosine {} vs {reference_cosine}",
                    kernel.name(),
                    cosine
                );
                let scale = reference_sine.abs().max(1.0);
                assert!(
                    (sine - reference_sine).abs() / scale <= allowed,
                    "{} n={count} t={t}: sine {} vs {reference_sine}",
                    kernel.name(),
                    sine
                );
            }
        }
    }
}

#[test]
fn position_loop_agrees_with_the_state_loop() {
    let bytes = container_bytes(mixed_terms(97, 12345), 0);
    let view = view_of(&bytes);
    for kernel in kernels() {
        for t in [0.0_f64, -1.5, 3.25] {
            let (cosine, _) = linear_sums(kernel, &view, t);
            let position = position_terms(kernel, &view, t, 0);
            assert!(
                (position - cosine).abs() <= 1e-12 * cosine.abs().max(1.0),
                "{}: position-only loop disagrees at t={t}",
                kernel.name()
            );
        }
    }
}

#[test]
fn four_dates_match_four_single_evaluations() {
    let bytes = container_bytes(mixed_terms(53, 777), 0);
    let view = view_of(&bytes);
    let ts = [0.0_f64, 0.5, -1.25, 6.0];
    for kernel in kernels() {
        for alpha in [0_u8, 1, 3, 5] {
            let (positions, velocities) = state_terms4(kernel, &view, ts, alpha);
            for (lane, t) in ts.iter().enumerate() {
                let (position, velocity) = state_terms(kernel, &view, *t, alpha);
                assert!(
                    (positions[lane] - position).abs() <= 1e-12 * position.abs().max(1.0),
                    "{} alpha={alpha} lane {lane}: position differs",
                    kernel.name()
                );
                assert!(
                    (velocities[lane] - velocity).abs() <= 1e-12 * velocity.abs().max(1.0),
                    "{} alpha={alpha} lane {lane}: velocity differs",
                    kernel.name()
                );
            }
        }
    }
}

/// Section banks may start at any address: `Dataset::from_bytes` takes an
/// arbitrary `&[u8]`, and the plane decoder must not assume alignment.
#[test]
fn unaligned_sections_are_handled() {
    let bytes = container_bytes(mixed_terms(37, 0xA11F_0001), 0);
    let mut storage = vec![0_u8; bytes.len() + 2];
    let base = storage.as_ptr() as usize % 8;
    let offset = if base == 7 { 2 } else { 1 };
    storage[offset..offset + bytes.len()].copy_from_slice(&bytes);
    let unaligned = &storage[offset..offset + bytes.len()];
    assert_ne!(
        unaligned.as_ptr() as usize % 8,
        0,
        "needs an unaligned base"
    );
    let aligned_view = view_of(&bytes);
    let unaligned_view = view_of(unaligned);
    for kernel in kernels() {
        for t in [1.25_f64, -3.0] {
            let (aligned_value, aligned_rate) = linear_sums(kernel, &aligned_view, t);
            let (unaligned_value, unaligned_rate) = linear_sums(kernel, &unaligned_view, t);
            // The aligned path reads native `f64` planes; the fallback decodes
            // chunks onto the stack, so the summation groups differ in the last
            // bits. Both are the same series with the same kernel.
            let value_scale = aligned_value.abs().max(1.0);
            let rate_scale = aligned_rate.abs().max(1.0);
            assert!(
                (aligned_value - unaligned_value).abs() <= 1e-12 * value_scale,
                "{} t={t}: value {} vs {aligned_value}",
                kernel.name(),
                unaligned_value
            );
            assert!(
                (aligned_rate - unaligned_rate).abs() <= 1e-12 * rate_scale,
                "{} t={t}: rate {} vs {aligned_rate}",
                kernel.name(),
                unaligned_rate
            );
        }
    }
}

#[test]
fn max_argument_bounds_every_term() {
    let validity = (JD_J2000 - 365.25, JD_J2000 + 365.25);
    let sections = vec![SectionSpec::new(
        1,
        1,
        0,
        validity,
        vec![(0.5, 1000.0, 1.0), (-0.25, -3000.0, 1.0)],
    )];
    let bytes = fixture::build(1, 1, 1, sections);
    let container = Container::parse(&bytes, Verify::HeaderOnly).expect("fixture container");

    // max|phi0| + max|phi1| * max|T| = 0.5 + 3000 * 0.001
    let bound = max_argument(&container);
    assert!((bound - 3.5).abs() <= 1e-9, "bound was {bound}");
}

#[test]
fn extreme_arguments_fall_back_to_the_reference_kernel() {
    let validity = (JD_J2000 - 10.0, JD_J2000 + 10.0);
    let frequency = octant_series::LIMIT / (10.0 / DAYS_PER_JULIAN_MILLENNIUM) * 2.0;
    let sections = vec![SectionSpec::new(
        1,
        1,
        0,
        validity,
        vec![(0.0, frequency, 1.0)],
    )];
    let bytes = fixture::build(1, 1, 1, sections);
    let container = Container::parse(&bytes, Verify::HeaderOnly).expect("fixture container");
    assert!(max_argument(&container) > octant_series::LIMIT);
    assert_eq!(
        KernelSet::select(max_argument(&container)).strategy(),
        Strategy::Reference
    );
}

#[test]
fn vsop87_like_arguments_keep_a_fast_kernel() {
    let validity = (JD_J2000 - 1000.0 * 365.25, JD_J2000 + 1000.0 * 365.25);
    let sections = vec![SectionSpec::new(
        1,
        1,
        0,
        validity,
        vec![(0.5, 4.7e5, 1.0), (-0.25, -1.2e5, 1.0)],
    )];
    let bytes = fixture::build(1, 1, 1, sections);
    let container = Container::parse(&bytes, Verify::HeaderOnly).expect("fixture container");
    let kernel = KernelSet::select(max_argument(&container));
    assert_ne!(kernel.strategy(), Strategy::Reference);
    if cfg!(feature = "force-scalar") {
        assert_eq!(kernel.strategy(), Strategy::Scalar);
    }
}
