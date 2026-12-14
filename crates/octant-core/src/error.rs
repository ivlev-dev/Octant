//! Error types.

use core::fmt;

/// Errors produced when constructing a [`crate::JulianDate`].
///
/// The enum is `#[non_exhaustive]` so future checked constructors or time-scale
/// conversions can add variants without a breaking change. Match with a
/// wildcard arm when handling it exhaustively.
///
/// # Example
///
/// ```
/// use octant_core::{JulianDate, Tdb, TimeError};
///
/// assert_eq!(
///     JulianDate::<Tdb>::from_jd(f64::NAN),
///     Err(TimeError::NonFinite)
/// );
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeError {
    /// The Julian date was `NaN` or infinite.
    NonFinite,
}

impl fmt::Display for TimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite => f.write_str("Julian date must be finite"),
        }
    }
}

impl core::error::Error for TimeError {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::ToString;

    #[test]
    fn display_is_stable() {
        assert_eq!(
            TimeError::NonFinite.to_string(),
            "Julian date must be finite"
        );
    }
}
