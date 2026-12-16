//! Validity boundaries, extrapolation and the spherical/Cartesian agreement.

use octant_core::{JulianDate, Tdb};
use octant_elp2000::{BODY_ID, Elp82b, EvalError, Extrapolating};

mod support;

fn data_path() -> std::path::PathBuf {
    support::data_path()
}

fn require_data() -> bool {
    std::env::var("OCTANT_REQUIRE_DATA").is_ok_and(|value| !value.is_empty() && value != "0")
}

fn skip_or_fail(message: impl AsRef<str>) {
    let message = message.as_ref();
    assert!(
        !require_data(),
        "required test data is missing: {message} (OCTANT_REQUIRE_DATA=1)"
    );
    eprintln!("skipping: {message}");
}

fn dataset() -> Option<Elp82b<'static>> {
    let bytes = match std::fs::read(data_path()) {
        Ok(bytes) => bytes,
        Err(_) => {
            skip_or_fail(format!("{} is not present", data_path().display()));
            return None;
        }
    };
    let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
    Some(Elp82b::from_bytes(bytes).expect("valid container"))
}

fn jd(value: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(value).expect("finite date")
}

#[test]
fn extrapolating_view_and_validity_contract() {
    let Some(dataset) = dataset() else {
        return;
    };
    let window: Option<(f64, f64)> = dataset.validity();
    let (start, end) = window.expect("the Moon has a stored window");
    assert_eq!(
        dataset.container().body_validity(BODY_ID),
        Some((start, end))
    );

    let inside = jd(start + 1.0);
    let outside = jd(start - 10.0);
    let view: Extrapolating<'_> = dataset.extrapolate();
    assert!(matches!(
        dataset.state(outside),
        Err(EvalError::OutOfRange { .. })
    ));
    assert!(matches!(
        dataset.state_cartesian(outside),
        Err(EvalError::OutOfRange { .. })
    ));

    let inside_state = dataset.state(inside).expect("inside state");
    assert_eq!(
        view.state(inside).distance_km.to_bits(),
        inside_state.distance_km.to_bits()
    );
    let outside_state = view.state(outside);
    assert!(outside_state.distance_km > 300_000.0 && outside_state.distance_km.is_finite());
    let outside_cartesian = view.state_cartesian(outside);
    assert!(outside_cartesian.x_km.is_finite() && outside_cartesian.vx_km_per_day.is_finite());

    let times = [inside, outside];
    let mut out = vec![inside_state; times.len()];
    view.state_batch(&times, &mut out)
        .expect("extrapolating batch");
    assert_eq!(
        out[1].distance_km.to_bits(),
        outside_state.distance_km.to_bits()
    );
    assert!(matches!(
        view.state_batch(&times, &mut out[..1]),
        Err(EvalError::LengthMismatch { .. })
    ));
}

#[test]
fn closed_interval_is_accepted() {
    let Some(dataset) = dataset() else {
        return;
    };
    let (start, end) = dataset.validity().expect("Moon validity window");
    assert!(dataset.state(jd(start)).is_ok());
    assert!(dataset.state(jd(end)).is_ok());
    assert!(dataset.state_cartesian(jd(start)).is_ok());
    assert!(dataset.extrapolate().state(jd(start)).distance_km > 300_000.0);
}

#[test]
fn outside_the_interval_is_rejected_with_the_bounds() {
    let Some(dataset) = dataset() else {
        return;
    };
    let (start, end) = dataset.validity().expect("Moon validity window");
    for requested in [start - 1.0, end + 1.0, start - 10_000.0] {
        match dataset.state_cartesian(jd(requested)) {
            Err(EvalError::OutOfRange {
                body_id,
                start_jd,
                end_jd,
                jd,
            }) => {
                assert_eq!(body_id, BODY_ID);
                assert_eq!(start_jd, start);
                assert_eq!(end_jd, end);
                assert_eq!(jd, requested);
            }
            other => panic!("expected OutOfRange at {requested}, got {other:?}"),
        }
    }
}

#[test]
fn extrapolation_is_explicit_and_continuous() {
    let Some(dataset) = dataset() else {
        return;
    };
    let (start, _) = dataset.validity().expect("Moon validity window");
    let inside = dataset.extrapolate().state_cartesian(jd(start));
    let outside = dataset.extrapolate().state_cartesian(jd(start - 1.0));
    // One day outside must not jump: the Moon moves ~13 degrees per day.
    let step = ((outside.x_km - inside.x_km).powi(2)
        + (outside.y_km - inside.y_km).powi(2)
        + (outside.z_km - inside.z_km).powi(2))
    .sqrt();
    assert!((80_000.0..110_000.0).contains(&step), "step {step} km/day");
}

#[test]
fn spherical_and_cartesian_describe_the_same_state() {
    let Some(dataset) = dataset() else {
        return;
    };
    for time in [2_400_000.5, 2_451_545.0, 2_500_000.5] {
        let spherical = dataset.state(jd(time)).expect("in range");
        let cartesian = dataset.state_cartesian(jd(time)).expect("in range");
        assert!(
            (spherical.distance_km - {
                let [x, y, z] = cartesian.position();
                (x * x + y * y + z * z).sqrt()
            })
            .abs()
                < 1e-6
        );

        let lambda = spherical.longitude_arcsec / 206_264.806_247_096_36;
        let beta = spherical.latitude_arcsec / 206_264.806_247_096_36;
        let rebuilt = [
            spherical.distance_km * beta.cos() * lambda.cos(),
            spherical.distance_km * beta.cos() * lambda.sin(),
            spherical.distance_km * beta.sin(),
        ];
        for (rebuilt, expected) in rebuilt.iter().zip(cartesian.position()) {
            assert!((rebuilt - expected).abs() < 1e-6);
        }
        // Longitude is normalised to [0, 1 296 000) arcseconds = [0, 360).
        assert!((0.0..1_296_000.0).contains(&spherical.longitude_arcsec));
        assert!(spherical.latitude_arcsec.abs() < 20_000.0);
    }
}

#[test]
fn velocity_is_the_position_derivative() {
    let Some(dataset) = dataset() else {
        return;
    };
    for time in [2_400_000.5, 2_451_545.0, 2_500_000.5] {
        let state = dataset.state_cartesian(jd(time)).expect("in range");
        // Central differences at h and h/2, then Richardson extrapolation.
        let central = |step: f64, component: usize| {
            let before = dataset.extrapolate().state_cartesian(jd(time - step));
            let after = dataset.extrapolate().state_cartesian(jd(time + step));
            (after.position()[component] - before.position()[component]) / (2.0 * step)
        };
        for component in 0..3 {
            let coarse = central(0.04, component);
            let fine = central(0.02, component);
            let extrapolated = (4.0 * fine - coarse) / 3.0;
            assert!(
                (extrapolated - state.velocity()[component]).abs() < 5e-3,
                "component {component} at {time}: {extrapolated} vs {}",
                state.velocity()[component]
            );
        }
    }
}
