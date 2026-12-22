// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA

//! IAU 2006 precession, frame bias and precession-nutation matrices.
//!
//! Formulas are direct ports of ERFA v2.0.1 `obl06.c:eraObl06`,
//! `pfw06.c:eraPfw06` and `fw2m.c:eraFw2m`. Derivatives with respect to TT
//! days are analytic derivatives of the same polynomials.

use octant_time::{Epoch, Tt};

use crate::consts::{DAS2R, DJC};
use crate::error::FrameError;
use crate::frame::PnModel;
#[cfg(feature = "iau2000a")]
use crate::nutation::nut06a;
use crate::nutation::{Nutation, nut00b};
use crate::rot::Rot3;

/// Mean obliquity of the ecliptic at J2000.0, IAU 2006 (`84381.406` arcsec).
///
/// This is the value used for the ICRS/J2000-to-ecliptic rotation. It differs
/// from the IAU 1976 value `84381.448` arcsec by about 42 mas; the difference
/// is an intentional choice of the IAU 2006 model. Coordinates computed with
/// the older obliquity must be converted explicitly by the caller.
pub const EPS0_J2000: f64 = 84_381.406 * DAS2R;

const OBL06: [f64; 6] = [
    84_381.406,
    -46.836_769,
    -0.000_183_1,
    0.002_003_40,
    -0.000_000_576,
    -0.000_000_043_4,
];

const GAMB: [f64; 6] = [
    -0.052_928,
    10.556_378,
    0.493_204_4,
    -0.000_312_38,
    -0.000_002_788,
    0.000_000_026_0,
];

const PHIB: [f64; 6] = [
    84_381.412_819,
    -46.811_016,
    0.051_126_8,
    0.000_532_89,
    -0.000_000_440,
    -0.000_000_017_6,
];

const PSIB: [f64; 6] = [
    -0.041_775,
    5_038.481_484,
    1.558_417_5,
    -0.000_185_22,
    -0.000_026_452,
    -0.000_000_014_8,
];

/// Evaluates a degree-5 polynomial in arcseconds using Horner's scheme.
fn poly5(coefficients: [f64; 6], t: f64) -> f64 {
    coefficients[0]
        + t * (coefficients[1]
            + t * (coefficients[2]
                + t * (coefficients[3] + t * (coefficients[4] + t * coefficients[5]))))
}

/// Derivative of a degree-5 polynomial in arcseconds per century.
fn poly5_derivative(coefficients: [f64; 6], t: f64) -> f64 {
    coefficients[1]
        + t * (2.0 * coefficients[2]
            + t * (3.0 * coefficients[3]
                + t * (4.0 * coefficients[4] + t * (5.0 * coefficients[5]))))
}

/// Mean obliquity of the ecliptic, IAU 2006 (`eraObl06`), in radians.
#[must_use]
pub fn obl06(tt: Epoch<Tt>) -> f64 {
    poly5(OBL06, tt.julian_centuries()) * DAS2R
}

/// Derivative of [`obl06`] in radians per TT day.
#[must_use]
pub fn obl06_rate_per_day(tt: Epoch<Tt>) -> f64 {
    poly5_derivative(OBL06, tt.julian_centuries()) * DAS2R / DJC
}

/// Fukushima-Williams bias-precession angles and their TT-day rates.
///
/// All angles are in radians; the `_d` derivatives are radians per TT day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fw06 {
    /// γ̄ (`gamma_bar`) angle.
    pub gamb: f64,
    /// φ̄ (`phi_bar`) angle.
    pub phib: f64,
    /// ψ̄ (`psi_bar`) angle.
    pub psib: f64,
    /// ε_A (`epsilon_A`) mean obliquity.
    pub epsa: f64,
    /// Derivative of [`Fw06::gamb`] per TT day.
    pub gamb_d: f64,
    /// Derivative of [`Fw06::phib`] per TT day.
    pub phib_d: f64,
    /// Derivative of [`Fw06::psib`] per TT day.
    pub psib_d: f64,
    /// Derivative of [`Fw06::epsa`] per TT day.
    pub epsa_d: f64,
}

