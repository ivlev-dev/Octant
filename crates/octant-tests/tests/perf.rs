//! Performance gate: the dispatched kernel must stay far ahead of the portable
//! one.
//!
//! This is deliberately *not* part of the normal test run: it is timing
//! sensitive, it needs a quiet machine and it asserts a ratio rather than an
//! absolute number so it does not depend on the CPU model. CI runs it as an
//! explicit, non-blocking step:
//!
//! ```text
//! cargo test -p octant-tests --features bench-kernels --test perf -- --ignored --nocapture
//! ```

#![cfg(feature = "bench-kernels")]

use std::hint::black_box;
use std::time::Instant;

use octant_core::JulianDate;
use octant_tests::{Variant, a, load_bytes};
use octant_vsop87::bench::Kernel;

/// Minimum speedup of the dispatched kernel over the portable scalar kernel.
///
/// The measured ratio on a Zen+ laptop is ~3.0× for AVX2 at J2000 and ~3.3× at
/// the extreme validity edge; the threshold is set well below that so that a
/// noisy runner does not turn the gate red, while a regression in the SIMD path
/// (a lost intrinsic, a broken dispatch) still fails it.
const MINIMUM_SPEEDUP: f64 = 1.8;

/// Median wall time of `iterations` calls, in seconds.
fn time<F: FnMut() -> f64>(mut f: F, iterations: usize) -> f64 {
    // Warm up: page in the data and let the frequency settle.
    let mut accumulator = 0.0;
    for _ in 0..iterations {
        accumulator += f();
    }
    let mut best = f64::INFINITY;
    for _ in 0..5 {
        let start = Instant::now();
        for _ in 0..iterations {
            accumulator += f();
        }
        best = best.min(start.elapsed().as_secs_f64());
    }
    black_box(accumulator);
    best / iterations as f64
}

#[test]
#[ignore = "timing sensitive; run with --ignored on a quiet machine"]
fn dispatched_kernel_is_faster_than_scalar() {
    let bytes: &'static [u8] = Box::leak(load_bytes(Variant::A).into_boxed_slice());
    let dataset = a::Dataset::from_bytes(bytes).expect("dataset");

    let dispatched = dataset.kernel_name();
    if !Kernel::supports(Kernel::Avx2) && !Kernel::supports(Kernel::Sse41) {
        eprintln!("no SIMD kernel on this CPU; skipping (dispatched: {dispatched})");
        return;
    }
    if dispatched == "scalar" || dispatched == "reference" {
        eprintln!(
            "dispatched kernel is {dispatched}: build without `simd` or with `force-scalar`, \
             so there is nothing to compare"
        );
        return;
    }

    // Every planet of variant A at J2000: a mix of series sizes.
    let bodies = a::Body::ALL;
    let batch = |kernel: Kernel| {
        let mut accumulator = 0.0;
        for body in bodies {
            let state = dataset
                .state_with_kernel(kernel, body, JulianDate::J2000)
                .expect("state");
            accumulator += state.position.x;
        }
        accumulator
    };

    let iterations = 200;
    let scalar = time(|| batch(Kernel::Scalar), iterations);
    let fast = time(|| batch(Kernel::Auto), iterations);
    let speedup = scalar / fast;
    eprintln!(
        "dispatched={dispatched}: scalar {:.1} µs, dispatched {:.1} µs, speedup {speedup:.2}×",
        scalar * 1e6,
        fast * 1e6
    );
    assert!(
        speedup >= MINIMUM_SPEEDUP,
        "the dispatched kernel ({dispatched}) is only {speedup:.2}× faster than the portable one, \
         expected at least {MINIMUM_SPEEDUP}×"
    );
}
