//! Deterministic pseudo-random property checks: no panics, typed errors,
//! invariants on successful results and geometric bounds.

use core::convert::Infallible;
use std::f64::consts::PI;

use octant_events::{
    CrossingEvent, Direction, EventWindow, EventsError, Illumination, SearchOptions,
    find_angle_crossings, find_greatest_elongations, find_longitude_aspects, find_lunar_phases,
    find_minimum_separations,
};
use octant_time::{Epoch, Tdb, TimeDelta};

const DAY: f64 = 86_400.0;

fn tdb(mjd: f64) -> Epoch<Tdb> {
    Epoch::<Tdb>::from_mjd(mjd).expect("valid MJD")
}

fn seconds_since(base: Epoch<Tdb>, epoch: Epoch<Tdb>) -> f64 {
    epoch.difference(base).expect("finite").to_seconds()
}

struct Lcg(u64);

impl Lcg {
    fn next_u64(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0
    }

    fn unit(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) / ((1u64 << 53) as f64)
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
}

fn empty_crossing() -> CrossingEvent {
    CrossingEvent {
        epoch_tdb: tdb(51_544.0),
        value_rad: 0.0,
        tangential: false,
    }
}

#[test]
fn random_smooth_root_searches_never_panic_and_respect_invariants() {
    let mut rng = Lcg(0x5EED_CAFE_1234_5678);
    let opts = SearchOptions::default();
    for case in 0..150 {
        let start_mjd = rng.range(51_500.0, 55_000.0);
        let span_days = rng.range(0.5, 8.0);
        let step_seconds = rng.range(3600.0, 43_200.0);
        let start = tdb(start_mjd);
        let end = tdb(start_mjd + span_days);
        let win = EventWindow::new(
            start,
            end,
            TimeDelta::from_seconds(step_seconds).expect("step"),
        );
        let f0 = rng.range(-2.0, 2.0);
        let slope = rng.range(-0.8, 0.8);
        let amp = rng.range(0.0, 0.4);
        let freq = rng.range(0.1, 2.0);
        let mut calls = 0usize;
        let mut out = [empty_crossing(); 16];
        let result: Result<usize, EventsError<Infallible>> = find_angle_crossings(
            win,
            |epoch| {
                calls += 1;
                let d = seconds_since(start, epoch) / DAY;
                Ok(f0 + slope * d + amp * (freq * d).sin())
            },
            opts,
            &mut out,
        );
        match result {
            Ok(count) => {
                assert!(count <= out.len(), "case {case}");
                assert!(calls <= opts.max_samples, "case {case} calls {calls}");
                let mut prev = start;
                for event in out.iter().take(count) {
                    assert!(
                        event.epoch_tdb >= start && event.epoch_tdb < end,
                        "case {case} out of window"
                    );
                    assert!(event.epoch_tdb >= prev, "case {case} unsorted");
                    prev = event.epoch_tdb;
                    assert!(event.value_rad.is_finite(), "case {case}");
                    assert!(event.value_rad.abs() <= PI, "case {case}");
                }
            }
            Err(
                EventsError::Ambiguous
                | EventsError::BudgetExceeded
                | EventsError::TooManyEvents
                | EventsError::NoConvergence,
            ) => {}
            Err(other) => panic!("case {case}: unexpected error {other:?}"),
        }
    }
}

#[test]
fn random_invalid_inputs_return_typed_errors_without_panics() {
    let win = EventWindow::new(
        tdb(51_544.0),
        tdb(51_545.0),
        TimeDelta::from_seconds(21_600.0).expect("step"),
    );
    let mut out = [empty_crossing(); 4];
    let bad_options = [f64::NAN, f64::INFINITY, -1.0, 0.0];
    for value in bad_options {
        let mut opts = SearchOptions::default();
        opts.time_tol_seconds = value;
        let result: Result<usize, EventsError<Infallible>> =
            find_angle_crossings(win, |_| Ok(0.5), opts, &mut out);
        assert_eq!(result, Err(EventsError::InvalidOptions));

        let mut opts = SearchOptions::default();
        opts.angular_guard_rad = value;
        let result: Result<usize, EventsError<Infallible>> =
            find_angle_crossings(win, |_| Ok(0.5), opts, &mut out);
        assert_eq!(result, Err(EventsError::InvalidOptions));
    }
    let nan_values = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
    for value in nan_values {
        let result: Result<usize, EventsError<Infallible>> =
            find_angle_crossings(win, |_| Ok(value), SearchOptions::default(), &mut out);
        assert_eq!(result, Err(EventsError::NonFinite));
    }
}

