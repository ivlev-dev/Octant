//! Evaluation errors for the JPL DE facade.

use core::fmt;

use octant_data::DataError;

/// Errors produced while parsing or evaluating a JPL DE ephemeris.
///
/// The enum is `#[non_exhaustive]`.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EvalError {
    /// Container parsing, checksum or structural validation failed.
    Container(DataError),
    /// The requested body has no segment in this container.
    UnsupportedBody {
        /// Global Octant body identifier.
        body_id: u16,
    },
    /// A required SPK segment `target` relative to `center` is absent.
    MissingSegment {
        /// NAIF target identifier of the missing segment.
        target: i32,
        /// NAIF centre identifier of the missing segment.
        center: i32,
        /// Global Octant body identifier of the requested body.
        body_id: u16,
    },
    /// The requested epoch lies outside the coverage of a required segment.
    OutOfRange {
        /// Global Octant body identifier of the requested body.
        body_id: u16,
        /// First valid Julian date (TDB) of the segment.
        start_jd: f64,
        /// Last valid Julian date (TDB) of the segment.
        end_jd: f64,
        /// Requested Julian date (TDB).
        jd: f64,
    },
    /// A section uses a frame other than canonical ICRF/J2000 equatorial.
    UnsupportedFrame {
        /// Frame scheme byte.
        frame_scheme: u8,
        /// Frame identifier.
        frame_id: i32,
    },
    /// A numerical encoding is unsupported in this build.
    UnsupportedEncoding {
        /// Numeric encoding identifier.
        encoding: u16,
    },
    /// The requested epoch was `NaN` or infinite.
    NonFiniteTime,
    /// A batch output slice does not have the length the input implies.
    LengthMismatch {
        /// Number of output slots the call requires.
        expected: usize,
        /// Number of output slots supplied by the caller.
        found: usize,
    },
    /// A record contained invalid evaluator parameters.
    InvalidRecord,
}

impl From<DataError> for EvalError {
    fn from(value: DataError) -> Self {
        Self::Container(value)
    }
}

impl From<octant_spk::EvalError> for EvalError {
    fn from(value: octant_spk::EvalError) -> Self {
        Self::from_spk(value, 0)
    }
}

impl EvalError {
    pub(crate) fn from_spk(error: octant_spk::EvalError, body_id: u16) -> Self {
        match error {
            octant_spk::EvalError::Container(data) => Self::Container(data),
            octant_spk::EvalError::MissingSegment { target, center } => Self::MissingSegment {
                target,
                center,
                body_id,
            },
            octant_spk::EvalError::OutOfRange {
                target: _,
                center: _,
                start_jd,
                end_jd,
                jd,
            } => Self::OutOfRange {
                body_id,
                start_jd,
                end_jd,
                jd,
            },
            octant_spk::EvalError::UnsupportedFrame {
                frame_scheme,
                frame_id,
            } => Self::UnsupportedFrame {
                frame_scheme,
                frame_id,
            },
            octant_spk::EvalError::NonFiniteTime => Self::NonFiniteTime,
            octant_spk::EvalError::LengthMismatch { expected, found } => {
                Self::LengthMismatch { expected, found }
            }
            octant_spk::EvalError::UnsupportedEncoding { encoding } => {
                Self::UnsupportedEncoding { encoding }
            }
            octant_spk::EvalError::InvalidRecord => Self::InvalidRecord,
            _ => Self::InvalidRecord,
        }
    }
}

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Container(error) => write!(f, "{error}"),
            Self::UnsupportedBody { body_id } => {
                write!(
                    f,
                    "body {body_id} is not available in this JPL DE container"
                )
            }
            Self::MissingSegment {
                target,
                center,
                body_id,
            } => write!(
                f,
                "body {body_id} requires SPK segment target {target} relative to center {center}, which is absent"
            ),
            Self::OutOfRange {
                body_id,
                start_jd,
                end_jd,
                jd,
            } => write!(
                f,
                "body {body_id} is valid in JD {start_jd}..={end_jd}, requested {jd}; numerical ephemerides do not extrapolate"
            ),
            Self::UnsupportedFrame {
                frame_scheme,
                frame_id,
            } => write!(
                f,
                "unsupported numeric frame scheme {frame_scheme}, frame id {frame_id}"
            ),
            Self::UnsupportedEncoding { encoding } => {
                write!(
                    f,
                    "numeric encoding {encoding} is not supported in this build"
                )
            }
            Self::NonFiniteTime => f.write_str("Julian date must be finite"),
            Self::LengthMismatch { expected, found } => write!(
                f,
                "output length {found} does not match the {expected} required elements"
            ),
            Self::InvalidRecord => f.write_str("numerical record has invalid parameters"),
        }
    }
}

impl core::error::Error for EvalError {}
