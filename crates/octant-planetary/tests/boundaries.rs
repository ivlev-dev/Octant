//! Validity boundaries, extrapolation and the theory cross-check.

mod support;

use octant_core::{JulianDate, Tdb};
use octant_data::DataError;
use octant_planetary::{Body, EvalError, Planetary, Theory};

const WINDOW_TOLERANCE_DAYS: f64 = 400.0;

fn container_with_window(body: Body, start: f64, end: f64) -> Vec<u8> {
    let (theory_id, arg_set_id, param_set_id) = support::vsop2013();
    support::build(
        theory_id,
        arg_set_id,
        param_set_id,
        &support::orbit(body.id(), start, end),
    )
}

fn jd(value: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(value).expect("finite date")
}

fn dataset() -> Planetary<'static> {
    let bytes: &'static [u8] =
        Box::leak(support::all_bodies(7, &[1, 2, 4, 5, 6, 7, 8, 9, 11]).into_boxed_slice());
    Planetary::from_bytes(bytes).expect("parse")
}

#[test]
fn the_stored_window_comes_from_the_sections() {
    let dataset = dataset();
    for body in dataset.bodies() {
        let stored = dataset.validity(body).expect("window");
        let documented = Theory::Vsop2013.validity_jd(body);
        assert!(
            (stored.0 - documented.0).abs() < 1e-6 && (stored.1 - documented.1).abs() < 1e-6,
            "{}: stored {stored:?}, documented {documented:?}",
            body.name()
        );
    }
}

#[test]
fn pluto_uses_its_narrow_documented_window() {
    let dataset = dataset();
    let (start, end) = dataset.validity(Body::Pluto).expect("window");
    assert!((start - 2_268_920.0).abs() < 1e-6, "start {start}");
    assert!((end - 2_816_795.0).abs() < 1e-6, "end {end}");
    let (start, end) = dataset.validity(Body::Mercury).expect("window");
    assert!((start - 260_045.0).abs() < 1e-6, "start {start}");
    assert!((end - 4_643_045.0).abs() < 1e-6, "end {end}");
}

#[test]
fn the_closed_interval_is_accepted() {
    let dataset = dataset();
    for body in [Body::Mercury, Body::Pluto] {
        let (start, end) = dataset.validity(body).expect("window");
        assert!(dataset.state(body, jd(start)).is_ok());
        assert!(dataset.state(body, jd(end)).is_ok());
    }
}

#[test]
fn outside_the_interval_reports_the_bounds() {
    let dataset = dataset();
    let (start, end) = dataset.validity(Body::Mercury).expect("window");
    for requested in [start - 1.0, end + 1.0, start - 1.0e6] {
        match dataset.state(Body::Mercury, jd(requested)) {
            Err(EvalError::OutOfRange {
                body_id,
                start_jd,
                end_jd,
                jd: reported,
            }) => {
                assert_eq!(body_id, Body::Mercury.id());
                assert!((start_jd - start).abs() < 1e-9);
                assert!((end_jd - end).abs() < 1e-9);
                assert!((reported - requested).abs() < 1e-9);
            }
            other => panic!("expected OutOfRange, got {other:?}"),
        }
    }
}

#[test]
fn extrapolation_evaluates_outside_the_window() {
    let dataset = dataset();
    let (start, _) = dataset.validity(Body::Mercury).expect("window");
    let outside = jd(start - 10.0);
    assert!(dataset.state(Body::Mercury, outside).is_err());
    let view = dataset.with_extrapolation();
    assert!(view.extrapolate());
    assert!(view.state(Body::Mercury, outside).is_ok());
}

#[test]
fn the_documented_windows_are_calendar_years() {
    // Guard against the +2000-year regression: -4000 must map to JD 260045 and
    // Pluto's 1500..3000 to 2268920..2816795.
    assert!((octant_planetary::calendar_year_to_jd(2000.0) - 2_451_545.0).abs() < 1e-9);
    assert!((octant_planetary::calendar_year_to_jd(-4000.0) - 260_045.0).abs() < 1e-6);
    assert!((octant_planetary::calendar_year_to_jd(1500.0) - 2_268_920.0).abs() < 1e-6);
    assert!((octant_planetary::calendar_year_to_jd(3000.0) - 2_816_795.0).abs() < 1e-6);
}

#[test]
fn a_valid_stored_window_loads() {
    let (start, end) = Theory::Vsop2013.validity_jd(Body::Mercury);
    let bytes = container_with_window(Body::Mercury, start, end);
    let dataset = Planetary::from_bytes(&bytes).expect("valid window loads");
    let stored = dataset.validity(Body::Mercury).expect("window");
    assert_eq!(stored, (start, end));
}

#[test]
fn the_window_tolerance_boundary_is_inclusive() {
    let (start, end) = Theory::Vsop2013.validity_jd(Body::Mercury);
    for (stored_start, stored_end) in [
        (start + WINDOW_TOLERANCE_DAYS, end),
        (start, end - WINDOW_TOLERANCE_DAYS),
        (start + WINDOW_TOLERANCE_DAYS, end - WINDOW_TOLERANCE_DAYS),
    ] {
        let bytes = container_with_window(Body::Mercury, stored_start, stored_end);
        Planetary::from_bytes(&bytes)
            .unwrap_or_else(|error| panic!("exactly on the tolerance must load: {error}"));
    }
}

#[test]
fn a_window_outside_the_tolerance_is_rejected() {
    let (start, end) = Theory::Vsop2013.validity_jd(Body::Mercury);
    let over = WINDOW_TOLERANCE_DAYS + 0.001;
    for (stored_start, stored_end) in [(start + over, end), (start, end - over)] {
        let bytes = container_with_window(Body::Mercury, stored_start, stored_end);
        match Planetary::from_bytes(&bytes) {
            Err(DataError::TheoryWindowMismatch { body_id }) => {
                assert_eq!(body_id, Body::Mercury.id());
            }
            other => panic!("expected TheoryWindowMismatch, got {other:?}"),
        }
    }
}

#[test]
fn a_far_window_is_rejected_in_normal_builds() {
    let (start, end) = Theory::Vsop2013.validity_jd(Body::Mercury);
    let bytes = container_with_window(Body::Mercury, start + 5_000.0, end + 5_000.0);
    match Planetary::from_bytes(&bytes) {
        Err(DataError::TheoryWindowMismatch { body_id }) => {
            assert_eq!(body_id, Body::Mercury.id());
        }
        other => panic!("expected TheoryWindowMismatch, got {other:?}"),
    }
}

#[test]
fn non_finite_and_inverted_stored_windows_are_rejected() {
    for (start, end) in [(f64::NAN, 4_643_045.0), (4_643_045.0, 260_045.0)] {
        let (theory_id, arg_set_id, param_set_id) = support::vsop2013();
        let bytes = support::build(
            theory_id,
            arg_set_id,
            param_set_id,
            &support::orbit(Body::Mercury.id(), start, end),
        );
        assert!(
            Planetary::from_bytes(&bytes).is_err(),
            "invalid stored window {start}..{end} must be rejected"
        );
    }
}
