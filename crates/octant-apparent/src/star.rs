// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA

//! Star proper motion, space motion and apparent-place chain.
//!
//! Direct ports of ERFA v2.0.1 `pmpx.c:eraPmpx`, `starpv.c:eraStarpv`,
//! `starpm.c:eraStarpm` and `pmsafe.c:eraPmsafe`, plus the `eraAtciq`-style
//! stellar apparent-place composition. All trigonometry and square roots use
//! the deterministic `octant_time::__math` kernels.

use octant_frames::{PnModel, gcrs_to_cirs};
use octant_stars::Star;
use octant_time::__math::{atan2, sin_cos, sqrt};
use octant_time::{D2PI, Epoch, Tdb};

use crate::error::ApparentError;
use crate::observer::ObserverState;
use crate::relativity::{ab, cross, dot, finite3, ldsun, norm};
use crate::step::{ApparentPlace, AstrometricPlace};

/// Julian days per year (`ERFA_DJY`).
const DJY: f64 = 365.25;
/// Seconds per day (`ERFA_DAYSEC`).
const DAYSEC: f64 = 86_400.0;
/// Days per Julian millennium (`ERFA_DJM`).
const DJM: f64 = 365_250.0;
/// Astronomical unit in metres (`ERFA_DAU`).
const DAU_M: f64 = 149_597_870.7e3;
/// Speed of light in m/s (`ERFA_CMPS`).
const CMPS: f64 = 299_792_458.0;
/// Arcseconds per radian (`ERFA_DR2AS`).
const DR2AS: f64 = 206_264.806_247_096_36;
/// Arcseconds to radians (`ERFA_DAS2R`).
const DAS2R: f64 = octant_time::DAS2R;
/// Speed of light in AU/day (`ERFA_DC`).
const DC: f64 = crate::state::C_AU_PER_DAY;
/// Light time for one AU in seconds (`ERFA_AULT`).
const AULT: f64 = DAU_M / CMPS;
/// Light time for one AU in Julian years (`ERFA_AULTY`).
const AULTY: f64 = AULT / DAYSEC / DJY;
/// Kilometres per second to AU per year (`ERFA_DAYSEC * ERFA_DJM / ERFA_DAU`).
const VF: f64 = DAYSEC * DJM / DAU_M;
/// Cosine threshold below which coordinate RA proper motion is not formed.
const POLE_COS_LIMIT: f64 = 1.0e-8;

/// Minimum parallax used by `pmsafe`, arcseconds.
const PMS_SOLVE_PXMIN: f64 = 5.0e-7;
/// Factor limiting transverse speed in `pmsafe`.
const PMS_F: f64 = 326.0;
/// Minimum parallax used by `starpv`, arcseconds.
const STARPV_PXMIN: f64 = 1.0e-7;
/// Maximum accepted space speed in `starpv`, fraction of `c`.
const STARPV_VMAX: f64 = 0.5;
/// Maximum iterations of the relativistic correction in `starpv`.
const STARPV_IMAX: usize = 100;

/// Bit mask of non-fatal star-propagation warnings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StarWarnings(u8);

impl StarWarnings {
    /// No warnings.
    pub const NONE: Self = Self(0);
    /// Parallax was too small/non-positive and was overridden to a finite
    /// large distance (`eraPmsafe` status bit 1).
    pub const PARALLAX_OVERRIDDEN: Self = Self(1);
    /// Space velocity was a significant fraction of `c` and was zeroed
    /// (`eraStarpv` status bit 2).
    pub const VELOCITY_ZEROED: Self = Self(2);

    /// Returns `true` when all bits of `other` are set in `self`.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Raw bit mask (bit 0 = parallax overridden, bit 1 = velocity zeroed).
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Options controlling the strictness of catalog propagation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct StarPropagationOptions {
    /// Return an error instead of overriding a non-positive or tiny
    /// parallax.
    pub strict_parallax: bool,
    /// Return an error instead of zeroing an excessive space velocity.
    pub strict_velocity: bool,
}

/// Result of [`Star`] propagation to a new epoch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropagatedStar {
    /// Catalog coordinates and kinematics at the target epoch.
    pub catalog: Star,
    /// Non-fatal warnings issued by the ERFA-compatible chain.
    pub warnings: StarWarnings,
}

/// Options for [`apparent_star`](crate::apparent_star).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct StarApparentOptions {
    /// When `true`, request the reserved 3D-exact propagation branch. It is
    /// not implemented in the MVP and returns
    /// [`ApparentError::UnsupportedOption`] rather than silently falling back
    /// to the `pmpx` chain.
    pub exact_space_motion: bool,
}

/// Catalog star parameters in the ERFA `eraPmsafe`/`eraStarpm` convention:
/// RA proper motion is the coordinate rate `dα/dt` (radians per year), not
/// `μ_α* = cos(dec) · dα/dt`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProperMotionResult {
    /// Right ascension in radians, normalized to `[0, 2π)`.
    pub ra_rad: f64,
    /// Declination in radians.
    pub dec_rad: f64,
    /// RA proper motion `dα/dt`, radians per Julian year.
    pub pm_ra_rad_per_year: f64,
    /// Declination proper motion `dδ/dt`, radians per Julian year.
    pub pm_dec_rad_per_year: f64,
    /// Parallax in arcseconds.
    pub parallax_arcsec: f64,
    /// Radial velocity in km/s, positive receding.
    pub radial_velocity_km_per_s: f64,
}

