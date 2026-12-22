// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA

//! Relativistic aberration and solar light deflection.
//!
//! Direct ports of ERFA v2.0.1 `ab.c:eraAb`, `ld.c:eraLd` and
//! `ldsun.c:eraLdsun`, using the deterministic kernels from
//! `octant_time::__math` (no `std`, `libm` or FMA).

use octant_time::__math::sqrt;

use crate::error::ApparentError;

/// Schwarzschild radius of the Sun in AU, from ERFA v2.0.1 `erfam.h`
/// (`ERFA_SRS = 1.97412574336e-8`).
pub const ERFA_SRS_AU: f64 = 1.974_125_743_36e-8;

pub(crate) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn norm(a: [f64; 3]) -> f64 {
    sqrt(dot(a, a))
}

pub(crate) fn finite3(a: [f64; 3]) -> bool {
    a[0].is_finite() && a[1].is_finite() && a[2].is_finite()
}

/// Applies stellar aberration (`eraAb`, ERFA v2.0.1 `ab.c`).
///
/// `pnat` is the natural direction to the source (unit vector), `v` is the
/// observer barycentric velocity in units of `c`, `s` is the Sun–observer
/// distance in AU, and `bm1` is `sqrt(1 - |v|^2)`.
///
/// The formula includes the Sun's gravitational potential term (`ERFA_SRS`)
/// and performs rigorous normalization. The `eraAbp` variant does not exist
/// in ERFA v2.0.1 and is not implemented.
///
/// # Errors
///
/// Returns [`ApparentError::NonFinite`] for non-finite inputs or results,
/// and [`ApparentError::OutOfRange`] when `|v| >= 1`, `s <= 0`,
/// `bm1` is not in `(0, 1]`, or `pnat` is not a unit vector within `1e-6`.
#[must_use = "this function returns a Result"]
pub fn ab(pnat: [f64; 3], v: [f64; 3], s: f64, bm1: f64) -> Result<[f64; 3], ApparentError> {
    if !finite3(pnat) || !finite3(v) || !s.is_finite() || !bm1.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    if s <= 0.0 {
        return Err(ApparentError::OutOfRange);
    }
    let v2 = dot(v, v);
    if !v2.is_finite() || v2 >= 1.0 {
        return Err(ApparentError::OutOfRange);
    }
    if bm1 <= 0.0 || bm1 > 1.0 {
        return Err(ApparentError::OutOfRange);
    }
    let pnorm = norm(pnat);
    if !pnorm.is_finite() || pnorm == 0.0 || (pnorm - 1.0).abs() > 1.0e-6 {
        return Err(ApparentError::OutOfRange);
    }

    let pdv = dot(pnat, v);
    let w1 = 1.0 + pdv / (1.0 + bm1);
    let w2 = ERFA_SRS_AU / s;
    let mut p = [0.0; 3];
    for i in 0..3 {
        p[i] = pnat[i] * bm1 + w1 * v[i] + w2 * (v[i] - pdv * pnat[i]);
    }
    let r = sqrt(dot(p, p));
    if !r.is_finite() || r == 0.0 {
        return Err(ApparentError::NonFinite);
    }
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = p[i] / r;
        if !out[i].is_finite() {
            return Err(ApparentError::NonFinite);
        }
    }
    Ok(out)
}

/// Applies light deflection by a solar-system body (`eraLd`, ERFA v2.0.1
/// `ld.c`).
///
/// `bm` is the deflecting body mass in solar masses, `p` the observer-to-
/// source unit direction, `q` the body-to-source unit direction, `e` the
/// body-to-observer unit direction, `em` the body–observer distance in AU
/// and `dlim` the deflection limiter (positive). The result is not
/// renormalized, matching ERFA (the departure from unit length is
/// negligible).
///
/// # Errors
///
/// Returns [`ApparentError::NonFinite`] for non-finite inputs/results and
/// [`ApparentError::OutOfRange`] when `em <= 0`, `dlim <= 0`, or `bm < 0`.
#[allow(clippy::too_many_arguments)]
#[must_use = "this function returns a Result"]
pub fn ld(
    bm: f64,
    p: [f64; 3],
    q: [f64; 3],
    e: [f64; 3],
    em: f64,
    dlim: f64,
) -> Result<[f64; 3], ApparentError> {
    if !finite3(p)
        || !finite3(q)
        || !finite3(e)
        || !bm.is_finite()
        || !em.is_finite()
        || !dlim.is_finite()
    {
        return Err(ApparentError::NonFinite);
    }
    if em <= 0.0 || dlim <= 0.0 || bm < 0.0 {
        return Err(ApparentError::OutOfRange);
    }
    let qpe = [q[0] + e[0], q[1] + e[1], q[2] + e[2]];
    let qdqpe = dot(q, qpe);
    let denom = if qdqpe > dlim { qdqpe } else { dlim };
    let w = bm * ERFA_SRS_AU / em / denom;
    if !w.is_finite() {
        return Err(ApparentError::OutOfRange);
    }
    let eq = cross(e, q);
    let peq = cross(p, eq);
    let mut p1 = [0.0; 3];
    for i in 0..3 {
        p1[i] = p[i] + w * peq[i];
        if !p1[i].is_finite() {
            return Err(ApparentError::NonFinite);
        }
    }
    Ok(p1)
}

/// Applies solar light deflection (`eraLdsun`, ERFA v2.0.1 `ldsun.c`).
///
/// `p` is the observer-to-source unit direction, `e` the Sun-to-observer
/// unit direction and `em` the Sun–observer distance in AU.
///
/// # Errors
///
/// Returns [`ApparentError::NonFinite`] for non-finite inputs/results and
/// [`ApparentError::OutOfRange`] when `em <= 0` or the deflection limiter
/// underflows.
#[must_use = "this function returns a Result"]
pub fn ldsun(p: [f64; 3], e: [f64; 3], em: f64) -> Result<[f64; 3], ApparentError> {
    if !finite3(p) || !finite3(e) || !em.is_finite() {
        return Err(ApparentError::NonFinite);
    }
    if em <= 0.0 {
        return Err(ApparentError::OutOfRange);
    }
    let mut em2 = em * em;
    if em2 < 1.0 {
        em2 = 1.0;
    }
    let dlim = 1.0e-6 / em2;
    ld(1.0, p, p, e, em, dlim)
}
