//! Error types returned by `octant-observer`.

use core::fmt;

/// Errors returned by EOP and leap-second parsers and std file wrappers.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub enum EopError {
    /// Input is not valid UTF-8.
    InvalidUtf8,
    /// A line exceeds the 512-byte parser limit.
    LineTooLong,
    /// The input contains more lines than `EopParseOptions::max_rows`.
    TooManyLines,
    /// The supplied output buffer is too small for the rows in the input.
    CapacityTooSmall,
    /// A field, token, flag or line does not match the supported format.
    InvalidFormat,
    /// A numeric field is `NaN` or infinite.
    NonFinite,
    /// A value lies outside its supported physical or table range.
    OutOfRange,
    /// A calendar year, month or day does not match the MJD field.
    InvalidCalendar,
    /// Sample dates are not strictly increasing.
    NotMonotonic,
    /// Two samples have the same date.
    DuplicateEpoch,
    /// Consecutive sample dates are separated by more than `max_gap_mjd`.
    GapTooLarge,
    /// A record is missing required fields.
    IncompleteRow,
    /// A predicted row was encountered while predictions are rejected.
    PredictionNotAllowed,
    /// Some rows carry CIP offsets (`dX/dY`) and others do not.
    PartialCipOffsets,
    /// Only 0h UTC sampling is supported in this MVP.
    UnsupportedSampling,
    /// The table identifier is empty, contains control characters or is too
    /// long.
    MissingId,
    /// The input contains no data rows.
    EmptyTable,
    /// The resulting table fails `EopTable::new` or `LeapTable::new`.
    InvalidTable,
    /// The input exceeds `EopParseOptions::max_bytes`.
    InputTooLarge,
    /// A path does not refer to a regular file (symlinks are rejected).
    #[cfg(feature = "std")]
    NotRegularFile,
    /// A file-system operation failed while reading a data file.
    #[cfg(feature = "std")]
    Io(std::io::ErrorKind),
}

impl fmt::Display for EopError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8 => f.write_str("EOP/leap input is not valid UTF-8"),
            Self::LineTooLong => f.write_str("EOP/leap line exceeds 512 bytes"),
            Self::TooManyLines => f.write_str("too many lines in EOP/leap input"),
            Self::CapacityTooSmall => f.write_str("output buffer is too small"),
            Self::InvalidFormat => f.write_str("invalid EOP/leap format"),
            Self::NonFinite => f.write_str("non-finite numeric value in EOP/leap data"),
            Self::OutOfRange => f.write_str("EOP/leap value out of range"),
            Self::InvalidCalendar => f.write_str("calendar date does not match MJD"),
            Self::NotMonotonic => f.write_str("EOP/leap dates are not increasing"),
            Self::DuplicateEpoch => f.write_str("duplicate EOP/leap epoch"),
            Self::GapTooLarge => f.write_str("gap between EOP samples is too large"),
            Self::IncompleteRow => f.write_str("incomplete EOP row"),
            Self::PredictionNotAllowed => f.write_str("predicted EOP row is not allowed"),
            Self::PartialCipOffsets => {
                f.write_str("CIP offsets are present only in part of the table")
            }
            Self::UnsupportedSampling => f.write_str("unsupported EOP sampling"),
            Self::MissingId => f.write_str("missing or invalid table identifier"),
            Self::EmptyTable => f.write_str("EOP/leap table is empty"),
            Self::InvalidTable => f.write_str("invalid EOP/leap table"),
            Self::InputTooLarge => f.write_str("EOP/leap input exceeds the byte limit"),
            #[cfg(feature = "std")]
            Self::NotRegularFile => f.write_str("path is not a regular file"),
            #[cfg(feature = "std")]
            Self::Io(_) => f.write_str("I/O error while reading EOP/leap data"),
        }
    }
}

impl core::error::Error for EopError {}

/// Errors returned by rise/set and transit searches.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RiseSetError {
    /// The search window has `start >= end` or a non-finite span.
    InvalidWindow,
    /// The requested window needs more grid samples than `max_samples`.
    WindowTooLong,
    /// A search option is outside its domain.
    InvalidOptions,
    /// A sampled value or result is `NaN` or infinite.
    NonFinite,
    /// An internal source/conversion step failed.
    Source,
    /// A root search did not converge within `max_iter`.
    NoConvergence,
    /// More than one crossing of the same kind was found in the window.
    MultipleCrossings,
}

impl fmt::Display for RiseSetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidWindow => f.write_str("invalid rise/set search window"),
            Self::WindowTooLong => f.write_str("rise/set window exceeds max_samples"),
            Self::InvalidOptions => f.write_str("invalid rise/set search options"),
            Self::NonFinite => f.write_str("non-finite rise/set input or result"),
            Self::Source => f.write_str("rise/set source error"),
            Self::NoConvergence => f.write_str("rise/set root search did not converge"),
            Self::MultipleCrossings => f.write_str("multiple crossings of the same kind"),
        }
    }
}

impl core::error::Error for RiseSetError {}
