//! Unit tests for the evaluation kernels.

use super::*;
use crate::eval::coeffs::*;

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

/// Serialises `(A, B, C)` triples into container term bytes.
fn term_bytes(values: &[(f64, f64, f64)]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(values.len() * TERM_SIZE);
    for (a, b, c) in values {
        bytes.extend_from_slice(&a.to_le_bytes());
        bytes.extend_from_slice(&b.to_le_bytes());
        bytes.extend_from_slice(&c.to_le_bytes());
    }
    bytes
}

/// Every kernel this machine can run.
fn available_kernels() -> Vec<(KernelKind, Kernels)> {
    let mut kernels = vec![
        (KernelKind::Scalar, scalar::KERNELS),
        (KernelKind::Reference, reference::KERNELS),
    ];
    for kind in [KernelKind::Sse41, KernelKind::Avx2] {
        if let Some(set) = Kernels::for_kind(kind) {
            kernels.push((kind, set));
        }
    }
    kernels
}

/// Tolerance for comparing a kernel against the fused reference.
///
/// Without hardware FMA the portable kernel rounds `C*T + B` once, which shifts
/// the argument by up to half an ULP of its magnitude; the resulting error in
/// `cos` has the same absolute size. Every other kernel fuses the multiply-add
/// and is limited only by the 1 ULP polynomial.
fn tolerance(kind: KernelKind, max_argument: f64) -> f64 {
    match kind {
        KernelKind::Sse41 | KernelKind::Avx2 => 1e-13,
        _ => {
            let rounded_argument = 2.0 * f64::EPSILON * max_argument;
            rounded_argument.max(1e-13)
        }
    }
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
            (amplitude, phase, frequency)
        })
        .collect()
}

#[test]
fn constant_term_alpha_zero() {
    let bytes = term_bytes(&[(2.0, 0.0, 0.0)]);
    let kernels = scalar::KERNELS;
    assert_eq!(position_terms(&kernels, &bytes, 1.25, 0), 2.0);
    let (position, velocity) = state_terms(&kernels, &bytes, 1.25, 0);
    assert_eq!(position, 2.0);
    assert_eq!(velocity, 0.0);
}

#[test]
fn alpha_zero_at_epoch_is_safe() {
    let bytes = term_bytes(&[(1.0, 0.0, 1.0)]);
    let kernels = scalar::KERNELS;
    assert_eq!(state_terms(&kernels, &bytes, 0.0, 0), (1.0, 0.0));
    assert_eq!(position_terms(&kernels, &bytes, 0.0, 0), 1.0);
}

#[test]
fn linear_term_alpha_one() {
    let bytes = term_bytes(&[(1.0, 0.0, 0.0)]);
    let kernels = scalar::KERNELS;
    let t = 0.5;
    let (position, velocity) = state_terms(&kernels, &bytes, t, 1);
    assert!((position - t).abs() <= 1e-15);
    assert!((velocity - 1.0 / DAYS_PER_JULIAN_MILLENNIUM).abs() <= 1e-18);

    let (position, velocity) = state_terms(&kernels, &bytes, 0.0, 1);
    assert_eq!(position, 0.0);
    assert!((velocity - 1.0 / DAYS_PER_JULIAN_MILLENNIUM).abs() <= 1e-18);
}

#[test]
fn cosine_series_and_derivative() {
    let bytes = term_bytes(&[(1.0, 0.0, 1.0)]);
    let kernels = scalar::KERNELS;
    let t = 0.75;
    let (position, velocity) = state_terms(&kernels, &bytes, t, 0);
    assert!((position - t.cos()).abs() <= 1e-15);
    assert!((velocity + t.sin() / DAYS_PER_JULIAN_MILLENNIUM).abs() <= 1e-18);
}

#[test]
fn sum_of_terms() {
    let bytes = term_bytes(&[(1.0, 0.0, 0.0), (2.0, 0.0, 0.0), (-0.5, 0.0, 0.0)]);
    let kernels = scalar::KERNELS;
    assert!((position_terms(&kernels, &bytes, 3.0, 2) - 2.5 * 9.0).abs() <= 1e-14);
}

