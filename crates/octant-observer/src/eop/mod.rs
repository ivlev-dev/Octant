//! EOP and leap-second parsers.
//!
//! The core parsers are allocation-free: they write into caller-provided
//! slices and never depend on `std`, `alloc` or `libm`. With the `std`
//! feature, `EopFile` and `LeapFile` own their parsed vectors and can
//! read bounded regular files.
//!
//! Inputs are treated as untrusted bytes: every slice access is bounds
//! checked, numeric fields are strictly ASCII decimals, dates are verified
//! against the Gregorian calendar, and all errors are represented by
//! [`EopError`].

mod c04;
mod finals;
mod leap;
#[cfg(feature = "std")]
mod std_io;

pub use c04::parse_c04_into;
pub use finals::parse_finals2000a_into;
pub use leap::{parse_leap_dat_into, parse_leap_seconds_into};
#[cfg(feature = "std")]
pub use std_io::{EopFile, LeapFile};

use core::fmt;

use octant_time::{EopSample, EopTable, LeapEntry, LeapTable, TimeError};

pub use crate::error::EopError;

/// Maximum accepted line length in bytes.
pub(crate) const MAX_LINE_LENGTH: usize = 512;
/// Maximum accepted table identifier length in bytes.
pub(crate) const MAX_ID_LENGTH: usize = 128;
/// `DAS2R` re-exported for submodules.
pub(crate) const ARCSEC_TO_RAD: f64 = octant_time::DAS2R;
/// Bound for `|UT1 - UTC|` in seconds.
pub(crate) const MAX_ABS_UT1_MINUS_UTC: f64 = 2.0;
/// Bound for `|xp|, |yp|` in radians (1 arcsecond).
pub(crate) const MAX_ABS_POLAR_RAD: f64 = ARCSEC_TO_RAD;
/// Bound for `|dX|, |dY|` in radians (100 milliarcseconds).
pub(crate) const MAX_ABS_CIP_RAD: f64 = 0.1 * ARCSEC_TO_RAD;
/// `MJD` of `day = 0` in `octant-time`.
pub(crate) const MJD_DAY_ZERO: i64 = 51_544;
/// Minimum supported MJD.
pub(crate) const MIN_SUPPORTED_MJD: i64 = MJD_DAY_ZERO + octant_time::MIN_DAY;
/// Maximum supported MJD.
pub(crate) const MAX_SUPPORTED_MJD: i64 = MJD_DAY_ZERO + octant_time::MAX_DAY;
/// NTP epoch (1900-01-01) as MJD.
pub(crate) const NTP_EPOCH_MJD: i64 = 15_020;
/// Julian Date of MJD zero.
pub(crate) const JD_MJD_ZERO: f64 = 2_400_000.5;

/// Policy for IERS `finals2000A` prediction rows (`P` flags).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PredictionPolicy {
    /// Reject predicted rows and any row carrying a `P` flag.
    Reject,
    /// Accept predicted rows and record their count in [`EopMeta`].
    Allow,
}

/// Limits and policy for EOP/leap parsers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EopParseOptions {
    /// Treatment of `P` prediction flags in `finals2000A`.
    pub predictions: PredictionPolicy,
    /// Maximum input size in bytes (default 64 MiB).
    pub max_bytes: usize,
    /// Maximum number of physical input lines (default 1,000,000).
    pub max_rows: usize,
    /// Maximum gap between consecutive sample MJDs (default 1 day).
    pub max_gap_mjd: i64,
    /// Maximum number of header/comment/blank lines before the first data
    /// line (default 256).
    ///
    /// Header and comment lines may contain ASCII tabs; data lines are
    /// stricter and reject all control characters (including tab).
    pub max_header_lines: usize,
}

impl Default for EopParseOptions {
    fn default() -> Self {
        Self {
            predictions: PredictionPolicy::Reject,
            max_bytes: 64 * 1024 * 1024,
            max_rows: 1_000_000,
            max_gap_mjd: 1,
            max_header_lines: 256,
        }
    }
}

