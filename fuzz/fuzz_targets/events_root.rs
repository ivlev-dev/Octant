#![no_main]
//! Bounded deterministic fuzz target for the `octant-events` search core and
//! geometry helpers.
//!
//! All windows, grids, budgets and output slices are derived from the input
//! bytes and kept small (short spans, `max_samples <= 33`, `max_events <= 8`),
//! so the target is allocation-free and cannot hang or exhaust memory. The
//! property under test is that no input makes any public event/geometry API
//! panic; typed errors are expected and ignored.

use core::convert::Infallible;

use libfuzzer_sys::fuzz_target;
use octant_events::{
    find_angle_crossings, find_first_angle_crossing, find_greatest_elongations,
    find_longitude_aspects, find_lunar_phases, find_minimum_separations, AngleCoordinate, Aspect,
    ConjunctionEvent, ConjunctionKind, CrossingEvent, Direction, DirectionPair, EventWindow,
    GreatestElongation, Illumination, Phase, PhaseEvent, SearchOptions,
};
use octant_time::{Epoch, Tdb, TimeDelta};

const DAY: f64 = 86_400.0;

struct Input<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Input<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn byte(&mut self) -> u8 {
        let value = self.bytes.get(self.position).copied().unwrap_or(0);
        self.position = self.position.saturating_add(1);
        value
    }

    fn u16(&mut self) -> u16 {
        let low = u16::from(self.byte());
        let high = u16::from(self.byte());
        low | (high << 8)
    }

    fn signed(&mut self) -> f64 {
        // -1.0 ..= 1.0, always finite.
        f64::from(self.byte()) / 127.5 - 1.0
    }
}

#[derive(Clone, Copy)]
struct Wave {
    offset: f64,
    rate: f64,
    amplitude: f64,
    frequency: f64,
    phase: f64,
}

impl Wave {
    fn from_input(input: &mut Input<'_>) -> Self {
        let offset = input.signed() * core::f64::consts::PI;
        let rate = input.signed() * 4.0 * core::f64::consts::TAU;
        let amplitude = input.signed() * core::f64::consts::PI;
        let frequency = input.signed() * 8.0 * core::f64::consts::PI;
        let phase = input.signed() * core::f64::consts::PI;
        Self {
            offset,
            rate,
            amplitude,
            frequency,
            phase,
        }
    }

    fn at(self, start: Epoch<Tdb>, epoch: Epoch<Tdb>) -> f64 {
        let days = epoch
            .difference(start)
            .map(|delta| delta.to_seconds() / DAY)
            .unwrap_or(0.0);
        self.offset + self.rate * days + self.amplitude * (self.frequency * days + self.phase).sin()
    }
}

fn vector(input: &mut Input<'_>) -> [f64; 3] {
    let mut v = [input.signed(), input.signed(), input.signed()];
    match input.byte() % 8 {
        0 => v = [0.0, 0.0, 0.0],
        1 => v[0] = f64::NAN,
        2 => v[1] = f64::INFINITY,
        3 => v[2] = f64::NEG_INFINITY,
        _ => {
            if v.iter().all(|component| *component == 0.0) {
                v[0] = 1.0;
            }
        }
    }
    v
}

fn direction(v: [f64; 3], fallback: Direction) -> Direction {
    Direction::new(v).unwrap_or(fallback)
}

fn direction_from_angles(longitude: f64, latitude: f64, fallback: Direction) -> Direction {
    let (sin_lon, cos_lon) = longitude.sin_cos();
    let (sin_lat, cos_lat) = latitude.sin_cos();
    direction([cos_lat * cos_lon, cos_lat * sin_lon, sin_lat], fallback)
}

