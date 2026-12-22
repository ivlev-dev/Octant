//! Synthetic tests for minimum-separation and greatest-elongation searches.

use core::convert::Infallible;
use std::f64::consts::PI;

use octant_events::{
    Aspect, ConjunctionKind, Direction, DirectionPair, EventWindow, EventsError,
    GreatestElongation, SearchOptions, find_greatest_elongations, find_minimum_separations,
};
use octant_time::{Epoch, Tdb, TimeDelta};

const DAY: f64 = 86_400.0;

fn tdb(mjd: f64) -> Epoch<Tdb> {
    Epoch::<Tdb>::from_mjd(mjd).expect("valid MJD")
}

fn seconds_since(base: Epoch<Tdb>, epoch: Epoch<Tdb>) -> f64 {
    epoch.difference(base).expect("finite").to_seconds()
}

fn window(start_mjd: f64, span_days: f64, step_seconds: f64) -> EventWindow {
    EventWindow::new(
        tdb(start_mjd),
        tdb(start_mjd + span_days),
        TimeDelta::from_seconds(step_seconds).expect("step"),
    )
}

fn direction_xy(angle: f64) -> Direction {
    Direction::new([angle.cos(), angle.sin(), 0.0]).expect("unit direction")
}

fn direction_xyz(angle: f64, lat: f64) -> Direction {
    let c = lat.cos();
    Direction::new([c * angle.cos(), c * angle.sin(), lat.sin()]).expect("unit")
}

fn min_event() -> octant_events::ConjunctionEvent {
    octant_events::ConjunctionEvent {
        epoch_tdb: tdb(51_544.0),
        kind: ConjunctionKind::MinimumSeparation,
        aspect: Aspect::Conjunction,
        coordinate: octant_events::AngleCoordinate::EclipticLongitudeOfDate,
        value_rad: 0.0,
        rate_rad_per_day: 0.0,
        retrograde_a: false,
        retrograde_b: false,
        tangential: false,
    }
}

fn max_event() -> GreatestElongation {
    GreatestElongation {
        epoch_tdb: tdb(51_544.0),
        elongation_rad: 0.0,
        east: false,
    }
}

#[test]
fn minimum_separation_synthetic() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 4.0, 21_600.0);
    // Body A rotates with a 2-day period; B is fixed at zero. Separation has
    // minima at u = 0, 2, 4 days; the window excludes u = 4 (end), and the
    // boundary root at u = 0 is not an internal extremum.
    // Shift the grid by using a 2-day window around a minimum at u = 2.
    let win_inner = window(51_545.0, 2.0, 21_600.0); // days 1..3, min at 2
    let omega = 2.0 * PI / (2.0 * DAY);
    let mut out = [min_event(); 4];
    let count = find_minimum_separations::<_, Infallible>(
        win_inner,
        |epoch| {
            let u = seconds_since(start, epoch);
            Ok(DirectionPair {
                a: direction_xy(omega * u),
                b: direction_xy(0.0),
            })
        },
        SearchOptions::default(),
        &mut out,
    )
    .expect("minimum separation");
    assert_eq!(count, 1);
    assert_eq!(out[0].kind, ConjunctionKind::MinimumSeparation);
    assert_eq!(out[0].aspect, Aspect::Conjunction);
    assert!(out[0].value_rad <= 1.0e-4);
    assert!(out[0].rate_rad_per_day.abs() <= 1.0e-3);
    let got_days = seconds_since(tdb(51_544.0), out[0].epoch_tdb) / DAY;
    assert!((got_days - 2.0).abs() <= 1.0e-5, "got day {got_days}");

    // Boundary minimum at u = 0 of [0, 2) must not be reported if no other
    // internal minimum exists (the next minimum is at the end, excluded).
    let mut boundary = [min_event(); 4];
    let count = find_minimum_separations::<_, Infallible>(
        win,
        |epoch| {
            let u = seconds_since(start, epoch);
            Ok(DirectionPair {
                a: direction_xy(omega * u),
                b: direction_xy(0.0),
            })
        },
        SearchOptions::default(),
        &mut boundary,
    )
    .expect("window 0..4 has internal minima at 0? no, at 2 only; 4 excluded");
    assert_eq!(count, 1);
    let got_days = seconds_since(start, boundary[0].epoch_tdb) / DAY;
    assert!((got_days - 2.0).abs() <= 1.0e-5, "got day {got_days}");
}

#[test]
fn minimum_separation_zero_identically_is_ambiguous() {
    let win = window(51_544.0, 1.0, 21_600.0);
    let result: Result<usize, EventsError<Infallible>> = find_minimum_separations(
        win,
        |_| {
            Ok(DirectionPair {
                a: direction_xy(0.2),
                b: direction_xy(0.2),
            })
        },
        SearchOptions::default(),
        &mut [min_event(); 4],
    );
    assert_eq!(result, Err(EventsError::Ambiguous));
}

