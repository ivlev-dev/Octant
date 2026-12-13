//! Independent consistency checks outside the `vsop87.chk` epochs.
//!
//! `vsop87.chk` covers `T ∈ [−0.9, 0]` only. These tests sample positive
//! millennia (up to +3.5) and verify relations that the check file cannot
//! see:
//!
//! * A (Cartesian) ↔ B (spherical) at J2000, including the spherical velocity
//!   transformation;
//! * C (Cartesian of date) ↔ D (spherical of date);
//! * E(planet) − E(Sun) ≈ A(planet) for the eight planets (barycentric versus
//!   heliocentric origin);
//! * finiteness and continuity of every body of every variant through an
//!   analytic-versus-central-difference velocity check.

use octant_core::{DAYS_PER_JULIAN_MILLENNIUM, JD_J2000, JulianDate, Tdb};
use octant_tests::{
    ChkBody, Variant, a, b, body_a, body_b, body_c, body_d, body_e, c, d, e, load_bytes,
};

/// Dates used by the relation checks: `T` in millennia.
///
/// Jupiter and Saturn are valid for ±2000 years only (T = ±2); the other
/// planets, EMB and the Sun are valid for at least ±4000 years. Values stay
/// strictly inside each body's window.
const COMMON_DATES: [f64; 12] = [0.0, 0.1, 0.25, 0.5, 0.9, 1.0, 1.5, 1.9, 2.5, 3.0, 3.25, 3.5];
const GIANT_DATES: [f64; 6] = [0.0, 0.1, 0.25, 0.5, 1.0, 1.9];

/// The eight planets that exist in every variant.
const PLANETS: [ChkBody; 8] = [
    ChkBody::Mercury,
    ChkBody::Venus,
    ChkBody::Earth,
    ChkBody::Mars,
    ChkBody::Jupiter,
    ChkBody::Saturn,
    ChkBody::Uranus,
    ChkBody::Neptune,
];

fn dates_for(body: ChkBody) -> &'static [f64] {
    match body {
        ChkBody::Jupiter | ChkBody::Saturn => &GIANT_DATES,
        _ => &COMMON_DATES,
    }
}

/// Deterministic pseudo-random positive millennia inside the body's window.
fn random_dates(body: ChkBody, seed: u64) -> Vec<f64> {
    let max_millennia = match body {
        ChkBody::Jupiter | ChkBody::Saturn => 1.9,
        _ => 3.9,
    };
    let mut state = seed ^ u64::from(body.body_id());
    (0..32)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let unit = (state >> 11) as f64 / (1_u64 << 53) as f64;
            0.01 + (max_millennia - 0.01) * unit
        })
        .collect()
}

/// Empirical position threshold per body, from A↔B, C↔D and A/E sweeps over
/// the full validity window. Observed maxima (all three relations):
/// Mercury 6.5e-7, Venus 9.1e-7, Earth 1.8e-6, Mars 3.7e-6, Jupiter 1.3e-6,
/// Saturn 7.7e-6, Uranus 4.5e-5, Neptune 5.7e-5 AU/rad. The thresholds keep
/// at least a factor of two headroom.
fn position_tolerance(body: ChkBody) -> f64 {
    match body {
        ChkBody::Mercury => 2e-6,
        ChkBody::Venus => 2e-6,
        ChkBody::Earth => 4e-6,
        ChkBody::Mars => 1e-5,
        ChkBody::Jupiter => 2e-5,
        ChkBody::Saturn => 1e-4,
        ChkBody::Uranus => 2e-4,
        ChkBody::Neptune => 3e-4,
        ChkBody::Emb | ChkBody::Sun => 1e-3,
    }
}

/// Empirical velocity threshold; the worst observed value is 1.5e-7 AU/day.
const VELOCITY_TOLERANCE: f64 = 1e-5;

fn date(millennia: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(JD_J2000 + millennia * DAYS_PER_JULIAN_MILLENNIUM).expect("finite date")
}

/// Wraps an angular difference into `(−π, π]`.
fn wrap(delta: f64) -> f64 {
    delta.sin().atan2(delta.cos())
}

/// Converts a Cartesian state into spherical position and velocity.
fn cartesian_to_spherical(position: [f64; 3], velocity: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let [x, y, z] = position;
    let [vx, vy, vz] = velocity;
    let rho_squared = x * x + y * y;
    let rho = rho_squared.sqrt();
    let radius = (rho_squared + z * z).sqrt();

    let longitude = y.atan2(x);
    let latitude = z.atan2(rho);

    let longitude_rate = (x * vy - y * vx) / rho_squared;
    let rho_rate = (x * vx + y * vy) / rho;
    let latitude_rate = (rho * vz - z * rho_rate) / (radius * radius);
    let radius_rate = (x * vx + y * vy + z * vz) / radius;

    (
        [longitude, latitude, radius],
        [longitude_rate, latitude_rate, radius_rate],
    )
}

#[derive(Default)]
struct Maxima {
    label: String,
    position: [f64; 10],
    velocity: [f64; 10],
}

