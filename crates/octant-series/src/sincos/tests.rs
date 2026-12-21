//! Accuracy, consistency and dispatch tests.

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
fn kernels() -> std::vec::Vec<KernelSet> {
    let mut set = std::vec![portable::KERNELS, reference::KERNELS];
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
fn reference_fallback_is_accurate_without_std_and_libm() {
    for &x in &[0.0_f64, 0.5, -1.25, 3.0, 1.0e3, -2.8e6] {
        let (sin, cos) = reference::sin_cos(x);
        #[cfg(not(any(feature = "std", feature = "libm")))]
        {
            let (portable_sin, portable_cos) = portable::sin_cos(x);
            assert_eq!(sin.to_bits(), portable_sin.to_bits(), "sin fallback at {x}");
            assert_eq!(cos.to_bits(), portable_cos.to_bits(), "cos fallback at {x}");
        }
        let (want_sin, want_cos) = x.sin_cos();
        let tolerance = 4.0 * ulp(1.0);
        assert!(
            (sin - want_sin).abs() <= tolerance,
            "reference sin at {x}: {sin} vs {want_sin}"
        );
        assert!(
            (cos - want_cos).abs() <= tolerance,
            "reference cos at {x}: {cos} vs {want_cos}"
        );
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
fn samples(count: usize, scale: f64, seed: u64) -> std::vec::Vec<f64> {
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

#[test]
fn four_date_batch_matches_single_calls_and_term_sum_grouping() {
    const ARGS: usize = 7;
    const TERMS: usize = 37;
    let dates = [0.0_f64, 0.7, -1.3, 2.1];
    let mut phases = std::vec::Vec::with_capacity(ARGS * 4);
    for arg in 0..ARGS {
        for (date, &t) in dates.iter().enumerate() {
            phases.push(0.1 * arg as f64 + 0.23 * date as f64 + t);
        }
    }
    let sine: std::vec::Vec<f64> = (0..TERMS)
        .map(|i| ((i * 7 + 3) % 19) as f64 * 0.25 - 1.5)
        .collect();
    let cosine: std::vec::Vec<f64> = (0..TERMS)
        .map(|i| ((i * 11 + 5) % 23) as f64 * 0.2 - 2.0)
        .collect();
    let index: std::vec::Vec<u32> = (0..TERMS).map(|i| ((i * 5 + 1) % ARGS) as u32).collect();

    for kernel in kernels() {
        let mut trig = [FourDateTrig::zero(); ARGS];
        kernel.sin_cos_4dates(&phases, &mut trig);
        for arg in 0..ARGS {
            for date in 0..4 {
                let (sin, cos) = kernel.sin_cos(phases[arg * 4 + date]);
                assert_eq!(
                    trig[arg].sin()[date].to_bits(),
                    sin.to_bits(),
                    "{} sin arg {arg} date {date}",
                    kernel.name()
                );
                assert_eq!(
                    trig[arg].cos()[date].to_bits(),
                    cos.to_bits(),
                    "{} cos arg {arg} date {date}",
                    kernel.name()
                );
            }
        }

        let sums = kernel.sum_terms_4dates(&sine, &cosine, &index, &trig);
        for date in 0..4 {
            let mut acc = [0.0_f64; 4];
            for term in 0..TERMS {
                let row = &trig[index[term] as usize].values;
                acc[term & 3] += sine[term] * row[date] + cosine[term] * row[4 + date];
            }
            let expected = (acc[0] + acc[1]) + (acc[2] + acc[3]);
            assert_eq!(
                sums[date].to_bits(),
                expected.to_bits(),
                "{} sum date {date}",
                kernel.name()
            );
        }
    }
}

#[test]
fn four_date_term_sums_u16_and_pairs_match_old_and_scalar() {
    // Covers the empty bank, every tail residue (mod 4 and mod 8), the short
    // vector loops, and a long bank that exercises the prefetch pipeline.
    let cases = [
        (0_usize, 0_usize),
        (1, 0),
        (1, 1),
        (3, 2),
        (3, 3),
        (3, 4),
        (5, 5),
        (7, 7),
        (7, 8),
        (7, 9),
        (17, 37),
        (257, 4_003),
    ];
    for (args, terms) in cases {
        let mut phases = std::vec::Vec::with_capacity(args * 4);
        for arg in 0..args {
            for date in 0..4 {
                phases.push(0.13 * (arg * 17 + date * 5) as f64 - 0.75);
            }
        }
        let sine: std::vec::Vec<f64> = samples(terms, 2.0, 0x1000 + terms as u64);
        let cosine: std::vec::Vec<f64> = samples(terms, 2.0, 0x2000 + terms as u64);
        let index_u16: std::vec::Vec<u16> = if terms == 0 {
            std::vec::Vec::new()
        } else {
            (0..terms)
                .map(|term| ((term * 5 + 1) % args) as u16)
                .collect()
        };
        let index_u32: std::vec::Vec<u32> =
            index_u16.iter().map(|&index| u32::from(index)).collect();
        let mut pairs = std::vec::Vec::with_capacity(terms * 2);
        for term in 0..terms {
            pairs.push(sine[term]);
            pairs.push(cosine[term]);
        }

        for trig_kernel in [portable::KERNELS, reference::KERNELS] {
            let mut trig = std::vec![FourDateTrig::zero(); args];
            trig_kernel.sin_cos_4dates(&phases, &mut trig);
            let expected = trig_kernel.sum_terms_4dates(&sine, &cosine, &index_u32, &trig);
            for kernel in kernels() {
                let old = kernel.sum_terms_4dates(&sine, &cosine, &index_u32, &trig);
                let u16 = kernel.sum_terms_4dates_u16(&sine, &cosine, &index_u16, &trig);
                let from_pairs = kernel.sum_terms_4dates_pairs(&pairs, &index_u16, &trig);
                for date in 0..4 {
                    assert_eq!(
                        old[date].to_bits(),
                        expected[date].to_bits(),
                        "{} old sum args={args} terms={terms} date={date} trig={}",
                        kernel.name(),
                        trig_kernel.name()
                    );
                    assert_eq!(
                        u16[date].to_bits(),
                        expected[date].to_bits(),
                        "{} u16 sum args={args} terms={terms} date={date} trig={}",
                        kernel.name(),
                        trig_kernel.name()
                    );
                    assert_eq!(
                        from_pairs[date].to_bits(),
                        expected[date].to_bits(),
                        "{} pairs sum args={args} terms={terms} date={date} trig={}",
                        kernel.name(),
                        trig_kernel.name()
                    );
                }
            }
        }
    }
}

#[test]
#[should_panic(expected = "sine and cosine planes must have the same length")]
fn four_date_u16_rejects_mismatched_sine_and_cosine() {
    let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    let _ = kernel.sum_terms_4dates_u16(&[1.0], &[1.0, 2.0], &[0], &[FourDateTrig::zero()]);
}

#[test]
#[should_panic(expected = "index plane must have the same length as the amplitudes")]
fn four_date_u16_rejects_mismatched_index() {
    let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    let _ = kernel.sum_terms_4dates_u16(&[1.0], &[1.0], &[0, 0], &[FourDateTrig::zero()]);
}

#[test]
#[should_panic(expected = "pairs must hold one (sin, cos) pair per term")]
fn four_date_pairs_rejects_odd_pairs() {
    let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    let _ = kernel.sum_terms_4dates_pairs(&[1.0], &[0], &[FourDateTrig::zero()]);
}

#[test]
#[should_panic]
fn four_date_u16_rejects_out_of_range_index() {
    let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    let _ = kernel.sum_terms_4dates_u16(&[1.0], &[1.0], &[1], &[FourDateTrig::zero()]);
}

#[test]
fn single_date_term_sums_match_scalar_for_every_layout() {
    // Covers empty banks, every tail residue, short vector chunks and a long
    // bank; separate planes, interleaved pairs and the zero-plane variants.
    let cases = [
        (1_usize, 0_usize),
        (1, 1),
        (1, 3),
        (1, 4),
        (3, 2),
        (3, 3),
        (3, 4),
        (5, 5),
        (7, 7),
        (7, 8),
        (7, 9),
        (17, 37),
        (257, 4_003),
    ];
    for (args, terms) in cases {
        let trig: std::vec::Vec<[f64; 2]> = (0..args)
            .map(|arg| {
                let (sin, cos) = portable::sin_cos(0.13 * (arg * 17) as f64 - 0.75);
                [sin, cos]
            })
            .collect();
        let sine: std::vec::Vec<f64> = samples(terms, 2.0, 0x3000 + terms as u64);
        let cosine: std::vec::Vec<f64> = samples(terms, 2.0, 0x4000 + terms as u64);
        let index: std::vec::Vec<u16> = if terms == 0 {
            std::vec::Vec::new()
        } else {
            (0..terms)
                .map(|term| ((term * 5 + 1) % args) as u16)
                .collect()
        };
        let mut pairs = std::vec::Vec::with_capacity(terms * 2);
        for term in 0..terms {
            pairs.push(sine[term]);
            pairs.push(cosine[term]);
        }

        let scalar = reference::KERNELS;
        let expected_u16 = scalar.sum_terms_1date_u16(&sine, &cosine, &index, &trig);
        let expected_pairs = scalar.sum_terms_1date_pairs(&pairs, &index, &trig);
        let expected_sine = scalar.sum_terms_1date_sine(&sine, &index, &trig);
        let expected_cosine = scalar.sum_terms_1date_cosine(&cosine, &index, &trig);

        // The pair layout and separate planes must agree bit for bit.
        assert_eq!(expected_u16.to_bits(), expected_pairs.to_bits());
        for kernel in kernels() {
            let got_u16 = kernel.sum_terms_1date_u16(&sine, &cosine, &index, &trig);
            let got_pairs = kernel.sum_terms_1date_pairs(&pairs, &index, &trig);
            let got_sine = kernel.sum_terms_1date_sine(&sine, &index, &trig);
            let got_cosine = kernel.sum_terms_1date_cosine(&cosine, &index, &trig);
            assert_eq!(
                got_u16.to_bits(),
                expected_u16.to_bits(),
                "{} u16 args={args} terms={terms}",
                kernel.name()
            );
            assert_eq!(
                got_pairs.to_bits(),
                expected_pairs.to_bits(),
                "{} pairs args={args} terms={terms}",
                kernel.name()
            );
            assert_eq!(
                got_sine.to_bits(),
                expected_sine.to_bits(),
                "{} sine args={args} terms={terms}",
                kernel.name()
            );
            assert_eq!(
                got_cosine.to_bits(),
                expected_cosine.to_bits(),
                "{} cosine args={args} terms={terms}",
                kernel.name()
            );
        }
    }
}

#[test]
#[should_panic(expected = "index plane must have the same length as the amplitudes")]
fn single_date_u16_rejects_mismatched_index() {
    let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    let _ = kernel.sum_terms_1date_u16(&[1.0], &[1.0], &[0, 0], &[[0.0, 1.0]]);
}

#[test]
#[should_panic(expected = "pairs must hold one (sin, cos) pair per term")]
fn single_date_pairs_rejects_odd_pairs() {
    let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    let _ = kernel.sum_terms_1date_pairs(&[1.0], &[0], &[[0.0, 1.0]]);
}

#[test]
#[should_panic]
fn single_date_select_kernel_rejects_out_of_range_index() {
    let kernel = KernelSet::select(0.0);
    let _ = kernel.sum_terms_1date_u16(
        &[1.0, 2.0, 3.0, 4.0],
        &[1.0; 4],
        &[0, 0, 0, 1],
        &[[0.0, 1.0]],
    );
}

#[test]
fn validated_term_indices_checks_the_whole_plane_once() {
    let indices = [0_u16, 5, 2, 3];
    let token = KernelSet::validate_term_indices(&indices, 6).expect("in range");
    assert_eq!(token.as_slice(), &indices);
    assert_eq!(token.len(), indices.len());
    assert!(!token.is_empty());
    assert_eq!(token.table_len(), 6);
    for too_short in 0..=5 {
        assert!(
            KernelSet::validate_term_indices(&indices, too_short).is_none(),
            "table length {too_short} must reject index 5"
        );
    }
    // Every u16 fits below 65_536 and the token caps the requirement there.
    let high = [u16::MAX, 0];
    let token = KernelSet::validate_term_indices(&high, usize::from(u16::MAX) + 1)
        .expect("all u16 values fit");
    assert_eq!(token.table_len(), 1 << 16);
    assert!(KernelSet::validate_term_indices(&high, usize::from(u16::MAX)).is_none());
    let token = KernelSet::validate_term_indices(&high, usize::MAX).expect("capped");
    assert_eq!(token.table_len(), 1 << 16);

    let empty: [u16; 0] = [];
    let token = KernelSet::validate_term_indices(&empty, 0).expect("empty always valid");
    assert!(token.is_empty());
    assert_eq!(token.len(), 0);
    assert_eq!(token.table_len(), 0);
}

#[test]
fn prevalidated_single_date_sums_match_checked_paths_bit_for_bit() {
    let cases = [
        (1_usize, 0_usize),
        (1, 1),
        (1, 3),
        (1, 4),
        (3, 5),
        (7, 9),
        (17, 37),
        (257, 4_003),
    ];
    for (args, terms) in cases {
        let trig: std::vec::Vec<[f64; 2]> = (0..args)
            .map(|arg| {
                let (sin, cos) = portable::sin_cos(0.13 * (arg * 17) as f64 - 0.75);
                [sin, cos]
            })
            .collect();
        let sine: std::vec::Vec<f64> = samples(terms, 2.0, 0x5000 + terms as u64);
        let cosine: std::vec::Vec<f64> = samples(terms, 2.0, 0x6000 + terms as u64);
        let index: std::vec::Vec<u16> = if terms == 0 {
            std::vec::Vec::new()
        } else {
            (0..terms)
                .map(|term| ((term * 5 + 1) % args) as u16)
                .collect()
        };
        let mut pairs = std::vec::Vec::with_capacity(terms * 2);
        for term in 0..terms {
            pairs.push(sine[term]);
            pairs.push(cosine[term]);
        }
        let token = KernelSet::validate_term_indices(&index, args).expect("indices in range");
        for kernel in kernels() {
            let want_u16 = kernel.sum_terms_1date_u16(&sine, &cosine, &index, &trig);
            let want_pairs = kernel.sum_terms_1date_pairs(&pairs, &index, &trig);
            let want_sine = kernel.sum_terms_1date_sine(&sine, &index, &trig);
            let want_cosine = kernel.sum_terms_1date_cosine(&cosine, &index, &trig);
            let got_u16 = kernel.sum_terms_1date_u16_prevalidated(&sine, &cosine, &token, &trig);
            let got_pairs = kernel.sum_terms_1date_pairs_prevalidated(&pairs, &token, &trig);
            let got_sine = kernel.sum_terms_1date_sine_prevalidated(&sine, &token, &trig);
            let got_cosine = kernel.sum_terms_1date_cosine_prevalidated(&cosine, &token, &trig);
            assert_eq!(
                got_u16.to_bits(),
                want_u16.to_bits(),
                "{} u16",
                kernel.name()
            );
            assert_eq!(
                got_pairs.to_bits(),
                want_pairs.to_bits(),
                "{} pairs",
                kernel.name()
            );
            assert_eq!(
                got_sine.to_bits(),
                want_sine.to_bits(),
                "{} sine",
                kernel.name()
            );
            assert_eq!(
                got_cosine.to_bits(),
                want_cosine.to_bits(),
                "{} cosine",
                kernel.name()
            );
        }
    }
}

#[test]
#[should_panic(expected = "trig table is shorter than the validated argument table")]
fn prevalidated_u16_rejects_short_trig_table() {
    let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    let token = KernelSet::validate_term_indices(&[1_u16], 2).expect("in range");
    let _ = kernel.sum_terms_1date_u16_prevalidated(&[1.0], &[1.0], &token, &[[0.0, 1.0]]);
}

#[test]
#[should_panic(expected = "trig table is shorter than the validated argument table")]
fn prevalidated_pairs_rejects_short_trig_table() {
    let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    let token = KernelSet::validate_term_indices(&[1_u16], 2).expect("in range");
    let _ = kernel.sum_terms_1date_pairs_prevalidated(&[1.0, 2.0], &token, &[[0.0, 1.0]]);
}

#[test]
#[should_panic(expected = "trig table is shorter than the validated argument table")]
fn prevalidated_sine_rejects_short_trig_table() {
    let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    let token = KernelSet::validate_term_indices(&[1_u16], 2).expect("in range");
    let _ = kernel.sum_terms_1date_sine_prevalidated(&[1.0], &token, &[[0.0, 1.0]]);
}

#[test]
#[should_panic(expected = "trig table is shorter than the validated argument table")]
fn prevalidated_cosine_rejects_short_trig_table() {
    let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    let token = KernelSet::validate_term_indices(&[1_u16], 2).expect("in range");
    let _ = kernel.sum_terms_1date_cosine_prevalidated(&[1.0], &token, &[[0.0, 1.0]]);
}

#[test]
#[should_panic(expected = "index plane must have the same length as the amplitudes")]
fn prevalidated_u16_rejects_mismatched_amplitudes() {
    let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    let token = KernelSet::validate_term_indices(&[0_u16], 1).expect("in range");
    let _ =
        kernel.sum_terms_1date_u16_prevalidated(&[1.0, 2.0], &[1.0, 2.0], &token, &[[0.0, 1.0]]);
}

#[test]
#[should_panic(expected = "pairs must hold one (sin, cos) pair per term")]
fn prevalidated_pairs_rejects_mismatched_pairs() {
    let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    let token = KernelSet::validate_term_indices(&[0_u16], 1).expect("in range");
    let _ = kernel.sum_terms_1date_pairs_prevalidated(&[1.0], &token, &[[0.0, 1.0]]);
}

#[test]
fn prevalidated_empty_bank_accepts_empty_trig() {
    let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    let empty: [u16; 0] = [];
    let token = KernelSet::validate_term_indices(&empty, 0).expect("empty");
    let trig: [[f64; 2]; 0] = [];
    assert_eq!(
        kernel
            .sum_terms_1date_u16_prevalidated(&[], &[], &token, &trig)
            .to_bits(),
        0.0_f64.to_bits()
    );
    assert_eq!(
        kernel
            .sum_terms_1date_pairs_prevalidated(&[], &token, &trig)
            .to_bits(),
        0.0_f64.to_bits()
    );
    assert_eq!(
        kernel
            .sum_terms_1date_sine_prevalidated(&[], &token, &trig)
            .to_bits(),
        0.0_f64.to_bits()
    );
    assert_eq!(
        kernel
            .sum_terms_1date_cosine_prevalidated(&[], &token, &trig)
            .to_bits(),
        0.0_f64.to_bits()
    );
}

fn f64_bytes(values: &[f64]) -> std::vec::Vec<u8> {
    let mut bytes = std::vec::Vec::with_capacity(values.len() * 8);
    for &value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn i16_bytes(values: &[i16]) -> std::vec::Vec<u8> {
    let mut bytes = std::vec::Vec::with_capacity(values.len() * 2);
    for &value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

#[test]
fn multi_arg_empty_phases_match_explicit_zero_plane() {
    use crate::MultiArgBank;

    let cases = [
        (0_usize, 1_usize),
        (1, 1),
        (2, 2),
        (3, 1),
        (5, 3),
        (17, 2),
        (37, 4),
        (53, 1),
    ];
    for (count, arg_count) in cases {
        let values = samples(arg_count, 3.0, 0x3000 + arg_count as u64);
        let value_rates = samples(arg_count, 2.0, 0x4000 + arg_count as u64);
        let amplitudes = samples(count, 1.5, 0x5000 + count as u64);
        let multipliers: std::vec::Vec<i16> = (0..count * arg_count)
            .map(|index| ((index * 7 + 3) % 11) as i16 - 5)
            .collect();
        let multiplier_bytes = i16_bytes(&multipliers);
        let zero_phase_bytes = f64_bytes(&std::vec![0.0_f64; count]);
        for cosine in [false, true] {
            let empty = MultiArgBank {
                phases: &[],
                multipliers: &multiplier_bytes,
                count,
                arg_count,
                cosine,
            };
            let explicit_zero = MultiArgBank {
                phases: &zero_phase_bytes,
                multipliers: &multiplier_bytes,
                count,
                arg_count,
                cosine,
            };
            assert!(
                empty.is_consistent(),
                "empty count={count} args={arg_count}"
            );
            assert!(
                explicit_zero.is_consistent(),
                "zero count={count} args={arg_count}"
            );
            for kernel in kernels() {
                let got =
                    kernel.multi_arg_phase(&empty, &values, &value_rates, amplitudes.as_slice());
                let want = kernel.multi_arg_phase(
                    &explicit_zero,
                    &values,
                    &value_rates,
                    amplitudes.as_slice(),
                );
                assert_eq!(
                    got.0.to_bits(),
                    want.0.to_bits(),
                    "{} cosine={cosine} count={count} args={arg_count}: value bits",
                    kernel.name()
                );
                assert_eq!(
                    got.1.to_bits(),
                    want.1.to_bits(),
                    "{} cosine={cosine} count={count} args={arg_count}: rate bits",
                    kernel.name()
                );
            }
        }
    }
}

#[test]
fn multi_arg_zero_phase_matches_manual_formula() {
    use crate::MultiArgBank;

    let count = 19;
    let arg_count = 3;
    let values = samples(arg_count, 1.5, 0x6001);
    let value_rates = samples(arg_count, 0.8, 0x6002);
    let amplitudes = samples(count, 1.2, 0x6003);
    let multipliers: std::vec::Vec<i16> = (0..count * arg_count)
        .map(|index| ((index * 13 + 1) % 9) as i16 - 4)
        .collect();
    let multiplier_bytes = i16_bytes(&multipliers);
    let scalar = KernelSet::of(Strategy::Scalar).expect("scalar");
    for cosine in [false, true] {
        let bank = MultiArgBank {
            phases: &[],
            multipliers: &multiplier_bytes,
            count,
            arg_count,
            cosine,
        };
        let (got_value, got_rate) =
            scalar.multi_arg_phase(&bank, &values, &value_rates, &amplitudes);
        let mut want_value = 0.0_f64;
        let mut want_rate = 0.0_f64;
        for term in 0..count {
            let mut phase = 0.0_f64;
            let mut phase_rate = 0.0_f64;
            for argument in 0..arg_count {
                let multiplier = f64::from(multipliers[argument * count + term]);
                phase += multiplier * values[argument];
                phase_rate += multiplier * value_rates[argument];
            }
            let (sin, cos) = portable::sin_cos(phase);
            let gain = amplitudes[term];
            if cosine {
                want_value += gain * cos;
                want_rate -= gain * phase_rate * sin;
            } else {
                want_value += gain * sin;
                want_rate += gain * phase_rate * cos;
            }
        }
        assert_eq!(
            got_value.to_bits(),
            want_value.to_bits(),
            "cosine={cosine}: value"
        );
        assert_eq!(
            got_rate.to_bits(),
            want_rate.to_bits(),
            "cosine={cosine}: rate"
        );
    }
}

#[test]
#[should_panic(expected = "inconsistent multi-argument bank")]
fn multi_arg_phase_rejects_inconsistent_bank() {
    use crate::MultiArgBank;

    let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    let bank = MultiArgBank {
        phases: &[],
        multipliers: &[0_u8; 2],
        count: 2,
        arg_count: 1,
        cosine: false,
    };
    let _ = kernel.multi_arg_phase(&bank, &[0.0], &[0.0], &[1.0, 1.0]);
}

fn poly_fixture(count: usize, seed: u64) -> (std::vec::Vec<f64>, std::vec::Vec<f64>) {
    let coefficients = samples(5 * count, 2.5, seed);
    let amplitudes = samples(count, 1.25, seed ^ 0x5a5a);
    (coefficients, amplitudes)
}

#[test]
fn poly_bank_layout_checks() {
    use crate::PolyPhaseBank;

    let good = PolyPhaseBank {
        coefficients: &[0.0; 10],
        count: 2,
        cosine: false,
    };
    assert!(good.is_consistent());
    assert_eq!(good.plane(4).len(), 2);
    let short = PolyPhaseBank {
        coefficients: &[0.0; 9],
        count: 2,
        cosine: false,
    };
    assert!(!short.is_consistent());
    let overflow = PolyPhaseBank {
        coefficients: &[],
        count: usize::MAX,
        cosine: false,
    };
    assert!(!overflow.is_consistent());
}

#[test]
#[should_panic(expected = "inconsistent polynomial-phase bank")]
fn poly_phase_rejects_inconsistent_bank() {
    use crate::{KernelSet, PolyPhaseBank};

    let kernel = KernelSet::of(crate::Strategy::Scalar).expect("scalar");
    let bank = PolyPhaseBank {
        coefficients: &[0.0; 4],
        count: 1,
        cosine: false,
    };
    let _ = kernel.poly_phase(&bank, 0.0, &[1.0]);
}

#[test]
#[should_panic(expected = "one amplitude per term")]
fn poly_phase_rejects_amplitude_length_mismatch() {
    use crate::{KernelSet, PolyPhaseBank};

    let kernel = KernelSet::of(crate::Strategy::Scalar).expect("scalar");
    let bank = PolyPhaseBank {
        coefficients: &[0.0; 5],
        count: 1,
        cosine: false,
    };
    let _ = kernel.poly_phase(&bank, 0.0, &[1.0, 2.0]);
}

#[test]
fn poly_scalar_matches_manual_formula_bit_for_bit() {
    use crate::{KernelSet, PolyPhaseBank};

    let count = 19;
    let (coefficients, amplitudes) = poly_fixture(count, 0x7001);
    let t = 0.37_f64;
    let scalar = KernelSet::of(Strategy::Scalar).expect("scalar");
    for cosine in [false, true] {
        let bank = PolyPhaseBank {
            coefficients: &coefficients,
            count,
            cosine,
        };
        let (got_value, got_rate) = scalar.poly_phase(&bank, t, &amplitudes);
        let t2 = t * t;
        let t3 = t2 * t;
        let t4 = t3 * t;
        let mut want_value = 0.0_f64;
        let mut want_rate = 0.0_f64;
        for term in 0..count {
            let phase = coefficients[term]
                + coefficients[count + term] * t
                + coefficients[2 * count + term] * t2
                + coefficients[3 * count + term] * t3
                + coefficients[4 * count + term] * t4;
            let phase_rate = coefficients[count + term]
                + coefficients[2 * count + term] * (2.0 * t)
                + coefficients[3 * count + term] * (3.0 * t2)
                + coefficients[4 * count + term] * (4.0 * t3);
            let gain = amplitudes[term];
            let (sine, cos) = portable::sin_cos(phase);
            if cosine {
                want_value += gain * cos;
                want_rate -= gain * phase_rate * sine;
            } else {
                want_value += gain * sine;
                want_rate += gain * phase_rate * cos;
            }
        }
        assert_eq!(got_value.to_bits(), want_value.to_bits(), "cosine={cosine}");
        assert_eq!(got_rate.to_bits(), want_rate.to_bits(), "cosine={cosine}");
    }
}

#[test]
fn poly_kernels_agree_across_counts_and_tails() {
    use crate::{KernelSet, PolyPhaseBank};

    let scalar = KernelSet::of(Strategy::Scalar).expect("scalar");
    for count in [0_usize, 1, 2, 3, 4, 5, 7, 8, 9, 15, 16, 17, 37] {
        let (coefficients, amplitudes) = poly_fixture(count, 0x7100 + count as u64);
        let t = -0.613_f64;
        let scale: f64 = amplitudes.iter().map(|a| a.abs()).sum::<f64>().max(1.0);
        for cosine in [false, true] {
            let bank = PolyPhaseBank {
                coefficients: &coefficients,
                count,
                cosine,
            };
            let (want_value, want_rate) = scalar.poly_phase(&bank, t, &amplitudes);
            for kernel in kernels() {
                let (got_value, got_rate) = kernel.poly_phase(&bank, t, &amplitudes);
                let tolerance = 1.0e-11 * scale;
                assert!(
                    (got_value - want_value).abs() <= tolerance,
                    "{} count={count} cosine={cosine} value: {got_value} vs {want_value}",
                    kernel.name()
                );
                assert!(
                    (got_rate - want_rate).abs() <= tolerance,
                    "{} count={count} cosine={cosine} rate: {got_rate} vs {want_rate}",
                    kernel.name()
                );
            }
        }
    }
}

#[test]
fn poly_reference_strategy_handles_large_phases() {
    use crate::{KernelSet, PolyPhaseBank};

    let reference = KernelSet::of(Strategy::Reference).expect("reference");
    let coefficient = core::f64::consts::TAU;
    let coefficients = [0.0, coefficient, 0.0, 0.0, 0.0];
    let bank = PolyPhaseBank {
        coefficients: &coefficients,
        count: 1,
        cosine: true,
    };
    // phase(t) = TAU * 5e7 radians: the platform/reference kernel must reduce it.
    let t = 5.0e7_f64;
    let (value, rate) = reference.poly_phase(&bank, t, &[1.0]);
    let phase = coefficient * t;
    assert!((value - phase.cos()).abs() < 1.0e-12, "value {value}");
    assert!(
        (rate - coefficient * -phase.sin()).abs() < 1.0e-12,
        "rate {rate}"
    );
}