/// Summary metadata of a parsed EOP table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EopMeta {
    /// Whether the accepted rows carry CIP offsets `dX/dY`.
    pub has_cip_offsets: bool,
    /// Number of accepted rows that carried a prediction flag.
    pub predicted_rows: usize,
    /// Number of accepted samples.
    pub row_count: usize,
    /// First sample MJD (0h UTC).
    pub start_mjd: i64,
    /// Last sample MJD (0h UTC).
    pub end_mjd: i64,
}

/// Borrowed, validated view of EOP samples parsed into a caller buffer.
#[derive(Clone, Copy, Debug)]
pub struct ParsedEop<'a> {
    samples: &'a [EopSample],
    meta: EopMeta,
    id: &'a str,
}

impl<'a> ParsedEop<'a> {
    /// Parsed samples.
    #[must_use]
    pub fn samples(&self) -> &'a [EopSample] {
        self.samples
    }

    /// Table metadata.
    #[must_use]
    pub fn meta(&self) -> EopMeta {
        self.meta
    }

    /// Table identifier.
    #[must_use]
    pub fn id(&self) -> &'a str {
        self.id
    }

    /// Number of parsed samples.
    #[must_use]
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// Returns `true` when no samples were parsed (normally impossible for a
    /// successful parse, since empty tables are rejected).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Builds a validated [`EopTable`] over the parsed samples.
    ///
    /// # Errors
    ///
    /// Propagates [`EopTable::new`] errors.
    pub fn table(&self) -> Result<EopTable<'a>, TimeError> {
        EopTable::new(self.samples, self.id)
    }
}

/// Borrowed, validated view of leap-second entries parsed into a caller
/// buffer.
#[derive(Clone, Copy, Debug)]
pub struct ParsedLeap<'a> {
    entries: &'a [LeapEntry],
    id: &'a str,
    first_mjd: i64,
    last_mjd: i64,
}

impl<'a> ParsedLeap<'a> {
    /// Parsed leap-second entries.
    #[must_use]
    pub fn entries(&self) -> &'a [LeapEntry] {
        self.entries
    }

    /// Table identifier.
    #[must_use]
    pub fn id(&self) -> &'a str {
        self.id
    }

    /// First entry MJD.
    #[must_use]
    pub fn first_mjd(&self) -> i64 {
        self.first_mjd
    }

    /// Last entry MJD.
    #[must_use]
    pub fn last_mjd(&self) -> i64 {
        self.last_mjd
    }

    /// Number of parsed entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no entries were parsed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Builds a validated [`LeapTable`] over the parsed entries.
    ///
    /// # Errors
    ///
    /// Propagates [`LeapTable::new`] errors.
    pub fn table(&self) -> Result<LeapTable<'a>, TimeError> {
        LeapTable::new(self.entries, self.id)
    }
}

/// Iterator over lines without allocating.
pub(crate) struct ByteLines<'a> {
    rest: &'a [u8],
}

impl<'a> ByteLines<'a> {
    pub(crate) fn new(input: &'a [u8]) -> Self {
        Self { rest: input }
    }
}

impl<'a> Iterator for ByteLines<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        match self.rest.iter().position(|&b| b == b'\n') {
            Some(pos) => {
                let (line, after) = self.rest.split_at(pos);
                self.rest = after.get(1..).unwrap_or(&[]);
                Some(line)
            }
            None => {
                let line = self.rest;
                self.rest = &[];
                Some(line)
            }
        }
    }
}

/// Validates a table identifier.
pub(crate) fn validate_id(id: &str) -> Result<(), EopError> {
    if id.is_empty() || id.len() > MAX_ID_LENGTH {
        return Err(EopError::MissingId);
    }
    if id.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(EopError::MissingId);
    }
    Ok(())
}

/// Validates common options and input byte length.
pub(crate) fn validate_input(input: &[u8], opts: &EopParseOptions) -> Result<(), EopError> {
    if opts.max_gap_mjd < 0 {
        return Err(EopError::OutOfRange);
    }
    if input.len() > opts.max_bytes {
        return Err(EopError::InputTooLarge);
    }
    core::str::from_utf8(input).map_err(|_| EopError::InvalidUtf8)?;
    Ok(())
}

