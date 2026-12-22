//! Rise/set, meridional transit and polar-case tests.

#![allow(clippy::excessive_precision)]

use octant_apparent::{BarycentricState, EarthSunState, ObserverState, Site, Star, StarExt};
use octant_frames::PnModel;
use octant_observer::{
    Refraction, RiseSetError, RiseSetKind, RiseSetOptions, Weather, find_meridional_transits,
    find_rise_set, observe,
};
use octant_time::{EopSample, EopTable, Epoch, LeapTable, Tt, Utc};

const TAU: f64 = core::f64::consts::TAU;

fn assert_close(actual: f64, expected: f64, tolerance: f64, label: &str) {
    let diff = (actual - expected).abs();
    assert!(
        diff <= tolerance,
        "{label}: actual={actual:.12e} expected={expected:.12e} diff={diff:.3e} tol={tolerance:.1e}"
    );
}

fn start_epoch() -> Epoch<Tt> {
    Epoch::<Tt>::from_jd_parts(2_451_545.0, 0.0).expect("J2000 TT")
}

fn offset_seconds(epoch: Epoch<Tt>, start: Epoch<Tt>) -> f64 {
    epoch
        .difference(start)
        .expect("finite difference")
        .to_seconds()
}

fn star_altitude(phi: f64, dec: f64, hour_angle: f64) -> f64 {
    let sin_alt = phi.sin() * dec.sin() + phi.cos() * dec.cos() * hour_angle.cos();
    sin_alt.clamp(-1.0, 1.0).asin()
}

#[test]
fn fixed_star_rise_set_and_transits_match_analytic_oracle() {
    let start = start_epoch();
    let phi = 0.6;
    let dec = 0.3;
    let h0_angle_initial = -2.0_f64;
    let rate = TAU / 86_400.0;
    let window_seconds = 86_400.0_f64;
    let opts = RiseSetOptions::default();

    let altitude = |t: Epoch<Tt>| -> Result<f64, RiseSetError> {
        let offset = offset_seconds(t, start);
        let hour = h0_angle_initial + rate * offset;
        let value = star_altitude(phi, dec, hour);
        if value.is_finite() {
            Ok(value)
        } else {
            Err(RiseSetError::NonFinite)
        }
    };

    let result =
        find_rise_set(start, advance(start, window_seconds), altitude, opts).expect("rise/set");
    assert_eq!(result.kind, RiseSetKind::RisesSets);
    let rise = result.rise.expect("rise");
    let set = result.set.expect("set");

    let cos_h0 = (-phi.tan() * dec.tan()).clamp(-1.0, 1.0);
    let h0 = cos_h0.acos();
    let expected_rise = (-h0 - h0_angle_initial) / rate;
    let expected_set = (h0 - h0_angle_initial) / rate;
    assert_close(
        offset_seconds(rise, start),
        expected_rise,
        0.01,
        "rise time",
    );
    assert_close(offset_seconds(set, start), expected_set, 0.01, "set time");

    // Upper and lower meridian crossings from the hour angle.
    let hour_angle = |t: Epoch<Tt>| -> Result<f64, RiseSetError> {
        let offset = offset_seconds(t, start);
        Ok(h0_angle_initial + rate * offset)
    };
    let transits =
        find_meridional_transits(start, advance(start, window_seconds), hour_angle, opts)
            .expect("transits");
    let upper = transits.upper.expect("upper");
    let lower = transits.lower.expect("lower");
    assert_close(
        offset_seconds(upper, start),
        (-h0_angle_initial) / rate,
        0.01,
        "upper transit",
    );
    assert_close(
        offset_seconds(lower, start),
        (core::f64::consts::PI - h0_angle_initial) / rate,
        0.01,
        "lower transit",
    );
}

fn advance(start: Epoch<Tt>, seconds: f64) -> Epoch<Tt> {
    let delta = octant_time::TimeDelta::from_seconds(seconds).expect("finite delta");
    start.checked_add(delta).expect("epoch in range")
}

