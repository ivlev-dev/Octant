// ERFA v2.0.1 (BSD-3-Clause); Copyright (C) 2013-2023 NumFOCUS Foundation; see LICENSE-ERFA

//! WGS84 geodetic and geocentric (ITRS) coordinates.
//!
//! Direct ports of ERFA v2.0.1 `gd2gce.c:eraGd2gce` and
//! `gc2gde.c:eraGc2gde` using the WGS84 ellipsoid parameters of
//! `eform.c:eraEform`.

use core::f64::consts::FRAC_PI_2;

use crate::consts::{abs, normalize_angle};
use crate::error::FrameError;
use crate::math_bridge::{atan2, sin_cos, sqrt};

/// WGS84 semi-major axis in metres.
const WGS84_A_M: f64 = 6_378_137.0;

/// WGS84 flattening: `1 / 298.257223563`.
const WGS84_F: f64 = 1.0 / 298.257_223_563;

/// Largest accepted absolute geodetic height, in metres.
///
/// This is a generous numerical safety bound (far beyond Earth-orbiting
/// altitudes); larger magnitudes are rejected as outside the WGS84 domain
/// rather than risking overflow in the Cartesian conversion.
const MAX_ABS_HEIGHT_M: f64 = 1.0e9;

/// Largest accepted absolute ITRS coordinate, in metres.
///
/// Bounds the closed-form `eralGc2gde` polynomial and prevents intermediate
/// overflow in `x² + y²` and cubic terms.
const MAX_ABS_ITRS_M: f64 = 1.0e10;

/// Computes `sqrt(x² + y²)` without overflow or underflow for bounded finite
/// inputs (scaled hypot).
fn scaled_hypot(x: f64, y: f64) -> f64 {
    let ax = abs(x);
    let ay = abs(y);
    let scale = if ax > ay { ax } else { ay };
    if scale == 0.0 {
        return 0.0;
    }
    let sx = x / scale;
    let sy = y / scale;
    scale * sqrt(sx * sx + sy * sy)
}

/// Geodetic coordinates on the WGS84 ellipsoid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeodeticWgs84 {
    /// Geodetic longitude east of Greenwich, in radians.
    pub lon_rad: f64,
    /// Geodetic latitude, in radians, in `[-π/2, π/2]`.
    pub lat_rad: f64,
    /// Height above the ellipsoid, in metres.
    pub height_m: f64,
}

/// Geocentric Cartesian coordinates in ITRS, in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItrsMeters {
    /// X coordinate in metres.
    pub x_m: f64,
    /// Y coordinate in metres.
    pub y_m: f64,
    /// Z coordinate in metres.
    pub z_m: f64,
}

/// Converts geodetic WGS84 coordinates to ITRS metres.
///
/// Longitude is reduced modulo `2π` with the deterministic `fmod` before
/// evaluating trigonometric functions.
///
/// # Errors
///
/// Returns [`FrameError::GeodeticDomain`] if any field is not finite, if the
/// latitude lies outside `[-π/2, π/2]`, if `|height_m| > 1e9` (numerical
/// safety bound), or if any resulting coordinate is not finite.
#[must_use = "this function returns a Result"]
pub fn geodetic_to_itrs(g: GeodeticWgs84) -> Result<ItrsMeters, FrameError> {
    if !(g.lon_rad.is_finite() && g.lat_rad.is_finite() && g.height_m.is_finite())
        || abs(g.lat_rad) > FRAC_PI_2
        || abs(g.height_m) > MAX_ABS_HEIGHT_M
    {
        return Err(FrameError::GeodeticDomain);
    }

    let lon = normalize_angle(g.lon_rad);
    if !lon.is_finite() {
        return Err(FrameError::GeodeticDomain);
    }
    let (sp, cp) = sin_cos(g.lat_rad);
    let (slon, clon) = sin_cos(lon);
    let w = 1.0 - WGS84_F;
    let w2 = w * w;
    let d = cp * cp + w2 * sp * sp;
    let ac = WGS84_A_M / sqrt(d);
    let as_ = w2 * ac;
    let r = (ac + g.height_m) * cp;
    let x_m = r * clon;
    let y_m = r * slon;
    let z_m = (as_ + g.height_m) * sp;
    if !(x_m.is_finite() && y_m.is_finite() && z_m.is_finite()) {
        return Err(FrameError::GeodeticDomain);
    }
    Ok(ItrsMeters { x_m, y_m, z_m })
}

/// Converts geocentric ITRS metres to geodetic WGS84 coordinates.
///
/// Uses the closed-form Halley scheme of ERFA `eraGc2gde` (Fukushima 2006);
/// no latitude iteration is required.
///
/// # Errors
///
/// Returns [`FrameError::GeodeticDomain`] if any coordinate is not finite,
/// has magnitude above `1e10` m (numerical safety bound), or if the
/// closed-form conversion produces a non-finite latitude or height.
#[must_use = "this function returns a Result"]
pub fn itrs_to_geodetic(p: ItrsMeters) -> Result<GeodeticWgs84, FrameError> {
    if !(p.x_m.is_finite() && p.y_m.is_finite() && p.z_m.is_finite())
        || abs(p.x_m) > MAX_ABS_ITRS_M
        || abs(p.y_m) > MAX_ABS_ITRS_M
        || abs(p.z_m) > MAX_ABS_ITRS_M
    {
        return Err(FrameError::GeodeticDomain);
    }

    let a = WGS84_A_M;
    let f = WGS84_F;
    let aeps2 = a * a * 1e-32;
    let e2 = (2.0 - f) * f;
    let e4t = 1.5 * e2 * e2;
    let ec2 = 1.0 - e2;
    let ec = sqrt(ec2);
    let b = a * ec;

    let x = p.x_m;
    let y = p.y_m;
    let z = p.z_m;
    let rho = scaled_hypot(x, y);
    let p2 = rho * rho;
    let lon = if rho > 0.0 { atan2(y, x) } else { 0.0 };
    let absz = abs(z);

    let (mut lat, height) = if p2 > aeps2 {
        let s0 = absz / a;
        let pn = rho / a;
        let zc = ec * s0;

        let c0 = ec * pn;
        let c02 = c0 * c0;
        let c03 = c02 * c0;
        let s02 = s0 * s0;
        let s03 = s02 * s0;
        let a02 = c02 + s02;
        let a0 = sqrt(a02);
        let a03 = a02 * a0;
        let d0 = zc * a03 + e2 * s03;
        let f0 = pn * a03 - e2 * c03;
        let b0 = e4t * s02 * c02 * pn * (a0 - ec);
        let s1 = d0 * f0 - b0 * s0;
        let cc = ec * (f0 * f0 - b0 * c0);
        let lat = atan2(s1 / cc, 1.0);
        let s12 = s1 * s1;
        let cc2 = cc * cc;
        let denominator = sqrt(s12 + cc2);
        let height = (rho * cc + absz * s1 - a * sqrt(ec2 * s12 + cc2)) / denominator;
        (lat, height)
    } else {
        (FRAC_PI_2, absz - b)
    };

    if z < 0.0 {
        lat = -lat;
    }
    if !(lon.is_finite() && lat.is_finite() && height.is_finite()) {
        return Err(FrameError::GeodeticDomain);
    }

    Ok(GeodeticWgs84 {
        lon_rad: lon,
        lat_rad: lat,
        height_m: height,
    })
}
