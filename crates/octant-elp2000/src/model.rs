//! Numerical constants and argument polynomials of ELP2000-82B.
//!
//! Every constant is a transcription of the official Fortran reference
//! (`ELP82B_1`/`ELP82B_2`, BDL MCJCGF.9601) and is written in the same
//! association order so that constant folding produces the same `f64` bits as
//! the reference. `xtask/src/elp82b/{calibration.rs,reference.rs}` carries the
//! same values for the converter; this module is the runtime counterpart.
//!
//! The argument basis is the container's canonical 13-argument order:
//! `D, lp (=l'), l, F, Me, Ve, EM, Ma, Ju, Sa, Ur, Ne, zeta`.

use core::f64::consts::PI;

/// Days per Julian century: the ELP82B time variable is `t = (JD - J2000)/36525`.
pub const DAYS_PER_JULIAN_CENTURY: f64 = 36_525.0;
/// Arcseconds per radian used by the reference Fortran (`648000/pi`).
pub const ARCSEC_PER_RAD: f64 = 648_000.0 / PI;
/// Degrees to radians.
pub const DEG: f64 = PI / 180.0;
/// `A_TH` of the reference Fortran (arcseconds -> km scale of the mean distance).
pub const A_TH: f64 = 384_747.980_674_316_5;
/// `A_0` of the reference Fortran; the distance sum is scaled by `A0/A_TH`.
pub const A_0: f64 = 384_747.980_644_895_4;
/// Mean motion of the Moon (W1 linear coefficient), arcseconds per century.
const NU_RATE_ARCSEC: f64 = 1_732_559_343.736_04;

/// `delta nu / nu` of the DE200/LE200 calibration.
pub const DELNU: f64 = 0.55604 / ARCSEC_PER_RAD / (NU_RATE_ARCSEC / ARCSEC_PER_RAD);
/// `delta n' / nu` of the DE200/LE200 calibration.
pub const DELNP: f64 = -0.06424 / ARCSEC_PER_RAD / (NU_RATE_ARCSEC / ARCSEC_PER_RAD);
/// `delta gamma`, radians.
pub const DELG: f64 = -0.08066 / ARCSEC_PER_RAD;
/// `delta e`, radians.
pub const DELE: f64 = 0.01789 / ARCSEC_PER_RAD;
/// `delta e'`, radians.
pub const DELEP: f64 = -0.12879 / ARCSEC_PER_RAD;

/// Calibration deviations `Delta` of the DE200/LE200 parameter set
/// (`param_set = 1`), in partial-derivative order.
pub const CAL_DELTAS: [f64; 5] = [DELNU, DELNP, DELG, DELE, DELEP];

/// Number of fundamental arguments in the canonical ELP82B basis.
pub const ARG_COUNT: usize = 13;
/// Canonical argument names, in the container's `arg_ids` order.
pub const ARG_NAMES: [&str; ARG_COUNT] = [
    "D", "lp", "l", "F", "Me", "Ve", "EM", "Ma", "Ju", "Sa", "Ur", "Ne", "zeta",
];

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

/// Coefficients of `W1(t)`, the mean longitude added to the longitude series.
pub(crate) const W1_POLY: [f64; 5] = W1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_argument_order() {
        // The notice's file order is D, l', l, F; the container stores the named
        // basis, so the first four polynomials must be exactly the Delaunay
        // arguments of the reference Fortran.
        assert!((ARG_POLY[0][0] - (W1[0] - EART[0] + PI)).abs() < 1e-15);
        assert!((ARG_POLY[3][1] - (W1[1] - W3[1])).abs() < 1e-16);
        // zeta is the only argument with the precession rate folded in.
        assert!((ARG_POLY[12][1] - (W1[1] + PRECES)).abs() < 1e-16);
        // Every Delaunay polynomial is the difference of two mean longitudes.
        assert_eq!(ARG_POLY[2][0], W1[0] - W2[0]);
    }

    #[test]
    fn epilogue_matches_the_workspace_j2000() {
        assert_eq!(octant_core::JD_J2000, 2_451_545.0);
        assert_eq!(DAYS_PER_JULIAN_CENTURY, 36_525.0);
        // 1 rad = 648000/pi arcsec, the unit of the arcsecond series.
        assert!((ARCSEC_PER_RAD - 206_264.806_247_096_36).abs() < 1e-9);
    }

    #[test]
    fn calibration_deltas_match_the_converter() {
        // Values published in data/elp82b/octant/manifest.toml.
        assert!((DELNU - 3.209_356_158_623_529e-10).abs() < 1e-22);
        assert!((DELNP - -3.707_809_503_452_549e-11).abs() < 1e-23);
        assert!((DELG - -3.910_507_151_829_517e-7).abs() < 1e-20);
        assert!((DELE - 8.673_316_755_049_599e-8).abs() < 1e-20);
        assert!((DELEP - -6.243_915_399_009_713e-7).abs() < 1e-20);
    }
}