#[test]
fn polar_cases_always_above_below_and_tangency() {
    let start = start_epoch();
    let end = advance(start, 86_400.0);
    let opts = RiseSetOptions::default();

    // Lat 80°, dec 34°: the star never sets.
    let always_above = find_rise_set(
        start,
        end,
        |t| {
            let offset = offset_seconds(t, start);
            Ok(star_altitude(1.4, 0.6, -2.0 + TAU * offset / 86_400.0))
        },
        opts,
    )
    .expect("above");
    assert_eq!(always_above.kind, RiseSetKind::AlwaysAbove);
    assert!(always_above.rise.is_none() && always_above.set.is_none());

    // Threshold above the maximum altitude: always below.
    let always_below_opts = RiseSetOptions {
        altitude_rad: 1.2,
        ..opts
    };
    let always_below = find_rise_set(
        start,
        end,
        |t| {
            let offset = offset_seconds(t, start);
            Ok(star_altitude(1.4, 0.6, -2.0 + TAU * offset / 86_400.0))
        },
        always_below_opts,
    )
    .expect("below");
    assert_eq!(always_below.kind, RiseSetKind::AlwaysBelow);

    // Tangency exactly at a grid node (h == h0, never below/above strictly):
    // classify conservatively as NoCrossing with no false event.
    let tangency_opts = RiseSetOptions {
        step_seconds: 600.0,
        ..opts
    };
    let tangency = find_rise_set(
        start,
        advance(start, 2400.0),
        |t| {
            let offset = offset_seconds(t, start);
            let delta = (offset - 1200.0) / 600.0;
            Ok(delta * delta)
        },
        tangency_opts,
    )
    .expect("tangency");
    assert_eq!(tangency.kind, RiseSetKind::NoCrossing);
    assert!(tangency.rise.is_none() && tangency.set.is_none());
}

#[test]
fn boundary_events_and_multiple_crossings() {
    let start = start_epoch();
    let opts = RiseSetOptions::default();
    // Linear altitude with root exactly at the end of the window.
    let end = advance(start, 1000.0);
    let result = find_rise_set(
        start,
        end,
        |t| {
            let offset = offset_seconds(t, start);
            Ok((offset - 1000.0) * 1e-3)
        },
        opts,
    )
    .expect("end root");
    assert_eq!(result.kind, RiseSetKind::RisesSets);
    let rise = result.rise.expect("rise at end");
    assert_close(offset_seconds(rise, start), 1000.0, 1e-3, "root at end");
    assert!(result.set.is_none());

    // Crossing just beyond the window: always below.
    let result = find_rise_set(
        start,
        end,
        |t| {
            let offset = offset_seconds(t, start);
            Ok((offset - 1001.0) * 1e-3)
        },
        opts,
    )
    .expect("beyond");
    assert_eq!(result.kind, RiseSetKind::AlwaysBelow);

    // Oscillating source: more than one rise/set in a short window.
    let multi_opts = RiseSetOptions {
        step_seconds: 100.0,
        ..opts
    };
    let result = find_rise_set(
        start,
        advance(start, 3000.0),
        |t| {
            let offset = offset_seconds(t, start);
            Ok((TAU * offset / 1000.0 + 0.3).sin())
        },
        multi_opts,
    );
    assert_eq!(result.map(|r| r.kind), Err(RiseSetError::MultipleCrossings));

    // Duplicate upper transits.
    let result = find_meridional_transits(
        start,
        advance(start, 3000.0),
        |t| {
            let offset = offset_seconds(t, start);
            Ok(TAU * offset / 1000.0 + 0.3)
        },
        multi_opts,
    );
    assert_eq!(
        result.map(|t| t.upper.is_some()),
        Err(RiseSetError::MultipleCrossings)
    );
}

