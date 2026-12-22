//! Julian/Gregorian calendar, MJD conversion and ISO 8601 formatting.

use core::fmt;

use crate::epoch::{Epoch, SECONDS_PER_DAY, split_jd_parts};
use crate::error::TimeError;
use crate::leap::LeapTable;
use crate::math::floor;
use crate::scale::UniformScale;

/// Minimum supported astronomical year (`-4799`).
pub const MIN_YEAR: i32 = -4_799;
/// Maximum supported astronomical year (`9999`).
pub const MAX_YEAR: i32 = 9_999;

/// Minimum supported `Epoch` day (the day of `MIN_YEAR-01-01`).
pub const MIN_DAY: i64 = -2_483_283;
/// Maximum supported `Epoch` day (the day of `MAX_YEAR-12-31`).
pub const MAX_DAY: i64 = 2_921_939;

/// Reference MJD of the Gregorian calendar reform (1582-10-15).
///
/// The date is `-100_840` in the standard Modified Julian Date system
/// (`MJD 0 = 1858-11-17`).
pub const GREGORIAN_REFORM_MJD: i64 = -100_840;

/// Calendar system used to interpret years, months and days.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Calendar {
    /// Proleptic Gregorian calendar (leap years divisible by 4, except
    /// centuries not divisible by 400).
    Gregorian,
    /// Proleptic Julian calendar (every year divisible by 4 is a leap year).
    Julian,
}

/// A civil calendar date with astronomical year numbering (year 0 = 1 BCE).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CivilDate {
    /// Astronomical year in `MIN_YEAR..=MAX_YEAR`.
    pub year: i32,
    /// Month in `1..=12`.
    pub month: u8,
    /// Day of month in `1..=days_in_month`.
    pub day: u8,
}

/// A civil date and time of day.
///
/// `second` is normally in `[0, 60)`. On a UTC leap second it may be in
/// `[60, 61)` (with `hour = 23`, `minute = 59`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CivilDateTime {
    /// Calendar date.
    pub date: CivilDate,
    /// Hour in `0..=23`.
    pub hour: u8,
    /// Minute in `0..=59`.
    pub minute: u8,
    /// Seconds, including fractional part.
    pub second: f64,
}

/// Returns whether `year` is a leap year in `cal`.
#[must_use]
pub fn is_leap_year(cal: Calendar, year: i32) -> bool {
    match cal {
        Calendar::Gregorian => {
            year.rem_euclid(4) == 0 && (year.rem_euclid(100) != 0 || year.rem_euclid(400) == 0)
        }
        Calendar::Julian => year.rem_euclid(4) == 0,
    }
}

/// Number of days in the given month.
///
/// # Errors
///
/// Returns [`TimeError::OutOfRange`] for a year outside
/// `MIN_YEAR..=MAX_YEAR` and [`TimeError::InvalidCalendarDate`] for a month
/// outside `1..=12`.
pub fn days_in_month(cal: Calendar, year: i32, month: u8) -> Result<u8, TimeError> {
    if !(MIN_YEAR..=MAX_YEAR).contains(&year) {
        return Err(TimeError::OutOfRange);
    }
    if !(1..=12).contains(&month) {
        return Err(TimeError::InvalidCalendarDate);
    }
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if is_leap_year(cal, year) {
                29
            } else {
                28
            }
        }
    };
    Ok(days)
}

/// Converts a calendar date to a Modified Julian Date (MJD at 0h).
///
/// The Gregorian and Julian calendars are selected explicitly; no automatic
/// reform at 1582 is applied.
///
/// # Errors
///
/// Returns [`TimeError::OutOfRange`] for a year outside the supported range
/// and [`TimeError::InvalidCalendarDate`] for an invalid month or day.
pub fn ymd_to_mjd(cal: Calendar, year: i32, month: u8, day: u8) -> Result<i64, TimeError> {
    if !(MIN_YEAR..=MAX_YEAR).contains(&year) {
        return Err(TimeError::OutOfRange);
    }
    let days = days_in_month(cal, year, month)?;
    if day == 0 || day > days {
        return Err(TimeError::InvalidCalendarDate);
    }
    let y = i64::from(year);
    let m = i64::from(month);
    let d = i64::from(day);
    let a = (14 - m) / 12;
    let y_adj = y + 4800 - a;
    let m_adj = m + 12 * a - 3;
    let jdn = match cal {
        Calendar::Gregorian => {
            d + (153 * m_adj + 2) / 5 + 365 * y_adj + y_adj / 4 - y_adj / 100 + y_adj / 400 - 32_045
        }
        Calendar::Julian => d + (153 * m_adj + 2) / 5 + 365 * y_adj + y_adj / 4 - 32_083,
    };
    Ok(jdn - 2_400_001)
}

