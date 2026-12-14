//! Smoke test for the `no_std` + `libm` build.
//!
//! ```text
//! cargo test -p octant-planetary --no-default-features --features libm --test libm_smoke
//! ```
//!
//! The test harness itself links `std`, but the crate under test is compiled
//! without it, so this exercises the `libm` branches of the math shims and the
//! `KernelKind::Libm` fallback.

mod support;

use octant_core::{JulianDate, Tdb};
use octant_planetary::{Body, KernelKind, Planetary, Theory};

fn jd(value: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(value).expect("finite date")
}

#[test]
fn evaluates_with_the_libm_shims() {
    let bytes = support::all_bodies(7, &[1, 2, 4, 5, 6, 7, 8, 9, 11]);
    let dataset = Planetary::from_bytes(&bytes).expect("parse");
    let state = dataset.state(Body::Mars, jd(2_451_545.0)).expect("state");
    let values = [
        state.position.x,
        state.position.y,
        state.position.z,
        state.velocity.x,
        state.velocity.y,
        state.velocity.z,
    ];
    assert!(values.iter().all(|value| value.is_finite()), "{values:?}");
}

#[test]
fn the_libm_kernel_handles_large_arguments() {
    // A phase beyond the polynomial's documented range forces the fallback.
    let bytes = support::single_body(vec![support::Term {
        phase0: 5.0e8,
        phase1: 0.0,
        s: 1.0,
        c: 1.0,
    }]);
    let dataset = Planetary::from_bytes(&bytes).expect("parse");
    assert_eq!(dataset.kernel(), KernelKind::Libm);
    let elements = dataset
        .elements(Body::Mercury, jd(2_451_545.0))
        .expect("elements");
    assert!(elements.iter().all(|value| value.is_finite()));
    // The mean longitude is normalised into [0, 2π).
    let expected = octant_planetary::normalise(5.0e8_f64.sin() + 5.0e8_f64.cos());
    let mut delta = (elements[1] - expected).abs();
    delta = delta.min(std::f64::consts::TAU - delta);
    assert!(delta < 1e-6, "mean longitude {delta:.3e} off");
}

#[test]
fn theory_metadata_is_available_without_std() {
    assert_eq!(Theory::Vsop2013.id(), 7);
    assert_eq!(Theory::Top2010.file_name(), "top2010.octant");
    assert_eq!(Body::Emb.id(), 9);
}
