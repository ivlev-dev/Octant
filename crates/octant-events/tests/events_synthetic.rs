//! Synthetic tests for phase, aspect and conjunction event APIs.
//!
//! Real-ephemeris golden lunar-phase dates are intentionally not embedded
//! here: this crate has no ephemeris dependency, so external tables belong to
//! the integration tests in `octant-tests` with recorded provenance/tolerances.

use core::convert::Infallible;
use std::f64::consts::PI;

use octant_events::{
    AngleCoordinate, Aspect, ConjunctionEvent, ConjunctionKind, EventWindow, EventsError, Phase,
    PhaseEvent, SearchOptions, find_longitude_aspects, find_lunar_phases,
};
use octant_time::{Epoch, Tdb, TimeDelta};

const DAY: f64 = 86_400.0;
const SYNODIC_DAYS: f64 = 29.530_588_853;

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

fn phase_event() -> PhaseEvent {
    PhaseEvent {
        epoch_tdb: tdb(51_544.0),
        phase: Phase::NewMoon,
        tangential: false,
    }
}

fn conjunction_event() -> ConjunctionEvent {
    ConjunctionEvent {
        epoch_tdb: tdb(51_544.0),
        kind: ConjunctionKind::EclipticLongitude,
        aspect: Aspect::Conjunction,
        coordinate: AngleCoordinate::EclipticLongitudeOfDate,
        value_rad: 0.0,
        rate_rad_per_day: 0.0,
        retrograde_a: false,
        retrograde_b: false,
        tangential: false,
    }
}

#[test]
fn uniform_lunar_phases_two_lunations() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 2.0 * SYNODIC_DAYS, 21_600.0);
    let omega = 2.0 * PI / (SYNODIC_DAYS * DAY);
    let mut calls = 0usize;
    let mut out = [phase_event(); 12];
    let count = find_lunar_phases::<_, Infallible>(
        win,
        |epoch| {
            calls += 1;
            // Raw longitudes crossing many turns; only the difference matters.
            let u = seconds_since(start, epoch);
            let sun = 0.25 * u;
            let moon = sun + omega * u;
            Ok((moon, sun))
        },
        SearchOptions::default(),
        &mut out,
    )
    .expect("phases");
    assert_eq!(count, 8);
    assert!(calls <= SearchOptions::default().max_samples);
    let expected_phases = [
        Phase::NewMoon,
        Phase::FirstQuarter,
        Phase::FullMoon,
        Phase::LastQuarter,
        Phase::NewMoon,
        Phase::FirstQuarter,
        Phase::FullMoon,
        Phase::LastQuarter,
    ];
    for (k, event) in out.iter().take(count).enumerate() {
        assert_eq!(event.phase, expected_phases[k], "phase {k}");
        assert!(!event.tangential);
        let expected_days = k as f64 * SYNODIC_DAYS / 4.0;
        let got_days = seconds_since(start, event.epoch_tdb) / DAY;
        assert!(
            (got_days - expected_days).abs() <= 1.0e-5,
            "event {k}: got day {got_days}, expected {expected_days}"
        );
    }
}

#[test]
fn lunar_phase_targets_are_exact() {
    assert_eq!(Phase::NewMoon.longitude_target_rad(), 0.0);
    assert_eq!(Phase::FirstQuarter.longitude_target_rad(), PI / 2.0);
    assert_eq!(Phase::FullMoon.longitude_target_rad(), PI);
    assert_eq!(Phase::LastQuarter.longitude_target_rad(), 1.5 * PI);
}

#[test]
fn phase_event_at_window_start_is_included_and_end_excluded() {
    let start = tdb(51_544.0);
    let omega = 2.0 * PI / (SYNODIC_DAYS * DAY);
    let win = window(51_544.0, SYNODIC_DAYS, 21_600.0);
    let mut out = [phase_event(); 8];
    let count = find_lunar_phases::<_, Infallible>(
        win,
        |epoch| Ok((omega * seconds_since(start, epoch), 0.0)),
        SearchOptions::default(),
        &mut out,
    )
    .expect("one lunation");
    assert_eq!(count, 4);
    assert_eq!(out[0].epoch_tdb, start);
    assert_eq!(out[0].phase, Phase::NewMoon);
    assert!(seconds_since(start, out[3].epoch_tdb) < SYNODIC_DAYS * DAY);
}

#[test]
fn conjunctions_and_oppositions_by_longitude_are_merged_and_sorted() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 30.0, 43_200.0);
    let omega = 2.0 * PI / (10.0 * DAY);
    let mut out = [conjunction_event(); 8];
    let count = find_longitude_aspects::<_, Infallible>(
        win,
        AngleCoordinate::EclipticLongitudeOfDate,
        &[Aspect::Conjunction, Aspect::Opposition],
        |epoch| {
            let delta = omega * seconds_since(start, epoch);
            Ok((delta, 0.0))
        },
        SearchOptions::default(),
        &mut out,
    )
    .expect("aspects");
    assert_eq!(count, 6);
    for (k, event) in out.iter().take(count).enumerate() {
        assert_eq!(event.coordinate, AngleCoordinate::EclipticLongitudeOfDate);
        assert_eq!(event.kind, ConjunctionKind::EclipticLongitude);
        let expected_days = k as f64 * 5.0;
        let got_days = seconds_since(start, event.epoch_tdb) / DAY;
        assert!((got_days - expected_days).abs() <= 1.0e-5);
        let expected_aspect = if k % 2 == 0 {
            Aspect::Conjunction
        } else {
            Aspect::Opposition
        };
        assert_eq!(event.aspect, expected_aspect);
        assert!((event.rate_rad_per_day - omega * DAY).abs() <= 1.0e-6);
        assert!(!event.retrograde_a);
        assert!(!event.retrograde_b);
        // Common longitude at event: delta = k*pi -> 0 or pi.
        let expected_value = if k % 2 == 0 { 0.0 } else { PI };
        let diff = octant_events::wrap_pi(event.value_rad - expected_value);
        assert!(diff.abs() <= 1.0e-4, "value {} at {k}", event.value_rad);
    }
}