impl Maxima {
    fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            position: [0.0; 10],
            velocity: [0.0; 10],
        }
    }

    fn observe(&mut self, body: ChkBody, position: f64, velocity: f64) {
        let index = usize::from(body.body_id() - 1);
        self.position[index] = self.position[index].max(position);
        self.velocity[index] = self.velocity[index].max(velocity);
    }

    fn report(&self) {
        eprintln!("{}:", self.label);
        for body in ChkBody::ALL {
            let index = usize::from(body.body_id() - 1);
            if self.position[index] > 0.0 || self.velocity[index] > 0.0 {
                eprintln!(
                    "  {:8}: max |dpos| = {:.3e}, max |dvel| = {:.3e} (threshold {:.0e}/{:.0e})",
                    body.chk_name(),
                    self.position[index],
                    self.velocity[index],
                    position_tolerance(body),
                    VELOCITY_TOLERANCE,
                );
            }
        }
    }
}

#[test]
fn cartesian_a_matches_spherical_b_for_positive_millennia() {
    let bytes_a = load_bytes(Variant::A);
    let bytes_b = load_bytes(Variant::B);
    let data_a = a::Dataset::from_bytes(&bytes_a).expect("VSOP87A");
    let data_b = b::Dataset::from_bytes(&bytes_b).expect("VSOP87B");

    let mut maxima = Maxima::new("A<->B");

    for body in PLANETS {
        for millennia in dates_for(body)
            .iter()
            .copied()
            .chain(random_dates(body, 0x9e37_79b9_7f4a_7c15))
        {
            let time = date(millennia);
            let position_tolerance = position_tolerance(body);
            let state_a = data_a.state(body_a(body), time).expect("A state");
            let state_b = data_b.state(body_b(body), time).expect("B state");
            let (position_expected, velocity_expected) =
                cartesian_to_spherical(state_a.position.to_array(), state_a.velocity.to_array());
            let position_actual = state_b.position.to_array();
            let velocity_actual = state_b.velocity.to_array();

            let mut position_error: f64 = 0.0;
            let mut velocity_error: f64 = 0.0;
            for component in 0..3 {
                let position_delta = position_actual[component] - position_expected[component];
                position_error = position_error.max(if component == 0 {
                    wrap(position_delta).abs()
                } else {
                    position_delta.abs()
                });
                velocity_error = velocity_error
                    .max((velocity_actual[component] - velocity_expected[component]).abs());
            }
            maxima.observe(body, position_error, velocity_error);
            assert!(
                position_error <= position_tolerance,
                "A<->B position mismatch: body={body:?} T={millennia} diff={position_error:.3e} \
                 expected={position_expected:?} actual={position_actual:?}"
            );
            assert!(
                velocity_error <= VELOCITY_TOLERANCE,
                "A<->B velocity mismatch: body={body:?} T={millennia} diff={velocity_error:.3e} \
                 expected={velocity_expected:?} actual={velocity_actual:?}"
            );
        }
    }

    maxima.report();
}

#[test]
fn cartesian_c_matches_spherical_d_for_positive_millennia() {
    let bytes_c = load_bytes(Variant::C);
    let bytes_d = load_bytes(Variant::D);
    let data_c = c::Dataset::from_bytes(&bytes_c).expect("VSOP87C");
    let data_d = d::Dataset::from_bytes(&bytes_d).expect("VSOP87D");

    let mut maxima = Maxima::new("C<->D");

    for body in PLANETS {
        for millennia in dates_for(body)
            .iter()
            .copied()
            .chain(random_dates(body, 0x9e37_79b9_7f4a_7c15))
        {
            let time = date(millennia);
            let position_tolerance = position_tolerance(body);
            let state_c = data_c.state(body_c(body), time).expect("C state");
            let state_d = data_d.state(body_d(body), time).expect("D state");
            let (position_expected, velocity_expected) =
                cartesian_to_spherical(state_c.position.to_array(), state_c.velocity.to_array());
            let position_actual = state_d.position.to_array();
            let velocity_actual = state_d.velocity.to_array();

            let mut position_error: f64 = 0.0;
            let mut velocity_error: f64 = 0.0;
            for component in 0..3 {
                let position_delta = position_actual[component] - position_expected[component];
                position_error = position_error.max(if component == 0 {
                    wrap(position_delta).abs()
                } else {
                    position_delta.abs()
                });
                velocity_error = velocity_error
                    .max((velocity_actual[component] - velocity_expected[component]).abs());
            }
            maxima.observe(body, position_error, velocity_error);
            assert!(
                position_error <= position_tolerance,
                "C<->D position mismatch: body={body:?} T={millennia} diff={position_error:.3e} \
                 expected={position_expected:?} actual={position_actual:?}"
            );
            assert!(
                velocity_error <= VELOCITY_TOLERANCE,
                "C<->D velocity mismatch: body={body:?} T={millennia} diff={velocity_error:.3e} \
                 expected={velocity_expected:?} actual={velocity_actual:?}"
            );
        }
    }

    maxima.report();
}