/// Space-motion Cartesian state from [`starpv`], AU and AU/day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarPv {
    /// Position in AU.
    pub position_au: [f64; 3],
    /// Velocity in AU/day.
    pub velocity_au_per_day: [f64; 3],
}

fn all_finite(values: &[f64]) -> bool {
    values.iter().all(|value| value.is_finite())
}

fn normalize_ra(angle: f64) -> f64 {
    let mut w = octant_time::__math::fmod(angle, D2PI);
    if w < 0.0 {
        w += D2PI;
    }
    if w == 0.0 { 0.0 } else { w }
}

fn s2c(ra: f64, dec: f64) -> [f64; 3] {
    let (sr, cr) = sin_cos(ra);
    let (sd, cd) = sin_cos(dec);
    [cr * cd, sr * cd, sd]
}

fn seps(ra1: f64, dec1: f64, ra2: f64, dec2: f64) -> f64 {
    let a = s2c(ra1, dec1);
    let b = s2c(ra2, dec2);
    atan2(norm(cross(a, b)), dot(a, b))
}

/// Decomposes `p` into `(modulus, unit vector)` (`eraPn`).
fn pn(p: [f64; 3]) -> (f64, [f64; 3]) {
    let w = norm(p);
    if w == 0.0 {
        (0.0, [0.0; 3])
    } else {
        (w, [p[0] / w, p[1] / w, p[2] / w])
    }
}

/// Spherical position/velocity to Cartesian pv (`eraS2pv`).
#[allow(clippy::too_many_arguments)]
fn s2pv(theta: f64, phi: f64, r: f64, td: f64, pd: f64, rd: f64) -> ([f64; 3], [f64; 3]) {
    let (st, ct) = sin_cos(theta);
    let (sp, cp) = sin_cos(phi);
    let rcp = r * cp;
    let x = rcp * ct;
    let y = rcp * st;
    let rpd = r * pd;
    let w = rpd * sp - cp * rd;
    let p = [x, y, r * sp];
    let v = [-y * td - w * ct, x * td - w * st, rpd * cp + sp * rd];
    (p, v)
}

/// Cartesian position/velocity to spherical (`eraPv2s`).
fn pv2s(p: [f64; 3], v: [f64; 3]) -> (f64, f64, f64, f64, f64, f64) {
    let mut x = p[0];
    let mut y = p[1];
    let mut z = p[2];
    let xd = v[0];
    let yd = v[1];
    let zd = v[2];
    let mut rxy2 = x * x + y * y;
    let mut r2 = rxy2 + z * z;
    let rtrue = sqrt(r2);
    let mut rw = rtrue;
    if rtrue == 0.0 {
        x = xd;
        y = yd;
        z = zd;
        rxy2 = x * x + y * y;
        r2 = rxy2 + z * z;
        rw = sqrt(r2);
    }
    let rxy = sqrt(rxy2);
    let xyp = x * xd + y * yd;
    let (theta, phi, td, pd);
    if rxy2 != 0.0 {
        theta = atan2(y, x);
        phi = atan2(z, rxy);
        td = (x * yd - y * xd) / rxy2;
        pd = (zd * rxy2 - z * xyp) / (r2 * rxy);
    } else {
        theta = 0.0;
        phi = if z != 0.0 { atan2(z, rxy) } else { 0.0 };
        td = 0.0;
        pd = 0.0;
    }
    let rd = if rw != 0.0 { (xyp + z * zd) / rw } else { 0.0 };
    (theta, phi, rtrue, td, pd, rd)
}

fn pvu(dt: f64, p: [f64; 3], v: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    ([p[0] + dt * v[0], p[1] + dt * v[1], p[2] + dt * v[2]], v)
}

