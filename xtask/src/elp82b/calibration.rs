//! ELP2000-82B main-problem calibration.
//!
//! The main problem amplitudes in ELP1–ELP3 are published for the constants
//! of section 6 of the official notice; the DE200/LE200 fit of section 7 adds
//! small corrections. The reference Fortran (`elp82b_1`, `elp82b_2`) computes
//!
//! ```text
//! tgv = B1 + dtasm * B5
//! A_eff = A - [2A/3] * delta_nu
//!           + tgv * (delta_np - am * delta_nu)
//!           + B2 * delta_gamma + B3 * delta_e + B4 * delta_ep
//! ```
//!
//! where `[2A/3]` is present for the distance file ELP3 only. The notice's
//! Table G names the derivative columns unambiguously:
//!
//! - `B1 = dA/dm`, `B2 = dA/dGamma`, `B3 = dA/dE`,
//! - `B4 = dA/de'`, `B5 = dA/dalpha`, `B6 = dA/dmu` (unused).
//!
//! The container stores the raw `A` and five partial derivatives with respect
//! to the calibration parameter deviations
//! `(DELNU, DELNP, DELG, DELE, DELEP)`, so an evaluator reproduces
//! `A_eff = A + sum partials[k] * delta[k]`.
//!
//! **Important:** the "golden" examples `22639.55 -> 22639.38868` and
//! `385000.52719 -> 385000.518662` that circulated with the earlier research
//! notes apply the *gamma* correction to the `E` derivative (`B3 * DELG`).
//! That contradicts the notice (Table G) and the reference Fortran. The
//! correct official values are `22639.585779999783` and
//! `385000.5289868033`; they reproduce the official check values of the
//! notice's Table H to better than `1e-5 km` (see the reference test).
//!
//! **ELP3 distance scale:** the reference Fortran applies
//! `coef(1) -= 2*coef(1)*delnu/3` to *every* term of the distance file, not only
//! to the constant term. The stored partials for ELP3 already include it in
//! `partials[0]`, so `effective_amplitude` must be called with `distance = true`
//! for any ELP3 term. For `-20905.32206` with multipliers `0 0 1 0` this is the
//! difference between the official `-20905.355043243278` (printed by the
//! instrumented reference) and `-20905.35504771612`, which omits the scale.

use std::f64::consts::PI;

/// Ratio of the mean motions, `n' / nu`.
pub const AM: f64 = 0.074_801_329_518;
/// Ratio of the semi-major axes, `a0 / a'`.
pub const ALPHA: f64 = 0.002_571_881_335;
/// `dtasm = 2 * alpha / (3 * am)`.
pub const DTASM: f64 = 2.0 * ALPHA / (3.0 * AM);
/// Arcseconds per radian used by the reference Fortran (`648000/pi`).
pub const ARCSEC_PER_RAD: f64 = 648_000.0 / PI;
/// Mean motion of the Moon in arcseconds per Julian century (W1 rate).
pub const NU_RATE_ARCSEC: f64 = 1_732_559_343.736_04;
/// Degrees to radians.
pub const DEG: f64 = PI / 180.0;

/// Correction to the lunar mean motion ratio, `delta nu / nu`.
pub const DELNU: f64 = 0.55604 / ARCSEC_PER_RAD / (NU_RATE_ARCSEC / ARCSEC_PER_RAD);
/// Correction to the Earth-Moon barycentre mean motion ratio, `delta n' / nu`.
pub const DELNP: f64 = -0.06424 / ARCSEC_PER_RAD / (NU_RATE_ARCSEC / ARCSEC_PER_RAD);
/// Correction to the `Gamma` constant, in radians.
pub const DELG: f64 = -0.08066 / ARCSEC_PER_RAD;
/// Correction to the `E` constant, in radians.
pub const DELE: f64 = 0.01789 / ARCSEC_PER_RAD;
/// Correction to the `e'` constant, in radians.
pub const DELEP: f64 = -0.12879 / ARCSEC_PER_RAD;

/// Calibration parameter ids, in partial-derivative order.
pub const PARAM_IDS: [u8; 5] = [0, 1, 2, 3, 4];
/// Calibration parameter names, in partial-derivative order.
pub const PARAM_NAMES: [&str; 5] = ["DELNU", "DELNP", "DELG", "DELE", "DELEP"];
/// Calibration deviations, in partial-derivative order.
#[cfg(test)]
pub const DELTAS: [f64; 5] = [DELNU, DELNP, DELG, DELE, DELEP];

