//! Synthetic tests for the S1 root-search core (no ephemerides).

use core::convert::Infallible;
use std::f64::consts::PI;

use octant_events::{
    CrossingEvent, EventWindow, EventsError, SearchOptions, find_angle_crossings,
    find_first_angle_crossing,
};
use octant_time::{Epoch, Tdb, TimeDelta};

const DAY: f64 = 86_400.0;

fn tdb(mjd: f64) -> Epoch<Tdb> {
    Epoch::<Tdb>::from_mjd(mjd).expect("valid MJD")
}

fn window(start_mjd: f64, span_days: f64, step_seconds: f64) -> EventWindow {
    let start = tdb(start_mjd);
    let end = tdb(start_mjd + span_days);
    EventWindow::new(
        start,
        end,
        TimeDelta::from_seconds(step_seconds).expect("step"),
    )
}

fn seconds_since(base: Epoch<Tdb>, epoch: Epoch<Tdb>) -> f64 {
    epoch
        .difference(base)
        .expect("finite difference")
        .to_seconds()
}

fn empty_crossing() -> CrossingEvent {
    CrossingEvent {
        epoch_tdb: tdb(51_544.0),
        value_rad: 0.0,
        tangential: false,
    }
}

#[test]
fn linear_roots_are_exact_and_sorted() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 25.0, 43_200.0);
    // Period 10 days -> roots at 0, 10, 20 days in [0, 25).
    let period_days = 10.0_f64;
    let omega = 2.0 * PI / (period_days * DAY);
    let mut out = [empty_crossing(); 8];
    let result: Result<usize, EventsError<Infallible>> = find_angle_crossings(
        win,
        |epoch| {
            let u = seconds_since(start, epoch);
            Ok(omega * u)
        },
        SearchOptions::default(),
        &mut out,
    );
    let count = result.expect("search succeeds");
    assert_eq!(count, 3);
    for (k, event) in out.iter().take(count).enumerate() {
        let expected = k as f64 * period_days * DAY;
        let got = seconds_since(start, event.epoch_tdb);
        assert!(
            (got - expected).abs() <= 0.01,
            "root {k}: got {got}, expected {expected}"
        );
        assert!(event.value_rad.abs() < 1.0e-4);
        assert!(!event.tangential);
    }
    for event in out.iter().skip(count) {
        assert_eq!(event.epoch_tdb, tdb(51_544.0));
    }
}

#[test]
fn half_open_window_boundaries_and_gluing() {
    let start = tdb(51_544.0);
    let period_days = 10.0_f64;
    let omega = 2.0 * PI / (period_days * DAY);
    let make_window = |a: f64, b: f64| {
        EventWindow::new(
            tdb(51_544.0 + a),
            tdb(51_544.0 + b),
            TimeDelta::from_seconds(43_200.0).expect("step"),
        )
    };
    let eval =
        |epoch: Epoch<Tdb>| -> Result<f64, Infallible> { Ok(omega * seconds_since(start, epoch)) };
    let opts = SearchOptions::default();

    // Root at start is included.
    let mut out = [empty_crossing(); 4];
    let count = find_angle_crossings::<_, Infallible>(make_window(0.0, 1.0), eval, opts, &mut out)
        .expect("left");
    assert_eq!(count, 1);
    assert_eq!(out[0].epoch_tdb, start);

    // Root at end is excluded.
    let count = find_angle_crossings::<_, Infallible>(make_window(-1.0, 0.0), eval, opts, &mut out)
        .expect("right");
    assert_eq!(count, 0);

    // Gluing [0,10) and [10,30) equals [0,30).
    let mut a = [empty_crossing(); 4];
    let mut b = [empty_crossing(); 4];
    let mut c = [empty_crossing(); 4];
    let na = find_angle_crossings::<_, Infallible>(make_window(0.0, 10.0), eval, opts, &mut a)
        .expect("a");
    let nb = find_angle_crossings::<_, Infallible>(make_window(10.0, 30.0), eval, opts, &mut b)
        .expect("b");
    let nc = find_angle_crossings::<_, Infallible>(make_window(0.0, 30.0), eval, opts, &mut c)
        .expect("c");
    assert_eq!(nc, na + nb);
    assert_eq!(na, 1); // root at 0 included, root at 10 excluded
    assert_eq!(nb, 2); // roots at 10 and 20
    for k in 0..na {
        assert_eq!(a[k].epoch_tdb, c[k].epoch_tdb);
    }
    for k in 0..nb {
        assert_eq!(b[k].epoch_tdb, c[na + k].epoch_tdb);
    }
}

