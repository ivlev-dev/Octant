//! Cross-kernel agreement on the real container.
//!
//! Requires the `bench-kernels` measurement hook. Every available kernel is
//! compared against the portable scalar reference, in both phase modes (derived
//! linear-phase cache and direct multiplier evaluation). This is the test that
//! would catch a broken `i16` transpose, a bad reduction constant, a wrong
//! quadrant select, or a mistake in the phase cache.

#![cfg(feature = "bench-kernels")]

use octant_core::{JulianDate, Tdb};
use octant_elp2000::Elp82b;
use octant_elp2000::bench::{Kernel, Phases};

const DATA: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../data/elp82b/octant/elp82b.octant"
);

/// Position and velocity deviation allowed between kernels, in km and km/day.
///
/// The kernels differ only in summation order and in the `sin`/`cos`
/// polynomial (1.0 ULP vector vs 0.5 ULP scalar), so the spread is a few ULP of
/// a component of order `4e5` km; `1e-8` km leaves two orders of margin.
const POSITION_TOLERANCE: f64 = 1e-8;
const VELOCITY_TOLERANCE: f64 = 1e-8;

fn dates() -> Vec<f64> {
    // 64 epochs spread over 1800-2200: enough to hit every series' phase range
    // without making the debug build of this test slow.
    (0..64)
        .map(|index| 2_378_000.0 + f64::from(index) * 2_280.0)
        .collect()
}

#[test]
fn kernels_and_phase_modes_agree() {
    let Some(bytes) = std::fs::read(DATA).ok() else {
        eprintln!("skipping: {DATA} is not present");
        return;
    };
    let dataset = Elp82b::from_bytes(&bytes).expect("valid container");
    assert!(dataset.linear_terms() > 0, "linear-phase cache is empty");

    let mut worst_position = 0.0_f64;
    let mut worst_velocity = 0.0_f64;
    let mut compared = 0_usize;
    for jd in dates() {
        let date = JulianDate::<Tdb>::from_jd(jd).expect("finite");
        let reference = dataset
            .state_cartesian_with(date, Kernel::Scalar, Phases::Direct)
            .expect("in range");
        for kernel in Kernel::ALL {
            if !kernel.supports() {
                continue;
            }
            for phases in Phases::ALL {
                let other = dataset
                    .state_cartesian_with(date, kernel, phases)
                    .expect("in range");
                for component in 0..3 {
                    worst_position = worst_position
                        .max((reference.position()[component] - other.position()[component]).abs());
                    worst_velocity = worst_velocity
                        .max((reference.velocity()[component] - other.velocity()[component]).abs());
                }
                compared += 1;
            }
        }
    }
    println!(
        "{compared} kernel/date combinations: max |delta| {worst_position:.3e} km, \
         {worst_velocity:.3e} km/day"
    );
    assert!(
        worst_position < POSITION_TOLERANCE,
        "position spread {worst_position:e} km"
    );
    assert!(
        worst_velocity < VELOCITY_TOLERANCE,
        "velocity spread {worst_velocity:e} km/day"
    );
}

#[test]
fn automatic_kernel_matches_the_scalar_reference() {
    let Some(bytes) = std::fs::read(DATA).ok() else {
        return;
    };
    let dataset = Elp82b::from_bytes(&bytes).expect("valid container");
    for jd in dates().into_iter().take(40) {
        let date = JulianDate::<Tdb>::from_jd(jd).expect("finite");
        let automatic = dataset.state_cartesian(date).expect("in range");
        let scalar = dataset
            .state_cartesian_with(date, Kernel::Scalar, Phases::Direct)
            .expect("in range");
        for component in 0..3 {
            assert!(
                (automatic.position()[component] - scalar.position()[component]).abs() < 1e-8,
                "component {component} at JD {jd}"
            );
        }
    }
}
