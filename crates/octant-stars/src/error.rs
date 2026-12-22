//! Errors produced by `octant-stars`.

use core::fmt;

use octant_data::DataError;

/// Errors returned when constructing or validating a star catalog entry or
/// interpreting validated catalog data.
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
    /// Container parsing, validation or checksum verification failed.
    Container(DataError),
}

impl From<DataError> for StarError {
    fn from(value: DataError) -> Self {
        Self::Container(value)
    }
}

impl fmt::Display for StarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidField => f.write_str("star field is outside its domain"),
            Self::NonFinite => f.write_str("star field must be finite"),
            Self::OutOfRange => f.write_str("star field is outside the supported range"),
            Self::Container(error) => write!(f, "{error}"),
        }
    }
}

impl core::error::Error for StarError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Container(error) => Some(error),
            _ => None,
        }
    }
}