/// Raw `starpv`: returns position, velocity and warnings (without treating
/// non-convergence as status 4; that becomes an error).
fn starpv_internal(
    ra: f64,
    dec: f64,
    pmr: f64,
    pmd: f64,
    px: f64,
    rv: f64,
) -> Result<(StarPv, StarWarnings), ApparentError> {
    if !all_finite(&[ra, dec, pmr, pmd, px, rv]) {
        return Err(ApparentError::NonFinite);
    }
    let mut warnings = StarWarnings::NONE;
    let w = if px >= STARPV_PXMIN {
        px
    } else {
        warnings = warnings.union(StarWarnings::PARALLAX_OVERRIDDEN);
        STARPV_PXMIN
    };
    let r = DR2AS / w;
    let rd = DAYSEC * rv * 1.0e3 / DAU_M;
    let rad = pmr / DJY;
    let decd = pmd / DJY;
    let (position, mut velocity) = s2pv(ra, dec, r, rad, decd, rd);
    if !finite3(position) || !finite3(velocity) {
        return Err(ApparentError::NonFinite);
    }
    let v_mag = norm(velocity);
    if !v_mag.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    if v_mag / DC > STARPV_VMAX {
        velocity = [0.0; 3];
        warnings = warnings.union(StarWarnings::VELOCITY_ZEROED);
    }

    let (_, pu) = pn(position);
    let vsr = dot(pu, velocity);
    let usr = [vsr * pu[0], vsr * pu[1], vsr * pu[2]];
    let ust = [
        velocity[0] - usr[0],
        velocity[1] - usr[1],
        velocity[2] - usr[2],
    ];
    let vst = norm(ust);
    let betsr = vsr / DC;
    let betst = vst / DC;
    let mut bett = betst;
    let mut betr = betsr;
    let mut d = 0.0;
    let mut del = 0.0;
    let mut odd = 0.0;
    let mut oddel = 0.0;
    let mut od = 0.0;
    let mut odel = 0.0;
    let mut converged = false;
    for i in 0..STARPV_IMAX {
        d = 1.0 + betr;
        let w = betr * betr + bett * bett;
        if !w.is_finite() || w > 1.0 {
            return Err(ApparentError::NoConvergence);
        }
        let denom = sqrt(1.0 - w) + 1.0;
        if denom == 0.0 || !denom.is_finite() {
            return Err(ApparentError::NoConvergence);
        }
        del = -w / denom;
        betr = d * betsr + del;
        bett = d * betst;
        if i > 0 {
            let dd = (d - od).abs();
            let ddel = (del - odel).abs();
            if i > 1 && dd >= odd && ddel >= oddel {
                converged = true;
                break;
            }
            odd = dd;
            oddel = ddel;
        }
        od = d;
        odel = del;
    }
    if !converged {
        return Err(ApparentError::NoConvergence);
    }
    if !d.is_finite() || !del.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    let ut = [d * ust[0], d * ust[1], d * ust[2]];
    let radial_factor = DC * (d * betsr + del);
    let ur = [
        radial_factor * pu[0],
        radial_factor * pu[1],
        radial_factor * pu[2],
    ];
    let inertial_velocity = [ur[0] + ut[0], ur[1] + ut[1], ur[2] + ut[2]];
    if !finite3(inertial_velocity) {
        return Err(ApparentError::NonFinite);
    }
    Ok((
        StarPv {
            position_au: position,
            velocity_au_per_day: inertial_velocity,
        },
        warnings,
    ))
}

/// Converts a space-motion pv-vector to catalog parameters (`eraPvstar`).
///
/// The inverse of [`starpv`]; returns coordinate proper motions
/// `dα/dt`, `dδ/dt` in radians per Julian year.
///
/// # Errors
///
/// Returns [`ApparentError::NonFinite`] for non-finite inputs/results and
/// [`ApparentError::OutOfRange`] for zero distance or invalid relativistic
/// parameters.
#[must_use = "this function returns a Result"]
pub fn pvstar(
    position_au: [f64; 3],
    velocity_au_per_day: [f64; 3],
) -> Result<ProperMotionResult, ApparentError> {
    pvstar_internal(position_au, velocity_au_per_day)
}

/// Raw `pvstar`: transforms inertial pv to observed catalog parameters.
fn pvstar_internal(p: [f64; 3], v: [f64; 3]) -> Result<ProperMotionResult, ApparentError> {
    if !finite3(p) || !finite3(v) {
        return Err(ApparentError::NonFinite);
    }
    let (r, pu) = pn(p);
    if !r.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    if r == 0.0 {
        return Err(ApparentError::OutOfRange);
    }
    let vr = dot(pu, v);
    let ur = [vr * pu[0], vr * pu[1], vr * pu[2]];
    let ut = [v[0] - ur[0], v[1] - ur[1], v[2] - ur[2]];
    let vt = norm(ut);
    let bett = vt / DC;
    let betr = vr / DC;
    let d = 1.0 + betr;
    let w = betr * betr + bett * bett;
    if d == 0.0 || !d.is_finite() || !w.is_finite() || w > 1.0 {
        return Err(ApparentError::OutOfRange);
    }
    let denom = sqrt(1.0 - w) + 1.0;
    if denom == 0.0 || !denom.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    let del = -w / denom;
    let ust = [ut[0] / d, ut[1] / d, ut[2] / d];
    let usr_factor = DC * (betr - del) / d;
    let usr = [usr_factor * pu[0], usr_factor * pu[1], usr_factor * pu[2]];
    let observed_v = [usr[0] + ust[0], usr[1] + ust[1], usr[2] + ust[2]];
    if !finite3(observed_v) {
        return Err(ApparentError::NonFinite);
    }
    let (a, dec, r_out, rad, decd, rd) = pv2s(p, observed_v);
    if !all_finite(&[a, dec, r_out, rad, decd, rd]) {
        return Err(ApparentError::NonFinite);
    }
    if r_out == 0.0 {
        return Err(ApparentError::OutOfRange);
    }
    let ra = normalize_ra(a);
    let pmr = rad * DJY;
    let pmd = decd * DJY;
    let px = DR2AS / r_out;
    let rv = 1.0e-3 * rd * DAU_M / DAYSEC;
    if !all_finite(&[ra, dec, pmr, pmd, px, rv]) {
        return Err(ApparentError::NonFinite);
    }
    Ok(ProperMotionResult {
        ra_rad: ra,
        dec_rad: dec,
        pm_ra_rad_per_year: pmr,
        pm_dec_rad_per_year: pmd,
        parallax_arcsec: px,
        radial_velocity_km_per_s: rv,
    })
}

