//! Universal v6 zero-plane handling on synthetic ELP containers.
//!
//! The shipped data omit the main-problem phase and calibration-bias
//! planes (`ZERO_B`/`ZERO_CAL_B`) and the perturbation cosine planes
//! (`ZERO_C`). These tests pin that the parser, audit accessors and evaluator
//! treat them as logical zeros without reading bytes, while calibration
//! partials with a zero bias keep working.

use octant_core::{JD_J2000, JulianDate, Tdb};
use octant_data::ids::SeriesKind;
use octant_data::{BANK_FLAG_HAS_CAL, BANK_FLAG_ZERO_B, BANK_FLAG_ZERO_CAL_B, Schema6View};
use octant_elp2000::Elp82b;

mod support;

use support::{SectionSpec, linear_section, main_section, multi_arg_bank};

const VALIDITY: (f64, f64) = (JD_J2000 - 36_525.0, JD_J2000 + 36_525.0);
/// `DELNU` of the DE200/LE200 calibration (see `src/model.rs`).
const DELNU: f64 = 3.209_356_158_623_529e-10;

fn base_sections() -> Vec<SectionSpec> {
    let mut sections = vec![
        main_section(1, 1, SeriesKind::Sine.id()),
        main_section(2, 2, SeriesKind::Sine.id()),
        main_section(3, 3, SeriesKind::MultiArgCosine.id()),
        linear_section(4, 1, 0.5, 1.0, 10.0),
        linear_section(5, 3, core::f64::consts::FRAC_PI_2, 0.0, 100_000.0),
    ];
    for series_id in 6..=36 {
        sections.push(linear_section(series_id, 2, 0.0, 0.0, 0.0));
    }
    sections
}

fn parse(sections: Vec<SectionSpec>) -> Elp82b<'static> {
    let bytes: &'static [u8] = Box::leak(support::build(sections, VALIDITY).into_boxed_slice());
    Elp82b::from_bytes(bytes).expect("synthetic ELP container")
}

#[test]
fn legacy_v5_container_is_rejected_with_supported_v6() {
    let mut bytes = support::build(base_sections(), VALIDITY);
    bytes[8..10].copy_from_slice(&5_u16.to_le_bytes());
    match Elp82b::from_bytes(&bytes) {
        Err(octant_data::DataError::UnsupportedVersion { found, supported }) => {
            assert_eq!(found, 5);
            assert_eq!(supported, octant_data::FORMAT_VERSION_V6);
        }
        other => panic!("expected UnsupportedVersion, got {other:?}"),
    }
}

#[test]
fn linear_zero_cosine_bank_is_a_logical_zero_plane() {
    let dataset = parse(base_sections());
    let section = dataset
        .container()
        .sections()
        .find(|section| section.series_id == 4)
        .expect("ELP4");
    let bank = section.schema6_bank().expect("schema-6 bank");
    let Schema6View::Linear(view) = bank.view() else {
        panic!("linear bank expected");
    };
    assert!(view.has_sine_plane());
    assert!(!view.has_cosine_plane());
    assert!(view.cosine_plane().is_zero());
    assert_eq!(view.cosine_plane().len(), 1);

    let series = dataset.series(4).expect("ELP4 audit");
    assert!(series.is_linear());
    assert_eq!(series.amplitude(0), 10.0);
    assert_eq!(series.cosine_amplitude(0), 0.0);
    assert_eq!(series.effective_amplitude(0), 10.0);
    assert_eq!(series.phase(0), 0.5);
    assert_eq!(series.phase_rate(0), Some(1.0));

    // A zero-amplitude perturbation uses both ZERO_S and ZERO_C.
    let series6 = dataset.series(6).expect("ELP6 audit");
    assert_eq!(series6.amplitude(0), 0.0);
    assert_eq!(series6.cosine_amplitude(0), 0.0);
    let section6 = dataset
        .container()
        .sections()
        .find(|section| section.series_id == 6)
        .expect("ELP6");
    let Schema6View::Linear(view6) = section6.schema6_bank().expect("schema-6 bank").view() else {
        panic!("linear bank expected");
    };
    assert!(!view6.has_sine_plane());
    assert!(!view6.has_cosine_plane());

    let state = dataset
        .state_cartesian(JulianDate::<Tdb>::J2000)
        .expect("in range");
    assert!(state.position().iter().all(|value| value.is_finite()));
}

#[test]
fn main_zero_b_and_zero_cal_b_still_apply_calibration_partials() {
    let partial = 1_000.0_f64;
    let amplitude = 1_000.0_f64;
    let mut sections = base_sections();
    let mut elp1 = main_section(1, 1, SeriesKind::Sine.id());
    elp1.payload = multi_arg_bank(
        amplitude,
        0.0,
        &[0, 0, 1, 0],
        &[0.0; 6],
        0.0,
        &[partial, 0.0, 0.0, 0.0, 0.0],
    );
    sections[0] = elp1;
    let dataset = parse(sections);

    let section = dataset
        .container()
        .sections()
        .find(|section| section.series_id == 1)
        .expect("ELP1");
    let flags = u64::from_le_bytes(section.terms[8..16].try_into().expect("bank flags field"));
    assert_ne!(flags & BANK_FLAG_HAS_CAL, 0);
    assert_ne!(flags & BANK_FLAG_ZERO_B, 0);
    assert_ne!(flags & BANK_FLAG_ZERO_CAL_B, 0);

    let bank = section.schema6_bank().expect("schema-6 bank");
    let Schema6View::MultiArg(view) = bank.view() else {
        panic!("multi-argument bank expected");
    };
    assert!(view.phase_plane().is_zero());
    assert_eq!(view.phase(0), Some(0.0));
    assert_eq!(view.amplitude(0), Some(amplitude));
    let bias = view
        .calibration_bias_plane()
        .expect("HAS_CAL keeps a calibration bias plane");
    assert!(bias.is_zero());
    assert_eq!(view.calibration_bias(0), Some(0.0));
    let partials = view
        .calibration_partial_plane()
        .expect("calibration partial plane must remain present");
    assert!(!partials.is_zero());
    assert_eq!(view.calibration_partial(0, 0), Some(partial));

    let series = dataset.series(1).expect("ELP1 audit");
    assert!(series.is_main());
    assert_eq!(series.amplitude(0), amplitude);
    assert_eq!(series.phase(0), 0.0);
    assert_eq!(series.phase_rate(0), None);
    let delta = series.effective_amplitude(0) - series.amplitude(0);
    let expected = partial * DELNU;
    assert!(
        (delta - expected).abs() < 1e-12,
        "calibration delta {delta} != {expected}"
    );

    // The calibrated amplitude changes the evaluated state even though the
    // stored bias is zero.
    let mut plain_sections = base_sections();
    let mut plain = main_section(1, 1, SeriesKind::Sine.id());
    plain.payload = multi_arg_bank(amplitude, 0.0, &[0, 0, 1, 0], &[0.0; 6], 0.0, &[0.0; 5]);
    plain_sections[0] = plain;
    let plain_dataset = parse(plain_sections);
    let time = JulianDate::<Tdb>::J2000;
    let calibrated = dataset.state_cartesian(time).expect("in range");
    let uncalibrated = plain_dataset.state_cartesian(time).expect("in range");
    assert_ne!(calibrated.position(), uncalibrated.position());
}
