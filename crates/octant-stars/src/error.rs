//! Errors produced by `octant-stars`.

use core::fmt;

/// Errors returned when constructing or validating a star catalog entry.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarError {
    /// A field violates its documented physical or coordinate domain
    /// (for example, a declination outside `[-π/2, π/2]`).
    InvalidField,
    /// A numeric field is `NaN` or infinite.
    NonFinite,
    /// A numeric field or epoch is outside the conservative safety limits.
    OutOfRange,
}

impl fmt::Display for StarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidField => f.write_str("star field is outside its domain"),
            Self::NonFinite => f.write_str("star field must be finite"),
            Self::OutOfRange => f.write_str("star field is outside the supported range"),
        }
    }
}

impl core::error::Error for StarError {}