#[test]
fn polynomial_three_roots() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 10.0, 21_600.0);
    // f(days) = scale * (d - 2)(d - 5)(d - 8), kept well inside (-pi, pi).
    let scale = 1.0e-4_f64;
    let mut out = [empty_crossing(); 8];
    let count = find_angle_crossings::<_, Infallible>(
        win,
        |epoch| {
            let d = seconds_since(start, epoch) / DAY;
            Ok(scale * (d - 2.0) * (d - 5.0) * (d - 8.0))
        },
        SearchOptions::default(),
        &mut out,
    )
    .expect("three roots");
    assert_eq!(count, 3);
    for (k, expected_days) in [2.0_f64, 5.0, 8.0].iter().enumerate() {
        let got = seconds_since(start, out[k].epoch_tdb) / DAY;
        assert!((got - expected_days).abs() <= 1.0e-5, "root {k}: {got}");
        assert!(out[k].value_rad.abs() <= 1.0e-4);
    }
}

#[test]
fn sinusoidal_cardinal_roots_with_wrap() {
    // The closure returns a large unwrapped angle; the engine must wrap it.
    let start = tdb(51_544.0);
    let win = window(51_544.0, 3.5, 21_600.0);
    let period_days = 2.0_f64;
    let omega = 2.0 * PI / (period_days * DAY);
    // Add thousands of full turns and an arbitrary constant angle that is a
    // multiple of 2*pi, so the closure returns large unwrapped angles.
    let bias = 5_000.0 * 2.0 * PI;
    let mut out = [empty_crossing(); 4];
    let count = find_angle_crossings::<_, Infallible>(
        win,
        |epoch| {
            let u = seconds_since(start, epoch);
            Ok(bias + omega * u)
        },
        SearchOptions::default(),
        &mut out,
    )
    .expect("roots");
    // Period 2 days over [0,4): roots at 0, 2 days (4 excluded).
    assert_eq!(count, 2);
    for (k, event) in out.iter().take(count).enumerate() {
        let got = seconds_since(start, event.epoch_tdb) / DAY;
        assert!((got - 2.0 * k as f64).abs() <= 1.0e-5);
    }
}

#[test]
fn wrap_cut_is_not_a_root() {
    // The function jumps across +pi/-pi inside a cell without crossing 0 mod 2pi.
    // Actually wrap_pi maps +pi and -pi to +pi, so use a function that passes
    // from +170 deg to +190 deg: wrapped values +170 -> -170, a cut jump.
    let start = tdb(51_544.0);
    let win = window(51_544.0, 2.0, 21_600.0);
    let deg = PI / 180.0;
    let omega = 20.0 * deg / DAY; // +160 deg to +200 deg over 2 days, no zero mod 2pi
    let mut out = [empty_crossing(); 4];
    let count = find_angle_crossings::<_, Infallible>(
        win,
        |epoch| Ok(160.0 * deg + omega * seconds_since(start, epoch)),
        SearchOptions::default(),
        &mut out,
    )
    .expect("wrap cut skipped");
    assert_eq!(count, 0);
}

#[test]
fn tangency_is_detected_with_flag() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 2.0, 21_600.0);
    // f(days) = curvature * (d - 1.1)^2, tangent at day 1.1 (not on grid).
    let curvature = 1.0e-3_f64;
    let mut out = [empty_crossing(); 4];
    let count = find_angle_crossings::<_, Infallible>(
        win,
        |epoch| {
            let d = seconds_since(start, epoch) / DAY;
            Ok(curvature * (d - 1.1) * (d - 1.1))
        },
        SearchOptions::default(),
        &mut out,
    )
    .expect("tangency");
    assert_eq!(count, 1);
    assert!(out[0].tangential);
    let got = seconds_since(start, out[0].epoch_tdb) / DAY;
    assert!((got - 1.1).abs() <= 1.0e-5, "got {got}");
    assert!(out[0].value_rad.abs() <= 1.0e-10);
}