/// Converts a Modified Julian Date (at 0h) to a civil date.
///
/// # Errors
///
/// Returns [`TimeError::OutOfRange`] when the resulting year is outside
/// `MIN_YEAR..=MAX_YEAR`.
pub fn mjd_to_ymd(cal: Calendar, mjd: i64) -> Result<CivilDate, TimeError> {
    let jdn = i128::from(mjd) + 2_400_001;
    let (year, month, day) = match cal {
        Calendar::Gregorian => {
            let a = jdn + 32_044;
            let b = (4 * a + 3) / 146_097;
            let c = a - (146_097 * b) / 4;
            let d = (4 * c + 3) / 1_461;
            let e = c - (1_461 * d) / 4;
            let m = (5 * e + 2) / 153;
            let day = e - (153 * m + 2) / 5 + 1;
            let month = m + 3 - 12 * (m / 10);
            let year = 100 * b + d - 4800 + m / 10;
            (year, month, day)
        }
        Calendar::Julian => {
            let c = jdn + 32_082;
            let d = (4 * c + 3) / 1_461;
            let e = c - (1_461 * d) / 4;
            let m = (5 * e + 2) / 153;
            let day = e - (153 * m + 2) / 5 + 1;
            let month = m + 3 - 12 * (m / 10);
            let year = d - 4800 + m / 10;
            (year, month, day)
        }
    };
    if year < i128::from(MIN_YEAR) || year > i128::from(MAX_YEAR) {
        return Err(TimeError::OutOfRange);
    }
    Ok(CivilDate {
        year: year as i32,
        month: month as u8,
        day: day as u8,
    })
}

/// Parses the supported subset of ISO 8601 date-time strings.
///
/// Supported forms are `YYYY-MM-DDTHH:MM:SS[.fraction][Z]` and
/// `YYYY-MM-DD HH:MM:SS[.fraction][Z]`, with an optional leading minus sign
/// for astronomical years. Time-zone offsets, week dates, ordinal dates and
/// hour `24` are rejected. A syntactic `SS = 60` is returned to the caller;
/// [`Epoch::<Utc>::parse_utc_iso8601`] validates it against a leap table.
///
/// The returned flag is `true` when the input ended with `Z`.
///
/// # Errors
///
/// Returns [`TimeError::InvalidFormat`] for malformed syntax,
/// [`TimeError::InvalidTime`] for out-of-range hour/minute/second and
/// [`TimeError::InvalidCalendarDate`] or [`TimeError::OutOfRange`] for
/// invalid or unsupported dates.
pub fn parse_iso8601(s: &str) -> Result<(CivilDateTime, bool), TimeError> {
    let bytes = s.as_bytes();
    let mut pos = 0_usize;

    let negative_year = if bytes.first() == Some(&b'-') {
        pos = 1;
        true
    } else {
        false
    };
    let year = if negative_year {
        -parse_4_digits(bytes, pos)?
    } else {
        parse_4_digits(bytes, pos)?
    };
    pos += 4;

    // Remaining fixed form: -MM-DDTHH:MM:SS (15 bytes).
    if bytes.len() < pos + 15 {
        return Err(TimeError::InvalidFormat);
    }
    if bytes[pos] != b'-'
        || bytes[pos + 3] != b'-'
        || !matches!(bytes[pos + 6], b'T' | b' ')
        || bytes[pos + 9] != b':'
        || bytes[pos + 12] != b':'
    {
        return Err(TimeError::InvalidFormat);
    }
    let month = parse_2_digits(bytes, pos + 1)?;
    let day = parse_2_digits(bytes, pos + 4)?;
    let hour = parse_2_digits(bytes, pos + 7)?;
    let minute = parse_2_digits(bytes, pos + 10)?;
    let second_whole = parse_2_digits(bytes, pos + 13)?;
    pos += 15;

    let mut fraction = 0.0_f64;
    if pos < bytes.len() && bytes[pos] == b'.' {
        pos += 1;
        let start = pos;
        let mut value = 0_u32;
        let mut digits = 0_u32;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            digits += 1;
            if digits > 9 {
                return Err(TimeError::InvalidFormat);
            }
            value = value * 10 + u32::from(bytes[pos] - b'0');
            pos += 1;
        }
        if pos == start {
            return Err(TimeError::InvalidFormat);
        }
        let mut scale = 1_u32;
        for _ in 0..digits {
            scale *= 10;
        }
        fraction = f64::from(value) / f64::from(scale);
    }

    let has_z = if pos < bytes.len() && bytes[pos] == b'Z' {
        pos += 1;
        true
    } else {
        false
    };
    if pos != bytes.len() {
        return Err(TimeError::InvalidFormat);
    }

    if month > 12 || day == 0 || day > 31 {
        return Err(TimeError::InvalidCalendarDate);
    }
    let date = CivilDate {
        year,
        month: month as u8,
        day: day as u8,
    };
    // Validate the calendar date (also rejects day 29 February in non-leap
    // years and years outside the supported range).
    let _ = ymd_to_mjd(Calendar::Gregorian, date.year, date.month, date.day)?;

    if hour > 23 || minute > 59 || second_whole > 60 {
        return Err(TimeError::InvalidTime);
    }
    Ok((
        CivilDateTime {
            date,
            hour: hour as u8,
            minute: minute as u8,
            second: f64::from(second_whole) + fraction,
        },
        has_z,
    ))
}

