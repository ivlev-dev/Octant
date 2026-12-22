//! Constants and fundamental-argument polynomials of ELP/MPP02.
//!
//! Every constant is a transcription of the official Fortran
//! (`ELPMPP02.for`, JCGF0206) and is written in the same association order so
//! that constant folding produces the same `f64` bits as the reference.
//!
//! There are two calibration variants:
//!
//! * [`Variant::Llr`] — constants fitted to LLR observations 1970–2001;
//! * [`Variant::De405`] — constants fitted to DE405 over 1950–2060 plus the
//!   additive secular corrections of Table 6 for a closer match to DE406 over
//!   six millennia.
//!
//! The argument basis is the container's canonical 13-argument order:
//! `D, lp (=l'), l, F, Me, Ve, EM, Ma, Ju, Sa, Ur, Ne, zeta`.

use core::f64::consts::PI;

/// Days per Julian century: `t = (JD - J2000) / 36525`.
pub const DAYS_PER_JULIAN_CENTURY: f64 = 36_525.0;
/// Arcseconds per radian used by the official Fortran (`648000/pi`).
pub const ARCSEC_PER_RAD: f64 = 648_000.0 / PI;
/// Degrees to radians.
const DEG: f64 = PI / 180.0;
/// `a405` of the official Fortran: DE405 lunar semi-major axis (km).
pub const A_405: f64 = 384_747.961_370_172_5;
/// `aelp` of the official Fortran: ELP lunar semi-major axis (km).
pub const A_ELP: f64 = 384_747.980_674_318;

/// Calibration variant stored in `param_set` and used for argument constants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    /// Corrections fitted to LLR observations (`param_set = 2`).
    Llr,
    /// Corrections fitted to JPL DE405 plus Table 6 secular terms
    /// (`param_set = 3`).
    De405,
}

impl Variant {
    /// All supported variants.
    pub const ALL: [Self; 2] = [Self::Llr, Self::De405];

    /// Returns the container `param_set` identifier.
    #[must_use]
    pub const fn param_set(self) -> u8 {
        match self {
            Self::Llr => octant_data::ids::param_set::MPP02_LLR,
            Self::De405 => octant_data::ids::param_set::MPP02_DE405,
        }
    }

    /// Returns the variant for a container `param_set` identifier.
    #[must_use]
    pub const fn from_param_set(id: u8) -> Option<Self> {
        match id {
            octant_data::ids::param_set::MPP02_LLR => Some(Self::Llr),
            octant_data::ids::param_set::MPP02_DE405 => Some(Self::De405),
            _ => None,
        }
    }

    /// Stable lower-case name (`"llr"` or `"de405"`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Llr => "llr",
            Self::De405 => "de405",
        }
    }

    /// File name of the fetch-only converter output for this variant.
    #[must_use]
    pub const fn file_name(self) -> &'static str {
        match self {
            Self::Llr => "elpmpp02-llr.octant",
            Self::De405 => "elpmpp02-de405.octant",
        }
    }
}

/// Number of fundamental arguments in the canonical basis.
pub const ARG_COUNT: usize = 13;
/// Canonical argument names in `arg_ids` order.
pub const ARG_NAMES: [&str; ARG_COUNT] = [
    "D", "lp", "l", "F", "Me", "Ve", "EM", "Ma", "Ju", "Sa", "Ur", "Ne", "zeta",
];

fn dms(degrees: f64, minutes: f64, seconds: f64) -> f64 {
    (degrees + minutes / 60.0 + seconds / 3600.0) * DEG
}

/// `dtasm = (2 α)/(3 m)` from `INITIAL`.
fn dtasm() -> f64 {
    let alpha = 0.002571_881;
    let am = 0.074_801_329;
    (2.0 * alpha) / (3.0 * am)
}

/// Variant-specific secular polynomials and radial scale.
///
/// The fields mirror the `ELPCST` common block of `ELPMPP02.for`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Model {
    /// Fundamental argument polynomials, canonical order, `t^0..t^4`, radians.
    pub(crate) argument_poly: [[f64; 5]; ARG_COUNT],
    /// Mean longitude of the Moon `W1(t)`, `t^0..t^4`, radians.
    pub(crate) w1_poly: [f64; 5],
}

