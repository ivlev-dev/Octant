//! Errors produced while opening or evaluating PCK orientations.

use core::fmt;

use octant_data::DataError;

/// Errors produced by the PCK orientation reader and evaluator.
///
/// The enum is `#[non_exhaustive]` and implements [`core::error::Error`]
/// without `std`.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PckError {
    /// Container, checksum, section or PCK payload validation failed.
    Container(DataError),
    /// The container has no PCK orientation section.
    MissingPck,
    /// The container has more than one PCK orientation section.
    MultiplePck,
    /// No frame group matches the requested `(body_id, frame_class_id)`.
    MissingFrame {
        /// Requested NAIF body identifier.
        body_id: i32,
        /// Requested NAIF frame class identifier.
        frame_class_id: i32,
    },
    /// No frame group exists for the requested body.
    MissingBody {
        /// Requested NAIF body identifier.
        body_id: i32,
    },
    /// The body has more than one frame class and requires an explicit
    /// `frame_class_id`.
    AmbiguousBodyFrame {
        /// NAIF body identifier shared by the frames.
        body_id: i32,
        /// Number of distinct frame classes for the body.
        count: usize,
    },
    /// The frame uses an inertial base frame other than J2000 (`1`).
    UnsupportedBaseFrame {
        /// Base frame identifier found in the segment descriptor.
        found: i32,
    },
    /// The frame uses a base frame scheme other than NAIF (`1`).
    UnsupportedFrameScheme {
        /// Base frame scheme byte found in the segment descriptor.
        found: u8,
    },
    /// The requested epoch is outside the frame coverage or inside a gap.
    OutOfRange {
        /// NAIF body identifier of the requested frame.
        body_id: i32,
        /// NAIF frame class identifier of the requested frame.
        frame_class_id: i32,
        /// First covered Julian date (TDB) of the frame.
        coverage_start_jd: f64,
        /// Last covered Julian date (TDB) of the frame.
        coverage_end_jd: f64,
        /// Requested Julian date (TDB).
        jd: f64,
    },
    /// The requested epoch is `NaN` or infinite.
    NonFiniteTime,
    /// Evaluation produced a non-finite angle, angle rate or matrix element.
    NonFiniteEvaluation,
    /// An output slice does not match the number of requested epochs.
    LengthMismatch {
        /// Number of epochs supplied.
        expected: usize,
        /// Number of output elements supplied.
        found: usize,
    },
    /// The evaluated rotation is not orthonormal with determinant `+1`.
    InvalidMatrix,
}

impl From<DataError> for PckError {
    fn from(value: DataError) -> Self {
        Self::Container(value)
    }
}

impl fmt::Display for PckError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Container(error) => write!(formatter, "{error}"),
            Self::MissingPck => formatter.write_str("container has no PCK orientation section"),
            Self::MultiplePck => {
                formatter.write_str("container has more than one PCK orientation section")
            }
            Self::MissingFrame {
                body_id,
                frame_class_id,
            } => write!(
                formatter,
                "no PCK frame for body {body_id}, frame class {frame_class_id}"
            ),
            Self::MissingBody { body_id } => {
                write!(formatter, "no PCK frame for body {body_id}")
            }
            Self::AmbiguousBodyFrame { body_id, count } => write!(
                formatter,
                "body {body_id} has {count} PCK frames; select a frame class explicitly"
            ),
            Self::UnsupportedBaseFrame { found } => write!(
                formatter,
                "unsupported PCK base frame {found} (supported: 1 = J2000)"
            ),
            Self::UnsupportedFrameScheme { found } => write!(
                formatter,
                "unsupported PCK base frame scheme {found} (supported: 1 = NAIF)"
            ),
            Self::OutOfRange {
                body_id,
                frame_class_id,
                coverage_start_jd,
                coverage_end_jd,
                jd,
            } => write!(
                formatter,
                "PCK frame body {body_id} class {frame_class_id} covers JD {coverage_start_jd}..={coverage_end_jd}, requested {jd}; PCK orientations do not extrapolate"
            ),
            Self::NonFiniteTime => formatter.write_str("epoch must be finite"),
            Self::NonFiniteEvaluation => {
                formatter.write_str("PCK evaluation produced a non-finite angle, rate or matrix")
            }
            Self::LengthMismatch { expected, found } => write!(
                formatter,
                "output length {found} does not match the {expected} requested epochs"
            ),
            Self::InvalidMatrix => {
                formatter.write_str("PCK rotation matrix is not orthonormal with determinant +1")
            }
        }
    }
}

impl core::error::Error for PckError {}
