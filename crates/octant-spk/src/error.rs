//! Errors produced by the numerical v4 reader and evaluators.

use core::fmt;

use octant_data::DataError;

/// Errors produced while parsing or evaluating a numerical v4 container.
///
/// The enum is `#[non_exhaustive]`.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EvalError {
    /// Container parsing, checksum or structural validation failed.
    Container(DataError),
    /// No chain of numerical banks connects the requested target to the
    /// requested center, or a required bank is absent.
    MissingSegment {
        /// Requested NAIF target.
        target: i32,
        /// Requested NAIF center.
        center: i32,
    },
    /// A required bank exists but does not cover the requested epoch.
    OutOfRange {
        /// Bank target identifier.
        target: i32,
        /// Bank center identifier.
        center: i32,
        /// First covered Julian date (TDB) of the bank.
        start_jd: f64,
        /// Last covered Julian date (TDB) of the bank.
        end_jd: f64,
        /// Requested Julian date (TDB).
        jd: f64,
    },
    /// A section uses a frame that is not the canonical ICRF/J2000
    /// equatorial frame.
    UnsupportedFrame {
        /// Frame scheme byte of the offending section.
        frame_scheme: u8,
        /// Frame identifier of the offending section.
        frame_id: i32,
    },
    /// The requested epoch was `NaN` or infinite.
    NonFiniteTime,
    /// A caller-provided output slice does not have the required length.
    LengthMismatch {
        /// Number of output elements required.
        expected: usize,
        /// Number of output elements supplied.
        found: usize,
    },
    /// A numerical encoding is not supported in this build (for example
    /// encoding 7 without `std` or `libm`).
    UnsupportedEncoding {
        /// Numeric encoding identifier.
        encoding: u16,
    },
    /// A record's parameters are inconsistent with the evaluator's domain
    /// (for example a non-positive semi-latus rectum in an elements bank).
    InvalidRecord,
}

impl From<DataError> for EvalError {
    fn from(value: DataError) -> Self {
        Self::Container(value)
    }
}

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Container(error) => write!(f, "{error}"),
            Self::MissingSegment { target, center } => write!(
                f,
                "no numerical bank chain connects target {target} to center {center}"
            ),
            Self::OutOfRange {
                target,
                center,
                start_jd,
                end_jd,
                jd,
            } => write!(
                f,
                "segment {target}<-{center} covers JD {start_jd}..={end_jd}, requested {jd}; numerical ephemerides do not extrapolate"
            ),
            Self::UnsupportedFrame {
                frame_scheme,
                frame_id,
            } => write!(
                f,
                "unsupported numeric frame scheme {frame_scheme}, frame id {frame_id}"
            ),
            Self::NonFiniteTime => f.write_str("epoch must be finite"),
            Self::LengthMismatch { expected, found } => write!(
                f,
                "output length {found} does not match the {expected} required elements"
            ),
            Self::UnsupportedEncoding { encoding } => {
                write!(
                    f,
                    "numeric encoding {encoding} is not supported in this build"
                )
            }
            Self::InvalidRecord => f.write_str("numerical record has invalid parameters"),
        }
    }
}

impl core::error::Error for EvalError {}