impl Model {
    /// Builds the constants and argument polynomials for `variant`.
    pub(crate) fn new(variant: Variant) -> Self {
        let rad = ARCSEC_PER_RAD;
        let am = 0.074_801_329;
        let alpha = 0.002_571_881;
        let xa = (2.0 * alpha) / 3.0;
        let dprec = -0.299_65;

        let (
            dw1_0,
            dw2_0,
            dw3_0,
            deart_0,
            dperi,
            dw1_1,
            dgam,
            de,
            deart_1,
            dep,
            dw2_1,
            dw3_1,
            dw1_2,
        ) = match variant {
            Variant::Llr => (
                -0.105_25, 0.168_26, -0.107_60, -0.040_12, -0.048_54, -0.323_11, 0.000_69,
                0.000_05, 0.014_42, 0.002_26, 0.080_17, -0.043_17, -0.037_94,
            ),
            Variant::De405 => (
                -0.070_08, 0.207_94, -0.072_15, -0.000_33, -0.007_49, -0.351_06, 0.000_85,
                -0.000_06, 0.007_32, 0.002_24, 0.080_17, -0.043_17, -0.037_43,
            ),
        };

        let mut w1 = [
            dms(218.0, 18.0, 59.955_71 + dw1_0),
            (1_732_559_343.736_04 + dw1_1) / rad,
            (-6.808_4 + dw1_2) / rad,
            0.660_40e-2 / rad,
            -0.316_90e-4 / rad,
        ];
        let mut w2 = [
            dms(83.0, 21.0, 11.674_75 + dw2_0),
            (14_643_420.317_1 + dw2_1) / rad,
            -38.263_1 / rad,
            -0.450_47e-1 / rad,
            0.213_01e-3 / rad,
        ];
        let mut w3 = [
            dms(125.0, 2.0, 40.398_16 + dw3_0),
            (-6_967_919.538_3 + dw3_1) / rad,
            6.359_0 / rad,
            0.762_50e-2 / rad,
            -0.358_60e-4 / rad,
        ];
        let eart = [
            dms(100.0, 27.0, 59.138_85 + deart_0),
            (129_597_742.293_00 + deart_1) / rad,
            -0.020_200 / rad,
            0.900_00e-5 / rad,
            0.150_00e-6 / rad,
        ];
        let peri = [
            dms(102.0, 56.0, 14.457_66 + dperi),
            1_161.243_42 / rad,
            0.529_265 / rad,
            -0.118_14e-3 / rad,
            0.113_79e-4 / rad,
        ];

        if variant == Variant::De405 {
            w1[3] -= 0.000_188_65 / rad;
            w1[4] -= 0.000_010_24 / rad;
            w2[2] += 0.004_706_02 / rad;
            w2[3] -= 0.000_252_13 / rad;
            w3[2] -= 0.002_610_70 / rad;
            w3[3] -= 0.000_107_12 / rad;
        }

        // `bp(5,2)` column-major: row = constant, columns = perigee/node.
        let bp = [
            [
                0.311_079_095,
                -0.448_239_8e-2,
                -0.110_248_500e-2,
                0.105_606_2e-2,
                0.509_28e-4,
            ],
            [
                -0.103_837_907,
                0.668_287_0e-3,
                -0.129_807_200e-2,
                -0.178_028_0e-3,
                -0.373_42e-4,
            ],
        ];
        let x2 = w2[1] / w1[1];
        let x3 = w3[1] / w1[1];
        let y2 = am * bp[0][0] + xa * bp[0][4];
        let y3 = am * bp[1][0] + xa * bp[1][4];
        let d21 = x2 - y2;
        let d22 = w1[1] * bp[0][1];
        let d23 = w1[1] * bp[0][2];
        let d24 = w1[1] * bp[0][3];
        let d25 = y2 / am;
        let d31 = x3 - y3;
        let d32 = w1[1] * bp[1][1];
        let d33 = w1[1] * bp[1][2];
        let d34 = w1[1] * bp[1][3];
        let d35 = y3 / am;
        let cw2_1 = d21 * dw1_1 + d25 * deart_1 + d22 * dgam + d23 * de + d24 * dep;
        let cw3_1 = d31 * dw1_1 + d35 * deart_1 + d32 * dgam + d33 * de + d34 * dep;
        w2[1] += cw2_1 / rad;
        w3[1] += cw3_1 / rad;

        // Delaunay arguments in the Fortran order D, F, l, l'.
        let mut del = [[0.0_f64; 5]; 4];
        for i in 0..5 {
            del[0][i] = w1[i] - eart[i];
            del[1][i] = w1[i] - w3[i];
            del[2][i] = w1[i] - w2[i];
            del[3][i] = eart[i] - peri[i];
        }
        del[0][0] += PI;

        let planet: [[f64; 2]; 8] = [
            [dms(252.0, 15.0, 3.216_919), 538_101_628.668_88 / rad],
            [dms(181.0, 58.0, 44.758_419), 210_664_136.457_77 / rad],
            [dms(100.0, 27.0, 59.138_850), 129_597_742.293_00 / rad],
            [dms(355.0, 26.0, 3.642_778), 68_905_077.659_36 / rad],
            [dms(34.0, 21.0, 5.379_392), 10_925_660.573_35 / rad],
            [dms(50.0, 4.0, 38.902_495), 4_399_609.336_32 / rad],
            [dms(314.0, 3.0, 4.354_234), 1_542_482.578_45 / rad],
            [dms(304.0, 20.0, 56.808_371), 786_547.897_00 / rad],
        ];

        let mut argument_poly = [[0.0_f64; 5]; ARG_COUNT];
        // Canonical order: D, lp, l, F, Me..Ne, zeta.
        argument_poly[0] = del[0];
        argument_poly[1] = del[3];
        argument_poly[2] = del[2];
        argument_poly[3] = del[1];
        for (planet_index, pair) in planet.iter().enumerate() {
            argument_poly[4 + planet_index] = [pair[0], pair[1], 0.0, 0.0, 0.0];
        }
        argument_poly[12] = [
            w1[0],
            w1[1] + (5_029.096_6 + dprec) / rad,
            w1[2],
            w1[3],
            w1[4],
        ];

        Self {
            argument_poly,
            w1_poly: w1,
        }
    }
}