fn run(data: &[u8]) {
    let mut input = Input::new(data);
    let start_mjd = 51_544.0 + f64::from(input.byte() % 16) * 0.5;
    let span_days = 1.0e-5 + f64::from(input.u16() % 50_000) * 1.0e-4;
    let start = match Epoch::<Tdb>::from_mjd(start_mjd) {
        Ok(epoch) => epoch,
        Err(_) => return,
    };
    let end = match Epoch::<Tdb>::from_mjd(start_mjd + span_days) {
        Ok(epoch) => epoch,
        Err(_) => return,
    };

    let option_byte = input.byte();
    let mut opts = SearchOptions::default();
    opts.max_iter = 1 + u32::from(option_byte % 12);
    opts.max_depth = 1 + (option_byte >> 4) % 3;
    opts.max_events = 1 + usize::from(input.byte()) % 8;
    opts.max_samples = 2 + usize::from(input.byte()) % 32;
    opts.time_tol_seconds = 1.0e-4 * (1.0 + f64::from(input.byte() % 100));
    opts.value_tol = 1.0e-12 * (1.0 + f64::from(input.byte() % 250));
    opts.angular_guard_rad = 0.05 + f64::from(input.byte()) / 255.0 * 1.4;
    opts.derivative_step_seconds = 1.0 + f64::from(input.byte()) * 10.0;

    // Occasionally pass invalid options or a broken step to exercise the
    // validation error paths as well.
    let mode = input.byte();
    if mode & 0x01 != 0 {
        opts.max_iter = 0;
    }
    if mode & 0x02 != 0 {
        opts.max_depth = 0;
    }
    if mode & 0x04 != 0 {
        opts.max_samples = 1;
    }
    if mode & 0x08 != 0 {
        opts.max_events = 0;
    }
    if mode & 0x10 != 0 {
        opts.angular_guard_rad = core::f64::consts::FRAC_PI_2;
    }
    if mode & 0x20 != 0 {
        opts.time_tol_seconds = 0.0;
    }

    let span_seconds = span_days * DAY;
    let intervals_hint =
        1 + u64::from(input.u16()) % u64::from((opts.max_samples - 1).max(1) as u32);
    let mut step_seconds = span_seconds / intervals_hint as f64;
    if mode & 0x40 != 0 {
        step_seconds = f64::from(input.u16() % 60_000);
    }
    if mode & 0x80 != 0 {
        step_seconds = 0.0;
    }
    let step = match TimeDelta::from_seconds(step_seconds) {
        Ok(delta) => delta,
        Err(_) => TimeDelta::ZERO,
    };
    let window = EventWindow::new(start, end, step);

    let scalar = Wave::from_input(&mut input);
    let pair_a = Wave::from_input(&mut input);
    let pair_b = Wave::from_input(&mut input);
    let latitude_wave = Wave::from_input(&mut input);
    let separation_wave = Wave::from_input(&mut input);
    let elongation_wave = Wave::from_input(&mut input);

    let fallback = match Direction::new([1.0, 0.0, 0.0]) {
        Ok(direction) => direction,
        Err(_) => return,
    };

    let phase_template = PhaseEvent {
        epoch_tdb: start,
        phase: Phase::NewMoon,
        tangential: false,
    };
    let _ = find_lunar_phases::<_, Infallible>(
        window,
        |epoch| Ok((pair_a.at(start, epoch), pair_b.at(start, epoch))),
        opts,
        &mut [phase_template; 4],
    );

    let crossing_template = CrossingEvent {
        epoch_tdb: start,
        value_rad: 0.0,
        tangential: false,
    };
    let _ = find_angle_crossings::<_, Infallible>(
        window,
        |epoch| Ok(scalar.at(start, epoch)),
        opts,
        &mut [crossing_template; 8],
    );
    let _ = find_first_angle_crossing::<_, Infallible>(
        window,
        |epoch| Ok(scalar.at(start, epoch)),
        opts,
    );

    let conjunction_template = ConjunctionEvent {
        epoch_tdb: start,
        kind: ConjunctionKind::EclipticLongitude,
        aspect: Aspect::Conjunction,
        coordinate: AngleCoordinate::EclipticLongitudeOfDate,
        value_rad: 0.0,
        rate_rad_per_day: 0.0,
        retrograde_a: false,
        retrograde_b: false,
        tangential: false,
    };
    let coordinate = if input.byte() & 1 == 0 {
        AngleCoordinate::EclipticLongitudeOfDate
    } else {
        AngleCoordinate::RightAscensionOfDate
    };
    let aspects: &[Aspect] = if input.byte() & 1 == 0 {
        &[Aspect::Conjunction]
    } else {
        &[Aspect::Conjunction, Aspect::Opposition]
    };
    let _ = find_longitude_aspects::<_, Infallible>(
        window,
        coordinate,
        aspects,
        |epoch| Ok((pair_a.at(start, epoch), pair_b.at(start, epoch))),
        opts,
        &mut [conjunction_template; 8],
    );

    let _ = find_minimum_separations::<_, Infallible>(
        window,
        |epoch| {
            let a = direction_from_angles(
                pair_a.at(start, epoch),
                latitude_wave.at(start, epoch),
                fallback,
            );
            let b = direction_from_angles(
                pair_b.at(start, epoch),
                separation_wave.at(start, epoch),
                fallback,
            );
            Ok(DirectionPair { a, b })
        },
        opts,
        &mut [conjunction_template; 8],
    );

    let elongation_template = GreatestElongation {
        epoch_tdb: start,
        elongation_rad: 0.0,
        east: false,
    };
    let _ = find_greatest_elongations::<_, Infallible>(
        window,
        |epoch| {
            let body = direction_from_angles(
                elongation_wave.at(start, epoch),
                latitude_wave.at(start, epoch),
                fallback,
            );
            let sun = direction_from_angles(pair_b.at(start, epoch), 0.0, fallback);
            Ok(DirectionPair { a: body, b: sun })
        },
        opts,
        &mut [elongation_template; 8],
    );

    // Direction and illumination validation plus the pure geometry helpers.
    let body_vector = vector(&mut input);
    let sun_vector = vector(&mut input);
    let _ = Direction::new(body_vector);
    let _ = Direction::from_unit(sun_vector);
    let _ = Illumination::from_observer_vectors(body_vector, sun_vector);
    let body = direction(body_vector, fallback);
    let sun = direction(sun_vector, fallback);
    let _ = body.dot(sun);
    let _ = body.cross(sun);
    let _ = body.separation(sun);
    let _ = Illumination::from_apparent_directions(body, sun);
    let _ = Illumination::elongation_from_directions(body, sun);
}

fuzz_target!(|data: &[u8]| {
    run(data);
});
