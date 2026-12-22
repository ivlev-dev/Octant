//! Topocentric observers expressed in GCRS.

use octant_time::{EarthOrientation, Epoch, Tt, Ut1};

use crate::error::FrameError;
use crate::frame::PnModel;
use crate::geodetic::{GeodeticWgs84, geodetic_to_itrs};
use crate::terrestrial::itrs_to_gcrs;

/// A fixed observer on the WGS84 ellipsoid expressed in the GCRS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObserverGcrs {
    /// Geocentric GCRS position in metres.
    pub position_m: [f64; 3],
    /// Velocity relative to the geocentre in metres per second.
    pub velocity_m_per_s: [f64; 3],
}

/// Computes the GCRS position and velocity of a fixed geodetic observer.
///
/// The ITRS position is obtained with [`geodetic_to_itrs`] and rotated to
/// GCRS with [`itrs_to_gcrs`]. A fixed ITRS observer has zero ITRS velocity,
/// so its GCRS velocity comes from the rotation rate alone:
/// `T.rate * r_ITRS / 86400` (this includes the Earth rotation rate and the
/// analytic precession-nutation rate; polar motion `W` has zero rate in the
/// MVP).
///
/// # Errors
///
/// Returns [`FrameError::GeodeticDomain`] for invalid observer coordinates,
/// [`FrameError::InvalidOrientation`] for invalid orientation parameters,
/// [`FrameError::NonFinite`] if the resulting state is not finite, and
/// propagates [`FrameError::ModelUnavailable`].
#[must_use = "this function returns a Result"]
pub fn observer_gcrs(
    observer: GeodeticWgs84,
    tt: Epoch<Tt>,
    ut1: Epoch<Ut1>,
    orient: EarthOrientation,
    model: PnModel,
) -> Result<ObserverGcrs, FrameError> {
    let itrs = geodetic_to_itrs(observer)?;
    let p_itrs = [itrs.x_m, itrs.y_m, itrs.z_m];
    let transform = itrs_to_gcrs(tt, ut1, orient, model)?;
    let (position_m, velocity_m_per_s) = transform.apply_state_per_second(p_itrs, [0.0; 3]);
    if !position_m
        .iter()
        .chain(velocity_m_per_s.iter())
        .all(|value| value.is_finite())
    {
        return Err(FrameError::NonFinite);
    }
    Ok(ObserverGcrs {
        position_m,
        velocity_m_per_s,
    })
}
