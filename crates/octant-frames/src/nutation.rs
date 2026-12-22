// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA

//! IAU 2000B nutation model (`eraNut00b`).

use octant_time::{Epoch, Tt};

use crate::consts::{D2PI, DAS2R, DJC, TURNAS};
use crate::math_bridge::{fmod, sin_cos};
use crate::tables::{NUT00B_DEPLAN, NUT00B_DPPLAN, NUT00B_TERMS};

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
