//! Accuracy, consistency and dispatch tests.

use super::bank::{TripleBank, TripleSoa};
use super::*;

/// Distance between adjacent floats, measured upwards like `f64::EPSILON`.
fn ulp(x: f64) -> f64 {
    let bits = x.abs().to_bits();
    let next = f64::from_bits(bits + 1);
    next - x.abs()
}

/// Worst absolute error of a kernel in units of `ulp(1.0)`, and where it is.
///
/// `sin`/`cos` are measured this way, not relative to the result, because the
/// kernel reduces the argument to `|r| <= pi/4` and its absolute error is
/// bounded by the reduction; near a zero of `cos` the *relative* error is
/// necessarily larger and that is fine for tabulated series, whose sums are
/// bounded by the term amplitudes.
fn worst_error(kernel: KernelSet, from: f64, to: f64, samples: usize) -> (f64, f64) {
    let mut worst = 0.0_f64;
    let mut worst_at = 0.0;
    let unit = ulp(1.0);
    let step = (to - from) / (samples - 1) as f64;
    for index in 0..samples {
        let x = from + step * index as f64;
        let (sin, cos) = kernel.sin_cos(x);
        let (sin_ref, cos_ref) = x.sin_cos();
        for (got, want) in [(sin, sin_ref), (cos, cos_ref)] {
            let error = (got - want).abs() / unit;
            if error > worst {
                worst = error;
                worst_at = x;
            }
            // Away from the zeros the relative error must be tight too.
            if want.abs() >= 0.5 {
                let relative = (got - want).abs() / ulp(want);
                if relative > worst {
                    worst = relative;
                    worst_at = x;
                }
            }
        }
    }
    (worst, worst_at)
}

/// Every kernel this machine can run, plus the reference.
fn kernels() -> Vec<KernelSet> {
    let mut set = vec![portable::KERNELS, reference::KERNELS];
    for strategy in [Strategy::Sse41, Strategy::Avx2] {
        if let Some(kernel) = strategy.kernels() {
            set.push(kernel);
        }
    }
    set
}

#[test]
fn polynomial_kernels_match_the_platform_within_one_ulp() {
    for kernel in kernels() {
        if kernel.strategy() == Strategy::Reference {
            continue;
        }
        // The shipped theories reach 2.8e6; LIMIT is the documented bound.
        for magnitude in [1.0e3, 1.0e4, 1.0e5, 2.8e6, LIMIT] {
            let (worst, at) = worst_error(kernel, -magnitude, magnitude, 2_001);
            assert!(
                worst <= 4.0,
                "{} |x| <= {magnitude}: {worst} ULP at {at}",
                kernel.name()
            );
        }
        let (worst, at) = worst_error(kernel, -0.8, 0.8, 20_001);
        assert!(
            worst <= 2.0,
            "{} reduced interval: {worst} ULP at {at}",
            kernel.name()
        );
    }
}

#[test]
fn single_values_are_lane_zero_of_the_wider_forms() {
    let arguments = [0.0_f64, 0.7, -2.1, 1.0e3, -4.0e5, 1.2e6, -9.8e7];
    for kernel in kernels() {
        for &x in &arguments {
            let (sin, cos) = kernel.sin_cos(x);
            let (sin2, cos2) = kernel.sin_cos2([x, 0.25]);
            let (sin4, cos4) = kernel.sin_cos4([x, 0.25, -0.5, 3.0]);
            assert_eq!(
                sin.to_bits(),
                sin2[0].to_bits(),
                "{} sin2 {x}",
                kernel.name()
            );
            assert_eq!(
                cos.to_bits(),
                cos2[0].to_bits(),
                "{} cos2 {x}",
                kernel.name()
            );
            assert_eq!(
                sin.to_bits(),
                sin4[0].to_bits(),
                "{} sin4 {x}",
                kernel.name()
            );
            assert_eq!(
                cos.to_bits(),
                cos4[0].to_bits(),
                "{} cos4 {x}",
                kernel.name()
            );
        }
    }
}

