//! Unit directions, coordinate tags and ApparentPlace -> true equator /
//! true ecliptic of date helpers.

use core::convert::Infallible;

use octant_apparent::ApparentPlace;
use octant_frames::{FrameError, PnModel};
use octant_time::{
    __math::{atan2, sin_cos, sqrt},
    EarthOrientation, Epoch, Tt,
};

use crate::error::EventsError;
use crate::math::{clamp_unit, cross3, dot3, norm3, wrap_2pi};

/// A validated finite unit direction vector in an unspecified reference
/// frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Direction([f64; 3]);

impl Direction {
    /// Validates finiteness/non-zero length and normalizes `v`.
    ///
    /// # Errors
    ///
    /// Returns [`EventsError::NonFinite`] for non-finite components and
    /// [`EventsError::OutOfRange`] for a zero (or non-finite-norm) vector.
    pub fn new(v: [f64; 3]) -> Result<Self, EventsError<Infallible>> {
        if !v[0].is_finite() || !v[1].is_finite() || !v[2].is_finite() {
            return Err(EventsError::NonFinite);
        }
        let n = norm3(v);
        if !n.is_finite() {
            return Err(EventsError::NonFinite);
        }
        if n == 0.0 {
            return Err(EventsError::OutOfRange);
        }
        let out = [v[0] / n, v[1] / n, v[2] / n];
        if !out[0].is_finite() || !out[1].is_finite() || !out[2].is_finite() {
            return Err(EventsError::OutOfRange);
        }
        Ok(Self(out))
    }

    /// Validates a vector that is already expected to be unit length and
    /// re-normalizes it within a small tolerance.
    ///
    /// # Errors
    ///
    /// Returns [`EventsError::NonFinite`] for non-finite components and
    /// [`EventsError::OutOfRange`] for a zero vector or a length deviating
    /// from 1 by more than `1e-6`.
    pub fn from_unit(v: [f64; 3]) -> Result<Self, EventsError<Infallible>> {
        let dir = Self::new(v)?;
        let n = norm3(v);
        if (n - 1.0).abs() > 1.0e-6 {
            return Err(EventsError::OutOfRange);
        }
        Ok(dir)
    }

    /// Returns the underlying array components.
    #[must_use]
    pub const fn as_array(self) -> [f64; 3] {
        self.0
    }

    /// Dot product with another direction.
    #[must_use]
    pub fn dot(self, other: Self) -> f64 {
        clamp_unit(dot3(self.0, other.0))
    }

    /// Cross product with another direction.
    #[must_use]
    pub fn cross(self, other: Self) -> [f64; 3] {
        cross3(self.0, other.0)
    }

    /// Angular separation in `[0, pi]` via `atan2(||a x b||, a . b)`.
    #[must_use]
    pub fn separation(self, other: Self) -> f64 {
        let c = cross3(self.0, other.0);
        let cn = norm3(c);
        let d = dot3(self.0, other.0);
        if cn.is_finite() && d.is_finite() {
            atan2(cn, d)
        } else {
            f64::NAN
        }
    }
}

/// Pair of unit directions used by separation/elongation searches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DirectionPair {
    /// First direction.
    pub a: Direction,
    /// Second direction.
    pub b: Direction,
}

/// Coordinate convention used by aspect searches and reported in events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AngleCoordinate {
    /// Visible ecliptic longitude in the true ecliptic of date.
    EclipticLongitudeOfDate,
    /// Visible right ascension in the true equator/equinox of date.
    RightAscensionOfDate,
}

fn validate_place(place: &ApparentPlace) -> Result<(), EventsError<Infallible>> {
    let values = [
        place.ra_cirs_rad,
        place.dec_cirs_rad,
        place.unit_cirs[0],
        place.unit_cirs[1],
        place.unit_cirs[2],
    ];
    if values.iter().any(|v| !v.is_finite()) {
        return Err(EventsError::NonFinite);
    }
    let n = norm3(place.unit_cirs);
    if !n.is_finite() {
        return Err(EventsError::NonFinite);
    }
    if n == 0.0 || (n - 1.0).abs() > 1.0e-6 {
        return Err(EventsError::OutOfRange);
    }
    Ok(())
}