fn parse_2_digits(bytes: &[u8], start: usize) -> Result<u32, TimeError> {
    if start + 2 > bytes.len()
        || !bytes[start].is_ascii_digit()
        || !bytes[start + 1].is_ascii_digit()
    {
        return Err(TimeError::InvalidFormat);
    }
    Ok(u32::from(bytes[start] - b'0') * 10 + u32::from(bytes[start + 1] - b'0'))
}

fn parse_4_digits(bytes: &[u8], start: usize) -> Result<i32, TimeError> {
    if start + 4 > bytes.len() {
        return Err(TimeError::InvalidFormat);
    }
    let mut value = 0_i32;
    for &byte in &bytes[start..start + 4] {
        if !byte.is_ascii_digit() {
            return Err(TimeError::InvalidFormat);
        }
        value = value * 10 + i32::from(byte - b'0');
    }
    Ok(value)
}

fn split_rounded_seconds(
    seconds_of_day: f64,
    frac_digits: u8,
) -> Result<(u32, u32, u32), TimeError> {
    if frac_digits > 9 {
        return Err(TimeError::OutOfRange);
    }
    const POW10: [u32; 10] = [
        1,
        10,
        100,
        1_000,
        10_000,
        100_000,
        1_000_000,
        10_000_000,
        100_000_000,
        1_000_000_000,
    ];
    if !seconds_of_day.is_finite() || seconds_of_day < 0.0 {
        return Err(TimeError::OutOfRange);
    }
    let scale = POW10[frac_digits as usize];
    let whole_f = floor(seconds_of_day);
    let frac = seconds_of_day - whole_f;
    let mut units = floor(frac * f64::from(scale) + 0.5) as u32;
    let mut whole = whole_f as u32;
    if units >= scale {
        units -= scale;
        whole += 1;
    }
    Ok((whole, units, scale))
}

fn write_digits(
    out: &mut [u8],
    pos: &mut usize,
    value: u32,
    width: usize,
) -> Result<(), TimeError> {
    let mut divisor = 1_u32;
    for _ in 1..width {
        divisor *= 10;
    }
    for _ in 0..width {
        let digit = (value / divisor) % 10;
        if *pos >= out.len() {
            return Err(TimeError::OutOfRange);
        }
        out[*pos] = b'0' + digit as u8;
        *pos += 1;
        if divisor > 1 {
            divisor /= 10;
        }
    }
    Ok(())
}

struct IsoBufferFields {
    date: CivilDate,
    hour: u8,
    minute: u8,
    second: u8,
    frac_units: u32,
    frac_digits: u8,
    has_z: bool,
}