/// IAU 2006 Fukushima-Williams precession angles (`eraPfw06`).
///
/// The returned angles include the frame bias; adding the nutation
/// corrections of [`Nutation`] and forming [`fw2m`] gives the combined
/// bias-precession-nutation matrix.
#[must_use]
pub fn pfw06(tt: Epoch<Tt>) -> Fw06 {
    let t = tt.julian_centuries();
    let rate = |coefficients: [f64; 6]| poly5_derivative(coefficients, t) * DAS2R / DJC;
    Fw06 {
        gamb: poly5(GAMB, t) * DAS2R,
        phib: poly5(PHIB, t) * DAS2R,
        psib: poly5(PSIB, t) * DAS2R,
        epsa: poly5(OBL06, t) * DAS2R,
        gamb_d: rate(GAMB),
        phib_d: rate(PHIB),
        psib_d: rate(PSIB),
        epsa_d: rate(OBL06),
    }
}

/// Forms the Fukushima-Williams rotation matrix and its TT-day derivative.
///
/// The matrix is `Rx(-eps) Rz(-psi) Rx(phib) Rz(gamb)`, where
/// `psi = fw.psib + nut.dpsi` and `eps = fw.epsa + nut.deps`, matching
/// `eraFw2m`. The rates are the analytic derivatives of the same product.
#[must_use]
pub fn fw2m(fw: &Fw06, nut: &Nutation) -> Rot3 {
    let psi = fw.psib + nut.dpsi;
    let psi_d = fw.psib_d + nut.dpsi_d;
    let eps = fw.epsa + nut.deps;
    let eps_d = fw.epsa_d + nut.deps_d;
    Rot3::rz(fw.gamb, fw.gamb_d)
        .then(Rot3::rx(fw.phib, fw.phib_d))
        .then(Rot3::rz(-psi, -psi_d))
        .then(Rot3::rx(-eps, -eps_d))
}

/// Frame bias matrix `B` (ICRS/GCRS to the J2000 mean equator and equinox).
///
/// This is `eraFw2m` evaluated with the IAU 2006 angles at J2000.0. The matrix
/// is constant, so its derivative is zero.
#[must_use]
pub fn frame_bias() -> Rot3 {
    let fw = pfw06(Epoch::<Tt>::J2000);
    let constant = Fw06 {
        gamb: fw.gamb,
        phib: fw.phib,
        psib: fw.psib,
        epsa: fw.epsa,
        gamb_d: 0.0,
        phib_d: 0.0,
        psib_d: 0.0,
        epsa_d: 0.0,
    };
    fw2m(&constant, &Nutation::ZERO)
}

/// Bias-precession matrix `B·P` (GCRS to mean equator and equinox of date).
///
/// This is the IAU 2006 P03 matrix `eraPmat06`, with analytic TT-day rates.
#[must_use]
pub fn precession_bias(tt: Epoch<Tt>) -> Rot3 {
    fw2m(&pfw06(tt), &Nutation::ZERO)
}

/// Bias-precession-nutation matrix (GCRS to true equator and equinox of date).
///
/// For [`PnModel::Iau2006_2000B`] this combines IAU 2006 precession
/// (`eraPfw06`) with IAU 2000B nutation (`eraNut00b`). It is intentionally
/// **not** ERFA `eraPnm00b`, which uses IAU 2000 precession.
///
/// For [`PnModel::Iau2006_2000A`] (feature `iau2000a`) this combines IAU 2006
/// precession (`eraPfw06`) with IAU 2006/2000A nutation (`eraNut06a`) through
/// `eraFw2m`; it matches ERFA `eraPnm06a`, including analytic TT-day
/// derivatives of the 2000A nutation series.
///
/// # Errors
///
/// Returns [`FrameError::ModelUnavailable`] for [`PnModel::Iau2006_2000A`]
/// when the `iau2000a` feature is disabled (the 2000A tables are not compiled).
#[must_use = "this function returns a Result"]
pub fn pnm(tt: Epoch<Tt>, model: PnModel) -> Result<Rot3, FrameError> {
    match model {
        PnModel::Iau2006_2000B => Ok(fw2m(&pfw06(tt), &nut00b(tt))),
        PnModel::Iau2006_2000A => {
            #[cfg(feature = "iau2000a")]
            {
                Ok(fw2m(&pfw06(tt), &nut06a(tt)))
            }
            #[cfg(not(feature = "iau2000a"))]
            {
                Err(FrameError::ModelUnavailable)
            }
        }
    }
}