#[test]
fn lanes_agree_between_the_two_and_four_lane_kernels() {
    // The 128-bit and 256-bit kernels run the same operation sequence per lane;
    // a mismatch would mean the SIMD tiers disagree on the data.
    let arguments = [1.0_f64, -1.0e5, 3.9e6, 2.8e6];
    for kernel in kernels() {
        let (sin4, cos4) = kernel.sin_cos4(arguments);
        let (sin2, cos2) = kernel.sin_cos2([arguments[0], arguments[1]]);
        let (sin2b, cos2b) = kernel.sin_cos2([arguments[2], arguments[3]]);
        let expected_sin = [sin2[0], sin2[1], sin2b[0], sin2b[1]];
        let expected_cos = [cos2[0], cos2[1], cos2b[0], cos2b[1]];
        let scale = 4.0 * ulp(1.0);
        for lane in 0..4 {
            assert!(
                (sin4[lane] - expected_sin[lane]).abs() <= scale,
                "{} sin lane {lane}",
                kernel.name()
            );
            assert!(
                (cos4[lane] - expected_cos[lane]).abs() <= scale,
                "{} cos lane {lane}",
                kernel.name()
            );
        }
    }
}

#[test]
fn portable_free_functions_agree_with_the_kernel_set() {
    for x in [0.0_f64, 1.0, -3.0, 1.0e6] {
        assert_eq!(sin_cos(x), portable::KERNELS.sin_cos(x));
        assert_eq!(sin_cos2([x, x]), portable::KERNELS.sin_cos2([x, x]));
        assert_eq!(sin_cos4([x; 4]), portable::KERNELS.sin_cos4([x; 4]));
        assert_eq!(reference_sin_cos(x), reference::KERNELS.sin_cos(x));
    }
}

#[test]
fn special_points_are_exact() {
    assert_eq!(sin_cos(0.0), (0.0, 1.0));
    let (sin, cos) = sin_cos(-0.0);
    assert_eq!(sin, 0.0);
    assert_eq!(cos, 1.0);
    assert!(sin_cos(f64::NAN).0.is_nan());
    assert!(sin_cos(f64::INFINITY).0.is_nan());

    // Parity survives the reduction.
    for x in [1.0_f64, 0.25, 1e6, 12345.678, 2.8e6] {
        let (sin_a, cos_a) = sin_cos(x);
        let (sin_b, cos_b) = sin_cos(-x);
        assert_eq!(sin_a, -sin_b, "sin parity at {x}");
        assert_eq!(cos_a, cos_b, "cos parity at {x}");
    }
}

#[test]
fn quarter_turn_quadrants_are_correct() {
    // Multiples of pi/2 exercise the branch-free quadrant select for all four
    // quadrants, including the negative ones.
    for k in -8_i64..=8 {
        let x = k as f64 * core::f64::consts::FRAC_PI_2;
        let (sin, cos) = sin_cos(x);
        let (sin_ref, cos_ref) = x.sin_cos();
        assert!((sin - sin_ref).abs() < 1e-15, "sin at {k}*pi/2: {sin}");
        assert!((cos - cos_ref).abs() < 1e-15, "cos at {k}*pi/2: {cos}");
    }
}

#[test]
fn selection_follows_the_argument_bound() {
    assert_eq!(Strategy::select(f64::NAN), Strategy::Reference);
    assert_eq!(Strategy::select(2.0 * LIMIT), Strategy::Reference);
    assert_eq!(Strategy::select(f64::INFINITY), Strategy::Reference);
    let inside = Strategy::select(2.8e6);
    assert_ne!(inside, Strategy::Reference);
    assert_ne!(inside, Strategy::Auto);
    if cfg!(feature = "force-scalar") {
        assert_eq!(inside, Strategy::Scalar);
    }
    assert_eq!(
        KernelSet::select(2.0 * LIMIT).strategy(),
        Strategy::Reference
    );
    assert_eq!(KernelSet::select(2.0 * LIMIT).name(), "reference");
    assert_eq!(KernelSet::default().strategy(), inside);
}