#[test]
fn greatest_elongation_east_west_classification() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 4.0, 21_600.0);
    // theta(u) = A sin(2*pi*u/P), P = 2 days. Maxima of |theta| at
    // u = 0.5 (east, theta=+A) and 1.5 (west, theta=-A), 2.5, 3.5.
    let period = 2.0_f64;
    let omega = 2.0 * PI / (period * DAY);
    let amp = 0.5_f64; // rad, below pi/2
    let mut out = [max_event(); 8];
    let count = find_greatest_elongations::<_, Infallible>(
        win,
        |epoch| {
            let theta = amp * (omega * seconds_since(start, epoch)).sin();
            Ok(DirectionPair {
                a: direction_xy(theta),
                b: direction_xy(0.0),
            })
        },
        SearchOptions::default(),
        &mut out,
    )
    .expect("elongations");
    assert_eq!(count, 4);
    let expected_days = [0.5, 1.5, 2.5, 3.5];
    let expected_east = [true, false, true, false];
    for k in 0..count {
        let days = seconds_since(start, out[k].epoch_tdb) / DAY;
        assert!(
            (days - expected_days[k]).abs() <= 1.0e-5,
            "event {k} day {days}"
        );
        assert!((out[k].elongation_rad - amp).abs() <= 1.0e-5);
        assert_eq!(out[k].east, expected_east[k], "east/west {k}");
    }
}

#[test]
fn greatest_elongation_at_window_boundary_is_not_returned() {
    let start = tdb(51_544.0);
    let period = 2.0_f64;
    // Start window exactly at a maximum (u = 0.5 days relative to origin).
    let win = window(51_544.0 + 0.5, 1.0, 21_600.0);
    let omega = 2.0 * PI / (period * DAY);
    let amp = 0.5_f64;
    let mut out = [max_event(); 4];
    let count = find_greatest_elongations::<_, Infallible>(
        win,
        |epoch| {
            let u = seconds_since(start, epoch);
            let theta = amp * (omega * u).sin();
            Ok(DirectionPair {
                a: direction_xy(theta),
                b: direction_xy(0.0),
            })
        },
        SearchOptions::default(),
        &mut out,
    )
    .expect("boundary");
    // Window [0.5, 1.5) contains the minimum of |theta| at 1.0 and ends at a
    // maximum (1.5) excluded; the maximum at 0.5 is on the start boundary.
    assert_eq!(count, 0);
}

#[test]
fn east_west_undefined_at_collinear_maximum_is_ambiguous() {
    // A fixed body/sun separation maximum at zero z-component: synthetic
    // body remains in the ecliptic plane and passes through the Sun direction
    // at a local maximum of separation that is exactly pi? Instead use
    // directions with z-component exactly zero at every point: the z cross
    // product is always zero, so any local maximum triggers Ambiguous.
    let start = tdb(51_544.0);
    let win = window(51_544.0, 4.0, 21_600.0);
    let omega = 2.0 * PI / (2.0 * DAY);
    let amp = 0.5_f64;
    let result: Result<usize, EventsError<Infallible>> = find_greatest_elongations(
        win,
        |epoch| {
            let theta = amp * (omega * seconds_since(start, epoch)).sin();
            let sun = direction_xyz(0.0, 0.0);
            let body = direction_xyz(theta, 0.0);
            Ok(DirectionPair { a: body, b: sun })
        },
        SearchOptions::default(),
        &mut [max_event(); 8],
    );
    // For planar motion z = sin(theta), which is not zero at maxima; this
    // should succeed. A truly zero z situation is constructed below.
    assert!(result.is_ok());

    // Constant separation? That is covered by the ambiguous-flat test.
    // Here make the body always at the same azimuth projected on z=0 while
    // changing latitude only; the projected cross product z stays zero while
    // separation varies (maximum at |lat| = amp).
    let result: Result<usize, EventsError<Infallible>> = find_greatest_elongations(
        win,
        |epoch| {
            let lat = amp * (omega * seconds_since(start, epoch)).sin();
            Ok(DirectionPair {
                a: direction_xyz(0.0, lat),
                b: direction_xyz(0.0, 0.0),
            })
        },
        SearchOptions::default(),
        &mut [max_event(); 8],
    );
    assert_eq!(result, Err(EventsError::Ambiguous));
}

#[test]
fn greatest_elongation_low_max_iter_does_not_converge() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 4.0, 21_600.0);
    let omega = 2.0 * PI / (2.0 * DAY);
    let amp = 0.5_f64;
    let mut opts = SearchOptions::default();
    opts.max_iter = 1;
    let result: Result<usize, EventsError<Infallible>> = find_greatest_elongations(
        win,
        |epoch| {
            let theta = amp * (omega * seconds_since(start, epoch)).sin();
            Ok(DirectionPair {
                a: direction_xy(theta),
                b: direction_xy(0.0),
            })
        },
        opts,
        &mut [max_event(); 8],
    );
    assert_eq!(result, Err(EventsError::NoConvergence));
}

#[test]
fn extrema_guard_rejects_too_coarse_step_with_small_depth() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 2.0, 43_200.0); // 0.5-day cells
    // 200 deg/day -> 100 deg direction change per cell > 45 deg guard;
    // one split still leaves 50 deg > guard, so max_depth = 1 must fail.
    let deg = PI / 180.0;
    let omega = 200.0 * deg / DAY;
    let mut opts = SearchOptions::default();
    opts.max_depth = 1;
    let result: Result<usize, EventsError<Infallible>> = find_greatest_elongations(
        win,
        |epoch| {
            let theta = omega * seconds_since(start, epoch);
            Ok(DirectionPair {
                a: direction_xy(theta),
                b: direction_xy(0.0),
            })
        },
        opts,
        &mut [max_event(); 8],
    );
    assert_eq!(result, Err(EventsError::Ambiguous));
}

#[test]
fn minimum_separation_closure_error_propagates() {
    let win = window(51_544.0, 1.0, 21_600.0);
    let result: Result<usize, EventsError<u8>> = find_minimum_separations(
        win,
        |_| Err(7u8),
        SearchOptions::default(),
        &mut [min_event(); 4],
    );
    assert_eq!(result, Err(EventsError::Source(7)));
}
