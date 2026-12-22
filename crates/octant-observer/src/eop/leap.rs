//! Parsers for `leap-seconds.list` (NTP) and `tai-utc.dat` (USNO/IERS).

use octant_time::{Calendar, LeapEntry, ymd_to_mjd};

use super::{
    ByteLines, EopParseOptions, JD_MJD_ZERO, MAX_SUPPORTED_MJD, MIN_SUPPORTED_MJD, NTP_EPOCH_MJD,
    ParsedLeap, check_comment_line, check_data_line, check_line, first_non_blank, is_blank_line,
    parse_decimal_required, parse_i64_field, parse_u64_field, round_u64, validate_id,
    validate_input, write_leap,
};
use crate::error::EopError;

struct Tokens<'a> {
    rest: &'a [u8],
}

impl<'a> Tokens<'a> {
    fn new(line: &'a [u8]) -> Self {
        Self { rest: line }
    }

    fn next(&mut self) -> Option<&'a [u8]> {
        while let [b' ', rest @ ..] = self.rest {
            self.rest = rest;
        }
        if self.rest.is_empty() {
            return None;
        }
        let rest = self.rest;
        let first = rest.first().copied();
        if matches!(first, Some(b'(' | b')')) {
            self.rest = rest.get(1..).unwrap_or(&[]);
            return rest.get(..1);
        }
        let end = self
            .rest
            .iter()
            .position(|&b| b == b' ' || b == b'(' || b == b')')
            .unwrap_or(self.rest.len());
        let (token, rest) = self.rest.split_at(end);
        self.rest = rest;
        Some(token)
    }
}

fn equals_ascii_ignore_case(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|(&x, &y)| x.eq_ignore_ascii_case(&y))
}

fn finish_leap<'a>(
    out: &'a mut [LeapEntry],
    row_count: usize,
    id: &'a str,
    first_mjd: Option<i64>,
    last_mjd: Option<i64>,
) -> Result<ParsedLeap<'a>, EopError> {
    let (Some(first_mjd), Some(last_mjd)) = (first_mjd, last_mjd) else {
        return Err(EopError::EmptyTable);
    };
    let entries = out.get(..row_count).ok_or(EopError::CapacityTooSmall)?;
    Ok(ParsedLeap {
        entries,
        id,
        first_mjd,
        last_mjd,
    })
}

fn strip_inline_comment(line: &[u8]) -> &[u8] {
    match line.iter().position(|&b| b == b'#') {
        Some(pos) => line.get(..pos).unwrap_or(&[]),
        None => line,
    }
}

