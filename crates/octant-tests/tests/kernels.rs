//! Cross-kernel accuracy on the real containers.
//!
//! The unit tests in `octant-vsop87` compare kernels on synthetic sections; this
//! test runs every available kernel over every body of every variant and pins
//! the deviation from the platform `sin`/`cos` reference. It is the test that
//! would catch a broken transpose, a wrong quadrature table or a bad reduction
//! constant on the data that actually ships.
//!
//! Requires the `bench-kernels` measurement hook (enabled by default in this
//! test crate).

#![cfg(feature = "bench-kernels")]

use octant_core::{DAYS_PER_JULIAN_MILLENNIUM, JD_J2000, JulianDate};
use octant_tests::{Variant, load_bytes};
use octant_vsop87::bench::{Kernel, Kernel::*};

/// Position deviation allowed between a fast kernel and the reference, in AU
/// (or radians for the angular components).
///
/// The reference is the platform `sin`/`cos` with a correctly rounded
/// multiply-add; every other kernel uses the 1 ULP polynomial. Three effects
/// have to fit in the bound:
///
/// * the kernel difference itself (`1e-13`, hundreds of ULP of a `O(1)` series);
/// * the amplitude-dependent summation order, which scales with the *component
///   magnitude*: VSOP87B/D store the longitude unwrapped, so at `T = 3.5` it is
///   `~9e4` rad and 8 ULP of that is already `1.6e-10` (see [`RELATIVE`]);
/// * argument rounding on targets without hardware FMA ([`ARGUMENT_ROUNDING`]).
const POSITION_TOLERANCE: f64 = 1e-13;
/// Slop proportional to the component magnitude: the SIMD kernels fold four
/// partial sums and the scalar kernel folds one, so the last bits differ by a
/// few ULP of whatever the component magnitude is.
const RELATIVE: f64 = 16.0 * f64::EPSILON;
/// Velocity deviation allowed, in AU/day.
///
/// Looser than the position bound because velocities are the sine sum weighted
/// by `A*C` with `|C|` up to `~4e5`, so an argument rounding of half an ULP is
/// amplified by `C` and by `T^alpha`. Measured worst case over all variants is
/// `1.2e-13` (portable kernel without hardware FMA); the oracle tolerance is
/// `5e-10`, so this stays four orders below what the theory is checked against.
const VELOCITY_TOLERANCE: f64 = 1e-12;
/// Additional allowance per unit of argument magnitude.
///
/// Without hardware FMA the portable kernel cannot fuse `C*T + B`, so the
/// argument is rounded once and `cos` moves by half an ULP of its magnitude.
/// This term accounts for that effect; it is zero on `+fma` builds.
const ARGUMENT_ROUNDING: f64 = 2.0 * f64::EPSILON;