#[test]
fn tangency_near_grid_boundaries_is_detected() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 2.0, 43_200.0);
    let curvature = 1.0e-3_f64;
    // Each minimum lies in the first cell [0, 0.5) or the last cell [1.5, 2)
    // and is closer to the outer boundary than to the adjacent interior node.
    for &center in &[0.02_f64, 0.1, 1.9, 1.98] {
        let mut out = [empty_crossing(); 4];
        let count = find_angle_crossings::<_, Infallible>(
            win,
            |epoch| {
                let d = seconds_since(start, epoch) / DAY;
                Ok(curvature * (d - center) * (d - center))
            },
            SearchOptions::default(),
            &mut out,
        )
        .expect("boundary tangency");
        assert_eq!(count, 1, "center {center}");
        assert!(out[0].tangential, "center {center}");
        let got = seconds_since(start, out[0].epoch_tdb) / DAY;
        assert!((got - center).abs() <= 1.0e-5, "center {center}: got {got}");
        assert!(out[0].value_rad.abs() <= 1.0e-10, "center {center}");
    }
}

#[test]
fn tangency_in_single_interval_window_is_detected() {
    let start = tdb(51_544.0);
    // Span shorter than the nominal step: the grid has one interval only, so
    // there is no interior node triple at all.
    let win = window(51_544.0, 1.0, 2.0 * DAY);
    let curvature = 1.0e-3_f64;
    let center = 0.37_f64;
    let mut out = [empty_crossing(); 4];
    let count = find_angle_crossings::<_, Infallible>(
        win,
        |epoch| {
            let d = seconds_since(start, epoch) / DAY;
            Ok(curvature * (d - center) * (d - center))
        },
        SearchOptions::default(),
        &mut out,
    )
    .expect("single interval tangency");
    assert_eq!(count, 1);
    assert!(out[0].tangential);
    let got = seconds_since(start, out[0].epoch_tdb) / DAY;
    assert!((got - center).abs() <= 1.0e-5, "got {got}");
}

#[test]
fn tangency_at_exclusive_end_is_not_returned() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 2.0, 43_200.0);
    let curvature = 1.0e-3_f64;
    let mut out = [empty_crossing(); 4];
    let count = find_angle_crossings::<_, Infallible>(
        win,
        |epoch| {
            let d = seconds_since(start, epoch) / DAY;
            Ok(curvature * (d - 2.0) * (d - 2.0))
        },
        SearchOptions::default(),
        &mut out,
    )
    .expect("exclusive end tangency");
    assert_eq!(count, 0);
}

#[test]
fn near_tangency_within_ten_value_tol_is_ambiguous() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 2.0, 21_600.0);
    let curvature = 1.0e-3_f64;
    let offset = 5.0e-10_f64; // between value_tol (1e-10) and 10*value_tol
    let result: Result<usize, EventsError<Infallible>> = find_angle_crossings(
        win,
        |epoch| {
            let d = seconds_since(start, epoch) / DAY;
            Ok(offset + curvature * (d - 1.1) * (d - 1.1))
        },
        SearchOptions::default(),
        &mut [empty_crossing(); 4],
    );
    assert_eq!(result, Err(EventsError::Ambiguous));
}

#[test]
fn miss_above_ten_value_tol_is_not_a_root() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 2.0, 21_600.0);
    let curvature = 1.0e-3_f64;
    let offset = 1.0e-8_f64;
    let mut out = [empty_crossing(); 4];
    let count: usize = find_angle_crossings::<_, Infallible>(
        win,
        |epoch| {
            let d = seconds_since(start, epoch) / DAY;
            Ok(offset + curvature * (d - 1.1) * (d - 1.1))
        },
        SearchOptions::default(),
        &mut out,
    )
    .expect("no root");
    assert_eq!(count, 0);
}

#[test]
fn identically_zero_function_is_ambiguous() {
    let win = window(51_544.0, 1.0, 21_600.0);
    let result: Result<usize, EventsError<Infallible>> = find_angle_crossings(
        win,
        |_| Ok(0.0),
        SearchOptions::default(),
        &mut [empty_crossing(); 4],
    );
    assert_eq!(result, Err(EventsError::Ambiguous));
}