/// Counts a physical line, strips a trailing `\r`, and enforces the line
/// length bound.
///
/// Character validation is intentionally split from line framing so that
/// comment/header lines can accept ASCII tabs while data lines stay strict;
/// callers use [`check_comment_line`] or [`check_data_line`] accordingly.
pub(crate) fn check_line<'a>(
    raw: &'a [u8],
    lines_seen: &mut usize,
    max_rows: usize,
) -> Result<&'a [u8], EopError> {
    *lines_seen = lines_seen.checked_add(1).ok_or(EopError::TooManyLines)?;
    if *lines_seen > max_rows {
        return Err(EopError::TooManyLines);
    }
    let line = raw.strip_suffix(b"\r").unwrap_or(raw);
    if line.len() > MAX_LINE_LENGTH {
        return Err(EopError::LineTooLong);
    }
    Ok(line)
}

/// Validates a comment/header/blank line: printable bytes plus ASCII tab are
/// accepted; other ASCII control characters and DEL are rejected.
pub(crate) fn check_comment_line(line: &[u8]) -> Result<(), EopError> {
    if line.iter().any(|&b| (b < 0x20 && b != b'\t') || b == 0x7f) {
        return Err(EopError::InvalidFormat);
    }
    Ok(())
}

/// Validates a strict data line: all ASCII control characters (including
/// tab) and DEL are rejected.
pub(crate) fn check_data_line(line: &[u8]) -> Result<(), EopError> {
    if line.iter().any(|&b| b < 0x20 || b == 0x7f) {
        return Err(EopError::InvalidFormat);
    }
    Ok(())
}

/// Returns whether a line is empty or consists only of ASCII spaces/tabs.
pub(crate) fn is_blank_line(line: &[u8]) -> bool {
    line.iter().all(|&b| b == b' ' || b == b'\t')
}

/// Returns the first non-space/tab byte of a logical line.
pub(crate) fn first_non_blank(line: &[u8]) -> Option<u8> {
    line.iter().find(|&&b| b != b' ' && b != b'\t').copied()
}

/// Returns the line after skipping leading ASCII spaces/tabs.
pub(crate) fn trim_start_blank(line: &[u8]) -> &[u8] {
    let start = line
        .iter()
        .position(|&b| b != b' ' && b != b'\t')
        .unwrap_or(line.len());
    line.get(start..).unwrap_or(&[])
}

/// Trims ASCII spaces from both ends of a field.
pub(crate) fn trim_spaces(mut bytes: &[u8]) -> &[u8] {
    while let [b' ', rest @ ..] = bytes {
        bytes = rest;
    }
    while let [rest @ .., b' '] = bytes {
        bytes = rest;
    }
    bytes
}

/// Returns whether a field is empty or spaces only.
pub(crate) fn is_blank(bytes: &[u8]) -> bool {
    trim_spaces(bytes).is_empty()
}

/// Parses an ASCII decimal integer (no exponent, no underscores).
pub(crate) fn parse_i64_field(field: &[u8]) -> Result<i64, EopError> {
    let trimmed = trim_spaces(field);
    if trimmed.is_empty() {
        return Err(EopError::InvalidFormat);
    }
    let (negative, digits) = match trimmed.first() {
        Some(b'-') => (true, trimmed.get(1..).unwrap_or(&[])),
        Some(b'+') => (false, trimmed.get(1..).unwrap_or(&[])),
        _ => (false, trimmed),
    };
    if digits.is_empty() {
        return Err(EopError::InvalidFormat);
    }
    let mut value = 0_i64;
    for &byte in digits {
        if !byte.is_ascii_digit() {
            return Err(EopError::InvalidFormat);
        }
        let digit = i64::from(byte - b'0');
        value = value
            .checked_mul(10)
            .and_then(|v| v.checked_add(digit))
            .ok_or(EopError::OutOfRange)?;
    }
    if negative {
        value.checked_neg().ok_or(EopError::OutOfRange)
    } else {
        Ok(value)
    }
}

