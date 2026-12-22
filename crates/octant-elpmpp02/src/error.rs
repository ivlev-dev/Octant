//! Evaluation errors.

use core::fmt;

/// Errors produced while evaluating an ELP/MPP02 dataset.
///
/// The enum is non-exhaustive so that later theories can add variants without a
/// breaking release.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EvalError {
    /// The requested Julian date lies outside the dataset's validity interval.
    ///
    /// Use [`crate::Elpmpp02::extrapolate`] to evaluate outside the interval
    /// explicitly.
    OutOfRange {
        /// Global body identifier (the Moon, `12`).
        body_id: u16,
        /// First valid Julian date (TDB).
        start_jd: f64,
        /// Last valid Julian date (TDB).
        end_jd: f64,
        /// Requested Julian date (TDB).
        jd: f64,
    },
    /// A batch output slice does not have the same length as the input times.
    LengthMismatch {
        /// Number of requested dates.
        expected: usize,
        /// Number of output slots supplied by the caller.
        found: usize,
    },
}

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRange {
                body_id,
                start_jd,
                end_jd,
                jd,
            } => write!(
                f,
                "body {body_id} is valid in JD {start_jd}..={end_jd}, requested {jd}; \
                 use extrapolate() to evaluate outside"
            ),
            Self::LengthMismatch { expected, found } => write!(
                f,
                "output length {found} does not match the {expected} input elements"
            ),
        }
    }
}

impl core::error::Error for EvalError {}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    #[test]
    fn display_mentions_bounds_and_extrapolation() {
        let error = EvalError::OutOfRange {
            body_id: 12,
            start_jd: 10.0,
            end_jd: 20.0,
            jd: 30.0,
        };
        let text = error.to_string();
        assert!(text.contains("extrapolate()"));
        assert!(text.contains("30"));
    }

    #[test]
    fn display_mentions_batch_lengths() {
        let error = EvalError::LengthMismatch {
            expected: 4,
            found: 2,
        };
        let text = error.to_string();
        assert!(text.contains('4') && text.contains('2'), "{text}");
    }
}