#[test]
fn adaptive_guard_splits_and_succeeds() {
    let start = tdb(51_544.0);
    // Coarse step: 160 deg/day gives 80 deg per 0.5-day cell, above the
    // default 45-degree guard; one split halves it to 40 deg.
    let win = window(51_544.0, 2.0, 43_200.0);
    let deg = PI / 180.0;
    let omega = 160.0 * deg / DAY;
    let mut opts = SearchOptions::default();
    opts.max_depth = 4;
    let mut out = [empty_crossing(); 8];
    let count = find_angle_crossings::<_, Infallible>(
        win,
        |epoch| Ok(wrap_test(10.0 * deg + omega * seconds_since(start, epoch))),
        opts,
        &mut out,
    )
    .expect("adaptive guard");
    // 10..330 degrees over two days without crossing 0 mod 2pi.
    assert_eq!(count, 0);
}

fn wrap_test(x: f64) -> f64 {
    octant_events::wrap_pi(x)
}

#[test]
fn too_coarse_step_hits_max_depth_ambiguous() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 2.0, 43_200.0);
    let deg = PI / 180.0;
    let omega = 200.0 * deg / DAY;
    let mut opts = SearchOptions::default();
    opts.max_depth = 1;
    let result: Result<usize, EventsError<Infallible>> = find_angle_crossings(
        win,
        |epoch| Ok(wrap_test(10.0 * deg + omega * seconds_since(start, epoch))),
        opts,
        &mut [empty_crossing(); 8],
    );
    assert_eq!(result, Err(EventsError::Ambiguous));
}

#[test]
fn budget_is_enforced() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 3.0, DAY);
    // max_samples = 4 gives exactly 4 grid nodes; an interior root needs
    // extra refinement evaluations, which must exceed the budget.
    let mut opts = SearchOptions::default();
    opts.max_samples = 4;
    let mut out = [empty_crossing(); 4];
    let result: Result<usize, EventsError<Infallible>> = find_angle_crossings(
        win,
        |epoch| {
            let d = seconds_since(start, epoch) / DAY;
            Ok(d - 1.5)
        },
        opts,
        &mut out,
    );
    assert_eq!(result, Err(EventsError::BudgetExceeded));
}

#[test]
fn too_many_events_is_an_error() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 25.0, 43_200.0);
    let omega = 2.0 * PI / (10.0 * DAY);
    let mut out = [empty_crossing(); 1];
    let result: Result<usize, EventsError<Infallible>> = find_angle_crossings(
        win,
        |epoch| Ok(omega * seconds_since(start, epoch)),
        SearchOptions::default(),
        &mut out,
    );
    assert_eq!(result, Err(EventsError::TooManyEvents));

    let mut opts = SearchOptions::default();
    opts.max_events = 1;
    let mut out = [empty_crossing(); 8];
    let result: Result<usize, EventsError<Infallible>> = find_angle_crossings(
        win,
        |epoch| Ok(omega * seconds_since(start, epoch)),
        opts,
        &mut out,
    );
    assert_eq!(result, Err(EventsError::TooManyEvents));
}

#[test]
fn no_convergence_with_one_iteration() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 1.0, 43_200.0);
    let mut opts = SearchOptions::default();
    opts.max_iter = 1;
    let result: Result<usize, EventsError<Infallible>> = find_angle_crossings(
        win,
        |epoch| {
            let d = seconds_since(start, epoch) / DAY;
            Ok((d - 0.3) * (0.5 + 0.2 * d))
        },
        opts,
        &mut [empty_crossing(); 4],
    );
    // Root at 0.3 day inside [0, 0.5): the angular change is below the guard,
    // and one Brent iteration cannot reach 1 ms tolerance.
    assert_eq!(result, Err(EventsError::NoConvergence));
}

