//! Unit tests for the VSOP87 term loop and the `T^alpha` bookkeeping.
//!
//! The kernels themselves are tested in `octant-series`; here we check that the
//! v4 bank decode, the section loops, the derivative and the
//! argument-range guard are right for every strategy the machine can run.

use super::*;
use crate::dataset::fixture::{self, SectionSpec};
use octant_core::JD_J2000;
use octant_data::{Container, DataError, Verify};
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
    linear_view(&section).expect("linear analytical bank")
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

/// Builds a one-section container with explicit zero-plane flags.
fn container_bytes_with_flags(
    terms: Vec<(f64, f64, f64)>,
    alpha: u8,
    zero_sine: bool,
    zero_cosine: bool,
) -> Vec<u8> {
    let mut section = SectionSpec::new(1, 1, alpha, (JD_J2000 - 1000.0, JD_J2000 + 1000.0), terms);
    section.zero_sine = zero_sine;
    section.zero_cosine = zero_cosine;
    fixture::build(1, 1, 1, vec![section])
}

#[test]
fn zero_sine_flag_matches_an_explicit_zero_plane() {
    let terms = mixed_terms(37, 0x5151_0001);
    let zero_s = container_bytes(terms.clone(), 0);
    let explicit = container_bytes_with_flags(terms.clone(), 0, false, false);

    let zero_view = view_of(&zero_s);
    let explicit_view = view_of(&explicit);
    assert!(!zero_view.has_sine_plane());
    assert!(zero_view.sine_plane().is_zero());
    assert_eq!(zero_view.sine_plane().len(), terms.len());
    assert!(explicit_view.has_sine_plane());
    assert!(!explicit_view.sine_plane().is_zero());
    assert_eq!(zero_view.cosine_plane().len(), terms.len());

    let ts = [0.0_f64, 0.37, -2.0, 6.0];
    for kernel in kernels() {
        for t in ts {
            let (value, rate) = linear_sums(kernel, &zero_view, t);
            let (expected_value, expected_rate) = linear_sums(kernel, &explicit_view, t);
            assert_eq!(value.to_bits(), expected_value.to_bits());
            assert_eq!(rate.to_bits(), expected_rate.to_bits());
            let (position, velocity) = state_terms(kernel, &zero_view, t, 2);
            let (expected_position, expected_velocity) = state_terms(kernel, &explicit_view, t, 2);
            assert_eq!(position.to_bits(), expected_position.to_bits());
            assert_eq!(velocity.to_bits(), expected_velocity.to_bits());
        }
        let (positions, velocities) = state_terms4(kernel, &zero_view, ts, 1);
        let (expected_positions, expected_velocities) = state_terms4(kernel, &explicit_view, ts, 1);
        for lane in 0..4 {
            assert_eq!(
                positions[lane].to_bits(),
                expected_positions[lane].to_bits()
            );
            assert_eq!(
                velocities[lane].to_bits(),
                expected_velocities[lane].to_bits()
            );
        }
    }
}

#[test]
fn zero_cosine_section_uses_the_zero_fast_path() {
    let terms = mixed_terms(53, 0xC051_0002);
    let zero_c = container_bytes_with_flags(terms.clone(), 0, true, true);
    let view = view_of(&zero_c);
    assert!(!view.has_sine_plane());
    assert!(!view.has_cosine_plane());
    assert!(view.sine_plane().is_zero());
    assert!(view.cosine_plane().is_zero());
    assert_eq!(view.cosine_plane().len(), terms.len());
    assert!(matches!(Planes::from_view(&view), Planes::Zero));

    let explicit = container_bytes_with_flags(
        terms
            .iter()
            .map(|&(phi0, phi1, _)| (phi0, phi1, 0.0))
            .collect(),
        0,
        true,
        false,
    );
    let explicit_view = view_of(&explicit);
    assert!(explicit_view.has_cosine_plane());

    let ts = [0.0_f64, 0.5, -1.25, 6.0];
    for kernel in kernels() {
        for t in ts {
            assert_eq!(linear_sums(kernel, &view, t), (0.0, 0.0));
            assert_eq!(position_terms(kernel, &view, t, 3), 0.0);
            assert_eq!(state_terms(kernel, &view, t, 2), (0.0, 0.0));
            let (value, rate) = linear_sums(kernel, &explicit_view, t);
            assert_eq!(value, 0.0);
            assert_eq!(rate, 0.0);
            let (position, velocity) = state_terms(kernel, &explicit_view, t, 2);
            assert_eq!(position, 0.0);
            assert_eq!(velocity, 0.0);
        }
        assert_eq!(state_terms4(kernel, &view, ts, 4), ([0.0; 4], [0.0; 4]));
    }
}