#[test]
fn derivative_matches_central_difference() {
    let bytes = term_bytes(&[(0.3, 0.1, 0.7), (-1.2, 2.0, -0.4), (0.05, -0.3, 2.1)]);
    let kernels = scalar::KERNELS;
    for alpha in [0_u8, 1, 2, 5] {
        for t in [-0.5_f64, 0.0, 0.25] {
            let h = 1e-7;
            let plus = position_terms(&kernels, &bytes, t + h, alpha);
            let minus = position_terms(&kernels, &bytes, t - h, alpha);
            let numeric = (plus - minus) / (2.0 * h * DAYS_PER_JULIAN_MILLENNIUM);
            let (_, analytical) = state_terms(&kernels, &bytes, t, alpha);
            let tolerance = 1e-6 * analytical.abs().max(1.0);
            assert!(
                (numeric - analytical).abs() <= tolerance,
                "alpha={alpha} t={t}: numeric={numeric} analytical={analytical}"
            );
        }
    }
}

#[test]
fn empty_terms_are_zero() {
    let kernels = scalar::KERNELS;
    assert_eq!(position_terms(&kernels, &[], 1.0, 3), 0.0);
    assert_eq!(state_terms(&kernels, &[], 1.0, 3), (0.0, 0.0));
    let (position, velocity) = state_terms4(&kernels, &[], [1.0; 4], 3);
    assert_eq!(position, [0.0; 4]);
    assert_eq!(velocity, [0.0; 4]);
}

#[test]
fn all_kernels_agree_on_mixed_sections() {
    let kernels = available_kernels();
    assert!(
        kernels.len() >= 2,
        "scalar and reference must always be present"
    );

    let mut worst = 0.0_f64;
    for count in [0_usize, 1, 2, 3, 4, 5, 7, 8, 9, 16, 17, 64, 257] {
        let terms = mixed_terms(count, 0x9E37_79B9_7F4A_7C15 ^ count as u64);
        let bytes = term_bytes(&terms);
        for t in [0.0_f64, 0.37, -2.0, 6.0] {
            let max_argument = terms
                .iter()
                .map(|(_, b, c)| (b + c * t).abs())
                .fold(0.0_f64, f64::max);
            let (reference_cosine, reference_sine) = reference::KERNELS.sums(&bytes, t);
            for (kind, set) in &kernels {
                let allowed = tolerance(*kind, max_argument);
                let (cosine, sine) = set.sums(&bytes, t);
                let scale = reference_cosine.abs().max(1.0);
                let error = (cosine - reference_cosine).abs() / scale;
                worst = worst.max(error);
                assert!(
                    error <= allowed,
                    "{kind:?} n={count} t={t}: cosine {cosine} vs {reference_cosine} \
                     (error {error:.3e} > {allowed:.3e})"
                );
                let scale = reference_sine.abs().max(1.0);
                let error = (sine - reference_sine).abs() / scale;
                worst = worst.max(error);
                assert!(
                    error <= allowed,
                    "{kind:?} n={count} t={t}: sine {sine} vs {reference_sine} \
                     (error {error:.3e} > {allowed:.3e})"
                );
            }
        }
    }
    assert!(worst <= 1e-9, "worst relative deviation {worst}");
}

#[test]
fn position_and_state_kernels_agree() {
    let kernels = available_kernels();
    let bytes = term_bytes(&mixed_terms(97, 12345));
    for t in [0.0_f64, -1.5, 3.25] {
        for (kind, set) in &kernels {
            let (cosine, _) = set.sums(&bytes, t);
            let position = set.cosine_sum(&bytes, t);
            assert!(
                (position - cosine).abs() <= 1e-12 * cosine.abs().max(1.0),
                "{kind:?}: position-only kernel disagrees at t={t}"
            );
        }
    }
}

#[test]
fn batch_kernel_matches_single_calls() {
    let kernels = available_kernels();
    let bytes = term_bytes(&mixed_terms(53, 777));
    let ts = [0.0_f64, 0.5, -1.25, 6.0];
    for (kind, set) in &kernels {
        let (cosines, sines) = set.sums4(&bytes, ts);
        for (lane, t) in ts.iter().enumerate() {
            let (cosine, sine) = set.sums(&bytes, *t);
            assert!(
                (cosines[lane] - cosine).abs() <= 1e-12 * cosine.abs().max(1.0),
                "{kind:?} lane {lane}: cosine differs"
            );
            assert!(
                (sines[lane] - sine).abs() <= 1e-12 * sine.abs().max(1.0),
                "{kind:?} lane {lane}: sine differs"
            );
        }
    }
}