#[test]
fn window_and_option_validation() {
    let start = tdb(51_544.0);
    let end = tdb(51_545.0);
    let f = |_: Epoch<Tdb>| -> Result<f64, Infallible> { Ok(0.1) };
    let mut out = [empty_crossing(); 2];

    let bad = EventWindow::new(end, start, TimeDelta::from_seconds(3600.0).expect("step"));
    let result: Result<usize, EventsError<Infallible>> =
        find_angle_crossings(bad, f, SearchOptions::default(), &mut out);
    assert_eq!(result, Err(EventsError::InvalidWindow));

    let bad_step = EventWindow::new(start, end, TimeDelta::ZERO);
    let result: Result<usize, EventsError<Infallible>> =
        find_angle_crossings(bad_step, f, SearchOptions::default(), &mut out);
    assert_eq!(result, Err(EventsError::InvalidOptions));

    let neg_step = EventWindow::new(
        start,
        end,
        TimeDelta::from_seconds(-10.0).expect("negative delta"),
    );
    let result: Result<usize, EventsError<Infallible>> =
        find_angle_crossings(neg_step, f, SearchOptions::default(), &mut out);
    assert_eq!(result, Err(EventsError::InvalidOptions));

    let win = window(51_544.0, 10.0, DAY);
    let mut opts = SearchOptions::default();
    opts.max_iter = 0;
    let result: Result<usize, EventsError<Infallible>> =
        find_angle_crossings(win, f, opts, &mut out);
    assert_eq!(result, Err(EventsError::InvalidOptions));

    let mut opts = SearchOptions::default();
    opts.angular_guard_rad = PI / 2.0;
    let result: Result<usize, EventsError<Infallible>> =
        find_angle_crossings(win, f, opts, &mut out);
    assert_eq!(result, Err(EventsError::InvalidOptions));

    let mut opts = SearchOptions::default();
    opts.max_samples = 2;
    let result: Result<usize, EventsError<Infallible>> =
        find_angle_crossings(win, f, opts, &mut out);
    assert_eq!(result, Err(EventsError::WindowTooLong));

    let mut opts = SearchOptions::default();
    opts.max_events = 0;
    let result: Result<usize, EventsError<Infallible>> =
        find_angle_crossings(win, f, opts, &mut out);
    assert_eq!(result, Err(EventsError::InvalidOptions));
}

#[test]
fn closure_errors_and_nonfinite_are_propagated() {
    let win = window(51_544.0, 1.0, 21_600.0);
    let mut out = [empty_crossing(); 4];

    let result: Result<usize, EventsError<i32>> =
        find_angle_crossings(win, |_| Err(42), SearchOptions::default(), &mut out);
    assert_eq!(result, Err(EventsError::Source(42)));

    let result: Result<usize, EventsError<Infallible>> =
        find_angle_crossings(win, |_| Ok(f64::NAN), SearchOptions::default(), &mut out);
    assert_eq!(result, Err(EventsError::NonFinite));

    let result: Result<usize, EventsError<Infallible>> = find_angle_crossings(
        win,
        |_| Ok(f64::INFINITY),
        SearchOptions::default(),
        &mut out,
    );
    assert_eq!(result, Err(EventsError::NonFinite));
}

#[test]
fn first_crossing_variant_stops_at_first_root_or_no_root() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 25.0, 43_200.0);
    let omega = 2.0 * PI / (10.0 * DAY);
    let first: CrossingEvent = find_first_angle_crossing::<_, Infallible>(
        win,
        |epoch| Ok(omega * seconds_since(start, epoch)),
        SearchOptions::default(),
    )
    .expect("first root");
    assert_eq!(first.epoch_tdb, start);

    let win2 = window(51_544.0, 2.0, 21_600.0);
    let result: Result<CrossingEvent, EventsError<Infallible>> =
        find_first_angle_crossing(win2, |_| Ok(0.5), SearchOptions::default());
    assert_eq!(result, Err(EventsError::NoRoot));
}

#[test]
fn deterministic_repeatability_and_budget_count() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 25.0, 43_200.0);
    let omega = 2.0 * PI / (10.0 * DAY);
    let mut opts = SearchOptions::default();
    opts.max_samples = 10_000;
    let mut calls = 0usize;
    let mut out_a = [empty_crossing(); 8];
    let count_a = find_angle_crossings::<_, Infallible>(
        win,
        |epoch| {
            calls += 1;
            Ok(omega * seconds_since(start, epoch))
        },
        opts,
        &mut out_a,
    )
    .expect("first run");
    assert!(calls <= opts.max_samples, "calls {calls}");
    let mut out_b = [empty_crossing(); 8];
    let count_b = find_angle_crossings::<_, Infallible>(
        win,
        |epoch| Ok(omega * seconds_since(start, epoch)),
        opts,
        &mut out_b,
    )
    .expect("second run");
    assert_eq!(count_a, count_b);
    assert_eq!(&out_a[..count_a], &out_b[..count_b]);
}
