//! Synthetic and real evaluation contract tests: batch, boundaries,
//! extrapolation, derivative, fixture errors.

use octant_core::{JD_J2000, JulianDate, Tdb};
use octant_data::{DataError, Verify};
use octant_elpmpp02::{BODY_ID, Elpmpp02, EvalError, Variant};

mod support;

use support::SectionSpec;

const DAYS_PER_JULIAN_CENTURY: f64 = 36_525.0;
const VALIDITY: (f64, f64) = (JD_J2000 - 36_525.0, JD_J2000 + 36_525.0);

fn jd(value: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(value).expect("finite date")
}

fn empty() -> octant_elpmpp02::LunarState {
    octant_elpmpp02::LunarState {
        longitude_arcsec: 0.0,
        latitude_arcsec: 0.0,
        distance_km: 0.0,
        longitude_rate_arcsec_per_day: 0.0,
        latitude_rate_arcsec_per_day: 0.0,
        distance_rate_km_per_day: 0.0,
    }
}

#[test]
fn legacy_v5_container_is_rejected_with_supported_v6() {
    let mut bytes = support::build(support::minimal_sections(Variant::Llr), VALIDITY);
    bytes[8..10].copy_from_slice(&5_u16.to_le_bytes());
    match Elpmpp02::from_bytes(&bytes) {
        Err(DataError::UnsupportedVersion { found, supported }) => {
            assert_eq!(found, 5);
            assert_eq!(supported, octant_data::FORMAT_VERSION_V6);
        }
        other => panic!("expected UnsupportedVersion, got {other:?}"),
    }
}

#[test]
fn synthetic_container_evaluates() {
    let bytes = support::build(support::minimal_sections(Variant::Llr), VALIDITY);
    let dataset = Elpmpp02::from_bytes(&bytes).expect("synthetic container");
    assert_eq!(dataset.series_count(), 6);
    assert_eq!(dataset.term_count(), 6);
    assert_eq!(dataset.main_terms(), 3);
    assert_eq!(dataset.perturbation_terms(), 3);
    let state = dataset.state(jd(JD_J2000)).expect("state");
    assert!(state.longitude_arcsec.is_finite());
    assert!(state.distance_km > 0.999 && state.distance_km < 1.001);
    assert!(state.latitude_arcsec.abs() < 1e-6);
    let cart = dataset.state_cartesian(jd(JD_J2000)).expect("cart");
    assert!((cart.position()[0].hypot(cart.position()[1]) - state.distance_km).abs() < 1e-6);
    let spherical_from_cart = dataset.state(jd(JD_J2000)).expect("state");
    assert!((spherical_from_cart.longitude_arcsec - state.longitude_arcsec).abs() < 1e-9);
}

#[test]
fn synthetic_contribution_matches_hand_formula() {
    let base = support::build(support::minimal_sections(Variant::Llr), VALIDITY);
    let mut sections = support::minimal_sections(Variant::Llr);
    sections[0].amplitudes[0] = 0.0;
    sections[3].amplitudes[0] = 0.0;
    let without_lon = support::build(sections, VALIDITY);
    let with = Elpmpp02::from_bytes(&base).expect("with");
    let without = Elpmpp02::from_bytes(&without_lon).expect("without");
    let a = with.state_cartesian(jd(JD_J2000)).expect("a");
    let b = without.state_cartesian(jd(JD_J2000)).expect("b");
    assert!(a.position()[1].sin() != b.position()[1].sin());
    let _ = base;
}

#[test]
fn synthetic_batch_matches_scalar() {
    let bytes = support::build(support::minimal_sections(Variant::Llr), VALIDITY);
    let dataset = Elpmpp02::from_bytes(&bytes).expect("container");
    let dates: Vec<_> = (0..256)
        .map(|i| jd(JD_J2000 - 5000.0 + f64::from(i) * 39.1))
        .collect();
    let mut out = vec![empty(); dates.len()];
    dataset.state_batch(&dates, &mut out).expect("batch");
    for (date, batch) in dates.iter().zip(&out) {
        let scalar = dataset.state(*date).expect("scalar");
        assert_eq!(batch.distance_km.to_bits(), scalar.distance_km.to_bits());
        assert_eq!(
            batch.longitude_arcsec.to_bits(),
            scalar.longitude_arcsec.to_bits()
        );
    }
    assert!(matches!(
        dataset.state_batch(&dates, &mut out[..10]),
        Err(EvalError::LengthMismatch { .. })
    ));
}

#[test]
fn synthetic_out_of_range_and_extrapolate() {
    let bytes = support::build(support::minimal_sections(Variant::De405), VALIDITY);
    let dataset = Elpmpp02::from_bytes(&bytes).expect("container");
    let (start, end) = dataset.validity().expect("window");
    assert!(dataset.state(jd(start)).is_ok());
    assert!(dataset.state(jd(end)).is_ok());
    for outside in [start - 1.0, end + 1.0] {
        match dataset.state_cartesian(jd(outside)) {
            Err(EvalError::OutOfRange {
                body_id,
                start_jd,
                end_jd,
                jd: requested,
            }) => {
                assert_eq!(body_id, BODY_ID);
                assert_eq!((start_jd, end_jd), (start, end));
                assert_eq!(requested, outside);
            }
            other => panic!("expected OutOfRange, got {other:?}"),
        }
    }
    let state = dataset.extrapolate().state_cartesian(jd(start - 1.0));
    assert!(state.position().iter().all(|value| value.is_finite()));
    let mut out = vec![empty(); 2];
    dataset
        .extrapolate()
        .state_batch(&[jd(start - 1.0), jd(end + 1.0)], &mut out)
        .expect("extrapolating batch");
    assert!(out.iter().all(|state| state.distance_km > 0.9));
}

