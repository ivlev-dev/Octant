//! Validity boundaries, extrapolation and the theory cross-check.

mod support;

use octant_core::{JulianDate, Tdb};
use octant_data::DataError;
use octant_planetary::{Body, EvalError, Extrapolating, Planetary, Theory, Workspace};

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
    let view = dataset.extrapolate();
    assert!(view.state(Body::Mercury, outside).is_ok());
}

#[test]
fn extrapolating_view_supports_the_evaluation_api() {
    let dataset = dataset();
    let (start, end) = dataset.validity(Body::Mercury).expect("window");
    let inside = jd(start + 1.0);
    let outside = jd(start - 10.0);
    let view: Extrapolating<'_> = dataset.extrapolate();

    // The view is borrowed: the dataset still range-checks and its validity
    // window is unchanged.
    assert_eq!(dataset.validity(Body::Mercury), Some((start, end)));
    assert!(matches!(
        dataset.state(Body::Mercury, outside),
        Err(EvalError::OutOfRange { .. })
    ));

    let inside_state = dataset.state(Body::Mercury, inside).expect("inside state");
    assert_eq!(
        view.state(Body::Mercury, inside)
            .expect("view state")
            .position
            .x
            .to_bits(),
        inside_state.position.x.to_bits()
    );
    let outside_state = view.state(Body::Mercury, outside).expect("outside state");
    assert!(outside_state.position.x.is_finite());
    let mut workspace = Workspace::new();
    let via_workspace = view
        .state_with(Body::Mercury, outside, &mut workspace)
        .expect("state_with");
    assert_eq!(
        via_workspace.position.x.to_bits(),
        outside_state.position.x.to_bits()
    );
    assert_eq!(
        view.elements(Body::Mercury, outside).expect("elements")[0].to_bits(),
        view.elements_with(Body::Mercury, outside, &mut workspace)
            .expect("elements_with")[0]
            .to_bits()
    );
    let xyz = view.state_xyz(Body::Mercury, outside).expect("state_xyz");
    assert_eq!(xyz[0].to_bits(), outside_state.position.x.to_bits());
    assert!(
        view.state_icrf(Body::Mercury, outside)
            .expect("state_icrf")
            .position
            .x
            .is_finite()
    );

    let times = [inside, outside];
    let mut batch = vec![inside_state; times.len()];
    view.state_batch(Body::Mercury, &times, &mut batch)
        .expect("state_batch");
    assert_eq!(
        batch[0].position.x.to_bits(),
        inside_state.position.x.to_bits()
    );
    assert_eq!(
        batch[1].position.x.to_bits(),
        outside_state.position.x.to_bits()
    );

    let mut parallel = vec![inside_state; times.len()];
    view.state_batch_parallel(Body::Mercury, &times, &mut parallel)
        .expect("state_batch_parallel");
    assert_eq!(
        parallel[1].position.x.to_bits(),
        outside_state.position.x.to_bits()
    );
    let mut parallel_with = vec![inside_state; times.len()];
    view.state_batch_parallel_with(Body::Mercury, &times, &mut parallel_with, &mut workspace)
        .expect("state_batch_parallel_with");
    assert_eq!(
        parallel_with[1].position.x.to_bits(),
        outside_state.position.x.to_bits()
    );

    let bodies = [Body::Mercury, Body::Mars];
    let mut at = vec![inside_state; bodies.len()];
    view.states_for_bodies_at(&bodies, outside, &mut at)
        .expect("states_for_bodies_at");
    let at_mercury = at[0].position.x.to_bits();
    let at_mars = at[1].position.x.to_bits();
    assert_eq!(
        at_mercury,
        view.state(Body::Mercury, outside)
            .expect("Mercury")
            .position
            .x
            .to_bits()
    );
    let mut at_with = vec![inside_state; bodies.len()];
    view.states_for_bodies_at_with(&bodies, outside, &mut at_with, &mut workspace)
        .expect("states_for_bodies_at_with");
    assert_eq!(at_with[0].position.x.to_bits(), at_mercury);
    assert_eq!(at_with[1].position.x.to_bits(), at_mars);

    let mut matrix = vec![inside_state; times.len() * bodies.len()];
    view.states_for_bodies_batch(&bodies, &times, &mut matrix)
        .expect("states_for_bodies_batch");
    assert_eq!(
        matrix[0].position.x.to_bits(),
        inside_state.position.x.to_bits()
    );
    assert_eq!(matrix[3].position.x.to_bits(), at_mars);

    let all_bodies = dataset.bodies();
    let mut full = vec![inside_state; times.len() * all_bodies.len()];
    view.states_batch(&times, &mut full).expect("states_batch");
    assert_eq!(
        full[all_bodies.len()].position.x.to_bits(),
        view.state(all_bodies[0], outside)
            .expect("first body")
            .position
            .x
            .to_bits()
    );

    // Non-range errors still surface on the view.
    assert!(matches!(
        view.state_batch(Body::Mercury, &times, &mut batch[..1]),
        Err(EvalError::LengthMismatch { .. })
    ));
    assert!(matches!(
        view.state_batch_parallel(Body::Mercury, &times, &mut parallel[..1]),
        Err(EvalError::LengthMismatch { .. })
    ));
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
