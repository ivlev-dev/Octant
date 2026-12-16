//! Validity boundaries, `OutOfRange`, `extrapolate()` and `T = 0`.
//!
//! The contract is explicit: `position`/`state` reject dates outside the
//! per-body validity interval, there is no clamping, and `extrapolate()` is
//! the only way to evaluate outside it. `T = 0` (J2000) must be finite, and
//! the `alpha = 0` series alone must reproduce the position at that epoch.

use octant_core::{DAYS_PER_JULIAN_MILLENNIUM, JD_J2000, JulianDate, Tdb};
use octant_tests::{Variant, a, b, c, d, e, load_bytes};
use octant_vsop87::EvalError;

/// Sum of the `alpha = 0` cosine series at `T = 0`: `sum C*cos(phi0)`.
fn alpha_zero_sum(container: &octant_data::Container<'_>, body_id: u16, coordinate: u8) -> f64 {
    let mut expected = 0.0;
    for section in container.sections_for_body(body_id) {
        if section.coordinate != coordinate || section.alpha != 0 {
            continue;
        }
        let bank = section.schema6_bank().expect("schema-6 bank");
        let octant_data::Schema6View::Linear(view) = bank.view() else {
            panic!("expected a linear schema-6 bank");
        };
        for term in view.iter() {
            expected += term.c * term.phase0.cos();
        }
    }
    expected
}

fn check_out_of_range(
    result: Result<impl std::fmt::Debug, EvalError>,
    body_id: u16,
    start: f64,
    end: f64,
    jd: f64,
) {
    match result {
        Err(EvalError::OutOfRange {
            body_id: actual_body,
            start_jd,
            end_jd,
            jd: actual_jd,
        }) => {
            assert_eq!(actual_body, body_id);
            assert_eq!(start_jd, start);
            assert_eq!(end_jd, end);
            assert_eq!(actual_jd, jd);
        }
        other => panic!(
            "expected OutOfRange for body {body_id} at JD {jd}, got {other:?} \
             (validity {start}..={end})"
        ),
    }
}

macro_rules! boundary_variant {
    ($module:ident, $variant:expr, $checked:ident) => {{
        let variant = $variant;
        let bytes = load_bytes(variant);
        let dataset = $module::Dataset::from_bytes(&bytes)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", variant.file_name()));
        let container = dataset.container();
        let validity: Option<(f64, f64)> = dataset.validity();

        for &body in &$module::Body::ALL {
            let body_id = body.body_id();
            let (start, end) = container.body_validity(body_id).unwrap_or_else(|| {
                panic!("body {body_id} is missing from {}", variant.file_name())
            });
            assert!(start.is_finite() && end.is_finite());
            assert!(start < end);
            assert!(
                start <= JD_J2000 && JD_J2000 <= end,
                "J2000 is outside the {} validity of {}",
                variant.letter(),
                body.name()
            );

            // The exact boundaries are valid.
            for boundary in [start, end] {
                let time = JulianDate::from_jd(boundary).expect("finite boundary");
                let state = dataset
                    .state(body, time)
                    .unwrap_or_else(|error| panic!("boundary JD {boundary} rejected: {error}"));
                assert!(
                    state
                        .position
                        .to_array()
                        .iter()
                        .all(|value| value.is_finite())
                );
                assert!(
                    state
                        .velocity
                        .to_array()
                        .iter()
                        .all(|value| value.is_finite())
                );
                assert_eq!(
                    dataset
                        .position(body, time)
                        .expect("boundary position")
                        .to_array(),
                    state.position.to_array()
                );
            }

            // One day beyond each boundary and a far extrapolation point.
            for outside in [
                start - 1.0,
                end + 1.0,
                start - 10.0 * DAYS_PER_JULIAN_MILLENNIUM,
                end + 10.0 * DAYS_PER_JULIAN_MILLENNIUM,
            ] {
                let time = JulianDate::<Tdb>::from_jd(outside).expect("finite outside date");
                check_out_of_range(dataset.position(body, time), body_id, start, end, outside);
                check_out_of_range(dataset.state(body, time), body_id, start, end, outside);

                let extrapolated = dataset.extrapolate().state(body, time);
                assert!(
                    extrapolated
                        .position
                        .to_array()
                        .iter()
                        .all(|v| v.is_finite())
                );
                assert!(
                    extrapolated
                        .velocity
                        .to_array()
                        .iter()
                        .all(|v| v.is_finite())
                );
                assert_eq!(
                    dataset.extrapolate().position(body, time).to_array(),
                    extrapolated.position.to_array()
                );
            }

            // No clamping: one day past the end must differ from the endpoint.
            let end_state = dataset
                .state(body, JulianDate::from_jd(end).expect("end"))
                .expect("end");
            let beyond = dataset
                .extrapolate()
                .position(body, JulianDate::from_jd(end + 1.0).expect("beyond"));
            let delta: f64 = end_state
                .position
                .to_array()
                .iter()
                .zip(beyond.to_array())
                .map(|(a, b)| (a - b).abs())
                .sum();
            assert!(
                delta > 0.0,
                "{} {} appears to be clamped at the upper validity boundary",
                variant.letter(),
                body.name()
            );

            // J2000: finite, and identical through extrapolate().
            let view: $module::Extrapolating<'_> = dataset.extrapolate();
            let state_j2000 = dataset.state(body, JulianDate::J2000).expect("J2000");
            assert_eq!(
                view.state(body, JulianDate::J2000).position.to_array(),
                state_j2000.position.to_array()
            );
            assert!(
                state_j2000
                    .position
                    .to_array()
                    .iter()
                    .all(|v| v.is_finite())
            );
            assert!(
                state_j2000
                    .velocity
                    .to_array()
                    .iter()
                    .all(|v| v.is_finite())
            );
            assert_eq!(
                dataset
                    .extrapolate()
                    .state(body, JulianDate::J2000)
                    .position
                    .to_array(),
                state_j2000.position.to_array()
            );

            // At T = 0 the alpha > 0 terms vanish, so the checked position must
            // equal the plain sum of the alpha = 0 cosine series.
            let position = state_j2000.position.to_array();
            for coordinate in 1_u8..=3 {
                let expected = alpha_zero_sum(container, body_id, coordinate);
                let actual = position[usize::from(coordinate - 1)];
                assert!(
                    (actual - expected).abs() <= 1e-12,
                    "{}{} coordinate {coordinate}: T=0 alpha=0 mismatch, \
                     expected {expected:.17e} actual {actual:.17e}",
                    variant.letter(),
                    body.name()
                );
            }

            $checked += 1;
        }
        assert_eq!(
            validity,
            None,
            "shipped VSOP87{} bodies have different per-body windows",
            variant.letter()
        );
    }};
}