#[test]
fn state4_applies_alpha_per_lane() {
    let kernels = available_kernels();
    let bytes = term_bytes(&mixed_terms(31, 4242));
    let ts = [0.0_f64, 0.25, -3.0, 5.5];
    for (kind, set) in &kernels {
        for alpha in [0_u8, 1, 3, 5] {
            let (positions, velocities) = state_terms4(set, &bytes, ts, alpha);
            for (lane, t) in ts.iter().enumerate() {
                let (position, velocity) = state_terms(set, &bytes, *t, alpha);
                assert!(
                    (positions[lane] - position).abs() <= 1e-12 * position.abs().max(1.0),
                    "{kind:?} alpha={alpha} lane {lane}: position differs"
                );
                assert!(
                    (velocities[lane] - velocity).abs() <= 1e-12 * velocity.abs().max(1.0),
                    "{kind:?} alpha={alpha} lane {lane}: velocity differs"
                );
            }
        }
    }
}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
mod transpose {
    use super::*;

    #[test]
    fn avx2_transposes_four_terms() {
        let Some(_) = Kernels::for_kind(KernelKind::Avx2) else {
            return;
        };
        let mut rng = Rng(0xDEAD_BEEF_1234_5678);
        for _ in 0..32 {
            let mut values = [0.0_f64; 12];
            for value in &mut values {
                *value = rng.next_signed() * 1000.0;
            }
            let (a, b, c) = super::super::x86::test_support::decode4(&values);
            for lane in 0..4 {
                assert_eq!(a[lane], values[lane * 3], "A lane {lane}");
                assert_eq!(b[lane], values[lane * 3 + 1], "B lane {lane}");
                assert_eq!(c[lane], values[lane * 3 + 2], "C lane {lane}");
            }
        }
    }

    #[test]
    fn sse41_transposes_two_terms() {
        let Some(_) = Kernels::for_kind(KernelKind::Sse41) else {
            return;
        };
        let mut rng = Rng(0x0BAD_F00D_CAFE_0001);
        for _ in 0..32 {
            let mut values = [0.0_f64; 6];
            for value in &mut values {
                *value = rng.next_signed() * 1000.0;
            }
            let (a, b, c) = super::super::x86::test_support::decode2(&values);
            for lane in 0..2 {
                assert_eq!(a[lane], values[lane * 3], "A lane {lane}");
                assert_eq!(b[lane], values[lane * 3 + 1], "B lane {lane}");
                assert_eq!(c[lane], values[lane * 3 + 2], "C lane {lane}");
            }
        }
    }

    #[test]
    fn transposed_kernels_handle_every_tail_length() {
        // 1..=9 terms covers all `n % 4` and `n % 2` residues.
        for count in 1_usize..=9 {
            let bytes = term_bytes(&mixed_terms(count, 99 + count as u64));
            let (reference_cosine, reference_sine) = reference::KERNELS.sums(&bytes, 1.25);
            for kind in [KernelKind::Avx2, KernelKind::Sse41] {
                let Some(set) = Kernels::for_kind(kind) else {
                    continue;
                };
                let (cosine, sine) = set.sums(&bytes, 1.25);
                assert!(
                    (cosine - reference_cosine).abs() <= 1e-12 * reference_cosine.abs().max(1.0),
                    "{kind:?} n={count}: cosine"
                );
                assert!(
                    (sine - reference_sine).abs() <= 1e-12 * reference_sine.abs().max(1.0),
                    "{kind:?} n={count}: sine"
                );
            }
        }
    }
}

/// Section bytes may start at any address: `Dataset::from_bytes` takes an
/// arbitrary `&[u8]`, so the kernels must never assume 8-byte alignment.
///
/// This is a real hazard rather than a theoretical one: the batch-by-date
/// kernels used to read `A`, `B`, `C` through `&f64`, which is UB on an
/// unaligned slice even though x86 tolerates the instruction.
#[test]
fn kernels_accept_unaligned_term_slices() {
    let terms = mixed_terms(37, 0xA11F_0001);
    let aligned = term_bytes(&terms);
    // Place the same bytes at an address that is *not* a multiple of 8.
    let mut storage = vec![0_u8; aligned.len() + 2];
    let base = storage.as_ptr() as usize % 8;
    let offset = if base == 7 { 2 } else { 1 };
    storage[offset..offset + aligned.len()].copy_from_slice(&aligned);
    let unaligned = &storage[offset..offset + aligned.len()];
    assert_ne!(
        unaligned.as_ptr() as usize % 8,
        0,
        "the test needs an unaligned base pointer"
    );
    assert_eq!(unaligned, aligned, "same bytes, different address");

    let ts = [0.0_f64, 0.5, -1.25, 6.0];
    for (kind, set) in available_kernels() {
        let aligned_sums = set.sums(&aligned, 1.25);
        let unaligned_sums = set.sums(unaligned, 1.25);
        assert_eq!(aligned_sums, unaligned_sums, "{kind:?}: state");

        let aligned_cosine = set.cosine_sum(&aligned, 1.25);
        let unaligned_cosine = set.cosine_sum(unaligned, 1.25);
        assert_eq!(aligned_cosine, unaligned_cosine, "{kind:?}: position");

        assert_eq!(
            set.sums4(&aligned, ts),
            set.sums4(unaligned, ts),
            "{kind:?}: state4"
        );
    }
}