/// Converts catalog coordinates to a space-motion pv-vector (`eraStarpv`).
///
/// Proper motions are coordinate rates `pmr = dα/dt` and `pmd = dδ/dt` in
/// radians per Julian year; `px` is arcseconds and `rv` is km/s.
///
/// # Errors
///
/// Returns [`ApparentError::NonFinite`] for non-finite inputs/results and
/// [`ApparentError::NoConvergence`] when the relativistic correction does not
/// converge (ERFA status bit 4, treated as an error by Octant).
#[allow(clippy::too_many_arguments)]
#[must_use = "this function returns a Result"]
pub fn starpv(
    ra: f64,
    dec: f64,
    pmr: f64,
    pmd: f64,
    px: f64,
    rv: f64,
) -> Result<(StarPv, StarWarnings), ApparentError> {
    starpv_internal(ra, dec, pmr, pmd, px, rv)
}

/// Propagates catalog data between two TDB epochs (`eraStarpm`).
///
/// This is the raw ERFA-compatible function with coordinate RA proper motion
/// `pmr = dα/dt`; use [`pmsafe`] for the parallax-override policy and
/// [`Star`] for the `μ_α*` representation.
///
/// # Errors
///
/// Propagates errors from [`starpv`] and returns
/// [`ApparentError::OutOfRange`] when the relativistic light-time solution
/// is invalid.
#[allow(clippy::too_many_arguments)]
#[must_use = "this function returns a Result"]
pub fn starpm(
    ra1: f64,
    dec1: f64,
    pmr1: f64,
    pmd1: f64,
    px1: f64,
    rv1: f64,
    ep1: Epoch<Tdb>,
    ep2: Epoch<Tdb>,
) -> Result<(ProperMotionResult, StarWarnings), ApparentError> {
    let (pv1, warnings) = starpv_internal(ra1, dec1, pmr1, pmd1, px1, rv1)?;
    let tl1 = norm(pv1.position_au) / DC;
    if !tl1.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    let dt = epoch_difference_days(ep2, ep1)?;
    let (pv_pos, pv_vel) = pvu(dt + tl1, pv1.position_au, pv1.velocity_au_per_day);
    let r2 = dot(pv_pos, pv_pos);
    let rdv = dot(pv_pos, pv_vel);
    let v2 = dot(pv_vel, pv_vel);
    let c2mv2 = DC * DC - v2;
    if !c2mv2.is_finite() || c2mv2 <= 0.0 {
        return Err(ApparentError::OutOfRange);
    }
    let radicand = rdv * rdv + c2mv2 * r2;
    if !radicand.is_finite() || radicand < 0.0 {
        return Err(ApparentError::OutOfRange);
    }
    let tl2 = (-rdv + sqrt(radicand)) / c2mv2;
    if !tl2.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    let (pv2_pos, pv2_vel) = pvu(dt + (tl1 - tl2), pv1.position_au, pv1.velocity_au_per_day);
    let result = pvstar_internal(pv2_pos, pv2_vel)?;
    Ok((result, warnings))
}

/// Propagates catalog data with the `pmsafe` parallax-override policy
/// (`eraPmsafe`).
///
/// A non-positive or very small parallax is replaced by a finite-distance
/// override and reported in [`StarWarnings::PARALLAX_OVERRIDDEN`] unless
/// `opts.strict_parallax` is `true`.
///
/// # Errors
///
/// Propagates [`ApparentError`] from [`starpm`]; returns
/// [`ApparentError::InvalidStar`] when a strict option rejects an override.
#[allow(clippy::too_many_arguments)]
#[must_use = "this function returns a Result"]
pub fn pmsafe(
    ra1: f64,
    dec1: f64,
    pmr1: f64,
    pmd1: f64,
    px1: f64,
    rv1: f64,
    ep1: Epoch<Tdb>,
    ep2: Epoch<Tdb>,
    opts: StarPropagationOptions,
) -> Result<(ProperMotionResult, StarWarnings), ApparentError> {
    if !all_finite(&[ra1, dec1, pmr1, pmd1, px1, rv1]) {
        return Err(ApparentError::NonFinite);
    }
    let mut pm = seps(ra1, dec1, ra1 + pmr1, dec1 + pmd1);
    if !pm.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    let mut jpx = false;
    let mut px1a = px1;
    pm *= PMS_F;
    if px1a < pm {
        jpx = true;
        px1a = pm;
    }
    if px1a < PMS_SOLVE_PXMIN {
        jpx = true;
        px1a = PMS_SOLVE_PXMIN;
    }
    if jpx && opts.strict_parallax {
        return Err(ApparentError::InvalidStar);
    }
    let (result, mut warnings) = starpm(ra1, dec1, pmr1, pmd1, px1a, rv1, ep1, ep2)?;
    if jpx && !warnings.contains(StarWarnings::PARALLAX_OVERRIDDEN) {
        warnings = warnings.union(StarWarnings::PARALLAX_OVERRIDDEN);
    }
    if opts.strict_velocity && warnings.contains(StarWarnings::VELOCITY_ZEROED) {
        return Err(ApparentError::InvalidStar);
    }
    Ok((result, warnings))
}