#[test]
fn boundaries_errors_and_extrapolation_for_every_body() {
    let mut checked = 0_usize;
    boundary_variant!(a, Variant::A, checked);
    boundary_variant!(b, Variant::B, checked);
    boundary_variant!(c, Variant::C, checked);
    boundary_variant!(d, Variant::D, checked);
    boundary_variant!(e, Variant::E, checked);
    assert_eq!(checked, 42, "9 + 8 + 8 + 8 + 9 bodies");
}

#[test]
fn non_finite_time_is_rejected() {
    assert!(JulianDate::<Tdb>::from_jd(f64::NAN).is_err());
    assert!(JulianDate::<Tdb>::from_jd(f64::INFINITY).is_err());
    assert!(JulianDate::<Tdb>::from_jd(f64::NEG_INFINITY).is_err());

    let bytes = load_bytes(Variant::A);
    let dataset = a::Dataset::from_bytes(&bytes).expect("VSOP87A");
    // The unchecked constructor is public for `const` use; evaluating a NaN
    // date must still produce a typed range error instead of a panic.
    let nan = JulianDate::<Tdb>::from_jd_unchecked(f64::NAN);
    assert!(matches!(
        dataset.state(a::Body::Earth, nan),
        Err(EvalError::OutOfRange { .. })
    ));
    assert!(matches!(
        dataset.position(a::Body::Earth, nan),
        Err(EvalError::OutOfRange { .. })
    ));
}

#[test]
fn validity_windows_follow_the_documented_year_limits() {
    let years = |variant: Variant| {
        let bytes = load_bytes(variant);
        let container = octant_data::Container::parse(&bytes, octant_data::Verify::HeaderOnly)
            .expect("container");
        let mut windows = Vec::new();
        for section in container.sections() {
            let (start, end) = container.body_validity(section.body_id).expect("validity");
            windows.push((section.body_id, start, end));
        }
        windows
    };

    for variant in Variant::ALL {
        let windows = years(variant);
        for (body_id, start, end) in windows {
            let half = (end - start) / 2.0 / 365.25;
            let expected = match body_id {
                5 | 6 => 2000.0, // Jupiter, Saturn
                7 | 8 => 6000.0, // Uranus, Neptune
                _ => 4000.0,     // Mercury..Mars, EMB, Sun
            };
            assert!(
                (half - expected).abs() < 1e-6,
                "VSOP87{} body {body_id} window is ±{half} years, expected ±{expected}",
                variant.letter()
            );
            assert!(((start + end) / 2.0 - JD_J2000).abs() < 1e-9);
        }
    }
}
