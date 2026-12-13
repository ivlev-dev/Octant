//! Evaluation errors.

use core::fmt;

/// Errors produced while evaluating a VSOP87 dataset.
///
/// The enum is non-exhaustive so that future theories can add variants without
/// a breaking release.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EvalError {
    /// The requested Julian date lies outside the body's validity interval.
    ///
    /// Use the dataset's `extrapolate()` view to evaluate outside the
    /// interval explicitly.
    OutOfRange {
        /// Global body identifier.
        body_id: u16,
        /// First valid Julian date.
        start_jd: f64,
        /// Last valid Julian date.
        end_jd: f64,
        /// Requested Julian date.
        jd: f64,
    },
    /// An output slice does not have the same length as the matching input.
    ///
    /// Batch entry points such as `Dataset::states_into` write into a caller
    /// slice and therefore need the lengths to agree; they never allocate.
    LengthMismatch {
        /// Number of inputs (times or bodies).
        expected: usize,
        /// Number of output elements supplied by the caller.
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
            Self::LengthMismatch { expected, found } => {
                write!(
                    f,
                    "output length {found} does not match the {expected} input elements"
                )
            }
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
            body_id: 1,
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