/// Parses an NIST/IERS `leap-seconds.list` file into `out`.
///
/// Lines beginning with `#` or `$` are ignored; numeric rows contain
/// `ntp_seconds tai_minus_utc` followed by an optional `#` comment.
/// `ntp_seconds` is seconds since 1900-01-01 (MJD 15020) and must be at an
/// exact 0h boundary. Every produced entry is a constant-offset leap step.
///
/// Leading header/comment/blank lines are bounded by
/// [`EopParseOptions::max_header_lines`] (default 256, enough for the official
/// IERS/NIST file) and may contain ASCII tabs; data lines remain strict and
/// reject all ASCII control characters (including tab).
///
/// # Errors
///
/// Returns `EopError` for malformed rows, non-0h NTP times, duplicate or
/// non-monotonic dates, non-`+1` leap steps, out-of-range values or
/// insufficient output capacity.
pub fn parse_leap_seconds_into<'a>(
    input: &[u8],
    out: &'a mut [LeapEntry],
    opts: EopParseOptions,
    id: &'a str,
) -> Result<ParsedLeap<'a>, EopError> {
    validate_id(id)?;
    validate_input(input, &opts)?;
    if opts.max_gap_mjd < 0 {
        return Err(EopError::OutOfRange);
    }

    let lines = ByteLines::new(input);
    let mut lines_seen = 0_usize;
    let mut header_lines = 0_usize;
    let mut started = false;
    let mut row_count = 0_usize;
    let mut first_mjd: Option<i64> = None;
    let mut last_mjd: Option<i64> = None;
    let mut previous: Option<LeapEntry> = None;

    for raw in lines {
        let line = check_line(raw, &mut lines_seen, opts.max_rows)?;
        if is_blank_line(line) {
            if !started {
                check_comment_line(line)?;
                header_lines = header_lines.checked_add(1).ok_or(EopError::InvalidFormat)?;
                if header_lines > opts.max_header_lines {
                    return Err(EopError::InvalidFormat);
                }
            }
            continue;
        }
        let first_non_space = first_non_blank(line).unwrap_or(b' ');
        if first_non_space == b'#' || first_non_space == b'$' {
            check_comment_line(line)?;
            if !started {
                header_lines = header_lines.checked_add(1).ok_or(EopError::InvalidFormat)?;
                if header_lines > opts.max_header_lines {
                    return Err(EopError::InvalidFormat);
                }
            }
            continue;
        }
        check_data_line(line)?;

        let data = strip_inline_comment(line);
        let mut tokens = Tokens::new(data);
        let ntp_token = tokens.next().ok_or(EopError::InvalidFormat)?;
        let offset_token = tokens.next().ok_or(EopError::InvalidFormat)?;
        if tokens.next().is_some() {
            return Err(EopError::InvalidFormat);
        }
        started = true;

        let ntp_seconds = parse_u64_field(ntp_token)?;
        if ntp_seconds % 86_400 != 0 {
            return Err(EopError::UnsupportedSampling);
        }
        let days_u64 = ntp_seconds / 86_400;
        let days_i64 = i64::try_from(days_u64).map_err(|_| EopError::OutOfRange)?;
        let mjd = NTP_EPOCH_MJD
            .checked_add(days_i64)
            .ok_or(EopError::OutOfRange)?;
        if !(MIN_SUPPORTED_MJD..=MAX_SUPPORTED_MJD).contains(&mjd) {
            return Err(EopError::OutOfRange);
        }

        let offset = parse_i64_field(offset_token)?;
        if offset.unsigned_abs() > 100 {
            return Err(EopError::OutOfRange);
        }
        let entry = LeapEntry {
            mjd,
            ref_mjd: mjd,
            offset_at_ref: offset as f64,
            rate_per_day: 0.0,
        };

        if let Some(prev) = previous {
            if mjd == prev.mjd {
                return Err(EopError::DuplicateEpoch);
            }
            if mjd < prev.mjd {
                return Err(EopError::NotMonotonic);
            }
            // The +1 leap-step rule is enforced by LeapTable::new() when
            // ParsedLeap::table() is called.
            let _ = prev;
        }
        previous = Some(entry);
        if first_mjd.is_none() {
            first_mjd = Some(mjd);
        }
        last_mjd = Some(mjd);
        write_leap(out, row_count, entry)?;
        row_count = row_count.checked_add(1).ok_or(EopError::TooManyLines)?;
    }

    finish_leap(out, row_count, id, first_mjd, last_mjd)
}

