//! ELP2000-82B fundamental arguments, for the schema-6 linear-phase writer.
//!
//! The converter is independent from the library crates, so the argument
//! polynomials are transcribed here from the official Fortran (and kept
//! identical to `crates/octant-elp2000/src/model.rs`, the runtime counterpart).
//!
//! Perturbation series (`ELP4`–`ELP36`) keep the arguments to degree one, so
//! their phase is linear in the Julian century `t`:
//!
//! ```text
//! F_i(t) = B_i + Σ_j m_ij * (c_j0 + c_j1*t)
//!        = (B_i + Σ_j m_ij*c_j0) + (Σ_j m_ij*c_j1) * t
//!        = phi0_i + phi1_i * t
//! ```
//!
//! `phi0` therefore includes the constant argument offsets; storing the raw
//! phase alone would shift every perturbation series by `Σ m_j*c_j0`.
//!
//! The argument basis is the container's canonical 13-argument order:
//! `D, lp (=l'), l, F, Me, Ve, EM, Ma, Ju, Sa, Ur, Ne, zeta`.

use std::f64::consts::PI;

/// Canonical argument count.
pub const ARG_COUNT: usize = 13;
/// Arcseconds per radian used by the reference Fortran (`648000/pi`).
const ARCSEC_PER_RAD: f64 = 648_000.0 / PI;
/// Degrees to radians.
const DEG: f64 = PI / 180.0;

// Mean longitudes W1, W2, W3, the Earth's mean longitude and the solar perigee,
// as polynomials in Julian centuries (coefficients of t^0..t^4).
const W1: [f64; 5] = [
    (218.0 + 18.0 / 60.0 + 59.95571 / 3600.0) * DEG,
    1_732_559_343.736_04 / ARCSEC_PER_RAD,
    -5.8883 / ARCSEC_PER_RAD,
    0.6604e-2 / ARCSEC_PER_RAD,
    -0.3169e-4 / ARCSEC_PER_RAD,
];
const W2: [f64; 5] = [
    (83.0 + 21.0 / 60.0 + 11.67475 / 3600.0) * DEG,
    14_643_420.263_2 / ARCSEC_PER_RAD,
    -38.2776 / ARCSEC_PER_RAD,
    -0.45047e-1 / ARCSEC_PER_RAD,
    0.21301e-3 / ARCSEC_PER_RAD,
];
const W3: [f64; 5] = [
    (125.0 + 2.0 / 60.0 + 40.39816 / 3600.0) * DEG,
    -6_967_919.362_2 / ARCSEC_PER_RAD,
    6.3622 / ARCSEC_PER_RAD,
    0.7625e-2 / ARCSEC_PER_RAD,
    -0.3586e-4 / ARCSEC_PER_RAD,
];
const EART: [f64; 5] = [
    (100.0 + 27.0 / 60.0 + 59.22059 / 3600.0) * DEG,
    129_597_742.275_8 / ARCSEC_PER_RAD,
    -0.0202 / ARCSEC_PER_RAD,
    0.9e-5 / ARCSEC_PER_RAD,
    0.15e-6 / ARCSEC_PER_RAD,
];
const PERI: [f64; 5] = [
    (102.0 + 56.0 / 60.0 + 14.42753 / 3600.0) * DEG,
    1161.2283 / ARCSEC_PER_RAD,
    0.5327 / ARCSEC_PER_RAD,
    -0.138e-3 / ARCSEC_PER_RAD,
    0.0,
];
/// Precession constant of the notice, radians per century.
const PRECES: f64 = 5029.0966 / ARCSEC_PER_RAD;

// Mean planetary longitudes p(1..8), linear polynomials `p0 + p1*t`.
const PLANET: [[f64; 2]; 8] = [
    [
        (252.0 + 15.0 / 60.0 + 3.25986 / 3600.0) * DEG,
        538_101_628.688_98 / ARCSEC_PER_RAD,
    ],
    [
        (181.0 + 58.0 / 60.0 + 47.28305 / 3600.0) * DEG,
        210_664_136.433_55 / ARCSEC_PER_RAD,
    ],
    [EART[0], EART[1]],
    [
        (355.0 + 25.0 / 60.0 + 59.78866 / 3600.0) * DEG,
        68_905_077.592_84 / ARCSEC_PER_RAD,
    ],
    [
        (34.0 + 21.0 / 60.0 + 5.34212 / 3600.0) * DEG,
        10_925_660.428_61 / ARCSEC_PER_RAD,
    ],
    [
        (50.0 + 4.0 / 60.0 + 38.89694 / 3600.0) * DEG,
        4_399_609.659_32 / ARCSEC_PER_RAD,
    ],
    [
        (314.0 + 3.0 / 60.0 + 18.01841 / 3600.0) * DEG,
        1_542_481.193_93 / ARCSEC_PER_RAD,
    ],
    [
        (304.0 + 20.0 / 60.0 + 55.19575 / 3600.0) * DEG,
        786_550.320_74 / ARCSEC_PER_RAD,
    ],
];

