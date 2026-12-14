//! A synthetic schema-6 revision-2 reference: known coefficients, independent
//! Kepler.
//!
//! The PR CI cannot use the official VSOP2013/VSOP2010/TOP2013/TOP2010 series:
//! they are IMCCE licence-restricted and never committed. This test builds a
//! container from coefficients that are known exactly and checks the crate
//! against an implementation written from the element definitions instead of
//! from the crate's `ELLXYZ` port:
//!
//! * the element series are summed by hand, with one `sin`/`cos` per distinct
//!   `(φ0, φ1)` argument and a gather for every term — the same sharing the
//!   `Strategy::Shared` path performs;
//! * the state is solved through the classical Kepler equation and the
//!   perifocal → ecliptic rotation, sharing no code with `ELLXYZ`.
//!
//! The container has one constant argument plus three periodic ones, all six
//! elements (`a, l, k, h, q, p`) and both time powers 0 and 1. A coordinate
//! swap, a dropped section or a shuffled argument index changes the result.
//!
//! The `reference` test covers the official `.ctl` grids; it is a no-op in PR
//! CI because the data are absent. See `docs/planetary.md` and
//! `.github/workflows/planetary-reference.yml`.

mod support;

use octant_core::{JulianDate, Tdb};
use octant_planetary::{Body, Planetary, Strategy, Theory};

const TAU: f64 = std::f64::consts::TAU;

/// One body is enough: the layout checks are in `structural.rs`.
const BODY: Body = Body::Jupiter;

/// Dates inside the documented VSOP2013 window: J2000 and ±millennia.
const DATES: [f64; 3] = [1_355_795.0, 2_451_545.0, 2_908_107.5];

/// `(phase0, phase1)` in radians and radians per Julian millennium.
///
/// Argument 0 is the constant mean element; 1..3 are periodic. Every periodic
/// pair is reused by several coordinates and both time powers, so the shared
/// table has 4 entries for the 18 terms below.
const ARGUMENTS: [(f64, f64); 4] = [(0.0, 0.0), (0.3, 2.0), (1.1, -0.7), (-0.4, 0.05)];

/// `(coordinate, alpha, argument, sine amplitude, cosine amplitude)`.
///
/// Coordinate 1..6 is `a, l, k, h, q, p`; `alpha` is the time power. The
/// coefficients do not describe a real planet, only a well-conditioned orbit
/// (`e ≈ 0.067`, `i ≈ 0.032` rad, `a ≈ 5.2` au).
const TERMS: [(u8, u8, usize, f64, f64); 18] = [
    (1, 0, 0, 0.0, 5.2030),
    (1, 0, 1, 4.0e-4, 0.0),
    (1, 0, 2, -2.0e-4, 0.0),
    (1, 1, 1, 1.0e-5, 3.0e-5),
    (2, 0, 0, 0.0, 0.65),
    (2, 0, 1, 0.31, 0.0),
    (2, 0, 2, 0.19, 0.0),
    (2, 1, 3, 1.2e-3, 8.0e-4),
    (3, 0, 0, 0.0, 0.0479),
    (3, 0, 1, 1.1e-3, 0.0),
    (3, 0, 2, 2.1e-3, 0.0),
    (4, 0, 0, 0.0, -0.0467),
    (4, 0, 1, 1.3e-3, 0.0),
    (4, 0, 3, -2.1e-3, 0.0),
    (5, 0, 0, 0.0, 0.0113),
    (5, 0, 2, 4.9e-3, 0.0),
    (6, 0, 0, 0.0, 0.0040),
    (6, 0, 2, -6.1e-3, 0.0),
];

/// Elements at J2000 from an independent f64 implementation of [`TERMS`].
///
/// A golden copy catches a silent change to the coefficients or to the hand
/// sum. Do **not** regenerate it from the crate: it is the reference.
const GOLDEN_ELEMENTS: [f64; 6] = [
    5.202_939_966_610_653,
    0.910_940_662_476_688,
    0.050_096_607_683_456_49,
    -0.045_498_045_212_492_09,
    0.015_666_916_064_301_03,
    -0.001_436_364_896_374_756_4,
];

/// State (au, au/day) at J2000 from the same independent implementation.
const GOLDEN_STATE: [f64; 6] = [
    2.638_380_074_431_211_6,
    4.540_597_482_564_379,
    0.149_909_335_372_007_4,
    -0.006_195_515_328_943_617,
    0.004_175_255_211_352_272,
    0.000_113_070_688_855_601_66,
];

fn date(jd: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(jd).expect("finite date")
}

/// Julian millennia since J2000, the variable the series are defined in.
fn millennia(jd: f64) -> f64 {
    (jd - 2_451_545.0) / 365_250.0
}

fn dataset() -> Planetary<'static> {
    let bytes: &'static [u8] = Box::leak(container().into_boxed_slice());
    Planetary::from_bytes(bytes).expect("parse")
}