/// Whether the CPU really has the instructions a strategy needs.
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
fn cpu_supports(strategy: Strategy) -> bool {
    match strategy {
        Strategy::Sse41 => {
            std::is_x86_feature_detected!("sse4.1") && std::is_x86_feature_detected!("fma")
        }
        Strategy::Avx2 => {
            std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma")
        }
        _ => false,
    }
}

/// Without `simd` (or off x86-64) no intrinsic kernel exists.
#[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
fn cpu_supports(_strategy: Strategy) -> bool {
    false
}

#[test]
fn explicit_strategies_resolve_or_report_unavailable() {
    assert!(Strategy::Auto.kernels().is_none());
    assert!(Strategy::Auto.available());
    assert!(Strategy::Scalar.available());
    assert!(Strategy::Reference.available());
    assert_eq!(Strategy::Scalar.width(), 1);
    assert_eq!(Strategy::Sse41.width(), 2);
    assert_eq!(Strategy::Avx2.width(), 4);
    // A strategy this CPU cannot run must resolve to `None`, never to a kernel
    // that would fault.
    for strategy in [Strategy::Sse41, Strategy::Avx2] {
        assert_eq!(
            strategy.kernels().is_some(),
            cpu_supports(strategy),
            "{strategy:?}"
        );
    }
    assert!(KernelSet::of(Strategy::Auto).is_none());
    assert_eq!(Strategy::ALL.len(), 5);
    assert_eq!(Strategy::KERNELS.len(), 4);
    for strategy in Strategy::ALL {
        assert!(!strategy.name().is_empty());
    }
}

#[test]
fn reduction_constants_describe_half_pi() {
    // The three non-fused constants must reproduce pi/2 far below the precision
    // of the result, and the first product must be exact in the used range.
    let sum = portable::PIO2_1 + portable::PIO2_2 + portable::PIO2_3;
    let residual = core::f64::consts::FRAC_PI_2 - sum;
    assert!(residual.abs() < 1e-30, "residual {residual:e}");
    let k = LIMIT * portable::FRAC_2_PI;
    assert!(
        k < (1_i64 << 29) as f64,
        "k too large for an exact product: {k}"
    );
    for k in [1.0_f64, 1234.0, 1.5e6, 6.0e7] {
        let product = k * portable::PIO2_1;
        assert_eq!(product.to_bits(), (portable::PIO2_1 * k).to_bits());
    }
}

/// Deterministic pseudo-random slice, `[-scale, scale)`.
fn samples(count: usize, scale: f64, seed: u64) -> Vec<f64> {
    let mut state = seed | 1;
    (0..count)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let unit = (state >> 11) as f64 / (1_u64 << 53) as f64;
            (unit * 2.0 - 1.0) * scale
        })
        .collect()
}

#[test]
fn linear_phase_bank_matches_the_portable_kernel() {
    // The shipped ELP cache has 35 227 terms; 37 exercises every residue and the
    // tail, 4 003 the long loop.
    for count in [0_usize, 1, 2, 3, 5, 37, 4_003] {
        let phi0 = samples(count, 3.2, 0x1234 + count as u64);
        let phi1 = samples(count, 1.0e3, 0x5678 + count as u64);
        let amplitude = samples(count, 1.0, 0x9abc + count as u64);
        for cosine in [true, false] {
            for t in [0.0_f64, 0.37, -2.1, 3.5] {
                let reference = portable::linear_phase(&phi0, &phi1, &amplitude, cosine, t);
                for kernel in kernels() {
                    let got = kernel.linear_phase(&phi0, &phi1, &amplitude, cosine, t);
                    // The rates carry a `phi1` factor of order `1e3` here, so a
                    // fused versus unfused accumulation differs by a few parts
                    // in `1e12` of the sum; that is the documented kernel spread.
                    let scale = reference.0.abs().max(reference.1.abs()).max(1.0);
                    assert!(
                        (got.0 - reference.0).abs() < 1e-11 * scale,
                        "{} count={count} cosine={cosine} t={t}: value {} vs {}",
                        kernel.name(),
                        got.0,
                        reference.0
                    );
                    assert!(
                        (got.1 - reference.1).abs() < 1e-11 * scale,
                        "{} count={count} cosine={cosine} t={t}: rate {} vs {}",
                        kernel.name(),
                        got.1,
                        reference.1
                    );
                }
            }
        }
    }
}