/// Parses a USNO/IERS `tai-utc.dat` file into `out`.
///
/// The restricted grammar accepts lines of the form
/// `YYYY MON D [HH:MM:SS] [JD <jd>] TAI-UTC= <value> S [ + (MJD|JD - <ref>) X
/// <rate> S ]`, with optional `#` comments. Pre-1972 drift entries keep
/// `offset_at_ref` and `rate_per_day`; constant entries use `ref_mjd == mjd`.
///
/// Leading header/comment/blank lines are bounded by
/// [`EopParseOptions::max_header_lines`] and may contain ASCII tabs; data
/// lines remain strict and reject all ASCII control characters (including
/// tab).
///
/// # Errors
///
/// Returns `EopError` for unrecognized syntax, invalid dates, non-finite or
/// out-of-range values, duplicate/non-monotonic dates, invalid constant leap
/// steps or insufficient output capacity.
pub fn parse_leap_dat_into<'a>(
    input: &[u8],
    out: &'a mut [LeapEntry],
    opts: EopParseOptions,
    id: &'a str,
) -> Result<ParsedLeap<'a>, EopError> {
    validate_id(id)?;
    validate_input(input, &opts)?;
    if opts.max_gap_mjd < 0 {
        return Err(EopError::OutOfRange);
    }

    let lines = ByteLines::new(input);
    let mut lines_seen = 0_usize;
    let mut header_lines = 0_usize;
    let mut started = false;
    let mut row_count = 0_usize;
    let mut first_mjd: Option<i64> = None;
    let mut last_mjd: Option<i64> = None;
    let mut previous: Option<LeapEntry> = None;

    for raw in lines {
        let line = check_line(raw, &mut lines_seen, opts.max_rows)?;
        if is_blank_line(line) {
            if !started {
                check_comment_line(line)?;
                header_lines = header_lines.checked_add(1).ok_or(EopError::InvalidFormat)?;
                if header_lines > opts.max_header_lines {
                    return Err(EopError::InvalidFormat);
                }
            }
            continue;
        }
        let first_non_space = first_non_blank(line).unwrap_or(b' ');
        if first_non_space == b'#' {
            check_comment_line(line)?;
            if !started {
                header_lines = header_lines.checked_add(1).ok_or(EopError::InvalidFormat)?;
                if header_lines > opts.max_header_lines {
                    return Err(EopError::InvalidFormat);
                }
            }
            continue;
        }
        check_data_line(line)?;

        let data = strip_inline_comment(line);
        let mut tokens = Tokens::new(data);
        let year_token = tokens.next().ok_or(EopError::InvalidFormat)?;
        let month_token = tokens.next().ok_or(EopError::InvalidFormat)?;
        let day_token = tokens.next().ok_or(EopError::InvalidFormat)?;
        let year_i = parse_i64_field(year_token)?;
        let day_i = parse_i64_field(day_token)?;
        let year = i32::try_from(year_i).map_err(|_| EopError::InvalidCalendar)?;
        let month = parse_month_name(month_token)?;
        let day = u8::try_from(day_i).map_err(|_| EopError::InvalidCalendar)?;
        let mjd = ymd_to_mjd(Calendar::Gregorian, year, month, day)
            .map_err(|_| EopError::InvalidCalendar)?;
        if !(MIN_SUPPORTED_MJD..=MAX_SUPPORTED_MJD).contains(&mjd) {
            return Err(EopError::OutOfRange);
        }
        started = true;

        let mut next = tokens.next().ok_or(EopError::InvalidFormat)?;
        if next.contains(&b':') {
            validate_time_token(next)?;
            next = tokens.next().ok_or(EopError::InvalidFormat)?;
        }

        // Optional JD epoch.
        if equals_ascii_ignore_case(next, b"JD") {
            let jd_token = tokens.next().ok_or(EopError::InvalidFormat)?;
            let jd = parse_decimal_required(jd_token)?;
            if !jd.is_finite() || jd <= 0.0 {
                return Err(EopError::NonFinite);
            }
            if (jd - JD_MJD_ZERO - mjd as f64).abs() > 1.0e-4 {
                return Err(EopError::InvalidCalendar);
            }
            next = tokens.next().ok_or(EopError::InvalidFormat)?;
        }

        // TAI-UTC= <value> S
        let remainder = next
            .strip_prefix(b"TAI-UTC")
            .ok_or(EopError::InvalidFormat)?;
        let value_token: &[u8] = if remainder.is_empty() {
            let eq = tokens.next().ok_or(EopError::InvalidFormat)?;
            if eq != b"=" {
                return Err(EopError::InvalidFormat);
            }
            tokens.next().ok_or(EopError::InvalidFormat)?
        } else if remainder == b"=" {
            tokens.next().ok_or(EopError::InvalidFormat)?
        } else if let Some(rest) = remainder.strip_prefix(b"=") {
            rest
        } else {
            return Err(EopError::InvalidFormat);
        };
        let offset = parse_decimal_required(value_token)?;
        if offset.abs() > 100.0 {
            return Err(EopError::OutOfRange);
        }
        let unit = tokens.next().ok_or(EopError::InvalidFormat)?;
        if !equals_ascii_ignore_case(unit, b"S") {
            return Err(EopError::InvalidFormat);
        }

        let mut rate = 0.0_f64;
        let mut ref_mjd = mjd;
        if let Some(sign_or_paren) = tokens.next() {
            let paren = if sign_or_paren == b"+" {
                tokens.next().ok_or(EopError::InvalidFormat)?
            } else {
                sign_or_paren
            };
            if paren != b"(" {
                return Err(EopError::InvalidFormat);
            }
            let ref_kind = tokens.next().ok_or(EopError::InvalidFormat)?;
            let ref_is_jd = if equals_ascii_ignore_case(ref_kind, b"JD") {
                true
            } else if equals_ascii_ignore_case(ref_kind, b"MJD") {
                false
            } else {
                return Err(EopError::InvalidFormat);
            };
            let sign_token = tokens.next().ok_or(EopError::InvalidFormat)?;
            // The grammar is `(MJD - <ref>)` or `(JD - <ref>)`: the sign is
            // the subtraction operator and <ref> is the positive reference
            // epoch. Accept both `-` and `+` as separators.
            let number_token = if sign_token == b"-" || sign_token == b"+" {
                tokens.next().ok_or(EopError::InvalidFormat)?
            } else {
                sign_token
            };
            let ref_raw = parse_decimal_required(number_token)?;
            if !ref_raw.is_finite() {
                return Err(EopError::NonFinite);
            }
            let ref_value = ref_raw.abs();
            let close = tokens.next().ok_or(EopError::InvalidFormat)?;
            if close != b")" {
                return Err(EopError::InvalidFormat);
            }
            let x_token = tokens.next().ok_or(EopError::InvalidFormat)?;
            if !equals_ascii_ignore_case(x_token, b"X") {
                return Err(EopError::InvalidFormat);
            }
            let rate_token = tokens.next().ok_or(EopError::InvalidFormat)?;
            rate = parse_decimal_required(rate_token)?;
            if rate.abs() > 1.0 {
                return Err(EopError::OutOfRange);
            }
            if let Some(unit) = tokens.next() {
                if !equals_ascii_ignore_case(unit, b"S") || tokens.next().is_some() {
                    return Err(EopError::InvalidFormat);
                }
            }
            let converted = if ref_is_jd || ref_value.abs() > 1_000_000.0 {
                round_u64(ref_value - JD_MJD_ZERO)
            } else {
                round_u64(ref_value)
            };
            if !(MIN_SUPPORTED_MJD..=MAX_SUPPORTED_MJD).contains(&converted) {
                return Err(EopError::OutOfRange);
            }
            ref_mjd = if rate == 0.0 { mjd } else { converted };
        }

        let entry = LeapEntry {
            mjd,
            ref_mjd,
            offset_at_ref: offset,
            rate_per_day: rate,
        };
        if let Some(prev) = previous {
            if entry.mjd == prev.mjd {
                return Err(EopError::DuplicateEpoch);
            }
            if entry.mjd < prev.mjd {
                return Err(EopError::NotMonotonic);
            }
            // Constant-step +1 validation is delegated to LeapTable::new().
            let _ = prev;
        }
        previous = Some(entry);
        if first_mjd.is_none() {
            first_mjd = Some(mjd);
        }
        last_mjd = Some(mjd);
        write_leap(out, row_count, entry)?;
        row_count = row_count.checked_add(1).ok_or(EopError::TooManyLines)?;
    }

    finish_leap(out, row_count, id, first_mjd, last_mjd)
}