fn write_iso_buffer(fields: IsoBufferFields, out: &mut [u8]) -> Result<usize, TimeError> {
    let IsoBufferFields {
        date,
        hour,
        minute,
        second,
        frac_units,
        frac_digits,
        has_z,
    } = fields;
    let year_digits = 4 + usize::from(date.year < 0);
    let mut required = year_digits + 15;
    if frac_digits > 0 {
        required += 1 + frac_digits as usize;
    }
    if has_z {
        required += 1;
    }
    if out.len() < required {
        return Err(TimeError::OutOfRange);
    }
    let mut pos = 0_usize;
    let year_abs = date.year.unsigned_abs();
    if date.year < 0 {
        out[pos] = b'-';
        pos += 1;
    }
    write_digits(out, &mut pos, year_abs, 4)?;
    out[pos] = b'-';
    pos += 1;
    write_digits(out, &mut pos, u32::from(date.month), 2)?;
    out[pos] = b'-';
    pos += 1;
    write_digits(out, &mut pos, u32::from(date.day), 2)?;
    out[pos] = b'T';
    pos += 1;
    write_digits(out, &mut pos, u32::from(hour), 2)?;
    out[pos] = b':';
    pos += 1;
    write_digits(out, &mut pos, u32::from(minute), 2)?;
    out[pos] = b':';
    pos += 1;
    write_digits(out, &mut pos, u32::from(second), 2)?;
    if frac_digits > 0 {
        out[pos] = b'.';
        pos += 1;
        let mut divisor = 1_u32;
        for _ in 1..frac_digits {
            divisor *= 10;
        }
        for _ in 0..frac_digits {
            let digit = (frac_units / divisor) % 10;
            out[pos] = b'0' + digit as u8;
            pos += 1;
            if divisor > 1 {
                divisor /= 10;
            }
        }
    }
    if has_z {
        out[pos] = b'Z';
        pos += 1;
    }
    Ok(pos)
}

impl CivilDateTime {
    /// Formats this civil date/time as ISO 8601 into a caller buffer.
    ///
    /// `frac_digits` must be in `0..=9`; the fractional second is rounded
    /// half-up and carries into the next second, minute, hour or day.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::OutOfRange`] for `frac_digits > 9`, a buffer
    /// shorter than the resulting string, or a date outside the supported
    /// range, and [`TimeError::InvalidTime`] for invalid fields.
    pub fn format_iso8601(self, frac_digits: u8, out: &mut [u8]) -> Result<usize, TimeError> {
        let mjd = ymd_to_mjd(
            Calendar::Gregorian,
            self.date.year,
            self.date.month,
            self.date.day,
        )?;
        if self.hour > 23 || self.minute > 59 || !self.second.is_finite() {
            return Err(TimeError::InvalidTime);
        }
        if self.second < 0.0 || self.second >= 61.0 {
            return Err(TimeError::InvalidTime);
        }
        let leap_label = self.second >= 60.0;
        if leap_label && (self.hour != 23 || self.minute != 59) {
            return Err(TimeError::InvalidTime);
        }
        let seconds_of_day =
            f64::from(self.hour) * 3600.0 + f64::from(self.minute) * 60.0 + self.second;
        let (whole, units, _scale) = split_rounded_seconds(seconds_of_day, frac_digits)?;
        let mut day = mjd;
        let mut whole = whole;
        if leap_label {
            if whole >= 86401 {
                whole -= 86401;
                day = day.checked_add(1).ok_or(TimeError::OutOfRange)?;
            }
        } else if whole >= 86400 {
            whole -= 86400;
            day = day.checked_add(1).ok_or(TimeError::OutOfRange)?;
        }
        let date = mjd_to_ymd(Calendar::Gregorian, day)?;
        let hour = (whole / 3600) as u8;
        let minute = ((whole % 3600) / 60) as u8;
        let second = (whole % 60) as u8;
        let (hour, minute, second) = if whole == 86400 && leap_label {
            (23, 59, 60)
        } else {
            (hour, minute, second)
        };
        write_iso_buffer(
            IsoBufferFields {
                date,
                hour,
                minute,
                second,
                frac_units: units,
                frac_digits,
                has_z: false,
            },
            out,
        )
    }
}

