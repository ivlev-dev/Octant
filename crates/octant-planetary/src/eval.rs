//! Elliptic elements and the reference `ELLXYZ` conversion.
//!
//! `ELLXYZ` is a port of `VSOP2013.f`: the same operation order, the same
//! complex-arithmetic Kepler iteration, with a bounded iteration count (40) and
//! a guard for the degenerate `1 - e·cos(...) = 0` case the Fortran would
//! divide by. A failure returns `None`, which the caller turns into
//! [`crate::EvalError::Degenerate`] instead of a silent `NaN`.

use octant_core::{Cartesian, State};

use crate::sincos::{atan2, hypot, powf, sqrt};
use crate::theory::Theory;

/// One full turn (rad).
pub const TAU: f64 = core::f64::consts::TAU;

/// Elliptic elements `a, l, k, h, q, p`.
///
/// `a` is in au, `l` in radians, and `k, h, q, p` are dimensionless:
/// `k = e·cos ϖ`, `h = e·sin ϖ`, `q = sin(i/2)·cos Ω`, `p = sin(i/2)·sin Ω`.
pub type Elements = [f64; 6];

/// Heliocentric ecliptic-J2000 state in au and au/day.
pub type PlanetaryState = State<Cartesian>;

/// Normalises an angle into `[0, 2π)`.
#[inline]
#[must_use]
pub fn normalise(angle: f64) -> f64 {
    let mut value = angle % TAU;
    if value < 0.0 {
        value += TAU;
    }
    value
}

/// Converts elliptic elements to a rectangular state (`ELLXYZ`).
#[must_use]
pub(crate) fn ellxyz(element: &Elements, rgm: f64) -> Option<PlanetaryState> {
    let [xa, xl, xk, xh, xq, xp] = *element;

    let xfi = sqrt(1.0 - xk * xk - xh * xh);
    let xki = sqrt(1.0 - xq * xq - xp * xp);
    if !(xfi.is_finite() && xki.is_finite()) || xfi == 0.0 || xki == 0.0 {
        return None;
    }
    let u = 1.0 / (1.0 + xfi);
    let ex = hypot(xk, xh);
    let ex2 = ex * ex;
    let ex3 = ex2 * ex;
    let gl = xl % TAU;
    let gm = gl - atan2(xh, xk);
    let mut e = gl
        + (ex - 0.125 * ex3) * crate::sincos::platform_sin_cos(gm).0
        + 0.5 * ex2 * crate::sincos::platform_sin_cos(2.0 * gm).0
        + 0.375 * ex3 * crate::sincos::platform_sin_cos(3.0 * gm).0;

    // The values of the *last* iteration, before its update: the Fortran leaves
    // the loop on `|dl| < 1e-15` and then uses `zteta`, `z3` and `rsa` as they
    // were.
    let mut state = (1.0_f64, 0.0_f64, 0.0_f64, 1.0_f64);
    let mut converged = false;
    for _ in 0..40 {
        let (sin_e, cos_e) = crate::sincos::platform_sin_cos(e);
        let z3_re = xk * cos_e + xh * sin_e;
        let z3_im = xk * sin_e - xh * cos_e;
        let delta = gl - e + z3_im;
        let rsa = 1.0 - z3_re;
        if rsa == 0.0 {
            return None;
        }
        e += delta / rsa;
        state = (cos_e, sin_e, z3_im, rsa);
        if delta.abs() < 1e-15 {
            converged = true;
            break;
        }
    }
    if !converged {
        return None;
    }
    let (cos_e, sin_e, z3_im, rsa) = state;

    // z2 = (imag(z1), -real(z1)) with z1 = u * z * imag(z3), z = (xk, xh).
    let z2_re = u * z3_im * xh;
    let z2_im = -(u * z3_im * xk);
    let xcw = (-xk + cos_e + z2_re) / rsa;
    let xsw = (-xh + sin_e + z2_im) / rsa;

    let xm = xp * xcw - xq * xsw;
    let xr = xa * rsa;

    let x = xr * (xcw - 2.0 * xp * xm);
    let y = xr * (xsw + 2.0 * xq * xm);
    let z = -2.0 * xr * xki * xm;

    let xms = xa * (xh + xsw) / xfi;
    let xmc = xa * (xk + xcw) / xfi;
    let xn = rgm / powf(xa, 1.5);

    let vx = xn * ((2.0 * xp * xp - 1.0) * xms + 2.0 * xp * xq * xmc);
    let vy = xn * ((1.0 - 2.0 * xq * xq) * xmc - 2.0 * xp * xq * xms);
    let vz = 2.0 * xn * xki * (xp * xms + xq * xmc);

    if [x, y, z, vx, vy, vz].iter().all(|value| value.is_finite()) {
        Some(State::new(
            Cartesian::new(x, y, z),
            Cartesian::new(vx, vy, vz),
        ))
    } else {
        None
    }
}

