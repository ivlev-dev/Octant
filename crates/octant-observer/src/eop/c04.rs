//! Parser for IERS EOP 20 C04 (0h UTC) files.

use octant_time::EopSample;

use super::{
    ARCSEC_TO_RAD, ByteLines, EopMeta, EopParseOptions, ParsedEop, check_comment_line,
    check_data_line, check_dates, check_line, check_ymd_mjd, first_non_blank, is_blank_line,
    parse_decimal_required, parse_i64_field, parse_mjd_whole, validate_eop_values, validate_id,
    validate_input, write_eop,
};
use crate::error::EopError;

struct Fields<'a> {
    rest: &'a [u8],
}

impl<'a> Fields<'a> {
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
        match self.rest.iter().position(|&b| b == b' ') {
            Some(pos) => {
                let (token, after) = self.rest.split_at(pos);
                self.rest = after;
                Some(token)
            }
            None => {
                let token = self.rest;
                self.rest = &[];
                Some(token)
            }
        }
    }
}

fn next_required<'a>(fields: &mut Fields<'a>) -> Result<&'a [u8], EopError> {
    fields.next().ok_or(EopError::InvalidFormat)
}

/// Parses an IERS EOP 20 C04 file into `out`.
///
/// MVP support is limited to 0h UTC rows (`HH == 0`); rows with `HH == 12`
/// or any other sampling hour are rejected with
/// [`EopError::UnsupportedSampling`]. The parser accepts either the base 13
/// columns or all 21 columns (13 values plus 8 error columns). In C04,
/// `x`, `y`, `dX` and `dY` are in arcseconds and are converted with
/// `DAS2R` (unlike `finals2000A`, where `dX/dY` are milliarcseconds).
///
/// Leading comment/header/blank lines before the first data row are bounded
/// by [`EopParseOptions::max_header_lines`] and may contain ASCII tabs; data
/// rows remain strict and reject all ASCII control characters (including
/// tab).
///
/// # Errors
///
/// Returns [`EopError`] for malformed rows, non-0h sampling, calendar or MJD
/// mismatches, non-monotonic or gapped dates, physical-range violations, or
/// insufficient output capacity.
pub fn parse_c04_into<'a>(
    input: &[u8],
    out: &'a mut [EopSample],
    opts: EopParseOptions,
    id: &'a str,
) -> Result<ParsedEop<'a>, EopError> {
    validate_id(id)?;
    validate_input(input, &opts)?;

    let lines = ByteLines::new(input);
    let mut lines_seen = 0_usize;
    let mut header_lines = 0_usize;
    let mut started = false;
    let mut row_count = 0_usize;
    let mut first_mjd: Option<i64> = None;
    let mut last_mjd: Option<i64> = None;
    let mut previous_mjd: Option<i64> = None;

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
        started = true;

        let mut fields = Fields::new(line);
        let year_i = parse_i64_field(next_required(&mut fields)?)?;
        let month_i = parse_i64_field(next_required(&mut fields)?)?;
        let day_i = parse_i64_field(next_required(&mut fields)?)?;
        let hour_i = parse_i64_field(next_required(&mut fields)?)?;

        if hour_i != 0 {
            return Err(EopError::UnsupportedSampling);
        }
        let year = i32::try_from(year_i).map_err(|_| EopError::InvalidCalendar)?;
        let month = u8::try_from(month_i).map_err(|_| EopError::InvalidCalendar)?;
        let day = u8::try_from(day_i).map_err(|_| EopError::InvalidCalendar)?;

        let mjd = parse_mjd_whole(next_required(&mut fields)?)?;
        check_ymd_mjd(year, month, day, mjd)?;

        let x_arcsec = parse_decimal_required(next_required(&mut fields)?)?;
        let y_arcsec = parse_decimal_required(next_required(&mut fields)?)?;
        let ut1_minus_utc = parse_decimal_required(next_required(&mut fields)?)?;
        let dx_arcsec = parse_decimal_required(next_required(&mut fields)?)?;
        let dy_arcsec = parse_decimal_required(next_required(&mut fields)?)?;
        let _xrt = parse_decimal_required(next_required(&mut fields)?)?;
        let _yrt = parse_decimal_required(next_required(&mut fields)?)?;
        let _lod = parse_decimal_required(next_required(&mut fields)?)?;

        // Optional eight error columns (13 + 8 = 21 columns total).
        let mut extra = 0_usize;
        while let Some(token) = fields.next() {
            if extra >= 8 {
                return Err(EopError::InvalidFormat);
            }
            let _error_value = parse_decimal_required(token)?;
            extra += 1;
        }
        if extra != 0 && extra != 8 {
            return Err(EopError::InvalidFormat);
        }

        let xp = x_arcsec * ARCSEC_TO_RAD;
        let yp = y_arcsec * ARCSEC_TO_RAD;
        // C04 dX/dY are arcseconds, not milliarcseconds.
        let dx = dx_arcsec * ARCSEC_TO_RAD;
        let dy = dy_arcsec * ARCSEC_TO_RAD;
        validate_eop_values(ut1_minus_utc, xp, yp, dx, dy)?;

        check_dates(previous_mjd, mjd, opts.max_gap_mjd)?;
        previous_mjd = Some(mjd);
        if first_mjd.is_none() {
            first_mjd = Some(mjd);
        }
        last_mjd = Some(mjd);

        let sample = EopSample {
            mjd_utc: mjd,
            ut1_minus_utc,
            xp,
            yp,
            dx,
            dy,
        };
        write_eop(out, row_count, sample)?;
        row_count = row_count.checked_add(1).ok_or(EopError::TooManyLines)?;
    }

    let (Some(start_mjd), Some(end_mjd)) = (first_mjd, last_mjd) else {
        return Err(EopError::EmptyTable);
    };
    let samples = out.get(..row_count).ok_or(EopError::CapacityTooSmall)?;
    let meta = EopMeta {
        has_cip_offsets: true,
        predicted_rows: 0,
        row_count,
        start_mjd,
        end_mjd,
    };
    Ok(ParsedEop { samples, meta, id })
}