impl fmt::Display for CivilDateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.date.year < 0 {
            write!(f, "-{:04}", self.date.year.unsigned_abs())?;
        } else {
            write!(f, "{:04}", self.date.year)?;
        }
        write!(
            f,
            "-{:02}-{:02}T{:02}:{:02}:",
            self.date.month, self.date.day, self.hour, self.minute
        )?;
        let whole = floor(self.second) as u32;
        write!(f, "{whole:02}")?;
        let frac = self.second - floor(self.second);
        if frac > 0.0 {
            let mut units = floor(frac * 1_000_000_000.0 + 0.5) as u64;
            if units >= 1_000_000_000 {
                units = 999_999_999;
            }
            if units > 0 {
                f.write_str(".")?;
                let mut digits = 9_u32;
                while units % 10 == 0 && digits > 1 {
                    units /= 10;
                    digits -= 1;
                }
                let mut divisor = 1_u64;
                for _ in 1..digits {
                    divisor *= 10;
                }
                for _ in 0..digits {
                    let digit = (units / divisor) % 10;
                    write!(f, "{digit}")?;
                    if divisor > 1 {
                        divisor /= 10;
                    }
                }
            }
        }
        Ok(())
    }
}

impl<S: UniformScale> Epoch<S> {
    /// Converts a uniform-scale epoch to a civil date/time in `cal`.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::OutOfRange`] if the day falls outside the
    /// supported calendar range.
    pub fn to_civil(self, cal: Calendar) -> Result<CivilDateTime, TimeError> {
        let mjd = 51_544_i64
            .checked_add(self.day())
            .ok_or(TimeError::OutOfRange)?;
        let date = mjd_to_ymd(cal, mjd)?;
        let sec = self.seconds_of_day();
        let hour = floor(sec / 3600.0) as u8;
        let rem = sec - f64::from(hour) * 3600.0;
        let minute = floor(rem / 60.0) as u8;
        let second = rem - f64::from(minute) * 60.0;
        Ok(CivilDateTime {
            date,
            hour,
            minute,
            second,
        })
    }

    /// Constructs a uniform-scale epoch from a civil date/time in `cal`.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::InvalidCalendarDate`], [`TimeError::InvalidTime`],
    /// [`TimeError::NonFinite`] or [`TimeError::OutOfRange`] for invalid
    /// fields.
    pub fn from_civil(cal: Calendar, datetime: CivilDateTime) -> Result<Self, TimeError> {
        let mjd = ymd_to_mjd(
            cal,
            datetime.date.year,
            datetime.date.month,
            datetime.date.day,
        )?;
        if datetime.hour > 23 || datetime.minute > 59 {
            return Err(TimeError::InvalidTime);
        }
        if !datetime.second.is_finite() {
            return Err(TimeError::NonFinite);
        }
        if !(0.0..60.0).contains(&datetime.second) {
            return Err(TimeError::InvalidTime);
        }
        let day = mjd.checked_sub(51_544).ok_or(TimeError::OutOfRange)?;
        let sec =
            f64::from(datetime.hour) * 3600.0 + f64::from(datetime.minute) * 60.0 + datetime.second;
        Self::new(day, sec)
    }

    /// Converts to a civil date/time and formats it as ISO 8601 in `cal`.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::OutOfRange`] for `frac_digits > 9` or a buffer
    /// shorter than the resulting string.
    pub fn format_iso8601(
        self,
        cal: Calendar,
        frac_digits: u8,
        out: &mut [u8],
    ) -> Result<usize, TimeError> {
        let (whole, units, _scale) = split_rounded_seconds(self.seconds_of_day(), frac_digits)?;
        let mut day = self.day();
        let mut whole = whole;
        if whole >= 86400 {
            whole -= 86400;
            day = day.checked_add(1).ok_or(TimeError::OutOfRange)?;
        }
        let mjd = 51_544_i64.checked_add(day).ok_or(TimeError::OutOfRange)?;
        let date = mjd_to_ymd(cal, mjd)?;
        let hour = (whole / 3600) as u8;
        let minute = ((whole % 3600) / 60) as u8;
        let second = (whole % 60) as u8;
        write_iso_buffer(
            IsoBufferFields {
                date,
                hour,
                minute,
                second,
                frac_units: units,
                frac_digits,
                has_z: false,
            },
            out,
        )
    }
}

