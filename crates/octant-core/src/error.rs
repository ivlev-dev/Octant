//! Error types.

use core::fmt;

/// Errors produced when constructing a [`crate::JulianDate`].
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