/// Applies proper motion and parallax (`eraPmpx`).
///
/// `pr` is the coordinate RA proper motion `dα/dt` (radians/year), not
/// `μ_α*`; `pmt` is the proper-motion time interval in Julian years for
/// light reaching the SSB; `pob` is the SSB→observer position in AU. The
/// Roemer effect is applied approximately as in ERFA.
///
/// # Errors
///
/// Returns [`ApparentError::NonFinite`] for non-finite inputs/results and
/// [`ApparentError::OutOfRange`] when the resulting direction is zero.
#[allow(clippy::too_many_arguments)]
#[must_use = "this function returns a Result"]
pub fn pmpx(
    rc: f64,
    dc: f64,
    pr: f64,
    pd: f64,
    px: f64,
    rv: f64,
    pmt: f64,
    pob: [f64; 3],
) -> Result<[f64; 3], ApparentError> {
    if !all_finite(&[rc, dc, pr, pd, px, rv, pmt]) || !finite3(pob) {
        return Err(ApparentError::NonFinite);
    }
    pmpx_internal(rc, dc, pr, pd, px, rv, pmt, pob)
}

/// Pole-safe variant of [`pmpx`] taking `μ_α* = cos(dec) · dα/dt` directly.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pmpx_with_mu(
    rc: f64,
    dc: f64,
    mu_ra_cosdec: f64,
    pmd: f64,
    px: f64,
    rv: f64,
    pmt: f64,
    pob: [f64; 3],
) -> Result<[f64; 3], ApparentError> {
    if !all_finite(&[rc, dc, mu_ra_cosdec, pmd, px, rv, pmt]) || !finite3(pob) {
        return Err(ApparentError::NonFinite);
    }
    pmpx_tangent_common(rc, dc, mu_ra_cosdec, pmd, px, rv, pmt, pob)
}

#[allow(clippy::too_many_arguments)]
fn pmpx_internal(
    rc: f64,
    dc: f64,
    pr: f64,
    pd: f64,
    px: f64,
    rv: f64,
    pmt: f64,
    pob: [f64; 3],
) -> Result<[f64; 3], ApparentError> {
    let (sr, cr) = sin_cos(rc);
    let (sd, cd) = sin_cos(dc);
    let x = cr * cd;
    let y = sr * cd;
    let z = sd;
    let p = [x, y, z];
    let dt = pmt + dot(p, pob) * AULTY;
    let pxr = px * DAS2R;
    let w = VF * rv * pxr;
    let pdz = pd * z;
    let pm = [
        -pr * y - pdz * cr + w * x,
        pr * x - pdz * sr + w * y,
        pd * cd + w * z,
    ];
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = p[i] + dt * pm[i] - pxr * pob[i];
        if !out[i].is_finite() {
            return Err(ApparentError::NonFinite);
        }
    }
    let (r, pco) = pn(out);
    if !r.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    if r == 0.0 {
        return Err(ApparentError::OutOfRange);
    }
    if !finite3(pco) {
        return Err(ApparentError::NonFinite);
    }
    Ok(pco)
}

#[allow(clippy::too_many_arguments)]
fn pmpx_tangent_common(
    rc: f64,
    dc: f64,
    mu_ra_cosdec: f64,
    pd: f64,
    px: f64,
    rv: f64,
    pmt: f64,
    pob: [f64; 3],
) -> Result<[f64; 3], ApparentError> {
    let (sr, cr) = sin_cos(rc);
    let (sd, cd) = sin_cos(dc);
    let x = cr * cd;
    let y = sr * cd;
    let z = sd;
    let p = [x, y, z];
    let dt = pmt + dot(p, pob) * AULTY;
    let pxr = px * DAS2R;
    let w = VF * rv * pxr;
    let pdz = pd * z;
    let pm = [
        -mu_ra_cosdec * sr - pdz * cr + w * x,
        mu_ra_cosdec * cr - pdz * sr + w * y,
        pd * cd + w * z,
    ];
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = p[i] + dt * pm[i] - pxr * pob[i];
        if !out[i].is_finite() {
            return Err(ApparentError::NonFinite);
        }
    }
    let (r, pco) = pn(out);
    if !r.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    if r == 0.0 {
        return Err(ApparentError::OutOfRange);
    }
    if !finite3(pco) {
        return Err(ApparentError::NonFinite);
    }
    Ok(pco)
}

fn epoch_difference_days(later: Epoch<Tdb>, earlier: Epoch<Tdb>) -> Result<f64, ApparentError> {
    let seconds = later
        .difference(earlier)
        .map_err(ApparentError::Time)?
        .to_seconds();
    if !seconds.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    let days = seconds / DAYSEC;
    if !days.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    Ok(days)
}

/// Converts a two-part TDB epoch to a single number of days since J2000.
fn days_since_j2000(epoch: Epoch<Tdb>) -> Result<f64, ApparentError> {
    let days = epoch.day() as f64 + (epoch.seconds_of_day() - 43_200.0) / DAYSEC;
    if !days.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    Ok(days)
}

fn map_star_error(_error: octant_stars::StarError) -> ApparentError {
    ApparentError::InvalidStar
}

fn build_star(
    ra: f64,
    dec: f64,
    mu_ra_cosdec: f64,
    pmd: f64,
    px: f64,
    rv: f64,
    epoch: Epoch<Tdb>,
) -> Result<Star, ApparentError> {
    Star::new(ra, dec, mu_ra_cosdec, pmd, px, rv, epoch).map_err(map_star_error)
}