impl Epoch<crate::Utc> {
    /// Constructs a UTC epoch from normalized-invariant parts and a leap table.
    ///
    /// `sec` must lie in `[0, 86401)` on a leap day and `[0, 86400)` on an
    /// ordinary day. A value exactly equal to `86401` on a leap day carries
    /// into the next day. Hours before 1960 (the start of the leap table)
    /// return [`TimeError::LeapSecondUnknown`].
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::NonFinite`], [`TimeError::OutOfRange`],
    /// [`TimeError::LeapSecondUnknown`] or [`TimeError::NotLeapSecond`].
    pub fn new(day: i64, sec: f64, leap: &LeapTable) -> Result<Self, TimeError> {
        leap.normalize_utc(day, sec)
    }

    /// Alias for [`Epoch::<Utc>::new`].
    ///
    /// # Errors
    ///
    /// See [`Epoch::<Utc>::new`].
    pub fn from_parts(day: i64, sec: f64, leap: &LeapTable) -> Result<Self, TimeError> {
        leap.normalize_utc(day, sec)
    }

    /// Constructs a UTC epoch from an arbitrary two-part Julian Date.
    ///
    /// # Leap seconds
    ///
    /// Julian Dates use nominal 86 400-second days, so a leap second is
    /// normalized into the following day and this constructor never returns
    /// `sec >= 86400`. In particular
    /// `Epoch::<Utc>::jd_parts` followed by `from_jd_parts` maps `2016-12-31T23:59:60.5` to
    /// `2017-01-01T00:00:00.5` (it is not invertible inside the leap-second
    /// interval). Use [`Epoch::<Utc>::new`] or
    /// [`Epoch::<Utc>::from_civil`] to preserve the leap-second label.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Epoch::<Utc>::new`] plus
    /// [`TimeError::OutOfRange`] for non-representable dates.
    pub fn from_jd_parts(d1: f64, d2: f64, leap: &LeapTable) -> Result<Self, TimeError> {
        let (day, sec) = split_jd_parts(d1, d2)?;
        leap.normalize_utc(day, sec)
    }

    /// Constructs a UTC epoch from a Modified Julian Date with fraction.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Epoch::<Utc>::new`].
    pub fn from_mjd(mjd: f64, leap: &LeapTable) -> Result<Self, TimeError> {
        if !mjd.is_finite() {
            return Err(TimeError::NonFinite);
        }
        if mjd.abs() > 1.0e12 {
            return Err(TimeError::OutOfRange);
        }
        let mjd_floor = floor(mjd);
        let frac = mjd - mjd_floor;
        let day = (mjd_floor as i64)
            .checked_sub(51_544)
            .ok_or(TimeError::OutOfRange)?;
        leap.normalize_utc(day, frac * SECONDS_PER_DAY)
    }

    /// Parses an ISO 8601 UTC timestamp using the leap-second table.
    ///
    /// A second value of `60` (or `60.xxx`) is accepted only at `23:59` on a
    /// confirmed leap day. The optional trailing `Z` is accepted but not
    /// required.
    ///
    /// # Errors
    ///
    /// Propagates parsing errors and returns [`TimeError::NotLeapSecond`] or
    /// [`TimeError::LeapSecondUnknown`] according to the leap table policy.
    pub fn parse_utc_iso8601(s: &str, leap: &LeapTable) -> Result<Self, TimeError> {
        let (datetime, _has_z) = parse_iso8601(s)?;
        Self::from_civil(Calendar::Gregorian, datetime, leap)
    }

    /// Constructs a UTC epoch from a civil date/time using the leap table.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::InvalidTime`] for invalid time fields and the
    /// exceptions of [`Epoch::<Utc>::new`] for coverage/leap-second checks.
    pub fn from_civil(
        cal: Calendar,
        datetime: CivilDateTime,
        leap: &LeapTable,
    ) -> Result<Self, TimeError> {
        let mjd = ymd_to_mjd(
            cal,
            datetime.date.year,
            datetime.date.month,
            datetime.date.day,
        )?;
        if datetime.hour > 23 || datetime.minute > 59 {
            return Err(TimeError::InvalidTime);
        }
        if !datetime.second.is_finite() {
            return Err(TimeError::NonFinite);
        }
        if datetime.second < 0.0 || datetime.second >= 61.0 {
            return Err(TimeError::InvalidTime);
        }
        let day = mjd.checked_sub(51_544).ok_or(TimeError::OutOfRange)?;
        let sec = if datetime.second >= 60.0 {
            if datetime.hour != 23 || datetime.minute != 59 {
                return Err(TimeError::InvalidTime);
            }
            86_400.0 + (datetime.second - 60.0)
        } else {
            f64::from(datetime.hour) * 3600.0 + f64::from(datetime.minute) * 60.0 + datetime.second
        };
        leap.normalize_utc(day, sec)
    }

    /// Converts a UTC epoch to a civil date/time in `cal`.
    ///
    /// Leap seconds are returned as `hour = 23`, `minute = 59`,
    /// `second in [60, 61)`.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::LeapSecondUnknown`] if the day is not covered by
    /// the table (practically unreachable for a constructed `Epoch<Utc>`).
    pub fn to_civil(self, cal: Calendar, leap: &LeapTable) -> Result<CivilDateTime, TimeError> {
        let day = self.day();
        let mjd = 51_544_i64.checked_add(day).ok_or(TimeError::OutOfRange)?;
        let date = mjd_to_ymd(cal, mjd)?;
        let _ = leap.tai_minus_utc(day, 0.0)?;
        let sec = self.seconds_of_day();
        if sec >= 86_400.0 {
            if !leap.is_leap_day(day) {
                return Err(TimeError::NotLeapSecond);
            }
            return Ok(CivilDateTime {
                date,
                hour: 23,
                minute: 59,
                second: 60.0 + (sec - 86_400.0),
            });
        }
        let hour = floor(sec / 3600.0) as u8;
        let rem = sec - f64::from(hour) * 3600.0;
        let minute = floor(rem / 60.0) as u8;
        let second = rem - f64::from(minute) * 60.0;
        Ok(CivilDateTime {
            date,
            hour,
            minute,
            second,
        })
    }

    /// Formats a UTC epoch as Gregorian ISO 8601 with a trailing `Z`.
    ///
    /// `frac_digits` must be in `0..=9`. Rounding half-up carries into the
    /// next leap second, second, minute, hour or day as appropriate.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::OutOfRange`] for `frac_digits > 9` or a buffer
    /// shorter than the resulting string, and leap-table errors for uncoverd
    /// epochs.
    pub fn format_utc_iso8601(
        self,
        leap: &LeapTable,
        frac_digits: u8,
        out: &mut [u8],
    ) -> Result<usize, TimeError> {
        let mut day = self.day();
        let _ = leap.tai_minus_utc(day, 0.0)?;
        let is_leap = leap.is_leap_day(day);
        let day_len = if is_leap { 86_401.0 } else { 86_400.0 };
        let sec = self.seconds_of_day();
        if sec < 0.0 || sec >= day_len {
            return Err(if sec >= 86_400.0 && !is_leap {
                TimeError::NotLeapSecond
            } else {
                TimeError::OutOfRange
            });
        }
        let (whole, units, _scale) = split_rounded_seconds(sec, frac_digits)?;
        let mut whole = whole;
        let mut leap_second = false;
        if is_leap && whole >= 86_400 {
            if whole == 86_400 {
                leap_second = true;
            } else {
                whole -= 86_401;
                day = day.checked_add(1).ok_or(TimeError::OutOfRange)?;
            }
        } else if whole >= 86_400 {
            whole -= 86_400;
            day = day.checked_add(1).ok_or(TimeError::OutOfRange)?;
        }
        let mjd = 51_544_i64.checked_add(day).ok_or(TimeError::OutOfRange)?;
        let date = mjd_to_ymd(Calendar::Gregorian, mjd)?;
        let (hour, minute, second) = if leap_second {
            (23, 59, 60)
        } else {
            (
                (whole / 3600) as u8,
                ((whole % 3600) / 60) as u8,
                (whole % 60) as u8,
            )
        };
        write_iso_buffer(
            IsoBufferFields {
                date,
                hour,
                minute,
                second,
                frac_units: units,
                frac_digits,
                has_z: true,
            },
            out,
        )
    }
}

/// Convenience free function mirroring [`CivilDateTime::format_iso8601`].
///
/// # Errors
///
/// See [`CivilDateTime::format_iso8601`].
pub fn format_iso8601(
    datetime: CivilDateTime,
    frac_digits: u8,
    out: &mut [u8],
) -> Result<usize, TimeError> {
    datetime.format_iso8601(frac_digits, out)
}