/// Builds one section per `(coordinate, alpha)` that carries terms.
fn container() -> Vec<u8> {
    let (theory_id, arg_set_id, param_set_id) = support::vsop2013();
    let (validity_start, validity_end) = Theory::Vsop2013.validity_jd(BODY);
    let mut sections = Vec::new();
    for coordinate in 1..=6_u8 {
        for alpha in 0..=1_u8 {
            let terms: Vec<support::Term> = TERMS
                .iter()
                .filter(|term| term.0 == coordinate && term.1 == alpha)
                .map(|&(_, _, argument, s, c)| {
                    let (phase0, phase1) = ARGUMENTS[argument];
                    support::Term {
                        phase0,
                        phase1,
                        s,
                        c,
                    }
                })
                .collect();
            if terms.is_empty() {
                continue;
            }
            sections.push(support::Section {
                body_id: BODY.id(),
                coordinate,
                alpha,
                validity_start,
                validity_end,
                terms,
            });
        }
    }
    support::build(theory_id, arg_set_id, param_set_id, &sections)
}

/// Sums the synthetic series the way the container does: one `sin`/`cos` per
/// distinct argument, then a gather for every term.
fn expected_elements(t: f64) -> [f64; 6] {
    let trig: Vec<(f64, f64)> = ARGUMENTS
        .iter()
        .map(|&(phase0, phase1)| {
            let phase = phase0 + phase1 * t;
            (phase.sin(), phase.cos())
        })
        .collect();
    let mut powers = [1.0_f64; 2];
    powers[1] = t;
    let mut elements = [0.0_f64; 6];
    for &(coordinate, alpha, argument, s, c) in &TERMS {
        let (sin, cos) = trig[argument];
        elements[usize::from(coordinate) - 1] += powers[usize::from(alpha)] * (s * sin + c * cos);
    }
    elements[1] = elements[1].rem_euclid(TAU);
    elements
}

/// Converts `a, l, k, h, q, p` to a state through the classical Kepler
/// equation: `M = E - e·sin E`, the perifocal state, then
/// `R3(-Ω)·R1(-i)·R3(-ω)`.
///
/// This deliberately shares no code with `ELLXYZ`; the published Pluto vector
/// below pins the convention.
fn independent_state([a, l, k, h, q, p]: [f64; 6], rgm: f64) -> [f64; 6] {
    let eccentricity = k.hypot(h);
    let perihelion = h.atan2(k);
    let sin_half_i = q.hypot(p).min(1.0);
    let inclination = 2.0 * sin_half_i.asin();
    let node = p.atan2(q);

    let mean_anomaly = (l - perihelion).rem_euclid(TAU);
    let mut eccentric_anomaly = mean_anomaly;
    let mut converged = false;
    for _ in 0..64 {
        let residual = eccentric_anomaly - eccentricity * eccentric_anomaly.sin() - mean_anomaly;
        let step = residual / (1.0 - eccentricity * eccentric_anomaly.cos());
        eccentric_anomaly -= step;
        if step.abs() < 1.0e-15 {
            converged = true;
            break;
        }
    }
    assert!(converged, "Kepler iteration did not converge");

    let (sin_e, cos_e) = eccentric_anomaly.sin_cos();
    // `dE/dt = n / (1 - e·cos E)`, so `sigma = 1 - e·cos E`.
    let sigma = 1.0 - eccentricity * cos_e;
    let semi_minor = a * (1.0 - eccentricity * eccentricity).sqrt();
    let mean_motion = rgm / a.powf(1.5);
    let position = [a * (cos_e - eccentricity), semi_minor * sin_e, 0.0];
    let velocity = [
        -a * mean_motion * sin_e / sigma,
        semi_minor * mean_motion * cos_e / sigma,
        0.0,
    ];

    let (sin_w, cos_w) = (perihelion - node).sin_cos();
    let (sin_node, cos_node) = node.sin_cos();
    let (sin_i, cos_i) = inclination.sin_cos();
    let rotate = |[x, y, _]: [f64; 3]| {
        // R3(-ω), then R1(-i), then R3(-Ω). The input is in the orbital plane.
        let x1 = cos_w * x - sin_w * y;
        let y1 = sin_w * x + cos_w * y;
        let y2 = cos_i * y1;
        let z2 = sin_i * y1;
        [
            cos_node * x1 - sin_node * y2,
            sin_node * x1 + cos_node * y2,
            z2,
        ]
    };
    let r = rotate(position);
    let v = rotate(velocity);
    [r[0], r[1], r[2], v[0], v[1], v[2]]
}

fn assert_elements_close(actual: &[f64; 6], expected: &[f64; 6], context: &str) {
    for (index, (&actual, &expected)) in actual.iter().zip(expected).enumerate() {
        let tolerance = 1.0e-13 * (1.0 + expected.abs());
        assert!(
            (actual - expected).abs() <= tolerance,
            "{context}: element {index}: {actual:.17e} vs {expected:.17e} \
             (|Δ| = {:.3e}, tolerance {tolerance:.1e})",
            (actual - expected).abs()
        );
    }
}