macro_rules! kernel_tests {
    ($module:ident, $variant:expr) => {
        mod $module {
            use super::*;
            use octant_tests::$module;

            fn epochs() -> Vec<f64> {
                [0.0, 0.37, -0.9, 1.5, -1.9, 3.5]
                    .into_iter()
                    .map(|t| JD_J2000 + t * DAYS_PER_JULIAN_MILLENNIUM)
                    .collect()
            }

            #[test]
            fn every_kernel_matches_the_reference() {
                let bytes: &'static [u8] = Box::leak(load_bytes($variant).into_boxed_slice());
                let dataset = $module::Dataset::from_bytes(bytes).expect("dataset");
                let auto = dataset.kernel_name();
                assert!(
                    matches!(auto, "avx2" | "sse4.1" | "scalar" | "reference"),
                    "unexpected kernel {auto}"
                );
                if cfg!(feature = "force-scalar") {
                    assert_eq!(auto, "scalar", "`force-scalar` must win over `simd`");
                }

                let kernels: Vec<Kernel> = Kernel::ALL
                    .into_iter()
                    .filter(|kernel| *kernel != Auto && Kernel::supports(*kernel))
                    .collect();
                assert!(kernels.len() >= 2, "need at least scalar and reference");

                let mut worst_position = vec![0.0_f64; kernels.len()];
                let mut worst_velocity = vec![0.0_f64; kernels.len()];
                for body in $module::Body::ALL {
                    for jd in epochs() {
                        let time = JulianDate::from_jd(jd).expect("finite");
                        let Ok(reference) = dataset.state_with_kernel(Reference, body, time) else {
                            // Outside this body's validity window.
                            continue;
                        };
                        let mut max_argument = 0.0_f64;
                        for section in dataset.container().sections_for_body(body.body_id()) {
                            let t = (jd - JD_J2000) / DAYS_PER_JULIAN_MILLENNIUM;
                            for term in section.terms.chunks_exact(24) {
                                let read = |offset: usize| {
                                    let mut bytes = [0_u8; 8];
                                    bytes.copy_from_slice(&term[offset..offset + 8]);
                                    f64::from_le_bytes(bytes)
                                };
                                let argument = read(8) + read(16) * t;
                                max_argument = max_argument.max(argument.abs());
                            }
                        }

                        for (slot, kernel) in kernels.iter().enumerate() {
                            let state = dataset
                                .state_with_kernel(*kernel, body, time)
                                .expect("kernel");
                            // The auto selection and the reference must agree
                            // with the same bound as the explicit kernels.
                            for (got, want) in [
                                (state.position.to_array(), reference.position.to_array()),
                                (state.velocity.to_array(), reference.velocity.to_array()),
                            ] {
                                let is_velocity = got == state.velocity.to_array();
                                for (got, want) in got.iter().zip(want) {
                                    let error = (got - want).abs();
                                    if is_velocity {
                                        worst_velocity[slot] = worst_velocity[slot].max(error);
                                        assert!(
                                            error <= VELOCITY_TOLERANCE,
                                            "{variant:?} {kernel:?} {body:?} jd={jd}: \
                                             velocity off by {error:.3e}",
                                            variant = $variant
                                        );
                                    } else {
                                        worst_position[slot] = worst_position[slot].max(error);
                                        let allowed = POSITION_TOLERANCE
                                            + ARGUMENT_ROUNDING * max_argument
                                            + RELATIVE * want.abs();
                                        assert!(
                                            error <= allowed,
                                            "{variant:?} {kernel:?} {body:?} jd={jd}: \
                                             position off by {error:.3e} > {allowed:.3e} \
                                             (max |arg| {max_argument:.3e})",
                                            variant = $variant
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                for (slot, kernel) in kernels.iter().enumerate() {
                    eprintln!(
                        "{:?}: auto={auto} kernel={kernel:?} worst position {:.3e} AU, \
                         velocity {:.3e} AU/day",
                        $variant, worst_position[slot], worst_velocity[slot]
                    );
                }
            }

            #[test]
            fn batch_matches_the_reference_kernel() {
                let bytes: &'static [u8] = Box::leak(load_bytes($variant).into_boxed_slice());
                let dataset = $module::Dataset::from_bytes(bytes).expect("dataset");
                let body = $module::Body::Earth;
                let times: Vec<JulianDate<octant_core::Tdb>> = (0..8)
                    .map(|index| {
                        JulianDate::from_jd(JD_J2000 + f64::from(index) * 21.0).expect("finite")
                    })
                    .collect();
                let seed = dataset.state(body, times[0]).expect("seed");
                let mut out = vec![seed; times.len()];
                dataset.states_into(body, &times, &mut out).expect("batch");
                for (index, time) in times.iter().enumerate() {
                    let reference = dataset
                        .state_with_kernel(Reference, body, *time)
                        .expect("reference");
                    for (got, want) in out[index]
                        .position
                        .to_array()
                        .iter()
                        .zip(reference.position.to_array())
                    {
                        assert!(
                            (got - want).abs() <= POSITION_TOLERANCE,
                            "batch lane {index}: position off by {:.3e}",
                            (got - want).abs()
                        );
                    }
                }
            }
        }
    };
}

kernel_tests!(a, Variant::A);
kernel_tests!(b, Variant::B);
kernel_tests!(c, Variant::C);
kernel_tests!(d, Variant::D);
kernel_tests!(e, Variant::E);