/// Computes the five partial derivatives of the effective amplitude.
///
/// `coefs` are the six raw derivative columns `B1..B6` in file order; `raw_a`
/// is the published amplitude, and `distance` selects the ELP3 scale term.
/// The returned array is ordered `DELNU, DELNP, DELG, DELE, DELEP` and matches
/// [`PARAM_IDS`].
pub fn partials(coefs: &[f64], raw_a: f64, distance: bool) -> [f64; 5] {
    debug_assert_eq!(coefs.len(), 6);
    let tgv = coefs[0] + DTASM * coefs[4];
    let scale = if distance { 2.0 * raw_a / 3.0 } else { 0.0 };
    [-AM * tgv - scale, tgv, coefs[1], coefs[2], coefs[3]]
}

/// Evaluates the official effective amplitude directly from the raw columns.
///
/// This mirrors the reference Fortran operation order and is used by tests and
/// manifest spot checks; the container itself stores [`partials`] instead.
#[cfg(test)]
pub fn effective_amplitude(coefs: &[f64], raw_a: f64, distance: bool) -> f64 {
    debug_assert_eq!(coefs.len(), 6);
    let tgv = coefs[0] + DTASM * coefs[4];
    let mut value = raw_a;
    if distance {
        value -= 2.0 * raw_a * DELNU / 3.0;
    }
    value + tgv * (DELNP - AM * DELNU) + coefs[1] * DELG + coefs[2] * DELE + coefs[3] * DELEP
}

/// Reconstructs `A_eff` from the stored raw amplitude and partials.
#[cfg(test)]
pub fn from_partials(raw_a: f64, partials: &[f64; 5]) -> f64 {
    let mut value = raw_a;
    for (partial, delta) in partials.iter().zip(DELTAS) {
        value += partial * delta;
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(left: f64, right: f64, tolerance: f64) -> bool {
        (left - right).abs() <= tolerance
    }

    #[test]
    fn official_main_problem_amplitudes() {
        // ELP1, `0 0 1 0`: the equation of centre.
        let coefs = [0.0, 0.0, 412_529.61, 0.0, 0.0, 0.0];
        let effective = effective_amplitude(&coefs, 22_639.55, false);
        assert!(close(effective, 22_639.585_779_999_783, 1e-9));
        let computed = partials(&coefs, 22_639.55, false);
        assert!(close(from_partials(22_639.55, &computed), effective, 1e-9));

        // ELP3, `0 0 0 0`: the mean distance.
        let coefs = [-7_992.63, -11.06, 21_578.08, -4.53, 11.39, -0.06];
        let effective = effective_amplitude(&coefs, 385_000.527_19, true);
        assert!(close(effective, 385_000.528_986_803_3, 1e-9));
        let computed = partials(&coefs, 385_000.527_19, true);
        assert!(close(
            from_partials(385_000.527_19, &computed),
            effective,
            1e-9
        ));

        // ELP3, `0 0 1 0`: a large distance harmonic. `distance = true` because
        // the reference Fortran applies the ELP3 scale to every term.
        let coefs = [6_888.23, -35.83, -380_331.74, 22.31, 1.77, 0.0];
        let effective = effective_amplitude(&coefs, -20_905.322_06, true);
        assert!(close(effective, -20_905.355_043_243_28, 1e-9));
        let computed = partials(&coefs, -20_905.322_06, true);
        assert!(close(
            from_partials(-20_905.322_06, &computed),
            effective,
            1e-9
        ));
        // Dropping the distance scale shifts the amplitude by 2A*delnu/3 and is
        // the mistake this regression test guards against.
        let unscaled = effective_amplitude(&coefs, -20_905.322_06, false);
        assert!(close(unscaled, -20_905.355_047_716_12, 1e-9));
        assert!((effective - unscaled).abs() > 1e-6);
    }

    #[test]
    fn partials_have_the_notice_semantics() {
        let coefs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let computed = partials(&coefs, 100.0, true);
        let tgv = 1.0 + DTASM * 5.0;
        assert!(close(computed[0], -AM * tgv - 200.0 / 3.0, 1e-15));
        assert!(close(computed[1], tgv, 1e-15));
        assert_eq!(computed[2], 2.0);
        assert_eq!(computed[3], 3.0);
        assert_eq!(computed[4], 4.0);
    }
}