#[test]
fn max_argument_bounds_every_term() {
    use crate::dataset::fixture::{self, SectionSpec};
    use octant_core::JD_J2000;

    let validity = (JD_J2000 - 365.25, JD_J2000 + 365.25);
    let sections = vec![SectionSpec::new(
        1,
        1,
        0,
        validity,
        vec![(1.0, 0.5, 1000.0), (1.0, -0.25, -3000.0)],
    )];
    let bytes = fixture::build(1, 1, 1, sections);
    let container =
        Container::parse(&bytes, octant_data::Verify::HeaderOnly).expect("fixture container");

    // max|B| + max|C| * max|T| = 0.5 + 3000 * 0.001
    let bound = max_argument(&container);
    assert!((bound - 3.5).abs() <= 1e-9, "bound was {bound}");
}

#[test]
fn select_falls_back_to_reference_for_extreme_arguments() {
    use crate::dataset::fixture::{self, SectionSpec};
    use octant_core::{DAYS_PER_JULIAN_MILLENNIUM, JD_J2000};

    let validity = (JD_J2000 - 10.0, JD_J2000 + 10.0);
    // Frequency large enough that |B + C*T| exceeds MAX_SAFE_ARGUMENT even at
    // |T| ~ 2.7e-5.
    let frequency = MAX_SAFE_ARGUMENT / (10.0 / DAYS_PER_JULIAN_MILLENNIUM) * 2.0;
    let sections = vec![SectionSpec::new(
        1,
        1,
        0,
        validity,
        vec![(1.0, 0.0, frequency)],
    )];
    let bytes = fixture::build(1, 1, 1, sections);
    let container =
        Container::parse(&bytes, octant_data::Verify::HeaderOnly).expect("fixture container");
    assert!(max_argument(&container) > MAX_SAFE_ARGUMENT);
    assert_eq!(Kernels::select(&container).kind(), KernelKind::Reference);
}

#[test]
fn select_uses_a_fast_kernel_for_vsop87_like_arguments() {
    use crate::dataset::fixture::{self, SectionSpec};
    use octant_core::JD_J2000;

    let validity = (JD_J2000 - 1000.0 * 365.25, JD_J2000 + 1000.0 * 365.25);
    let sections = vec![SectionSpec::new(
        1,
        1,
        0,
        validity,
        vec![(1.0, 0.5, 3.9e5), (1.0, -0.25, -1.2e5)],
    )];
    let bytes = fixture::build(1, 1, 1, sections);
    let container =
        Container::parse(&bytes, octant_data::Verify::HeaderOnly).expect("fixture container");
    let kernels = Kernels::select(&container);
    assert_ne!(kernels.kind(), KernelKind::Reference);
    if cfg!(feature = "force-scalar") {
        assert_eq!(kernels.kind(), KernelKind::Scalar);
    }
}

#[test]
fn coefficient_tables_have_the_expected_degree() {
    // Guards against a truncated regeneration of `coeffs.rs`.
    let sin = [SIN_0, SIN_1, SIN_2, SIN_3, SIN_4, SIN_5];
    let cos = [COS_0, COS_1, COS_2, COS_3, COS_4, COS_5];
    assert!(sin[0] < 0.0 && sin[1] > 0.0 && sin[2] < 0.0, "{sin:?}");
    assert!(cos[0] > 0.0 && cos[1] < 0.0 && cos[2] > 0.0, "{cos:?}");
    assert!((sin[0] + 1.0 / 6.0).abs() < 1e-6, "SIN_0 must be ~-1/6");
    assert!((cos[0] - 1.0 / 24.0).abs() < 1e-6, "COS_0 must be ~1/24");
    assert!(sin[5].abs() < 1e-9 && cos[5].abs() < 1e-10);
}