#[test]
fn zero_sine_and_zero_cosine_keep_the_term_count() {
    let terms = mixed_terms(19, 0xB07A_0003);
    let bytes = container_bytes_with_flags(terms.clone(), 1, true, true);
    let view = view_of(&bytes);
    assert_eq!(view.len(), terms.len());
    assert!(!view.has_sine_plane());
    assert!(!view.has_cosine_plane());
    assert_eq!(view.sine_plane().len(), terms.len());
    assert_eq!(view.cosine_plane().len(), terms.len());
    assert_eq!(view.phase0_plane().len(), terms.len());
    assert_eq!(view.phase1_plane().len(), terms.len());
    assert_eq!(position_terms(scalar(), &view, 2.5, 1), 0.0);
    assert_eq!(state_terms(scalar(), &view, 2.5, 1), (0.0, 0.0));
}

#[test]
fn nonzero_explicit_sine_plane_is_rejected() {
    let terms = vec![(0.0, 1.0, 2.0)];
    let bytes = container_bytes_with_flags(terms, 0, false, false);
    let container = Container::parse(&bytes, Verify::HeaderOnly).expect("fixture container");
    let section = container.section(0).expect("one section");
    let base = usize::try_from(section.term_offset).expect("offset");
    let sine = usize::try_from(u64::from_le_bytes(
        section.terms[40..48].try_into().expect("sine offset"),
    ))
    .expect("sine offset");
    let mut mutated = bytes;
    mutated[base + sine] = 1;
    let __header_len = octant_data::HEADER_LEN;
    {
        let bytes = &mut mutated;
        let offset = u64::from_le_bytes(bytes[120..128].try_into().expect("chunk table")) as usize;
        let digests: Vec<[u8; 32]> = bytes[__header_len..offset]
            .chunks(octant_data::CHUNK_SIZE)
            .map(octant_data::sha256)
            .collect();
        for (index, digest) in digests.iter().enumerate() {
            let base = offset + index * 32;
            bytes[base..base + 32].copy_from_slice(digest);
        }
        let mut root = Vec::new();
        root.extend_from_slice(octant_data::ROOT_DOMAIN);
        root.extend_from_slice(&(octant_data::CHUNK_SIZE as u64).to_le_bytes());
        root.extend_from_slice(&((offset - __header_len) as u64).to_le_bytes());
        root.extend_from_slice(&(digests.len() as u64).to_le_bytes());
        for digest in &digests {
            root.extend_from_slice(digest);
        }
        let digest = octant_data::sha256(&root);
        bytes[56..88].copy_from_slice(&digest);
    }

    let spec = crate::dataset::TheorySpec {
        theory_id: 1,
        frame: 1,
        coordinate_system: 1,
        units: 1,
        time_scale: 1,
        bodies: &[1],
    };
    assert!(matches!(
        crate::dataset::parse(&mutated, &spec),
        Err(DataError::InvalidSection)
    ));
}

#[test]
fn max_argument_skips_zero_cosine_sections() {
    let validity = (JD_J2000 - 365.25, JD_J2000 + 365.25);
    let contributing = SectionSpec::new(1, 1, 0, validity, vec![(0.5, 1000.0, 1.0)]);
    let dead = SectionSpec::new(1, 2, 0, validity, vec![(0.0, 1.0e9, 0.0)]).with_zero_cosine();
    let bytes = fixture::build(1, 1, 1, vec![contributing, dead]);
    let container = Container::parse(&bytes, Verify::HeaderOnly).expect("fixture container");
    let bound = max_argument(&container);
    assert!((bound - 1.5).abs() <= 1e-9, "bound was {bound}");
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