/// Calibration deltas of the main-problem series for a variant.
///
/// Mirrors the second half of `INITIAL` and `READFILE` of `ELPMPP02.for`:
/// `A_eff = A' + (B1 + dtasm*B5)*(delnp - am*delnu) + B2*delg + B3*dele +
/// B4*delep`, with the distance scale `A' = A - 2*A*delnu/3` folded into the
/// stored amplitude by the converter.
#[derive(Clone, Copy, Debug)]
pub struct Calibration {
    /// `m = n'/ν`.
    pub am: f64,
    /// `dtasm = (2 α)/(3 m)`.
    pub dtasm: f64,
    /// Relative `δν/ν`.
    pub delnu: f64,
    /// `δΓ`, radians.
    pub delg: f64,
    /// `δE`, radians.
    pub dele: f64,
    /// Relative `δn'/ν`.
    pub delnp: f64,
    /// `δe'`, radians.
    pub delep: f64,
}

impl Calibration {
    /// Computes the calibration deltas for `variant` exactly as `INITIAL`.
    #[must_use]
    pub fn new(variant: Variant) -> Self {
        let rad = ARCSEC_PER_RAD;
        let am = 0.074_801_329;
        let model = Model::new(variant);
        let (dw1_1, de, dgam, deart_1, dep) = match variant {
            Variant::Llr => (-0.323_11, 0.000_05, 0.000_69, 0.014_42, 0.002_26),
            Variant::De405 => (-0.351_06, -0.000_06, 0.000_85, 0.007_32, 0.002_24),
        };
        let w1_1 = model.w1_poly[1];
        Self {
            am,
            dtasm: dtasm(),
            delnu: (0.556_04 + dw1_1) / rad / w1_1,
            dele: (0.017_89 + de) / rad,
            delg: (-0.080_66 + dgam) / rad,
            delnp: (-0.064_24 + deart_1) / rad / w1_1,
            delep: (-0.128_79 + dep) / rad,
        }
    }

    /// Applies the `READFILE` correction to a main-problem term.
    ///
    /// `amplitude` is the raw `A` column, `b1..b5` the first five derivative
    /// columns and `distance` selects the ELP3 scale (`-2 A δν / 3`).
    #[must_use]
    pub fn effective_amplitude(&self, amplitude: f64, b: [f64; 5], distance: bool) -> f64 {
        let mut a = amplitude;
        if distance {
            a -= 2.0 * a * self.delnu / 3.0;
        }
        let tgv = b[0] + self.dtasm * b[4];
        a + tgv * (self.delnp - self.am * self.delnu)
            + b[1] * self.delg
            + b[2] * self.dele
            + b[3] * self.delep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_have_distinct_constants() {
        let llr = Model::new(Variant::Llr);
        let de405 = Model::new(Variant::De405);
        assert_ne!(llr.argument_poly[0][0], de405.argument_poly[0][0]);
        assert_eq!(
            llr.argument_poly[12][1],
            llr.w1_poly[1] + (5029.0966 - 0.29965) / ARCSEC_PER_RAD
        );
        // Planetary argument `T` is nominal, independent of the Deart correction.
        assert_eq!(llr.argument_poly[6][0], de405.argument_poly[6][0]);
        assert_eq!(llr.argument_poly[6][1], de405.argument_poly[6][1]);
    }

    #[test]
    fn calibration_deltas_match_fortran_llr() {
        let cal = Calibration::new(Variant::Llr);
        assert!((cal.delnu - 1.344_427_253_736_407_8e-10).abs() < 1e-22);
        assert!((cal.delnp - -2.875_514_780_455_409_8e-11).abs() < 1e-23);
        assert!((cal.delg - -3.877_055_007_832_959e-7).abs() < 1e-19);
        assert!((cal.dele - 8.697_557_439_105_076e-8).abs() < 1e-19);
        assert!((cal.delep - -6.134_347_507_078_958e-7).abs() < 1e-19);
    }
}