/// Converts a CIRS [`ApparentPlace`] to a unit direction in the true equator
/// and equinox of date.
///
/// `tt`, `model` and `orient` must match the epoch, precession-nutation model
/// and Earth orientation used to construct `place`.
///
/// # Errors
///
/// Returns [`EventsError::NonFinite`]/[`EventsError::OutOfRange`] for invalid
/// place fields and [`EventsError::Frame`] for frame-model failures
/// (for example `PnModel::Iau2006_2000A` without the `iau2000a` feature).
pub fn true_equator_of_date(
    place: &ApparentPlace,
    tt: Epoch<Tt>,
    model: PnModel,
    orient: EarthOrientation,
) -> Result<Direction, EventsError<Infallible>> {
    validate_place(place)?;
    let q = octant_frames::gcrs_to_cirs(tt, model, orient).map_err(EventsError::Frame)?;
    let p_gcrs = q.inverse().apply_position(place.unit_cirs);
    let transform =
        octant_frames::icrs_to_true_equator_of_date(tt, model).map_err(EventsError::Frame)?;
    let p_true = transform.apply_position(p_gcrs);
    Direction::new(p_true)
}

/// Converts a CIRS [`ApparentPlace`] to a unit direction in the true ecliptic
/// and equinox of date.
///
/// The obliquity is `obl06(tt) + deps`, where `deps` comes from `nut00b` for
/// `PnModel::Iau2006_2000B` and from `nut06a` for `PnModel::Iau2006_2000A`
/// (requires the `iau2000a` feature). Nutation in longitude is already in the
/// `NPB` rotation and is not added again.
///
/// # Errors
///
/// Returns [`EventsError::NonFinite`]/[`EventsError::OutOfRange`] for invalid
/// place fields and [`EventsError::Frame`] for frame-model failures.
pub fn true_ecliptic_of_date(
    place: &ApparentPlace,
    tt: Epoch<Tt>,
    model: PnModel,
    orient: EarthOrientation,
) -> Result<Direction, EventsError<Infallible>> {
    validate_place(place)?;
    let q = octant_frames::gcrs_to_cirs(tt, model, orient).map_err(EventsError::Frame)?;
    let p_gcrs = q.inverse().apply_position(place.unit_cirs);
    let transform =
        octant_frames::icrs_to_true_equator_of_date(tt, model).map_err(EventsError::Frame)?;
    let p_true = transform.apply_position(p_gcrs);
    let deps = match model {
        PnModel::Iau2006_2000B => octant_frames::nut00b(tt).deps,
        #[cfg(feature = "iau2000a")]
        PnModel::Iau2006_2000A => octant_frames::nut06a(tt).deps,
        _ => return Err(EventsError::Frame(FrameError::ModelUnavailable)),
    };
    let eps = octant_frames::obl06(tt) + deps;
    let (sin_e, cos_e) = sin_cos(eps);
    let x = p_true[0];
    let y = p_true[1];
    let z = p_true[2];
    let y_ecl = y * cos_e + z * sin_e;
    let z_ecl = -y * sin_e + z * cos_e;
    Direction::new([x, y_ecl, z_ecl])
}

/// Ecliptic longitude in `[0, 2*pi)` from a direction (x toward equinox,
/// z toward the pole).
#[must_use]
pub fn longitude_rad(dir: Direction) -> f64 {
    let v = dir.as_array();
    wrap_2pi(atan2(v[1], v[0]))
}

/// Right ascension in `[0, 2*pi)` from a direction.
#[must_use]
pub fn right_ascension_rad(dir: Direction) -> f64 {
    longitude_rad(dir)
}

/// Declination in `[-pi/2, pi/2]` from a direction.
#[must_use]
pub fn declination_rad(dir: Direction) -> f64 {
    let v = dir.as_array();
    atan2(v[2], sqrt(v[0] * v[0] + v[1] * v[1]))
}
