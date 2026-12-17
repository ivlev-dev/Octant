//! Evaluation errors.

use core::fmt;

/// Errors produced while evaluating a JPL DE ephemeris.
///
/// The enum is `#[non_exhaustive]`.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EvalError {
    /// The requested body has no segment in this container.
    UnsupportedBody {
        /// Global Octant body identifier.
        body_id: u16,
    },
    /// A required SPK segment `target` relative to `center` is absent, so the
    /// requested derived state cannot be formed.
    MissingSegment {
        /// NAIF target identifier of the missing segment.
        target: i32,
        /// NAIF centre identifier of the missing segment.
        center: i32,
        /// Global Octant body identifier of the requested body.
        body_id: u16,
    },
    /// The requested epoch lies outside the coverage of one required segment.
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
    /// The requested epoch was `NaN` or infinite.
    NonFiniteTime,
    /// A batch output slice does not have the length the input implies.
    LengthMismatch {
        /// Number of output slots the call requires.
        expected: usize,
        /// Number of output slots supplied by the caller.
        found: usize,
    },
}

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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
            Self::NonFiniteTime => f.write_str("Julian date must be finite"),
            Self::LengthMismatch { expected, found } => write!(
                f,
                "output length {found} does not match the {expected} required elements"
            ),
        }
    }
}

impl core::error::Error for EvalError {}