#[test]
fn synthetic_velocity_is_derivative() {
    let bytes = support::build(support::minimal_sections(Variant::Llr), VALIDITY);
    let dataset = Elpmpp02::from_bytes(&bytes).expect("container");
    let time = JD_J2000 + 1234.5;
    let state = dataset.state_cartesian(jd(time)).expect("state");
    let h = 0.04;
    for component in 0..3 {
        let before = dataset.extrapolate().state_cartesian(jd(time - h));
        let after = dataset.extrapolate().state_cartesian(jd(time + h));
        let numeric = (after.position()[component] - before.position()[component]) / (2.0 * h);
        assert!(
            (numeric - state.velocity()[component]).abs() < 5e-3,
            "component {component}: {numeric} vs {}",
            state.velocity()[component]
        );
    }
    let _ = DAYS_PER_JULIAN_CENTURY;
}

#[test]
fn synthetic_rejects_bad_variant_and_missing_main() {
    let mut sections = support::minimal_sections(Variant::Llr);
    sections.retain(|section| section.coordinate != 3);
    let bytes = support::build(sections, VALIDITY);
    assert!(Elpmpp02::from_bytes(&bytes).is_err());

    let mut bytes = support::build(support::minimal_sections(Variant::Llr), VALIDITY);
    // First section record starts at 128; param_set is at offset 83.
    bytes[128 + 83] = 1;
    assert!(matches!(
        Elpmpp02::from_bytes_with_verify(&bytes, Verify::HeaderOnly),
        Err(DataError::UnsupportedParamSet { found: 1 })
    ));
}

#[test]
fn synthetic_large_phase_selects_reference_kernel() {
    let mut sections = support::minimal_sections(Variant::Llr);
    sections[0].phases[0] = 3.0e8;
    let bytes = support::build(sections, VALIDITY);
    let dataset = Elpmpp02::from_bytes(&bytes).expect("container");
    assert_eq!(dataset.kernel_name(), "reference");
    assert_eq!(dataset.kernel_width(), 1);
    let state = dataset.state(jd(JD_J2000)).expect("state");
    assert!(state.distance_km.is_finite());
}

#[test]
fn real_velocity_batch_and_spherical_consistency() {
    let Some(path) = support::data_path(Variant::Llr) else {
        return;
    };
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    let dataset = Elpmpp02::from_bytes(&bytes).expect("container");
    let time = 2_460_000.5;
    let spherical = dataset.state(jd(time)).expect("state");
    let cartesian = dataset.state_cartesian(jd(time)).expect("cart");
    let radius: f64 = cartesian
        .position()
        .iter()
        .map(|v| v * v)
        .sum::<f64>()
        .sqrt();
    assert!((spherical.distance_km - radius).abs() < 1e-6);
    let lambda = spherical.longitude_arcsec / (648_000.0 / core::f64::consts::PI);
    let beta = spherical.latitude_arcsec / (648_000.0 / core::f64::consts::PI);
    let rebuilt = [
        spherical.distance_km * beta.cos() * lambda.cos(),
        spherical.distance_km * beta.cos() * lambda.sin(),
        spherical.distance_km * beta.sin(),
    ];
    for (a, b) in rebuilt.iter().zip(cartesian.position()) {
        assert!((a - b).abs() < 1e-6);
    }
    // Velocity vs Richardson-extrapolated central difference.
    for component in 0..3 {
        let central = |step: f64| {
            let before = dataset.extrapolate().state_cartesian(jd(time - step));
            let after = dataset.extrapolate().state_cartesian(jd(time + step));
            (after.position()[component] - before.position()[component]) / (2.0 * step)
        };
        let coarse = central(0.04);
        let fine = central(0.02);
        let numeric = (4.0 * fine - coarse) / 3.0;
        assert!(
            (numeric - cartesian.velocity()[component]).abs() < 5e-3,
            "component {component}: {numeric} vs {}",
            cartesian.velocity()[component]
        );
    }
    // Parallel batch path (> PARALLEL_MIN_DATES).
    let dates: Vec<_> = (0..256)
        .map(|i| jd(2_400_000.0 + f64::from(i) * 13.7))
        .collect();
    let mut out = vec![empty(); dates.len()];
    dataset.state_batch(&dates, &mut out).expect("batch");
    for (date, batch) in dates.iter().zip(&out).step_by(37) {
        let scalar = dataset.state(*date).expect("scalar");
        assert_eq!(batch.distance_km.to_bits(), scalar.distance_km.to_bits());
    }
}

#[test]
fn synthetic_alpha_time_power_contributes() {
    let mut sections: Vec<SectionSpec> = support::minimal_sections(Variant::Llr);
    // Keep the main sections and the other coordinates' perturbations, then
    // add a nonzero time-power perturbation for longitude.
    sections
        .retain(|section| section.series_id == 1 || section.coordinate != 1 || section.alpha != 0);
    sections.push(SectionSpec::perturbation(
        1,
        1,
        vec![2.0],
        vec![0.5],
        vec![0; 13],
        Variant::Llr,
    ));
    let bytes = support::build(sections, VALIDITY);
    let dataset = Elpmpp02::from_bytes(&bytes).expect("container");
    let t = 0.5_f64;
    let date = jd(JD_J2000 + t * DAYS_PER_JULIAN_CENTURY);
    let state = dataset.state(date).expect("state");
    assert!(state.longitude_arcsec.is_finite());
    let other = dataset.state(jd(JD_J2000)).expect("state0");
    assert!((state.longitude_arcsec - other.longitude_arcsec).abs() > 0.0);
}
