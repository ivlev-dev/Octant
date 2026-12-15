//! Kernel selection from the stored argument bound.
//!
//! The shipped container keeps every phase far below `octant_series::LIMIT`,
//! so it must keep the polynomial/SIMD kernel. A synthetic container with a
//! large stored `phi0` or a large validity window must select the platform
//! reference kernel instead of the range-limited reduction. The expected value
//! is checked against the platform `sin`, and extrapolation beyond a small
//! validity window must switch to the same kernel at run time.

use octant_core::{JD_J2000, JulianDate, Tdb};
use octant_data::ids::SeriesKind;
use octant_elp2000::Elp82b;

mod support;

use support::{linear_section, main_section};

const TAU_ARCSEC: f64 = 1_296_000.0;
const HALF_TAU_ARCSEC: f64 = TAU_ARCSEC / 2.0;

#[derive(Clone, Copy)]
struct DatasetSpec {
    validity: (f64, f64),
    target_phi0: f64,
    target_phi1: f64,
    target_amplitude: f64,
}

fn build(spec: DatasetSpec) -> Vec<u8> {
    let sections = vec![
        main_section(1, 1, SeriesKind::Sine.id()),
        main_section(2, 2, SeriesKind::Sine.id()),
        main_section(3, 3, SeriesKind::MultiArgCosine.id()),
        linear_section(
            4,
            1,
            spec.target_phi0,
            spec.target_phi1,
            spec.target_amplitude,
        ),
        // A nonzero distance term keeps the spherical conversion well-defined.
        linear_section(5, 3, core::f64::consts::FRAC_PI_2, 0.0, 100_000.0),
    ];
    let mut sections = sections;
    for series_id in 6..=36 {
        sections.push(linear_section(series_id, 2, 0.0, 0.0, 0.0));
    }
    support::build(sections, spec.validity)
}

fn parse(spec: DatasetSpec) -> Elp82b<'static> {
    let bytes: &'static [u8] = Box::leak(build(spec).into_boxed_slice());
    Elp82b::from_bytes(bytes).expect("synthetic ELP container")
}

fn wrap_arcsec(delta: f64) -> f64 {
    (delta + HALF_TAU_ARCSEC).rem_euclid(TAU_ARCSEC) - HALF_TAU_ARCSEC
}

fn assert_target_matches(spec: DatasetSpec, expected_phase: f64) {
    let target = parse(spec);
    let baseline = parse(DatasetSpec {
        target_amplitude: 0.0,
        ..spec
    });
    assert_eq!(target.kernel_name(), "reference");
    assert_eq!(target.kernel_width(), 1);

    let time = JulianDate::<Tdb>::J2000;
    let target_state = target.state(time).expect("in range");
    let baseline_state = baseline.state(time).expect("in range");
    let delta = wrap_arcsec(target_state.longitude_arcsec - baseline_state.longitude_arcsec);
    let expected = spec.target_amplitude * expected_phase.sin();
    assert!(
        (delta - expected).abs() < 1e-8,
        "target contribution {delta} arcsec, expected {expected} for phase {expected_phase}"
    );
    assert!(target_state.distance_km.is_finite());
}

#[test]
fn a_large_stored_phase_selects_the_reference_kernel() {
    let phi0 = 3.0e8 + 0.25;
    assert!(phi0 > octant_series::LIMIT);
    assert_target_matches(
        DatasetSpec {
            validity: (JD_J2000 - 36_525.0, JD_J2000 + 36_525.0),
            target_phi0: phi0,
            target_phi1: 0.0,
            target_amplitude: 1.0,
        },
        phi0,
    );
}

#[test]
fn a_large_validity_window_selects_the_reference_kernel() {
    let phi0 = 0.3;
    let validity = (
        JD_J2000 - 36_525.0 * 100_000.0,
        JD_J2000 + 36_525.0 * 100_000.0,
    );
    let spec = DatasetSpec {
        validity,
        target_phi0: phi0,
        // The stored rate makes the validity window alone exceed the limit.
        target_phi1: 1.0e6,
        target_amplitude: 1.0,
    };
    let dataset = parse(spec);
    assert_eq!(dataset.kernel_name(), "reference");
    assert_target_matches(spec, phi0);
}

#[test]
fn extrapolation_switches_to_the_reference_kernel_at_run_time() {
    let small = DatasetSpec {
        validity: (JD_J2000 - 36_525.0, JD_J2000 + 36_525.0),
        target_phi0: 0.3,
        target_phi1: 2.0e6,
        target_amplitude: 1.0,
    };
    let large = DatasetSpec {
        validity: (
            JD_J2000 - 36_525.0 * 100_000.0,
            JD_J2000 + 36_525.0 * 100_000.0,
        ),
        ..small
    };

    let small_dataset = parse(small);
    let large_dataset = parse(large);
    // The stored window alone does not force the fallback for `small`.
    assert_ne!(small_dataset.kernel_name(), "reference");
    assert_eq!(large_dataset.kernel_name(), "reference");

    // JD J2000 + 100 Julian centuries is far outside the small window and
    // gives a phase of ~2e8 rad, well beyond `octant_series::LIMIT`.
    let jd = JD_J2000 + 100.0 * 36_525.0;
    let time = JulianDate::<Tdb>::from_jd(jd).expect("finite date");
    let extrapolated = small_dataset.extrapolate().state_cartesian(time);
    let reference = large_dataset.state_cartesian(time).expect("in range");
    for (got, want) in extrapolated.position().iter().zip(reference.position()) {
        assert!(got.is_finite());
        assert!(
            (got - want).abs() < 1e-9,
            "extrapolated position {got} differs from the reference {want}"
        );
    }
    for (got, want) in extrapolated.velocity().iter().zip(reference.velocity()) {
        assert!(got.is_finite());
        assert!(
            (got - want).abs() < 1e-9,
            "extrapolated velocity {got} differs from the reference {want}"
        );
    }
}