/// Rotates an ecliptic-J2000 vector into the ICRF frame of the reference code.
///
/// The matrix is `R3(-φ)·R1(ε)` with the obliquity and pole offset of the
/// theory; it is the one the official `.ctl` files were produced with.
#[must_use]
pub(crate) fn to_icrf(vector: [f64; 3], theory: Theory) -> [f64; 3] {
    let eps = theory.obliquity_deg().to_radians();
    let phi = (theory.pole_offset_arcsec() / 3600.0).to_radians();
    // `sin_cos` returns (sin, cos).
    let (sin_eps, cos_eps) = crate::sincos::platform_sin_cos(eps);
    let (sin_phi, cos_phi) = crate::sincos::platform_sin_cos(phi);
    [
        cos_phi * vector[0] - sin_phi * cos_eps * vector[1] + sin_phi * sin_eps * vector[2],
        sin_phi * vector[0] + cos_phi * cos_eps * vector[1] - cos_phi * sin_eps * vector[2],
        sin_eps * vector[1] + cos_eps * vector[2],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theory::Body;

    fn pluto_at_j2000() -> Elements {
        // VSOP2013 Pluto at JD 2451545.0 (from `VSOP2013.ctl`).
        [
            39.422_721_915_9,
            1.391_026_096_1,
            -0.177_750_842_3,
            -0.175_166_170_9,
            -0.051_590_660_3,
            0.140_092_456_5,
        ]
    }

    #[test]
    fn ellxyz_matches_the_reference_state() {
        let rgm = Body::Pluto.rgm(Theory::Vsop2013);
        let state = ellxyz(&pluto_at_j2000(), rgm).expect("converges");
        let expected = [17.621_294_408_8, 43.656_798_338_7, -9.771_543_595_5];
        let actual = [state.position.x, state.position.y, state.position.z];
        for (index, (value, reference)) in actual.iter().zip(expected.iter()).enumerate() {
            assert!(
                (value - reference).abs() < 5e-9,
                "component {index}: {value} vs {reference}"
            );
        }
    }

    #[test]
    fn degenerate_elements_are_rejected() {
        let mut element = pluto_at_j2000();
        element[4] = 0.9;
        element[5] = 0.9;
        assert!(ellxyz(&element, 0.01).is_none());
    }

    #[test]
    fn icrf_rotation_maps_the_pole() {
        let pole = to_icrf([0.0, 0.0, 1.0], Theory::Vsop2013);
        let eps = Theory::Vsop2013.obliquity_deg().to_radians();
        assert!((pole[1] + eps.sin()).abs() < 1e-12);
        assert!((pole[2] - eps.cos()).abs() < 1e-12);
    }

    #[test]
    fn normalise_wraps() {
        assert!((normalise(-0.5) - (TAU - 0.5)).abs() < 1e-15);
        assert!((normalise(TAU + 0.25) - 0.25).abs() < 1e-15);
    }
}