#[test]
fn random_illumination_invariants() {
    let mut rng = Lcg(0xABCD_EF01_2345_6789);
    for _ in 0..500 {
        let b = [
            rng.range(-5.0, 5.0),
            rng.range(-5.0, 5.0),
            rng.range(-5.0, 5.0),
        ];
        let s = [
            rng.range(-5.0, 5.0),
            rng.range(-5.0, 5.0),
            rng.range(-5.0, 5.0),
        ];
        if b == [0.0; 3] {
            continue;
        }
        match Illumination::from_observer_vectors(b, s) {
            Ok(illum) => {
                assert!((0.0..=PI).contains(&illum.phase_angle_rad));
                assert!((-1.0..=1.0).contains(&illum.cos_phase_angle));
                assert!((0.0..=1.0).contains(&illum.fraction));
                assert!(illum.phase_angle_rad.is_finite());
                // fraction = (1 + cos i) / 2 and cos i = cos(phase_angle)
                let expected_fraction = 0.5 * (1.0 + illum.cos_phase_angle);
                assert!((illum.fraction - expected_fraction).abs() <= 1.0e-12);
            }
            Err(EventsError::OutOfRange | EventsError::NonFinite) => {}
            Err(other) => panic!("unexpected illumination error {other:?}"),
        }

        let ub = Direction::new(b);
        let us = Direction::new(s);
        if let (Ok(ub), Ok(us)) = (ub, us) {
            let a = Illumination::from_apparent_directions(ub, us).expect("valid dirs");
            let swapped = Illumination::from_apparent_directions(us, ub).expect("symmetry");
            assert!((a.phase_angle_rad - swapped.phase_angle_rad).abs() <= 1.0e-12);
            assert!((a.fraction - swapped.fraction).abs() <= 1.0e-12);
            assert!((0.0..=PI).contains(&ub.separation(us)));
        }
    }
}