#[test]
fn barycentric_e_minus_sun_matches_heliocentric_a() {
    let bytes_a = load_bytes(Variant::A);
    let bytes_e = load_bytes(Variant::E);
    let data_a = a::Dataset::from_bytes(&bytes_a).expect("VSOP87A");
    let data_e = e::Dataset::from_bytes(&bytes_e).expect("VSOP87E");

    let mut maxima = Maxima::new("E(planet)-E(Sun) vs A(planet)");

    for body in PLANETS {
        for millennia in dates_for(body)
            .iter()
            .copied()
            .chain(random_dates(body, 0x9e37_79b9_7f4a_7c15))
        {
            let time = date(millennia);
            let position_tolerance = position_tolerance(body);
            let sun = data_e.state(body_e(ChkBody::Sun), time).expect("E Sun");
            let barycentric = data_e.state(body_e(body), time).expect("E planet");
            let heliocentric = data_a.state(body_a(body), time).expect("A planet");

            let mut position_error: f64 = 0.0;
            let mut velocity_error: f64 = 0.0;
            for component in 0..3 {
                let expected =
                    barycentric.position.to_array()[component] - sun.position.to_array()[component];
                let actual = heliocentric.position.to_array()[component];
                position_error = position_error.max((expected - actual).abs());

                let expected_velocity =
                    barycentric.velocity.to_array()[component] - sun.velocity.to_array()[component];
                let actual_velocity = heliocentric.velocity.to_array()[component];
                velocity_error = velocity_error.max((expected_velocity - actual_velocity).abs());
            }
            maxima.observe(body, position_error, velocity_error);
            assert!(
                position_error <= position_tolerance,
                "A/E barycentre position mismatch: body={body:?} T={millennia} \
                 diff={position_error:.3e}"
            );
            assert!(
                velocity_error <= VELOCITY_TOLERANCE,
                "A/E barycentre velocity mismatch: body={body:?} T={millennia} \
                 diff={velocity_error:.3e}"
            );
        }
    }

    maxima.report();
}

macro_rules! continuity_variant {
    ($module:ident, $variant:expr, $maxima:ident) => {{
        let bytes = load_bytes($variant);
        let dataset = $module::Dataset::from_bytes(&bytes)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", $variant.file_name()));
        for &body in &$module::Body::ALL {
            let probes: &[f64] = match body.name() {
                "Jupiter" | "Saturn" => &[-1.0, 0.0, 0.5, 1.0, 1.9],
                _ => &[-1.0, 0.0, 0.5, 1.0, 2.0, 3.0],
            };
            for &millennia in probes {
                let time = date(millennia);
                let state = dataset.state(body, time).expect("in-range state");
                let position = state.position.to_array();
                let velocity = state.velocity.to_array();
                assert!(
                    position.iter().all(|value| value.is_finite()),
                    "non-finite position: variant={} body={} T={millennia}",
                    $variant.letter(),
                    body.name()
                );
                assert!(
                    velocity.iter().all(|value| value.is_finite()),
                    "non-finite velocity: variant={} body={} T={millennia}",
                    $variant.letter(),
                    body.name()
                );
                assert_eq!(
                    dataset
                        .position(body, time)
                        .expect("in-range position")
                        .to_array(),
                    position,
                    "position() and state().position disagree: variant={} body={}",
                    $variant.letter(),
                    body.name()
                );

                // Central difference in days; `h` is 1e-6 millennia (~0.37 d).
                let h = 1e-8;
                let plus = dataset
                    .state(body, date(millennia + h))
                    .expect("plus state")
                    .position
                    .to_array();
                let minus = dataset
                    .state(body, date(millennia - h))
                    .expect("minus state")
                    .position
                    .to_array();
                let scale = 2.0 * h * DAYS_PER_JULIAN_MILLENNIUM;
                for component in 0..3 {
                    let numeric = (plus[component] - minus[component]) / scale;
                    let difference = (numeric - velocity[component]).abs();
                    let tolerance = 1e-9 + 1e-6 * velocity[component].abs();
                    // The central difference is only used as a continuity probe;
                    // the exact derivative is checked in `octant-vsop87`.
                    $maxima = $maxima.max(difference);
                    assert!(
                        difference <= tolerance,
                        "discontinuity: variant={} body={} T={millennia} component={component} \
                         analytic={:.6e} numeric={:.6e} diff={difference:.3e}",
                        $variant.letter(),
                        body.name(),
                        velocity[component],
                        numeric
                    );
                }
            }
        }
    }};
}

#[test]
fn every_body_of_every_variant_is_finite_and_continuous() {
    let mut maxima = 0.0_f64;
    continuity_variant!(a, Variant::A, maxima);
    continuity_variant!(b, Variant::B, maxima);
    continuity_variant!(c, Variant::C, maxima);
    continuity_variant!(d, Variant::D, maxima);
    continuity_variant!(e, Variant::E, maxima);
    eprintln!("central-difference velocity probe max |dvel| = {maxima:.3e}");
}