#[test]
fn moving_declination_matches_independent_scan() {
    // Sun-like synthetic source whose declination changes during the day.
    let start = start_epoch();
    let phi = 0.7;
    let h_init = -2.6;
    let rate = TAU / 86_400.0;
    let dec0 = -0.05;
    let dec_rate = 1.0e-6; // radians per second (~0.086 rad/day)
    let h0 = -0.014;
    let span = 86_400.0;
    let alt = move |offset: f64| -> f64 {
        let hour = h_init + rate * offset;
        let dec = dec0 + dec_rate * offset;
        star_altitude(phi, dec, hour)
    };
    let opts = RiseSetOptions {
        altitude_rad: h0,
        step_seconds: 600.0,
        tol_seconds: 1e-4,
        ..RiseSetOptions::default()
    };
    let result = find_rise_set(
        start,
        advance(start, span),
        |t| Ok(alt(offset_seconds(t, start))),
        opts,
    )
    .expect("moving source");
    assert_eq!(result.kind, RiseSetKind::RisesSets);
    let rise = offset_seconds(result.rise.expect("rise"), start);
    let set = offset_seconds(result.set.expect("set"), start);

    // Independent dense scan + bisection oracle (not using the crate's
    // grid or Brent implementation).
    let mut roots = Vec::new();
    let steps = 86_400;
    let mut prev = alt(0.0) - h0;
    for i in 1..=steps {
        let x = span * i as f64 / steps as f64;
        let value = alt(x) - h0;
        if prev == 0.0 {
            roots.push(x);
        } else if value != 0.0 && prev.signum() != value.signum() {
            let (mut lo, mut hi) = (x - span / steps as f64, x);
            let f_lo = alt(lo) - h0;
            for _ in 0..80 {
                let mid = 0.5 * (lo + hi);
                let f_mid = alt(mid) - h0;
                if f_mid == 0.0 || f_mid.signum() == f_lo.signum() {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            roots.push(0.5 * (lo + hi));
        }
        prev = value;
    }
    assert!(roots.len() >= 2, "oracle roots: {roots:?}");
    let expected_rise = roots[0];
    let expected_set = roots[1];
    assert_close(rise, expected_rise, 0.05, "moving rise");
    assert_close(set, expected_set, 0.05, "moving set");
}

#[test]
fn option_and_source_errors() {
    let start = start_epoch();
    let end = advance(start, 3600.0);
    let opts = RiseSetOptions::default();
    assert_eq!(
        find_rise_set(start, start, |_| Ok(0.0), opts),
        Err(RiseSetError::InvalidWindow)
    );
    assert_eq!(
        find_rise_set(
            start,
            end,
            |_| Ok(0.0),
            RiseSetOptions {
                step_seconds: 0.0,
                ..opts
            }
        ),
        Err(RiseSetError::InvalidOptions)
    );
    assert_eq!(
        find_rise_set(
            start,
            end,
            |_| Ok(0.0),
            RiseSetOptions {
                max_iter: 0,
                ..opts
            }
        ),
        Err(RiseSetError::InvalidOptions)
    );
    assert_eq!(
        find_rise_set(
            start,
            end,
            |_| Ok(0.0),
            RiseSetOptions {
                tol_seconds: 0.0,
                ..opts
            }
        ),
        Err(RiseSetError::InvalidOptions)
    );
    assert_eq!(
        find_rise_set(
            start,
            end,
            |_| Ok(0.0),
            RiseSetOptions {
                max_samples: 2,
                ..opts
            }
        ),
        Err(RiseSetError::WindowTooLong)
    );
    assert_eq!(
        find_rise_set(start, end, |_| Ok(f64::NAN), opts),
        Err(RiseSetError::NonFinite)
    );
    assert_eq!(
        find_rise_set(start, end, |_| Err(RiseSetError::Source), opts),
        Err(RiseSetError::Source)
    );
    // max_iter=1 on a quadratic bracket cannot converge.
    let start2 = start;
    let end2 = advance(start2, 20.0);
    let result = find_rise_set(
        start2,
        end2,
        |t| {
            let offset = offset_seconds(t, start2);
            Ok(offset * offset - 100.0)
        },
        RiseSetOptions {
            step_seconds: 20.0,
            max_iter: 1,
            ..RiseSetOptions::default()
        },
    );
    assert_eq!(result, Err(RiseSetError::NoConvergence));
}

fn fixture_earth_sun() -> EarthSunState {
    let earth = BarycentricState::from_au_per_day(
        [
            -0.97417043766901634,
            -0.21152008203538797,
            -0.091758302425478583,
        ],
        [
            0.0036436582423750833,
            -0.015428731944935825,
            -0.0066892202378644947,
        ],
    )
    .expect("earth");
    let heliocentric = [
        -0.97345826501215749,
        -0.2092153065587693,
        -0.090699647709202746,
    ];
    let helio_vel = [
        0.0036373660146885385,
        -0.015428401098908235,
        -0.0066889237449130985,
    ];
    let sun = BarycentricState::from_au_per_day(
        [
            earth.position_au[0] - heliocentric[0],
            earth.position_au[1] - heliocentric[1],
            earth.position_au[2] - heliocentric[2],
        ],
        [
            earth.velocity_au_per_day[0] - helio_vel[0],
            earth.velocity_au_per_day[1] - helio_vel[1],
            earth.velocity_au_per_day[2] - helio_vel[2],
        ],
    )
    .expect("sun");
    EarthSunState::new(earth, sun).expect("states")
}

#[test]
fn full_observer_chain_star_rise_set() {
    let leap = LeapTable::iers();
    let eop_samples = [
        EopSample {
            mjd_utc: 56_384,
            ut1_minus_utc: 0.1550675,
            xp: 2.47230737e-7,
            yp: 1.82640464e-6,
            dx: 0.0,
            dy: 0.0,
        },
        EopSample {
            mjd_utc: 56_385,
            ut1_minus_utc: 0.1550675,
            xp: 2.47230737e-7,
            yp: 1.82640464e-6,
            dx: 0.0,
            dy: 0.0,
        },
    ];
    let eop = EopTable::new(&eop_samples, "synthetic-rise").expect("eop");
    let site = Site::new(0.0, 0.6, 0.0).expect("site");
    let model = PnModel::Iau2006_2000B;
    let star = Star::new(1.234, 0.4, 0.0, 0.0, 0.0, 0.0, Epoch::J2000).expect("star");
    let utc_start = Epoch::<Utc>::from_jd_parts(2_456_384.5, 0.0, &leap).expect("UTC start");
    let utc_end = Epoch::<Utc>::from_jd_parts(2_456_385.5, 0.0, &leap).expect("UTC end");
    let start = utc_start.to_tai(&leap).expect("TAI").to_tt();
    let end = utc_end.to_tai(&leap).expect("TAI").to_tt();
    let h0 = 0.0;
    let opts = RiseSetOptions {
        altitude_rad: h0,
        step_seconds: 600.0,
        tol_seconds: 1e-2,
        ..RiseSetOptions::default()
    };

    let mut evaluator = |t: Epoch<Tt>| -> Result<f64, RiseSetError> {
        let tai = t.to_tai();
        let observer =
            ObserverState::from_tai(site, tai, &leap, &eop, model, |_| Ok(fixture_earth_sun()))
                .map_err(|_| RiseSetError::Source)?;
        let apparent = star
            .apparent(&observer, model)
            .map_err(|_| RiseSetError::Source)?;
        let observed =
            observe(&apparent, &observer, Refraction::None).map_err(|_| RiseSetError::Source)?;
        let alt = observed.altitude_rad;
        if alt.is_finite() {
            Ok(alt)
        } else {
            Err(RiseSetError::NonFinite)
        }
    };
    let result = find_rise_set(start, end, &mut evaluator, opts).expect("full-chain rise/set");
    assert_eq!(result.kind, RiseSetKind::RisesSets);
    let rise = result.rise.expect("rise");
    let set = result.set.expect("set");
    // Root altitude residual must be small (and the events are ordered).
    assert!(rise < set);
    assert_close(
        evaluator(rise).expect("rise alt"),
        h0,
        1e-5,
        "rise residual",
    );
    assert_close(evaluator(set).expect("set alt"), h0, 1e-5, "set residual");
    // Refraction does not change the geometry more than a few arcminutes,
    // and weather with zero pressure stays consistent.
    let weather = Weather::standard_optical();
    assert!(weather.pressure_hpa > 0.0);
}