/// Polynomial coefficients (t^0..t^4) of each fundamental argument, radians.
pub const ARG_POLY: [[f64; 5]; ARG_COUNT] = {
    let mut poly = [[0.0f64; 5]; ARG_COUNT];
    // Delaunay arguments: D, l', l, F.
    poly[0] = [
        W1[0] - EART[0] + PI,
        W1[1] - EART[1],
        W1[2] - EART[2],
        W1[3] - EART[3],
        W1[4] - EART[4],
    ];
    poly[1] = [
        EART[0] - PERI[0],
        EART[1] - PERI[1],
        EART[2] - PERI[2],
        EART[3] - PERI[3],
        EART[4] - PERI[4],
    ];
    poly[2] = [
        W1[0] - W2[0],
        W1[1] - W2[1],
        W1[2] - W2[2],
        W1[3] - W2[3],
        W1[4] - W2[4],
    ];
    poly[3] = [
        W1[0] - W3[0],
        W1[1] - W3[1],
        W1[2] - W3[2],
        W1[3] - W3[3],
        W1[4] - W3[4],
    ];
    // Planetary mean longitudes: linear only.
    let mut planet = 0;
    while planet < 8 {
        poly[4 + planet] = [PLANET[planet][0], PLANET[planet][1], 0.0, 0.0, 0.0];
        planet += 1;
    }
    // zeta = W1 + precession rate.
    poly[12] = [W1[0], W1[1] + PRECES, 0.0, 0.0, 0.0];
    poly
};

/// Reduces an ELP perturbation term to `(phi0, phi1)` in Julian centuries.
///
/// `multipliers` and `arg_ids` are in canonical order and must have the same
/// length; `phase` is the raw phase in radians. The operation order matches the
/// evaluator's `phi0 + phi1*t` contraction and is checked bit-for-bit by
/// `cargo xtask elp82b check`.
#[must_use]
pub fn linear_phase(phase: f64, multipliers: &[i16], arg_ids: &[u8]) -> (f64, f64) {
    debug_assert_eq!(multipliers.len(), arg_ids.len());
    let mut phi0 = phase;
    let mut phi1 = 0.0;
    for (&multiplier, &argument) in multipliers.iter().zip(arg_ids) {
        let poly = &ARG_POLY[usize::from(argument)];
        let multiplier = f64::from(multiplier);
        phi0 += multiplier * poly[0];
        phi1 += multiplier * poly[1];
    }
    (phi0, phi1)
}

/// Approximate period in years implied by a phase rate per Julian century.
///
/// The published ELP period column is a positive duration, so a negative phase
/// rate yields the same period as its magnitude.
#[must_use]
pub fn period_years(phi1: f64) -> Option<f64> {
    if phi1 == 0.0 || !phi1.is_finite() {
        return None;
    }
    Some(2.0 * PI / phi1.abs() * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argument_polynomials_match_the_reference() {
        assert_eq!(ARG_POLY[0][0], W1[0] - EART[0] + PI);
        assert_eq!(ARG_POLY[1][0], EART[0] - PERI[0]);
        assert_eq!(ARG_POLY[2][0], W1[0] - W2[0]);
        assert_eq!(ARG_POLY[3][0], W1[0] - W3[0]);
        for poly in ARG_POLY.iter().take(12).skip(4) {
            assert_eq!(poly[2], 0.0);
            assert_eq!(poly[3], 0.0);
            assert_eq!(poly[4], 0.0);
        }
        assert_eq!(ARG_POLY[12][1], W1[1] + PRECES);
    }

    #[test]
    fn linear_phase_includes_the_constant_argument_offsets() {
        // ELP4 `0 0 0 1`: phase 270°, multiplier 1 on F.
        let (phi0, phi1) =
            linear_phase(270.0_f64.to_radians(), &[0, 0, 0, 1, 0], &[0, 1, 2, 3, 12]);
        assert_eq!(
            phi0.to_bits(),
            (270.0_f64.to_radians() + ARG_POLY[3][0]).to_bits()
        );
        assert_eq!(phi1.to_bits(), ARG_POLY[3][1].to_bits());

        // A combination is a plain sum in argument order.
        let (phi0, phi1) = linear_phase(0.5, &[1, -2, 3, 4], &[0, 1, 2, 3]);
        let mut expected0 = 0.5;
        let mut expected1 = 0.0;
        for (argument, multiplier) in [(0, 1.0), (1, -2.0), (2, 3.0), (3, 4.0)] {
            expected0 += multiplier * ARG_POLY[argument][0];
            expected1 += multiplier * ARG_POLY[argument][1];
        }
        assert_eq!(phi0.to_bits(), expected0.to_bits());
        assert_eq!(phi1.to_bits(), expected1.to_bits());
    }

    #[test]
    fn derived_period_matches_the_published_perturbation_period() {
        // ELP4 first record is `0 0 0 1`, phase 270°, period 0.075 years.
        let (_, phi1) = linear_phase(0.0, &[0, 0, 0, 1, 0], &[0, 1, 2, 3, 12]);
        let years = period_years(phi1).expect("non-zero rate");
        assert!(
            (years - 0.075).abs() < 5e-4,
            "F rate implies {years} years, published period is 0.075"
        );
        assert_eq!(period_years(0.0), None);
    }
}
