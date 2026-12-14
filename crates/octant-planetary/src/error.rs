//! Evaluation errors.

use core::fmt;

/// Errors produced while evaluating a planetary dataset.
///
/// The enum is non-exhaustive so that later theories can add variants without a
/// breaking release.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EvalError {
    /// The requested body is not part of the theory in this container.
    ///
    /// TOP2013/TOP2010 contain only Jupiter..Pluto, so asking for Mercury from
    /// a TOP container is this error and not [`EvalError::OutOfRange`].
    UnsupportedBody {
        /// Global body identifier.
        body_id: u16,
    },
    /// The requested Julian date lies outside the body's validity interval.
    ///
    /// Use [`crate::Planetary::with_extrapolation`] to obtain a view that
    /// evaluates outside the interval explicitly; note that
    /// [`crate::Planetary::extrapolate`] itself is only a boolean getter, not
    /// an extrapolating view. The caller gets the bounds together with the
    /// request.
    OutOfRange {
        /// Global body identifier.
        body_id: u16,
        /// First valid Julian date (TDB).
        start_jd: f64,
        /// Last valid Julian date (TDB).
        end_jd: f64,
        /// Requested Julian date (TDB).
        jd: f64,
    },
    /// A batch output slice does not have the length the input implies.
    LengthMismatch {
        /// Number of output slots the call requires.
        expected: usize,
        /// Number of output slots supplied by the caller.
        found: usize,
    },
    /// The elliptic elements are degenerate or the Kepler iteration diverged.
    ///
    /// `ELLXYZ` is bounded at 40 iterations and rejects `1 - q^2 - p^2 <= 0`;
    /// this variant is what a caller sees instead of a `NaN` position.
    Degenerate {
        /// Global body identifier.
        body_id: u16,
        /// Requested Julian date (TDB).
        jd: f64,
    },
}

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedBody { body_id } => {
                write!(f, "body {body_id} is not part of this theory")
            }
            Self::OutOfRange {
                body_id,
                start_jd,
                end_jd,
                jd,
            } => write!(
                f,
                "body {body_id} is valid in JD {start_jd}..={end_jd}, requested {jd}; \
                 use with_extrapolation() to evaluate outside"
            ),
            Self::LengthMismatch { expected, found } => write!(
                f,
                "output length {found} does not match the {expected} required elements"
            ),
            Self::Degenerate { body_id, jd } => write!(
                f,
                "body {body_id} has degenerate elliptic elements at JD {jd}"
            ),
        }
    }
}

impl core::error::Error for EvalError {}

#[cfg(test)]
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
        assert!(text.contains("with_extrapolation()"));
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