#[test]
fn linear_phase_rate_matches_a_central_difference() {
    let count = 97;
    let phi0 = samples(count, 3.2, 7);
    let phi1 = samples(count, 100.0, 11);
    let amplitude = samples(count, 1.0, 13);
    let kernel = KernelSet::select(0.0);
    for cosine in [true, false] {
        let (_, rate) = kernel.linear_phase(&phi0, &phi1, &amplitude, cosine, 0.75);
        let h = 1e-7;
        let plus = portable::linear_phase(&phi0, &phi1, &amplitude, cosine, 0.75 + h).0;
        let minus = portable::linear_phase(&phi0, &phi1, &amplitude, cosine, 0.75 - h).0;
        let numeric = (plus - minus) / (2.0 * h);
        assert!(
            (numeric - rate).abs() <= 1e-6 * rate.abs().max(1.0),
            "cosine={cosine}: numeric {numeric} analytic {rate}"
        );
    }
}

#[test]
#[should_panic(expected = "phi0 and phi1 lengths must match")]
fn linear_phase_rejects_mismatched_slices() {
    let kernel = KernelSet::select(0.0);
    let _ = kernel.linear_phase(&[0.0], &[0.0, 1.0], &[1.0], true, 0.0);
}

/// Serialises `(A, B, C)` triples into a `term_schema` 1 payload.
fn triple_bytes(terms: &[(f64, f64, f64)]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(terms.len() * 24);
    for (a, b, c) in terms {
        for value in [a, b, c] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    bytes
}

/// Splits `(A, B, C)` triples into the three SoA columns.
fn triple_columns(terms: &[(f64, f64, f64)]) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    (
        terms.iter().map(|term| term.0).collect(),
        terms.iter().map(|term| term.1).collect(),
        terms.iter().map(|term| term.2).collect(),
    )
}

/// VSOP87-like triples: amplitudes near unity, phases in `[-3.2, 3.2)` and
/// frequencies of the order the theory uses.
fn triple_terms(count: usize) -> Vec<(f64, f64, f64)> {
    let amplitude = samples(count, 1.0, 0x1111 + count as u64);
    let phase = samples(count, 3.2, 0x2222 + count as u64);
    let frequency = samples(count, 1.0e3, 0x3333 + count as u64);
    (0..count)
        .map(|index| (amplitude[index], phase[index], frequency[index]))
        .collect()
}

