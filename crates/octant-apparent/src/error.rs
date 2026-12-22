//! Errors returned by `octant-apparent`.

use core::fmt;

use octant_frames::FrameError;
use octant_time::TimeError;

/// Errors encountered while building or using an [`ObserverState`].
///
/// [`ObserverState`]: crate::ObserverState
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ObserverError {
    /// The geodetic site coordinates are outside the WGS84 domain.
    InvalidSite,
    /// Weather parameters are outside their physical domain (reserved for
    /// `octant-observer`).
    InvalidWeather,
    /// An Earth/Sun or observer state contains non-finite values or is
    /// physically invalid.
    InvalidState,
    /// No Earth-orientation sample covers the requested epoch.
    MissingEop,
    /// A time-scale, calendar or EOP conversion failed.
    Time(TimeError),
    /// A reference-frame transformation failed.
    Frame(FrameError),
    /// The caller-supplied ephemeris adapter failed.
    Ephemeris,
    /// A numeric result is not finite.
    NonFinite,
    /// A numeric input or result is outside its supported domain.
    OutOfRange,
}

impl fmt::Display for ObserverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSite => f.write_str("invalid observer site coordinates"),
            Self::InvalidWeather => f.write_str("invalid weather parameters"),
            Self::InvalidState => f.write_str("invalid barycentric or observer state"),
            Self::MissingEop => f.write_str("Earth orientation is not available for this epoch"),
            Self::Time(error) => write!(f, "time error: {error}"),
            Self::Frame(error) => write!(f, "frame error: {error}"),
            Self::Ephemeris => f.write_str("ephemeris adapter error"),
            Self::NonFinite => f.write_str("non-finite observer state value"),
            Self::OutOfRange => f.write_str("observer value out of range"),
        }
    }
}

impl core::error::Error for ObserverError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Time(error) => Some(error),
            Self::Frame(error) => Some(error),
            _ => None,
        }
    }
}

impl From<TimeError> for ObserverError {
    fn from(error: TimeError) -> Self {
        Self::Time(error)
    }
}

impl From<FrameError> for ObserverError {
    fn from(error: FrameError) -> Self {
        Self::Frame(error)
    }
}

/// Errors returned by apparent-place calculations.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ApparentError {
    /// A numeric value is `NaN` or infinite.
    NonFinite,
    /// A numeric value lies outside its supported domain.
    OutOfRange,
    /// A star catalog entry is invalid.
    InvalidStar,
    /// A state vector is non-finite or invalid.
    InvalidState,
    /// An observer state is invalid.
    InvalidObserver,
    /// A time conversion failed.
    Time(TimeError),
    /// A reference-frame transformation failed.
    Frame(FrameError),
    /// An observer construction or geometry error occurred.
    Observer(ObserverError),
    /// A caller-supplied ephemeris adapter failed.
    Ephemeris,
    /// An iterative solution did not converge within the configured limit.
    NoConvergence,
    /// The requested option is reserved and not implemented in this build.
    UnsupportedOption,
}

impl fmt::Display for ApparentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite => f.write_str("non-finite astrometric input or result"),
            Self::OutOfRange => f.write_str("astrometric value out of range"),
            Self::InvalidStar => f.write_str("invalid star catalog entry"),
            Self::InvalidState => f.write_str("invalid state vector"),
            Self::InvalidObserver => f.write_str("invalid observer state"),
            Self::Time(error) => write!(f, "time error: {error}"),
            Self::Frame(error) => write!(f, "frame error: {error}"),
            Self::Observer(error) => write!(f, "observer error: {error}"),
            Self::Ephemeris => f.write_str("ephemeris adapter error"),
            Self::NoConvergence => f.write_str("iterative solution did not converge"),
            Self::UnsupportedOption => f.write_str("requested option is not supported"),
        }
    }
}

impl core::error::Error for ApparentError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Time(error) => Some(error),
            Self::Frame(error) => Some(error),
            Self::Observer(error) => Some(error),
            _ => None,
        }
    }
}

impl From<TimeError> for ApparentError {
    fn from(error: TimeError) -> Self {
        Self::Time(error)
    }
}

impl From<FrameError> for ApparentError {
    fn from(error: FrameError) -> Self {
        Self::Frame(error)
    }
}

impl From<ObserverError> for ApparentError {
    fn from(error: ObserverError) -> Self {
        Self::Observer(error)
    }
}