/// Parses an unsigned integer (decimal ASCII only).
pub(crate) fn parse_u64_field(field: &[u8]) -> Result<u64, EopError> {
    let trimmed = trim_spaces(field);
    if trimmed.is_empty() {
        return Err(EopError::InvalidFormat);
    }
    let mut value = 0_u64;
    for &byte in trimmed {
        if !byte.is_ascii_digit() {
            return Err(EopError::InvalidFormat);
        }
        let digit = u64::from(byte - b'0');
        value = value
            .checked_mul(10)
            .and_then(|v| v.checked_add(digit))
            .ok_or(EopError::OutOfRange)?;
    }
    Ok(value)
}

/// Parses an optional decimal ASCII field.
///
/// Rejects `NaN`, infinities, exponents, underscores and any non-decimal
/// syntax. Explicit `NaN`/`Inf` spellings are reported as
/// [`EopError::NonFinite`].
pub(crate) fn parse_decimal_opt(field: &[u8]) -> Result<Option<f64>, EopError> {
    let trimmed = trim_spaces(field);
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > 64 {
        return Err(EopError::InvalidFormat);
    }
    let unsigned = match trimmed.first() {
        Some(b'+' | b'-') => trimmed.get(1..).unwrap_or(&[]),
        _ => trimmed,
    };
    if equals_ascii_case(unsigned, b"nan")
        || equals_ascii_case(unsigned, b"inf")
        || equals_ascii_case(unsigned, b"infinity")
    {
        return Err(EopError::NonFinite);
    }
    let mut digits_before = 0_usize;
    let mut digits_after = 0_usize;
    let mut seen_dot = false;
    for &byte in trimmed {
        match byte {
            b'+' | b'-' => {}
            b'.' if !seen_dot => seen_dot = true,
            b'0'..=b'9' => {
                if seen_dot {
                    digits_after += 1;
                } else {
                    digits_before += 1;
                }
            }
            _ => return Err(EopError::InvalidFormat),
        }
    }
    // Signs are only allowed as the first character.
    if let Some(rest) = trimmed.get(1..) {
        if rest.iter().any(|&b| b == b'+' || b == b'-') {
            return Err(EopError::InvalidFormat);
        }
    }
    if digits_before + digits_after == 0 {
        return Err(EopError::InvalidFormat);
    }
    let text = core::str::from_utf8(trimmed).map_err(|_| EopError::InvalidUtf8)?;
    let value = text.parse::<f64>().map_err(|_| EopError::InvalidFormat)?;
    if !value.is_finite() {
        return Err(EopError::NonFinite);
    }
    Ok(Some(value))
}

/// Parses a required decimal ASCII field.
pub(crate) fn parse_decimal_required(field: &[u8]) -> Result<f64, EopError> {
    match parse_decimal_opt(field)? {
        Some(value) => Ok(value),
        None => Err(EopError::InvalidFormat),
    }
}

fn equals_ascii_case(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|(&x, &y)| x.eq_ignore_ascii_case(&y))
}

/// Parses an integer-valued MJD that may be written with a `.00` suffix.
///
/// A nonzero fractional part returns [`EopError::UnsupportedSampling`].
pub(crate) fn parse_mjd_whole(field: &[u8]) -> Result<i64, EopError> {
    let trimmed = trim_spaces(field);
    if trimmed.is_empty() {
        return Err(EopError::InvalidFormat);
    }
    let (negative, body) = match trimmed.first() {
        Some(b'-') => (true, trimmed.get(1..).unwrap_or(&[])),
        Some(b'+') => (false, trimmed.get(1..).unwrap_or(&[])),
        _ => (false, trimmed),
    };
    let (whole, frac) = match body.iter().position(|&b| b == b'.') {
        Some(pos) => (
            body.get(..pos).unwrap_or(&[]),
            body.get(pos + 1..).unwrap_or(&[]),
        ),
        None => (body, &[][..]),
    };
    if whole.is_empty() {
        return Err(EopError::InvalidFormat);
    }
    let mut value = 0_i64;
    for &byte in whole {
        if !byte.is_ascii_digit() {
            return Err(EopError::InvalidFormat);
        }
        let digit = i64::from(byte - b'0');
        value = value
            .checked_mul(10)
            .and_then(|v| v.checked_add(digit))
            .ok_or(EopError::OutOfRange)?;
    }
    let mut fractional_nonzero = false;
    for &byte in frac {
        if !byte.is_ascii_digit() {
            return Err(EopError::InvalidFormat);
        }
        if byte != b'0' {
            fractional_nonzero = true;
        }
    }
    if fractional_nonzero {
        return Err(EopError::UnsupportedSampling);
    }
    let signed = if negative {
        value.checked_neg().ok_or(EopError::OutOfRange)?
    } else {
        value
    };
    if !(MIN_SUPPORTED_MJD..=MAX_SUPPORTED_MJD).contains(&signed) {
        return Err(EopError::OutOfRange);
    }
    Ok(signed)
}