fn parse_month_name(token: &[u8]) -> Result<u8, EopError> {
    const MONTHS: [&[u8]; 12] = [
        b"JAN", b"FEB", b"MAR", b"APR", b"MAY", b"JUN", b"JUL", b"AUG", b"SEP", b"OCT", b"NOV",
        b"DEC",
    ];
    for (index, name) in MONTHS.iter().enumerate() {
        if token.eq_ignore_ascii_case(name) {
            return u8::try_from(index + 1).map_err(|_| EopError::InvalidFormat);
        }
    }
    Err(EopError::InvalidCalendar)
}

fn validate_time_token(token: &[u8]) -> Result<(), EopError> {
    let mut parts = 0_usize;
    let mut rest = token;
    let mut hour = None;
    let mut minute = None;
    let mut second = None;
    loop {
        let (part, tail) = match rest.iter().position(|&b| b == b':') {
            Some(pos) => (
                rest.get(..pos).unwrap_or(&[]),
                Some(rest.get(pos + 1..).unwrap_or(&[])),
            ),
            None => (rest, None),
        };
        if part.is_empty() || !part.iter().all(|&b| b.is_ascii_digit()) {
            return Err(EopError::InvalidFormat);
        }
        let value = parse_i64_field(part)?;
        match parts {
            0 => hour = Some(value),
            1 => minute = Some(value),
            2 => second = Some(value),
            _ => return Err(EopError::InvalidFormat),
        }
        parts += 1;
        match tail {
            Some(next) => rest = next,
            None => break,
        }
    }
    if parts != 2 && parts != 3 {
        return Err(EopError::InvalidFormat);
    }
    let h = hour.ok_or(EopError::InvalidFormat)?;
    let m = minute.ok_or(EopError::InvalidFormat)?;
    if !(0..=23).contains(&h) || !(0..=59).contains(&m) {
        return Err(EopError::InvalidCalendar);
    }
    if let Some(s) = second {
        if !(0..=60).contains(&s) {
            return Err(EopError::InvalidCalendar);
        }
    }
    Ok(())
}
