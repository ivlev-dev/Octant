//! Kernels: the AVX2 four-lane `sin_cos` against the scalar polynomial, and the
//! exactness of the dense and shared strategies.

mod support;

use octant_core::{JulianDate, Tdb};
use octant_planetary::{KernelKind, Planetary, Strategy, Workspace};

fn jd(value: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(value).expect("finite date")
}

/// Deterministic pseudo-random terms with phases spread over the real range.
fn terms(count: usize, seed: u64) -> Vec<support::Term> {
    let mut state = seed | 1;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1_u64 << 53) as f64
    };
    (0..count)
        .map(|_| support::Term {
            // |phase| up to ~1.4e6 rad, the range the shipped data reaches.
            phase0: (next() - 0.5) * 2.0e6,
            phase1: (next() - 0.5) * 4.0e5,
            s: (next() - 0.5) * 1.0e-4,
            c: (next() - 0.5) * 1.0e-4,
        })
        .collect()
}

#[test]
fn scalar_and_simd_kernels_agree() {
    let scalar = KernelKind::Scalar;
    // The dataset selects the kernel the same way `state()` will.
    let probe = support::single_body(terms(4, 1));
    let simd = Planetary::from_bytes(&probe).expect("parse").kernel();
    let mut state = 0x1234_5678_9abc_def0_u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1_u64 << 53) as f64
    };
    let mut worst = 0.0_f64;
    for _ in 0..10_000 {
        let x = (next() - 0.5) * 2.8e6;
        let (sin, cos) = scalar.sin_cos(x);
        let (simd_sin, simd_cos) = simd.sin_cos(x);
        worst = worst
            .max((sin - simd_sin).abs())
            .max((cos - simd_cos).abs());
    }
    // Both kernels are 1 ULP; the absolute difference is bounded by the ULP of
    // unity regardless of the argument magnitude.
    assert!(worst <= 2.5e-16, "kernel difference {worst:.3e}");
}

#[test]
fn dense_and_shared_are_bit_identical() {
    let bytes = support::single_body(terms(517, 0xdead_beef));
    let mut dataset = Planetary::from_bytes(&bytes).expect("parse");
    let mut workspace = Workspace::new();
    let mut dense_workspace = Workspace::new();
    for &value in &[2_411_545.0, 2_451_545.0, 2_500_000.0, 3_000_000.0] {
        let time = jd(value);
        dataset.set_strategy(Strategy::Shared);
        let shared = dataset
            .elements_with(octant_planetary::Body::Mercury, time, &mut workspace)
            .expect("elements");
        dataset.set_strategy(Strategy::Dense);
        let dense = dataset
            .elements_with(octant_planetary::Body::Mercury, time, &mut dense_workspace)
            .expect("elements");
        for index in 0..6 {
            assert_eq!(
                shared[index].to_bits(),
                dense[index].to_bits(),
                "component {index} at {value}"
            );
        }
    }
}

#[test]
fn shared_arguments_do_not_change_the_sum() {
    // Two terms that differ only in their amplitude must share one argument.
    let shared = support::single_body(vec![
        support::Term {
            phase0: 0.5,
            phase1: 2.0,
            s: 1.0,
            c: 0.0,
        },
        support::Term {
            phase0: 0.5,
            phase1: 2.0,
            s: 0.0,
            c: 1.0,
        },
    ]);
    let dataset = Planetary::from_bytes(&shared).expect("parse");
    assert_eq!(dataset.argument_count(), 1);
    assert_eq!(dataset.term_count(), 2);
    let elements = dataset
        .elements(octant_planetary::Body::Mercury, jd(2_451_545.0))
        .expect("elements");
    // Both terms share t = 0 here, so the mean longitude is sin(0.5) + cos(0.5).
    assert!((elements[1] - (0.5_f64.sin() + 0.5_f64.cos())).abs() < 1e-15);
}

#[test]
fn kernel_selection_respects_the_argument_range() {
    // Arguments beyond the polynomial's documented range fall back to libm.
    let bytes = support::single_body(vec![support::Term {
        phase0: 2.0e8,
        phase1: 0.0,
        s: 1.0,
        c: 1.0,
    }]);
    let dataset = Planetary::from_bytes(&bytes).expect("parse");
    assert_eq!(dataset.kernel(), KernelKind::Libm);

    let normal = support::single_body(terms(4, 7));
    let dataset = Planetary::from_bytes(&normal).expect("parse");
    assert_ne!(dataset.kernel(), KernelKind::Libm);
}