/// Pole-safe 3D propagation used only when `|cos(dec)| <= 1e-8`.
fn propagate_near_pole(
    star: &Star,
    to: Epoch<Tdb>,
    opts: StarPropagationOptions,
) -> Result<PropagatedStar, ApparentError> {
    let mut warnings = StarWarnings::NONE;
    let (sr, cr) = sin_cos(star.ra_rad());
    let (sd, cd) = sin_cos(star.dec_rad());
    let mu_a = star.pm_ra_cosdec_rad_per_year();
    let mu_d = star.pm_dec_rad_per_year();
    let mu_mag = sqrt(mu_a * mu_a + mu_d * mu_d);
    if !mu_mag.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    let mut jpx = false;
    let mut px = star.parallax_arcsec();
    let limit = PMS_F * mu_mag;
    if px < limit {
        jpx = true;
        px = limit;
    }
    if px < PMS_SOLVE_PXMIN {
        jpx = true;
        px = PMS_SOLVE_PXMIN;
    }
    if jpx {
        if opts.strict_parallax {
            return Err(ApparentError::InvalidStar);
        }
        warnings = warnings.union(StarWarnings::PARALLAX_OVERRIDDEN);
    }
    let r = DR2AS / px;
    let n = [cd * cr, cd * sr, sd];
    let e_alpha = [-sr, cr, 0.0];
    let e_delta = [-sd * cr, -sd * sr, cd];
    let tangent = [
        mu_a * e_alpha[0] + mu_d * e_delta[0],
        mu_a * e_alpha[1] + mu_d * e_delta[1],
        mu_a * e_alpha[2] + mu_d * e_delta[2],
    ];
    let rd = DAYSEC * star.radial_velocity_km_per_s() * 1.0e3 / DAU_M;
    let pos = [r * n[0], r * n[1], r * n[2]];
    let mut vel = [0.0; 3];
    for i in 0..3 {
        vel[i] = r / DJY * tangent[i] + rd * n[i];
    }
    if !finite3(pos) || !finite3(vel) {
        return Err(ApparentError::NonFinite);
    }
    let v_mag = norm(vel);
    if !v_mag.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    if v_mag / DC > STARPV_VMAX {
        vel = [0.0; 3];
        if opts.strict_velocity {
            return Err(ApparentError::InvalidStar);
        }
        warnings = warnings.union(StarWarnings::VELOCITY_ZEROED);
    }
    // Relativistic observed -> inertial correction, matching eraStarpv.
    let (_, pu) = pn(pos);
    let vsr = dot(pu, vel);
    let usr = [vsr * pu[0], vsr * pu[1], vsr * pu[2]];
    let ust = [vel[0] - usr[0], vel[1] - usr[1], vel[2] - usr[2]];
    let vst = norm(ust);
    let betsr = vsr / DC;
    let betst = vst / DC;
    let mut bett = betst;
    let mut betr = betsr;
    let mut d = 0.0;
    let mut del = 0.0;
    let mut odd = 0.0;
    let mut oddel = 0.0;
    let mut od = 0.0;
    let mut odel = 0.0;
    let mut converged = false;
    for i in 0..STARPV_IMAX {
        d = 1.0 + betr;
        let w = betr * betr + bett * bett;
        if !w.is_finite() || w > 1.0 {
            return Err(ApparentError::NoConvergence);
        }
        let denom = sqrt(1.0 - w) + 1.0;
        if denom == 0.0 || !denom.is_finite() {
            return Err(ApparentError::NoConvergence);
        }
        del = -w / denom;
        betr = d * betsr + del;
        bett = d * betst;
        if i > 0 {
            let dd = (d - od).abs();
            let ddel = (del - odel).abs();
            if i > 1 && dd >= odd && ddel >= oddel {
                converged = true;
                break;
            }
            odd = dd;
            oddel = ddel;
        }
        od = d;
        odel = del;
    }
    if !converged || !d.is_finite() || !del.is_finite() {
        return Err(ApparentError::NoConvergence);
    }
    let ut = [d * ust[0], d * ust[1], d * ust[2]];
    let radial_factor = DC * (d * betsr + del);
    let ur = [
        radial_factor * pu[0],
        radial_factor * pu[1],
        radial_factor * pu[2],
    ];
    let inertial_velocity = [ur[0] + ut[0], ur[1] + ut[1], ur[2] + ut[2]];
    if !finite3(inertial_velocity) {
        return Err(ApparentError::NonFinite);
    }
    let tl1 = norm(pos) / DC;
    let dt = epoch_difference_days(to, star.reference_epoch())?;
    let (pv_pos, pv_vel) = pvu(dt + tl1, pos, inertial_velocity);
    let r2 = dot(pv_pos, pv_pos);
    let rdv = dot(pv_pos, pv_vel);
    let v2 = dot(pv_vel, pv_vel);
    let c2mv2 = DC * DC - v2;
    if !c2mv2.is_finite() || c2mv2 <= 0.0 {
        return Err(ApparentError::OutOfRange);
    }
    let radicand = rdv * rdv + c2mv2 * r2;
    if !radicand.is_finite() || radicand < 0.0 {
        return Err(ApparentError::OutOfRange);
    }
    let tl2 = (-rdv + sqrt(radicand)) / c2mv2;
    if !tl2.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    let (pv2_pos, pv2_vel) = pvu(dt + (tl1 - tl2), pos, inertial_velocity);
    let result = pvstar_internal(pv2_pos, pv2_vel)?;
    let (_, cd2) = sin_cos(result.dec_rad);
    let mu_ra2 = result.pm_ra_rad_per_year * cd2;
    let catalog = build_star(
        result.ra_rad,
        result.dec_rad,
        mu_ra2,
        result.pm_dec_rad_per_year,
        result.parallax_arcsec,
        result.radial_velocity_km_per_s,
        to,
    )?;
    Ok(PropagatedStar { catalog, warnings })
}

