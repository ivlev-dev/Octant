//! Errors returned by reference-frame operations.

use core::fmt;

use octant_time::TimeError;

/// Errors returned by frame transformations, time-scale conversions and
/// geodetic coordinate conversions.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FrameError {
    /// A coordinate, angle or other numeric input is not finite.
    NonFinite,
    /// A numeric input lies outside the supported domain.
    OutOfRange,
    /// A time-scale or calendar conversion failed.
    Time(TimeError),
    /// The requested precession-nutation model is not available in this build.
    ModelUnavailable,
    /// Earth orientation parameters are not finite or define an invalid CIP.
    InvalidOrientation,
    /// Geodetic or geocentric WGS84 coordinates are outside the valid domain.
    GeodeticDomain,
}

impl From<TimeError> for FrameError {
    fn from(error: TimeError) -> Self {
        Self::Time(error)
    }
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite => f.write_str("non-finite numeric input"),
            Self::OutOfRange => f.write_str("numeric input out of range"),
            Self::Time(error) => write!(f, "time error: {error}"),
            Self::ModelUnavailable => f.write_str("precession-nutation model unavailable"),
            Self::InvalidOrientation => f.write_str("invalid Earth orientation parameters"),
            Self::GeodeticDomain => f.write_str("geodetic coordinates out of domain"),
        }
    }
}

impl core::error::Error for FrameError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Time(error) => Some(error),
            _ => None,
        }
    }
}
