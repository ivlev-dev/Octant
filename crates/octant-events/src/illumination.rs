//! Geometric phase angle and illuminated fraction.

use core::convert::Infallible;

use octant_time::__math::atan2;

use crate::coords::Direction;
use crate::error::EventsError;
use crate::math::{clamp_unit, cross3, dot3, norm3};

/// Geometric illumination of a body seen by an observer.
///
/// `phase_angle_rad` is the angle at the body between the directions to the
/// observer and to the Sun: `0` is full phase, `pi` is new phase / an object
/// behind the Sun as seen from the observer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Illumination {
    /// Phase angle `i` in `[0, pi]` radians.
    pub phase_angle_rad: f64,
    /// Exact cosine of the phase angle in `[-1, 1]`.
    pub cos_phase_angle: f64,
    /// Illuminated fraction `(1 + cos i) / 2` in `[0, 1]`.
    pub fraction: f64,
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn finite3(v: [f64; 3]) -> bool {
    v[0].is_finite() && v[1].is_finite() && v[2].is_finite()
}

fn from_cos_sin(cos_i: f64, sin_i: f64) -> Illumination {
    let cos_c = clamp_unit(cos_i);
    let phase = atan2(sin_i.max(0.0), cos_c);
    let fraction = clamp_unit(0.5 * (1.0 + cos_c));
    Illumination {
        phase_angle_rad: phase,
        cos_phase_angle: cos_c,
        fraction,
    }
}

impl Illumination {
    /// Computes exact illumination from observer-centered vectors.
    ///
    /// `body_from_observer` is the observer-to-body vector and
    /// `sun_from_observer` is the observer-to-Sun vector, in the same
    /// coordinate frame and units (for example AU). The body-to-observer
    /// vector is `-B` and the body-to-Sun vector is `S - B`, giving
    /// `cos i = (-B) . (S - B) / (|B| |S - B|)`.
    ///
    /// # Errors
    ///
    /// Returns [`EventsError::NonFinite`] for non-finite inputs/results and
    /// [`EventsError::OutOfRange`] when either relevant vector is zero.
    pub fn from_observer_vectors(
        body_from_observer: [f64; 3],
        sun_from_observer: [f64; 3],
    ) -> Result<Self, EventsError<Infallible>> {
        if !finite3(body_from_observer) || !finite3(sun_from_observer) {
            return Err(EventsError::NonFinite);
        }
        let v_bo = [
            -body_from_observer[0],
            -body_from_observer[1],
            -body_from_observer[2],
        ];
        let v_bs = sub3(sun_from_observer, body_from_observer);
        if !finite3(v_bo) || !finite3(v_bs) {
            return Err(EventsError::NonFinite);
        }
        let n_bo = norm3(v_bo);
        let n_bs = norm3(v_bs);
        if !n_bo.is_finite() || !n_bs.is_finite() {
            return Err(EventsError::NonFinite);
        }
        if n_bo == 0.0 || n_bs == 0.0 {
            return Err(EventsError::OutOfRange);
        }
        let u_bo = [v_bo[0] / n_bo, v_bo[1] / n_bo, v_bo[2] / n_bo];
        let u_bs = [v_bs[0] / n_bs, v_bs[1] / n_bs, v_bs[2] / n_bs];
        if !finite3(u_bo) || !finite3(u_bs) {
            return Err(EventsError::NonFinite);
        }
        let dot = clamp_unit(dot3(u_bo, u_bs));
        let cross = cross3(u_bo, u_bs);
        let sin_i = norm3(cross);
        if !sin_i.is_finite() {
            return Err(EventsError::NonFinite);
        }
        Ok(from_cos_sin(dot, sin_i))
    }

    /// Approximate illumination from apparent unit directions assuming the
    /// Sun and body are at infinity: `cos i = -u_b . u_s`.
    ///
    /// This has a small finite-distance error (up to about 0.15 degrees in
    /// phase angle for the Moon); prefer [`Illumination::from_observer_vectors`]
    /// when distances are available.
    ///
    /// # Errors
    ///
    /// Returns [`EventsError::NonFinite`] if the derived values are non-finite.
    pub fn from_apparent_directions(
        body_dir: Direction,
        sun_dir: Direction,
    ) -> Result<Self, EventsError<Infallible>> {
        let ub = body_dir.as_array();
        let us = sun_dir.as_array();
        let dot = clamp_unit(dot3(ub, us));
        let cross = cross3(ub, us);
        let sin_i = norm3(cross);
        if !dot.is_finite() || !sin_i.is_finite() {
            return Err(EventsError::NonFinite);
        }
        Ok(from_cos_sin(-dot, sin_i))
    }

    /// Angular separation (elongation) between body and Sun directions in
    /// `[0, pi]`; equals `pi - phase_angle` for the infinite-distance
    /// approximation.
    ///
    /// # Errors
    ///
    /// Returns [`EventsError::NonFinite`] if the angle is non-finite.
    pub fn elongation_from_directions(
        body_dir: Direction,
        sun_dir: Direction,
    ) -> Result<f64, EventsError<Infallible>> {
        let angle = body_dir.separation(sun_dir);
        if angle.is_finite() {
            Ok(angle)
        } else {
            Err(EventsError::NonFinite)
        }
    }
}
