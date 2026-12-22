// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA

//! IAU 2000B and IAU 2000A/2006 nutation models.
//!
//! `nut00b` is always compiled. `nut00a` and `nut06a` are available with the
//! `iau2000a` feature and use the generated `tables_2000a` tables.

use octant_time::{Epoch, Tt};

use crate::consts::{D2PI, DAS2R, DJC, TURNAS};
#[cfg(feature = "iau2000a")]
use crate::fund_args::{
    fae03, faf03, faju03, fal03, fama03, fame03, faom03, fapa03, fasa03, faur03, fave03,
};
use crate::math_bridge::{fmod, sin_cos};
use crate::tables::{NUT00B_DEPLAN, NUT00B_DPPLAN, NUT00B_TERMS};
#[cfg(feature = "iau2000a")]
use crate::tables_2000a::{NUT00A_PLANET_TERMS, NUT00A_TERMS};

/// Nutation in longitude and obliquity, with TT-day derivatives.
///
/// Angles are in radians; derivatives are radians per TT day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nutation {
    /// Nutation in longitude `Δψ`.
    pub dpsi: f64,
    /// Nutation in obliquity `Δε`.
    pub deps: f64,
    /// Derivative of [`Nutation::dpsi`] per TT day.
    pub dpsi_d: f64,
    /// Derivative of [`Nutation::deps`] per TT day.
    pub deps_d: f64,
}

impl Nutation {
    /// Zero nutation and zero derivatives.
    pub const ZERO: Self = Self {
        dpsi: 0.0,
        deps: 0.0,
        dpsi_d: 0.0,
        deps_d: 0.0,
    };
}

/// IAU 2000B nutation (`eraNut00b`), 77 luni-solar terms plus the fixed
/// planetary offset.
///
/// The summation order and fundamental-argument formulas follow ERFA v2.0.1
/// `nut00b.c`. The derivatives are analytic derivatives of the series with
/// respect to TT days.
#[must_use]
pub fn nut00b(tt: Epoch<Tt>) -> Nutation {
    let t = tt.julian_centuries();

    let el = fmod(485_868.249_036 + 1_717_915_923.217_8 * t, TURNAS) * DAS2R;
    let elp = fmod(1_287_104.793_05 + 129_596_581.048_1 * t, TURNAS) * DAS2R;
    let f = fmod(335_779.526_232 + 1_739_527_262.847_8 * t, TURNAS) * DAS2R;
    let d = fmod(1_072_260.703_69 + 1_602_961_601.209_0 * t, TURNAS) * DAS2R;
    let om = fmod(450_160.398_036 - 6_962_890.543_1 * t, TURNAS) * DAS2R;

    // Derivatives of the fundamental arguments with respect to Julian
    // centuries. Taking the derivative of a wrapped linear angle only uses
    // the linear coefficient.
    let el_t = 1_717_915_923.217_8 * DAS2R;
    let elp_t = 129_596_581.048_1 * DAS2R;
    let f_t = 1_739_527_262.847_8 * DAS2R;
    let d_t = 1_602_961_601.209_0 * DAS2R;
    let om_t = -6_962_890.543_1 * DAS2R;

    let mut dp = 0.0;
    let mut de = 0.0;
    let mut dp_d = 0.0;
    let mut de_d = 0.0;

    for term in NUT00B_TERMS.iter().rev() {
        let nl = f64::from(term.nl);
        let nlp = f64::from(term.nlp);
        let nf = f64::from(term.nf);
        let nd = f64::from(term.nd);
        let nom = f64::from(term.nom);

        let arg = fmod(nl * el + nlp * elp + nf * f + nd * d + nom * om, D2PI);
        let arg_d = nl * el_t + nlp * elp_t + nf * f_t + nd * d_t + nom * om_t;
        let (sarg, carg) = sin_cos(arg);

        let ps = term.ps + term.pst * t;
        let ec = term.ec + term.ect * t;

        dp += ps * sarg + term.pc * carg;
        de += ec * carg + term.es * sarg;

        dp_d += term.pst * sarg + (ps * carg - term.pc * sarg) * arg_d;
        de_d += term.ect * carg + (term.es * carg - ec * sarg) * arg_d;
    }

    let u2r = DAS2R / 1e7;

    Nutation {
        dpsi: dp * u2r + NUT00B_DPPLAN,
        deps: de * u2r + NUT00B_DEPLAN,
        dpsi_d: dp_d * u2r / DJC,
        deps_d: de_d * u2r / DJC,
    }
}