/// Checks a Gregorian civil date against an MJD.
pub(crate) fn check_ymd_mjd(year: i32, month: u8, day: u8, mjd: i64) -> Result<(), EopError> {
    let computed = octant_time::ymd_to_mjd(octant_time::Calendar::Gregorian, year, month, day)
        .map_err(|_| EopError::InvalidCalendar)?;
    if computed != mjd {
        return Err(EopError::InvalidCalendar);
    }
    Ok(())
}

/// Parses an I/P flag field. Returns `None` for blank, `Some(true)` for `P`.
pub(crate) fn parse_flag_opt(field: &[u8]) -> Result<Option<bool>, EopError> {
    match trim_spaces(field) {
        [] => Ok(None),
        [b'I'] => Ok(Some(false)),
        [b'P'] => Ok(Some(true)),
        _ => Err(EopError::InvalidFormat),
    }
}

/// Validates physical ranges of converted EOP fields.
pub(crate) fn validate_eop_values(
    ut1_minus_utc: f64,
    xp: f64,
    yp: f64,
    dx: f64,
    dy: f64,
) -> Result<(), EopError> {
    if !(ut1_minus_utc.is_finite()
        && xp.is_finite()
        && yp.is_finite()
        && dx.is_finite()
        && dy.is_finite())
    {
        return Err(EopError::NonFinite);
    }
    if ut1_minus_utc.abs() > MAX_ABS_UT1_MINUS_UTC
        || xp.abs() > MAX_ABS_POLAR_RAD
        || yp.abs() > MAX_ABS_POLAR_RAD
        || dx.abs() > MAX_ABS_CIP_RAD
        || dy.abs() > MAX_ABS_CIP_RAD
    {
        return Err(EopError::OutOfRange);
    }
    Ok(())
}

/// Checks monotonic dates and the configured maximum gap.
pub(crate) fn check_dates(
    previous: Option<i64>,
    mjd: i64,
    max_gap_mjd: i64,
) -> Result<(), EopError> {
    if let Some(prev) = previous {
        if mjd == prev {
            return Err(EopError::DuplicateEpoch);
        }
        if mjd < prev {
            return Err(EopError::NotMonotonic);
        }
        if mjd.checked_sub(prev).ok_or(EopError::OutOfRange)? > max_gap_mjd {
            return Err(EopError::GapTooLarge);
        }
    }
    Ok(())
}

/// Writes a sample into `out` at `index`.
pub(crate) fn write_eop(
    out: &mut [EopSample],
    index: usize,
    sample: EopSample,
) -> Result<(), EopError> {
    let slot = out.get_mut(index).ok_or(EopError::CapacityTooSmall)?;
    *slot = sample;
    Ok(())
}

/// Writes a leap entry into `out` at `index`.
pub(crate) fn write_leap(
    out: &mut [LeapEntry],
    index: usize,
    entry: LeapEntry,
) -> Result<(), EopError> {
    let slot = out.get_mut(index).ok_or(EopError::CapacityTooSmall)?;
    *slot = entry;
    Ok(())
}

/// Rounds a finite `f64` to the nearest integer (ties toward positive
/// infinity) using the crate's deterministic math.
pub(crate) fn round_u64(value: f64) -> i64 {
    let rounded = octant_time::__math::floor(value + 0.5);
    // Values have already been range-checked before reaching this helper.
    if rounded >= i64::MAX as f64 {
        i64::MAX
    } else if rounded <= i64::MIN as f64 {
        i64::MIN
    } else {
        rounded as i64
    }
}

impl fmt::Display for ParsedEop<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({} samples)", self.id, self.samples.len())
    }
}
