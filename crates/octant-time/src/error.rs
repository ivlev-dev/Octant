//! Errors produced by `octant-time`.

use core::fmt;

/// Errors returned by time, calendar, leap-second and EOP operations.
///
/// The enum is `#[non_exhaustive]` so future operations can add variants
/// without a breaking change. Match it with a wildcard arm when handling it
/// exhaustively.
///
/// # Example
///
/// ```
/// use octant_time::{Calendar, TimeError, ymd_to_mjd};
///
/// assert_eq!(
///     ymd_to_mjd(Calendar::Gregorian, 1900, 2, 29),
///     Err(TimeError::InvalidCalendarDate)
/// );
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeError {
    /// An epoch, delta or table value was `NaN` or infinite.
    NonFinite,
    /// A day, year, second count or arithmetic result is outside the
    /// supported range (including overflow).
    OutOfRange,
    /// A calendar month or day is invalid for the selected calendar.
    InvalidCalendarDate,
    /// An hour, minute or second field is invalid.
    InvalidTime,
    /// An ISO 8601 string does not have the supported form.
    InvalidFormat,
    /// UTC is undefined before 1960, or a leap second is attempted on a day
    /// whose status is not confirmed by the leap-second table.
    LeapSecondUnknown,
    /// A second `>= 86400` was supplied for an ordinary, covered UTC day.
    NotLeapSecond,
    /// No EOP sample covers the requested TAI epoch, or the EOP table does
    /// not cover the requested UT1 epoch.
    MissingEop,
    /// A caller-supplied table is empty, unsorted, contains duplicates or
    /// non-finite values, or has an empty identifier.
    InvalidTable,
}

impl fmt::Display for TimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite => f.write_str("time value must be finite"),
            Self::OutOfRange => f.write_str("time value is outside the supported range"),
            Self::InvalidCalendarDate => f.write_str("invalid calendar date"),
            Self::InvalidTime => f.write_str("invalid time of day"),
            Self::InvalidFormat => f.write_str("invalid ISO 8601 time string"),
            Self::LeapSecondUnknown => {
                f.write_str("UTC or leap-second status is unknown for this epoch")
            }
            Self::NotLeapSecond => f.write_str("second 60 is only valid on a leap-second day"),
            Self::MissingEop => f.write_str("no Earth-orientation sample covers this epoch"),
            Self::InvalidTable => f.write_str("invalid lookup table"),
        }
    }
}

impl core::error::Error for TimeError {}

#[cfg(test)]
mod tests {
    use super::TimeError;
    use std::string::ToString;

    #[test]
    fn display_messages_are_stable() {
        assert_eq!(
            TimeError::MissingEop.to_string(),
            "no Earth-orientation sample covers this epoch"
        );
        assert_eq!(
            TimeError::LeapSecondUnknown.to_string(),
            "UTC or leap-second status is unknown for this epoch"
        );
    }
}