fn assert_state_close(actual: &[f64; 6], expected: &[f64; 6], context: &str) {
    for (index, (&actual, &expected)) in actual.iter().zip(expected).enumerate() {
        // Position in au, velocity in au/day: separate scales, both far below
        // any physical significance. The independent solver agrees with
        // `ELLXYZ` to ~1e-15 au and ~1e-18 au/day on this dataset.
        let tolerance = if index < 3 {
            1.0e-12 * (1.0 + expected.abs())
        } else {
            1.0e-14 * (1.0 + expected.abs())
        };
        assert!(
            (actual - expected).abs() <= tolerance,
            "{context}: component {index}: {actual:.17e} vs {expected:.17e} \
             (|Δ| = {:.3e}, tolerance {tolerance:.1e})",
            (actual - expected).abs()
        );
    }
}

fn state_array(state: octant_planetary::PlanetaryState) -> [f64; 6] {
    [
        state.position.x,
        state.position.y,
        state.position.z,
        state.velocity.x,
        state.velocity.y,
        state.velocity.z,
    ]
}

#[test]
fn elements_match_the_hand_summed_series() {
    let dataset = dataset();
    assert_eq!(dataset.term_count(), TERMS.len());
    assert_eq!(
        dataset.argument_count(),
        ARGUMENTS.len(),
        "18 terms over 4 distinct (φ0, φ1) pairs must share one argument table"
    );

    for &jd in &DATES {
        let t = millennia(jd);
        let actual = dataset.elements(BODY, date(jd)).expect("elements");
        let expected = expected_elements(t);
        assert_elements_close(&actual, &expected, &format!("elements at t = {t}"));
    }

    let golden = dataset.elements(BODY, date(2_451_545.0)).expect("elements");
    assert_elements_close(&golden, &GOLDEN_ELEMENTS, "J2000 golden elements");
}

#[test]
fn state_matches_an_independent_kepler_solution() {
    let dataset = dataset();
    let rgm = BODY.rgm(Theory::Vsop2013);

    for &jd in &DATES {
        let t = millennia(jd);
        let expected = independent_state(expected_elements(t), rgm);
        let actual = state_array(dataset.state(BODY, date(jd)).expect("state"));
        assert_state_close(&actual, &expected, &format!("state at t = {t}"));
    }

    let golden = state_array(dataset.state(BODY, date(2_451_545.0)).expect("state"));
    assert_state_close(&golden, &GOLDEN_STATE, "J2000 golden state");
}

#[test]
fn independent_solver_reproduces_the_published_pluto_vector() {
    // VSOP2013 Pluto at JD 2451545.0, printed in `VSOP2013.ctl`. This pins the
    // element convention and the rotation independently of the crate, so a
    // shared mistake cannot make both sides of the comparison agree.
    let elements = [
        39.422_721_915_9,
        1.391_026_096_1,
        -0.177_750_842_3,
        -0.175_166_170_9,
        -0.051_590_660_3,
        0.140_092_456_5,
    ];
    let published = [17.621_294_408_8, 43.656_798_338_7, -9.771_543_595_5];
    let state = independent_state(elements, Body::Pluto.rgm(Theory::Vsop2013));
    for (index, (&actual, &expected)) in state[..3].iter().zip(&published).enumerate() {
        assert!(
            (actual - expected).abs() < 5.0e-9,
            "Pluto {index}: {actual:.10} vs {expected:.10}"
        );
    }
}

#[test]
fn shared_and_dense_strategies_agree_on_the_synthetic_series() {
    let shared = dataset();
    assert_eq!(shared.strategy(), Strategy::Shared);
    let mut dense = dataset();
    dense.set_strategy(Strategy::Dense);
    assert_eq!(dense.strategy(), Strategy::Dense);

    for &jd in &DATES {
        let shared_state = state_array(shared.state(BODY, date(jd)).expect("shared state"));
        let dense_state = state_array(dense.state(BODY, date(jd)).expect("dense state"));
        // The dense path evaluates consecutive terms; the shared path gathers
        // one argument at a time. They must still be bit-identical.
        for (index, (&left, &right)) in shared_state.iter().zip(&dense_state).enumerate() {
            assert_eq!(
                left.to_bits(),
                right.to_bits(),
                "state component {index} at JD {jd}: shared {left:.17e} vs dense {right:.17e}"
            );
        }

        let shared_elements = shared.elements(BODY, date(jd)).expect("shared elements");
        let dense_elements = dense.elements(BODY, date(jd)).expect("dense elements");
        for (index, (&left, &right)) in shared_elements.iter().zip(&dense_elements).enumerate() {
            assert_eq!(
                left.to_bits(),
                right.to_bits(),
                "element {index} at JD {jd}: shared {left:.17e} vs dense {right:.17e}"
            );
        }
    }
}