/// Propagates a [`Star`] to `to` using the ERFA-compatible `pmsafe`/`starpm`
/// chain.
///
/// Near the celestial poles (`|cos(dec)| <= 1e-8`) a 3D tangent-vector
/// propagation is used instead of dividing by `cos(dec)`.
///
/// # Errors
///
/// Returns [`ApparentError::InvalidStar`] for strict-option overrides or
/// resulting catalog fields outside the [`Star`] domain, and propagates
/// ERFA-port errors.
pub fn propagate_star(
    star: &Star,
    to: Epoch<Tdb>,
    opts: StarPropagationOptions,
) -> Result<PropagatedStar, ApparentError> {
    let dec = star.dec_rad();
    let (_, cd) = sin_cos(dec);
    if cd.abs() <= POLE_COS_LIMIT {
        return propagate_near_pole(star, to, opts);
    }
    let pmr = star.pm_ra_cosdec_rad_per_year() / cd;
    if !pmr.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    let (result, warnings) = pmsafe(
        star.ra_rad(),
        dec,
        pmr,
        star.pm_dec_rad_per_year(),
        star.parallax_arcsec(),
        star.radial_velocity_km_per_s(),
        star.reference_epoch(),
        to,
        opts,
    )?;
    let (_, cd2) = sin_cos(result.dec_rad);
    let mu_ra_cosdec = result.pm_ra_rad_per_year * cd2;
    let catalog = build_star(
        result.ra_rad,
        result.dec_rad,
        mu_ra_cosdec,
        result.pm_dec_rad_per_year,
        result.parallax_arcsec,
        result.radial_velocity_km_per_s,
        to,
    )?;
    Ok(PropagatedStar { catalog, warnings })
}

fn star_at_j2000(star: &Star) -> Result<(Star, StarWarnings), ApparentError> {
    let j2000 = Epoch::<Tdb>::J2000;
    if star.reference_epoch() == j2000 {
        Ok((*star, StarWarnings::NONE))
    } else {
        let propagated = propagate_star(star, j2000, StarPropagationOptions::default())?;
        Ok((propagated.catalog, propagated.warnings))
    }
}

fn star_direction_at_observation(
    star: &Star,
    observer: &ObserverState,
) -> Result<([f64; 3], StarWarnings), ApparentError> {
    let (j2000_star, warnings) = star_at_j2000(star)?;
    let t_obs = observer.tdb();
    let days = days_since_j2000(t_obs)?;
    let pmt = days / DJY;
    if !pmt.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    let pob = observer.observer_barycentric().position_au;
    let (_, cd) = sin_cos(j2000_star.dec_rad());
    let pco = if cd.abs() > POLE_COS_LIMIT {
        let pmr = j2000_star.pm_ra_cosdec_rad_per_year() / cd;
        if !pmr.is_finite() {
            return Err(ApparentError::NonFinite);
        }
        pmpx(
            j2000_star.ra_rad(),
            j2000_star.dec_rad(),
            pmr,
            j2000_star.pm_dec_rad_per_year(),
            j2000_star.parallax_arcsec(),
            j2000_star.radial_velocity_km_per_s(),
            pmt,
            pob,
        )?
    } else {
        pmpx_with_mu(
            j2000_star.ra_rad(),
            j2000_star.dec_rad(),
            j2000_star.pm_ra_cosdec_rad_per_year(),
            j2000_star.pm_dec_rad_per_year(),
            j2000_star.parallax_arcsec(),
            j2000_star.radial_velocity_km_per_s(),
            pmt,
            pob,
        )?
    };
    Ok((pco, warnings))
}

/// Computes the astrometric place of a star (light deflection by the Sun
/// included, no aberration or precession-nutation).
///
/// Light time and emission epoch are `None` for the infinite-distance star
/// model (`pmpx` chain).
///
/// # Errors
///
/// Propagates errors from catalog propagation, `pmpx`, deflection and frame
/// inputs.
pub fn astrometric_star(
    star: &Star,
    observer: &ObserverState,
) -> Result<AstrometricPlace, ApparentError> {
    let (pco, _warnings) = star_direction_at_observation(star, observer)?;
    let pnat = ldsun(
        pco,
        observer.sun_to_observer_unit(),
        observer.sun_distance_au(),
    )?;
    let r = norm(pnat);
    if !r.is_finite() || r == 0.0 {
        return Err(ApparentError::OutOfRange);
    }
    let unit_icrs = [pnat[0] / r, pnat[1] / r, pnat[2] / r];
    if !finite3(unit_icrs) {
        return Err(ApparentError::NonFinite);
    }
    let ra = normalize_ra(atan2(unit_icrs[1], unit_icrs[0]));
    let dec = atan2(
        unit_icrs[2],
        sqrt(unit_icrs[0] * unit_icrs[0] + unit_icrs[1] * unit_icrs[1]),
    );
    if !ra.is_finite() || !dec.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    Ok(AstrometricPlace {
        ra_icrs_rad: ra,
        dec_icrs_rad: dec,
        unit_icrs,
        distance_au: None,
        t_emit_tdb: None,
        light_time_days: None,
    })
}