#[test]
fn right_ascension_coordinate_is_tagged() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 12.0, 43_200.0);
    let omega = 2.0 * PI / (10.0 * DAY);
    let mut out = [conjunction_event(); 4];
    let count = find_longitude_aspects::<_, Infallible>(
        win,
        AngleCoordinate::RightAscensionOfDate,
        &[Aspect::Conjunction],
        |epoch| Ok((0.5 + omega * seconds_since(start, epoch), 0.5)),
        SearchOptions::default(),
        &mut out,
    )
    .expect("RA");
    assert_eq!(count, 2);
    assert_eq!(out[0].coordinate, AngleCoordinate::RightAscensionOfDate);
    assert_eq!(out[0].kind, ConjunctionKind::RightAscension);
}

#[test]
fn retrograde_pair_rates_and_flags() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 35.0, 43_200.0);
    let period = 5.0_f64;
    let rate_b = 1.0_f64; // rad/day
    let rate_a = rate_b - 2.0 * PI / period; // negative
    assert!(rate_a < 0.0 && rate_b > 0.0);
    let offset = 0.3_f64;
    let mut out = [conjunction_event(); 8];
    let count = find_longitude_aspects::<_, Infallible>(
        win,
        AngleCoordinate::EclipticLongitudeOfDate,
        &[Aspect::Conjunction],
        |epoch| {
            let u = seconds_since(start, epoch) / DAY;
            Ok((rate_a * u, rate_b * u - offset))
        },
        SearchOptions::default(),
        &mut out,
    )
    .expect("retrograde pair");
    // a - b = (rate_a - rate_b)u + offset = -2pi/5 u + offset = 0 mod 2pi
    // => u = (offset + 2pi k) * 5 / 2pi = 5*offset/(2pi) + 5k.
    let first = 5.0 * offset / (2.0 * PI);
    let expected: Vec<f64> = (0..7)
        .map(|k| first + 5.0 * k as f64)
        .filter(|u| *u < 35.0)
        .collect();
    assert_eq!(count, expected.len());
    for (k, event) in out.iter().take(count).enumerate() {
        let got = seconds_since(start, event.epoch_tdb) / DAY;
        assert!((got - expected[k]).abs() <= 1.0e-5, "event {k}: {got}");
        assert!(event.retrograde_a, "a should be retrograde at {k}");
        assert!(!event.retrograde_b, "b should be direct at {k}");
        assert!((event.rate_rad_per_day - rate_a).abs() <= 1.0e-6);
    }
}

#[test]
fn three_conjunctions_from_nonmonotonic_synthetic_function() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 10.0, 21_600.0);
    let scale = 1.0e-4_f64;
    let mut out = [conjunction_event(); 8];
    let count = find_longitude_aspects::<_, Infallible>(
        win,
        AngleCoordinate::EclipticLongitudeOfDate,
        &[Aspect::Conjunction],
        |epoch| {
            let d = seconds_since(start, epoch) / DAY;
            Ok((scale * (d - 2.0) * (d - 5.0) * (d - 8.0), 0.0))
        },
        SearchOptions::default(),
        &mut out,
    )
    .expect("three conjunctions");
    assert_eq!(count, 3);
    for (k, expected) in [2.0_f64, 5.0, 8.0].iter().enumerate() {
        let got = seconds_since(start, out[k].epoch_tdb) / DAY;
        assert!((got - expected).abs() <= 1.0e-5, "root {k}: {got}");
    }
}

#[test]
fn aspect_closure_errors_are_wrapped() {
    let win = window(51_544.0, 1.0, 21_600.0);
    let result: Result<usize, EventsError<u16>> = find_longitude_aspects(
        win,
        AngleCoordinate::EclipticLongitudeOfDate,
        &[Aspect::Conjunction],
        |_| Err(13),
        SearchOptions::default(),
        &mut [conjunction_event(); 4],
    );
    assert_eq!(result, Err(EventsError::Source(13)));
}

#[test]
fn empty_aspect_list_returns_zero_without_calling_closure() {
    let win = window(51_544.0, 1.0, 21_600.0);
    let mut called = false;
    let count = find_longitude_aspects::<_, Infallible>(
        win,
        AngleCoordinate::EclipticLongitudeOfDate,
        &[],
        |_| {
            called = true;
            Ok((0.0, 0.0))
        },
        SearchOptions::default(),
        &mut [conjunction_event(); 4],
    )
    .expect("empty");
    assert_eq!(count, 0);
    assert!(!called);
}

#[test]
fn duplicate_aspect_requests_do_not_duplicate_events() {
    let start = tdb(51_544.0);
    let win = window(51_544.0, 12.0, 43_200.0);
    let omega = 2.0 * PI / (10.0 * DAY);
    let mut out = [conjunction_event(); 4];
    let count = find_longitude_aspects::<_, Infallible>(
        win,
        AngleCoordinate::EclipticLongitudeOfDate,
        &[Aspect::Conjunction, Aspect::Conjunction],
        |epoch| Ok((omega * seconds_since(start, epoch), 0.0)),
        SearchOptions::default(),
        &mut out,
    )
    .expect("duplicate request");
    assert_eq!(count, 2);
    assert!(out[0].epoch_tdb < out[1].epoch_tdb);
}