#[test]
fn random_pair_and_extrema_searches_are_typed_and_sorted() {
    let mut rng = Lcg(0x0123_4567_89AB_CDEF);
    let opts = SearchOptions::default();
    for case in 0..60 {
        let start_mjd = rng.range(51_500.0, 52_000.0);
        let start = tdb(start_mjd);
        let span_days = rng.range(1.0, 20.0);
        let win = EventWindow::new(
            start,
            tdb(start_mjd + span_days),
            TimeDelta::from_seconds(21_600.0).expect("step"),
        );
        let period = rng.range(2.0, 12.0);
        let omega = 2.0 * PI / (period * DAY);
        let phase0 = rng.range(-PI, PI);
        let amp = rng.range(0.0, 0.5);
        let freq = rng.range(0.1, 1.0);

        // Phases from a synthetic anharmonic elongation.
        let mut phase_out = [octant_events::PhaseEvent {
            epoch_tdb: start,
            phase: octant_events::Phase::NewMoon,
            tangential: false,
        }; 64];
        let result = find_lunar_phases::<_, Infallible>(
            win,
            |epoch| {
                let u = seconds_since(start, epoch);
                let sun = 0.3 * u / DAY;
                let delta = phase0 + omega * u + amp * (freq * u / DAY).sin();
                Ok((sun + delta, sun))
            },
            opts,
            &mut phase_out,
        );
        match result {
            Ok(count) => {
                assert!(count <= phase_out.len());
                let mut prev = start;
                for event in phase_out.iter().take(count) {
                    assert!(event.epoch_tdb >= start && event.epoch_tdb < win.end);
                    assert!(event.epoch_tdb >= prev);
                    prev = event.epoch_tdb;
                }
            }
            Err(
                EventsError::Ambiguous
                | EventsError::BudgetExceeded
                | EventsError::TooManyEvents
                | EventsError::NoConvergence,
            ) => {}
            Err(other) => panic!("phase case {case}: {other:?}"),
        }

        // Aspects.
        let mut aspect_out = [octant_events::ConjunctionEvent {
            epoch_tdb: start,
            kind: octant_events::ConjunctionKind::EclipticLongitude,
            aspect: octant_events::Aspect::Conjunction,
            coordinate: octant_events::AngleCoordinate::EclipticLongitudeOfDate,
            value_rad: 0.0,
            rate_rad_per_day: 0.0,
            retrograde_a: false,
            retrograde_b: false,
            tangential: false,
        }; 64];
        let result = find_longitude_aspects::<_, Infallible>(
            win,
            octant_events::AngleCoordinate::EclipticLongitudeOfDate,
            &[
                octant_events::Aspect::Conjunction,
                octant_events::Aspect::Opposition,
            ],
            |epoch| {
                let u = seconds_since(start, epoch) / DAY;
                Ok((omega * DAY * u + 0.2 * (0.7 * u).sin(), 0.0))
            },
            opts,
            &mut aspect_out,
        );
        match result {
            Ok(count) => {
                assert!(count <= aspect_out.len());
                for event in aspect_out.iter().take(count) {
                    assert!(event.epoch_tdb >= start && event.epoch_tdb < win.end);
                    assert!(event.rate_rad_per_day.is_finite());
                    assert!(event.value_rad.is_finite());
                }
            }
            Err(
                EventsError::Ambiguous
                | EventsError::BudgetExceeded
                | EventsError::TooManyEvents
                | EventsError::NoConvergence,
            ) => {}
            Err(other) => panic!("aspect case {case}: {other:?}"),
        }

        // Minimum separation and greatest elongation with smooth planar
        // directions (may legitimately be ambiguous for east/west).
        let amp2 = rng.range(0.05, 1.2);
        let freq2 = rng.range(0.2, 1.5);
        let mut sep_out = [octant_events::ConjunctionEvent {
            epoch_tdb: start,
            kind: octant_events::ConjunctionKind::MinimumSeparation,
            aspect: octant_events::Aspect::Conjunction,
            coordinate: octant_events::AngleCoordinate::EclipticLongitudeOfDate,
            value_rad: 0.0,
            rate_rad_per_day: 0.0,
            retrograde_a: false,
            retrograde_b: false,
            tangential: false,
        }; 32];
        let result = find_minimum_separations::<_, Infallible>(
            win,
            |epoch| {
                let d = seconds_since(start, epoch) / DAY;
                let a = Direction::new([(0.4 * d).cos(), (0.4 * d).sin(), 0.0]).expect("unit");
                let b = Direction::new([
                    (amp2 * (freq2 * d).sin()).cos(),
                    (amp2 * (freq2 * d).sin()).sin(),
                    0.0,
                ])
                .expect("unit");
                Ok(octant_events::DirectionPair { a, b })
            },
            opts,
            &mut sep_out,
        );
        match result {
            Ok(count) => {
                assert!(count <= sep_out.len());
                for event in sep_out.iter().take(count) {
                    assert!(event.epoch_tdb >= start && event.epoch_tdb < win.end);
                    assert!((0.0..=PI).contains(&event.value_rad));
                }
            }
            Err(
                EventsError::Ambiguous
                | EventsError::BudgetExceeded
                | EventsError::TooManyEvents
                | EventsError::NoConvergence,
            ) => {}
            Err(other) => panic!("sep case {case}: {other:?}"),
        }

        let mut elong_out = [octant_events::GreatestElongation {
            epoch_tdb: start,
            elongation_rad: 0.0,
            east: false,
        }; 32];
        let result = find_greatest_elongations::<_, Infallible>(
            win,
            |epoch| {
                let d = seconds_since(start, epoch) / DAY;
                let theta = amp2 * (freq2 * d).sin();
                let a = Direction::new([theta.cos(), theta.sin(), 0.0]).expect("unit");
                let b = Direction::new([1.0, 0.0, 0.0]).expect("unit");
                Ok(octant_events::DirectionPair { a, b })
            },
            opts,
            &mut elong_out,
        );
        match result {
            Ok(count) => {
                assert!(count <= elong_out.len());
                for event in elong_out.iter().take(count) {
                    assert!(event.epoch_tdb >= start && event.epoch_tdb < win.end);
                    assert!((0.0..=PI).contains(&event.elongation_rad));
                }
            }
            Err(
                EventsError::Ambiguous
                | EventsError::BudgetExceeded
                | EventsError::TooManyEvents
                | EventsError::NoConvergence,
            ) => {}
            Err(other) => panic!("elong case {case}: {other:?}"),
        }
    }
}