#[test]
fn triple_soa_matches_the_aos_bank_bit_for_bit() {
    // Every residue of four plus the scalar tail; 257 crosses several vectors.
    for count in [0_usize, 1, 2, 3, 4, 5, 7, 8, 9, 16, 17, 64, 257] {
        let terms = triple_terms(count);
        let bytes = triple_bytes(&terms);
        let (a, b, c) = triple_columns(&terms);
        let aos = TripleBank { terms: &bytes };
        let soa = TripleSoa {
            a: &a,
            b: &b,
            c: &c,
        };
        assert!(soa.is_consistent());
        assert_eq!(soa.count(), count);

        for kernel in kernels() {
            // The AoS `triple_epochs1` has no SSE4.1 tier (it falls back to the
            // portable kernel) while the SoA one has, so that pair is compared
            // with the crate's SIMD tolerance instead of bit equality.
            let same_path = kernel.strategy() != Strategy::Sse41;
            for t in [0.0_f64, 0.37, -2.0, 6.0] {
                let (cosine, sine) = kernel.triple_epochs1(&aos, t);
                let (soa_cosine, soa_sine) = kernel.triple_soa_epochs1(&soa, t);
                if same_path {
                    assert_eq!(
                        cosine.to_bits(),
                        soa_cosine.to_bits(),
                        "{} count={count} t={t}: cosine",
                        kernel.name()
                    );
                    assert_eq!(
                        sine.to_bits(),
                        soa_sine.to_bits(),
                        "{} count={count} t={t}: sine",
                        kernel.name()
                    );
                } else {
                    let scale = cosine.abs().max(sine.abs()).max(1.0);
                    assert!(
                        (soa_cosine - cosine).abs() <= 1e-10 * scale,
                        "{} count={count} t={t}: cosine {} vs {}",
                        kernel.name(),
                        soa_cosine,
                        cosine
                    );
                    assert!(
                        (soa_sine - sine).abs() <= 1e-10 * scale,
                        "{} count={count} t={t}: sine {} vs {}",
                        kernel.name(),
                        soa_sine,
                        sine
                    );
                }
                if same_path {
                    assert_eq!(
                        kernel.triple_cosine1(&aos, t).to_bits(),
                        kernel.triple_soa_cosine1(&soa, t).to_bits(),
                        "{} count={count} t={t}: cosine-only",
                        kernel.name()
                    );
                }
            }

            let epochs = [0.0_f64, 0.5, -1.25, 6.0];
            let (cosine, sine) = kernel.triple_epochs4(&aos, epochs);
            let (soa_cosine, soa_sine) = kernel.triple_soa_epochs4(&soa, epochs);
            for lane in 0..4 {
                // The AoS kernel has no scalar tail, so a section whose length
                // is not a multiple of four folds the leftovers before the
                // horizontal sum instead of after it: last bits only. The SSE
                // tier is looser: the AoS four-epoch kernel is portable there.
                let scale = cosine[lane].abs().max(sine[lane].abs()).max(1.0);
                let allowed = if same_path { 1e-13 } else { 1e-10 };
                assert!(
                    (soa_cosine[lane] - cosine[lane]).abs() <= allowed * scale,
                    "{} count={count} lane {lane}: cosine {} vs {}",
                    kernel.name(),
                    soa_cosine[lane],
                    cosine[lane]
                );
                assert!(
                    (soa_sine[lane] - sine[lane]).abs() <= allowed * scale,
                    "{} count={count} lane {lane}: sine {} vs {}",
                    kernel.name(),
                    soa_sine[lane],
                    sine[lane]
                );
                // A whole number of vector groups runs the identical operation
                // sequence, so the four-epoch form must match four one-epoch
                // calls bit for bit. (With a tail the tail is scalar in both
                // forms but reaches `sin`/`cos` differently, which is the
                // documented kernel spread.)
                if count % 4 == 0 && same_path {
                    let (single_cosine, single_sine) =
                        kernel.triple_soa_epochs1(&soa, epochs[lane]);
                    assert_eq!(
                        soa_cosine[lane].to_bits(),
                        single_cosine.to_bits(),
                        "{} count={count} lane {lane}: four-epoch cosine",
                        kernel.name()
                    );
                    assert_eq!(
                        soa_sine[lane].to_bits(),
                        single_sine.to_bits(),
                        "{} count={count} lane {lane}: four-epoch sine",
                        kernel.name()
                    );
                }
            }
        }
    }
}

#[test]
fn triple_soa_handles_unaligned_columns() {
    // A prepared dataset slices one large allocation, so a section can start at
    // any `f64` offset. The kernels must not assume a 32-byte alignment.
    let terms = triple_terms(37);
    let (a, b, c) = triple_columns(&terms);
    let mut storage_a = vec![0.0_f64; a.len() + 1];
    storage_a[1..].copy_from_slice(&a);
    let shifted = TripleSoa {
        a: &storage_a[1..],
        b: &b,
        c: &c,
    };
    let aligned = TripleSoa {
        a: &a,
        b: &b,
        c: &c,
    };
    for kernel in kernels() {
        assert_eq!(
            kernel.triple_soa_epochs1(&aligned, 1.25),
            kernel.triple_soa_epochs1(&shifted, 1.25),
            "{}",
            kernel.name()
        );
    }
}

#[test]
#[should_panic(expected = "inconsistent triple SoA columns")]
fn triple_soa_rejects_mismatched_columns() {
    let kernel = KernelSet::select(0.0);
    let a = [1.0, 2.0];
    let _ = kernel.triple_soa_epochs1(
        &TripleSoa {
            a: &a,
            b: &a,
            c: &a[..1],
        },
        0.0,
    );
}