/// Computes the apparent place of a star in CIRS (ERFA `eraAtciq`-style
/// chain plus `Q = gcrs_to_cirs`).
///
/// The chain is: catalog to J2000 via `pmsafe` (if needed), `pmpx` with the
/// observer's barycentric position, solar light deflection `ldsun`, full
/// barycentric aberration `ab` (annual + diurnal) and the GCRS→CIRS
/// rotation `Q` using the supplied model and EOP CIP offsets.
///
/// Non-positive or very small catalog parallax is handled by the `pmsafe`
/// override policy (a finite-distance warning internally). Pre-propagate with
/// [`propagate_star`] and `strict_parallax` if an error is preferred.
///
/// # Errors
///
/// Propagates errors from catalog propagation, `pmpx`, `ldsun`, `ab` and
/// `gcrs_to_cirs`.
pub fn apparent_star_with_options(
    star: &Star,
    observer: &ObserverState,
    model: PnModel,
    opts: StarApparentOptions,
) -> Result<ApparentPlace, ApparentError> {
    if opts.exact_space_motion {
        return Err(ApparentError::UnsupportedOption);
    }
    let (pco, _warnings) = star_direction_at_observation(star, observer)?;
    let pnat = ldsun(
        pco,
        observer.sun_to_observer_unit(),
        observer.sun_distance_au(),
    )?;
    let ppr = ab(
        pnat,
        observer.velocity_over_c(),
        observer.sun_distance_au(),
        observer.bm1(),
    )?;
    let q =
        gcrs_to_cirs(observer.tt(), model, observer.orientation()).map_err(ApparentError::Frame)?;
    let rotated = q.apply_position(ppr);
    let r = norm(rotated);
    if !r.is_finite() || r == 0.0 {
        return Err(ApparentError::OutOfRange);
    }
    let unit_cirs = [rotated[0] / r, rotated[1] / r, rotated[2] / r];
    if !finite3(unit_cirs) {
        return Err(ApparentError::NonFinite);
    }
    let ra = normalize_ra(atan2(unit_cirs[1], unit_cirs[0]));
    let dec = atan2(
        unit_cirs[2],
        sqrt(unit_cirs[0] * unit_cirs[0] + unit_cirs[1] * unit_cirs[1]),
    );
    if !ra.is_finite() || !dec.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    Ok(ApparentPlace {
        ra_cirs_rad: ra,
        dec_cirs_rad: dec,
        unit_cirs,
        light_time_days: None,
        t_emit_tdb: None,
    })
}

/// Computes the apparent place of a star with default options.
///
/// # Errors
///
/// See [`apparent_star_with_options`].
pub fn apparent_star(
    star: &Star,
    observer: &ObserverState,
    model: PnModel,
) -> Result<ApparentPlace, ApparentError> {
    apparent_star_with_options(star, observer, model, StarApparentOptions::default())
}

/// Extension methods for [`Star`] that need the `octant-apparent` types.
///
/// The `Star` data type lives in `octant-stars`, which cannot depend on
/// `octant-apparent`; import this trait to call `star.apparent(...)` and
/// `star.propagate_to(...)`.
pub trait StarExt {
    /// Propagates the catalog entry to `to` (see [`propagate_star`]).
    fn propagate_to(
        &self,
        to: Epoch<Tdb>,
        opts: StarPropagationOptions,
    ) -> Result<PropagatedStar, ApparentError>;

    /// Astrometric place (see [`astrometric_star`]).
    fn astrometric(&self, observer: &ObserverState) -> Result<AstrometricPlace, ApparentError>;

    /// Apparent CIRS place with default options (see [`apparent_star`]).
    fn apparent(
        &self,
        observer: &ObserverState,
        model: PnModel,
    ) -> Result<ApparentPlace, ApparentError>;

    /// Apparent CIRS place with explicit options (see
    /// [`apparent_star_with_options`]).
    fn apparent_with_options(
        &self,
        observer: &ObserverState,
        model: PnModel,
        opts: StarApparentOptions,
    ) -> Result<ApparentPlace, ApparentError>;
}

impl StarExt for Star {
    fn propagate_to(
        &self,
        to: Epoch<Tdb>,
        opts: StarPropagationOptions,
    ) -> Result<PropagatedStar, ApparentError> {
        propagate_star(self, to, opts)
    }

    fn astrometric(&self, observer: &ObserverState) -> Result<AstrometricPlace, ApparentError> {
        astrometric_star(self, observer)
    }

    fn apparent(
        &self,
        observer: &ObserverState,
        model: PnModel,
    ) -> Result<ApparentPlace, ApparentError> {
        apparent_star(self, observer, model)
    }

    fn apparent_with_options(
        &self,
        observer: &ObserverState,
        model: PnModel,
        opts: StarApparentOptions,
    ) -> Result<ApparentPlace, ApparentError> {
        apparent_star_with_options(self, observer, model, opts)
    }
}