/// IAU 2000A nutation (`eraNut00a`), 678 luni-solar and 687 planetary terms.
///
/// The fundamental arguments, term order and conversion from 0.1
/// microarcseconds to radians follow ERFA v2.0.1 `nut00a.c`. The planetary
/// part uses the MHB2000 arguments and the IERS 2003 planetary mean
/// longitudes employed by ERFA. Derivatives are analytic derivatives of both
/// series with respect to TT days.
#[cfg(feature = "iau2000a")]
#[must_use]
pub fn nut00a(tt: Epoch<Tt>) -> Nutation {
    let t = tt.julian_centuries();

    // Luni-solar Delaunay arguments as evaluated by ERFA eraNut00a: l, F and
    // Om come from the IERS 2003 fundamental-argument functions; l' and D use
    // the MHB2000 truncated polynomials.
    let el = fal03(t);
    let elp = fmod(
        1_287_104.793_05
            + t * (129_596_581.048_1 + t * (-0.553_2 + t * (0.000_136 + t * (-0.000_011_49)))),
        TURNAS,
    ) * DAS2R;
    let f = faf03(t);
    let d = fmod(
        1_072_260.703_69
            + t * (1_602_961_601.209_0 + t * (-6.370_6 + t * (0.006_593 + t * (-0.000_031_69)))),
        TURNAS,
    ) * DAS2R;
    let om = faom03(t);

    // Derivatives of the unwrapped arguments with respect to Julian
    // centuries; wrapping modulo TURNAS does not change the derivative.
    let el_t = (1_717_915_923.217_8
        + t * (2.0 * 31.879_2 + t * (3.0 * 0.051_635 + t * (4.0 * (-0.000_244_70)))))
        * DAS2R;
    let elp_t = (129_596_581.048_1
        + t * (2.0 * (-0.553_2) + t * (3.0 * 0.000_136 + t * (4.0 * (-0.000_011_49)))))
        * DAS2R;
    let f_t = (1_739_527_262.847_8
        + t * (2.0 * (-12.751_2) + t * (3.0 * (-0.001_037) + t * (4.0 * 0.000_004_17))))
        * DAS2R;
    let d_t = (1_602_961_601.209_0
        + t * (2.0 * (-6.370_6) + t * (3.0 * 0.006_593 + t * (4.0 * (-0.000_031_69)))))
        * DAS2R;
    let om_t = (-6_962_890.543_1
        + t * (2.0 * 7.472_2 + t * (3.0 * 0.007_702 + t * (4.0 * (-0.000_059_39)))))
        * DAS2R;

    let mut dp = 0.0;
    let mut de = 0.0;
    let mut dp_t = 0.0;
    let mut de_t = 0.0;

    for term in NUT00A_TERMS.iter().rev() {
        let nl = f64::from(term.nl);
        let nlp = f64::from(term.nlp);
        let nf = f64::from(term.nf);
        let nd = f64::from(term.nd);
        let nom = f64::from(term.nom);

        let arg = fmod(nl * el + nlp * elp + nf * f + nd * d + nom * om, D2PI);
        let arg_t = nl * el_t + nlp * elp_t + nf * f_t + nd * d_t + nom * om_t;
        let (sarg, carg) = sin_cos(arg);

        let sp = term.sp + term.spt * t;
        let ce = term.ce + term.cet * t;

        dp += sp * sarg + term.cp * carg;
        de += ce * carg + term.se * sarg;

        dp_t += term.spt * sarg + (sp * carg - term.cp * sarg) * arg_t;
        de_t += term.cet * carg + (term.se * carg - ce * sarg) * arg_t;
    }

    // Planetary arguments: MHB2000 lunar/solar arguments, IERS 2003
    // planetary mean longitudes, and the MHB2000 Neptune longitude.
    let al = fmod(2.355_555_98 + 8_328.691_426_955_4 * t, D2PI);
    let af = fmod(1.627_905_234 + 8_433.466_158_131 * t, D2PI);
    let ad = fmod(5.198_466_741 + 7_771.377_146_812_1 * t, D2PI);
    let aom = fmod(2.182_439_20 - 33.757_045 * t, D2PI);
    let apa = fapa03(t);
    let alme = fame03(t);
    let alve = fave03(t);
    let alea = fae03(t);
    let alma = fama03(t);
    let alju = faju03(t);
    let alsa = fasa03(t);
    let alur = faur03(t);
    let alne = fmod(5.321_159_000 + 3.812_777_400_0 * t, D2PI);

    let al_t = 8_328.691_426_955_4;
    let af_t = 8_433.466_158_131;
    let ad_t = 7_771.377_146_812_1;
    let aom_t = -33.757_045;
    let apa_t = 0.024_381_750 + 2.0 * 0.000_005_386_91 * t;
    let alme_t = 2_608.790_314_157_4;
    let alve_t = 1_021.328_554_621_1;
    let alea_t = 628.307_584_999_1;
    let alma_t = 334.061_242_670_0;
    let alju_t = 52.969_096_264_1;
    let alsa_t = 21.329_910_496_0;
    let alur_t = 7.478_159_856_7;
    let alne_t = 3.812_777_400_0;

    let mut dp_pl = 0.0;
    let mut de_pl = 0.0;
    let mut dp_pl_t = 0.0;
    let mut de_pl_t = 0.0;

    for term in NUT00A_PLANET_TERMS.iter().rev() {
        let arg = fmod(
            f64::from(term.nl) * al
                + f64::from(term.nf) * af
                + f64::from(term.nd) * ad
                + f64::from(term.nom) * aom
                + f64::from(term.nme) * alme
                + f64::from(term.nve) * alve
                + f64::from(term.nea) * alea
                + f64::from(term.nma) * alma
                + f64::from(term.nju) * alju
                + f64::from(term.nsa) * alsa
                + f64::from(term.nur) * alur
                + f64::from(term.nne) * alne
                + f64::from(term.npa) * apa,
            D2PI,
        );
        let arg_t = f64::from(term.nl) * al_t
            + f64::from(term.nf) * af_t
            + f64::from(term.nd) * ad_t
            + f64::from(term.nom) * aom_t
            + f64::from(term.nme) * alme_t
            + f64::from(term.nve) * alve_t
            + f64::from(term.nea) * alea_t
            + f64::from(term.nma) * alma_t
            + f64::from(term.nju) * alju_t
            + f64::from(term.nsa) * alsa_t
            + f64::from(term.nur) * alur_t
            + f64::from(term.nne) * alne_t
            + f64::from(term.npa) * apa_t;
        let (sarg, carg) = sin_cos(arg);

        let sp = f64::from(term.sp);
        let cp = f64::from(term.cp);
        let se = f64::from(term.se);
        let ce = f64::from(term.ce);

        dp_pl += sp * sarg + cp * carg;
        de_pl += se * sarg + ce * carg;

        dp_pl_t += (sp * carg - cp * sarg) * arg_t;
        de_pl_t += (se * carg - ce * sarg) * arg_t;
    }

    // Convert from 0.1 microarcseconds to radians, mirroring ERFA's separate
    // luni-solar and planetary scaling before the final addition.
    let u2r = DAS2R / 1e7;
    Nutation {
        dpsi: dp * u2r + dp_pl * u2r,
        deps: de * u2r + de_pl * u2r,
        dpsi_d: (dp_t * u2r + dp_pl_t * u2r) / DJC,
        deps_d: (de_t * u2r + de_pl_t * u2r) / DJC,
    }
}

/// IAU 2006/2000A nutation (`eraNut06a`): IAU 2000A with the P03 adjustments.
///
/// This applies `dpsi = nut00a.dpsi + nut00a.dpsi * (0.4697e-6 + fj2)` and
/// `deps = nut00a.deps + nut00a.deps * fj2`, where `fj2 = -2.7774e-6 * t`
/// and `t` is in Julian centuries of TT from J2000.0, exactly as in ERFA
/// v2.0.1 `nut06a.c`. The derivatives include the derivative of `fj2`.
#[cfg(feature = "iau2000a")]
#[must_use]
pub fn nut06a(tt: Epoch<Tt>) -> Nutation {
    let t = tt.julian_centuries();
    let fj2 = -2.777_4e-6 * t;
    let fj2_d = -2.777_4e-6 / DJC;
    let base = nut00a(tt);
    let psi_factor = 0.469_7e-6 + fj2;
    Nutation {
        dpsi: base.dpsi + base.dpsi * psi_factor,
        deps: base.deps + base.deps * fj2,
        dpsi_d: base.dpsi_d * (1.0 + psi_factor) + base.dpsi * fj2_d,
        deps_d: base.deps_d * (1.0 + fj2) + base.deps * fj2_d,
    }
}
