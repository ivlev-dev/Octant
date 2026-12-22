//! Parser for IERS/USNO `finals2000A` fixed-column files.

use octant_time::EopSample;

use super::{
    ARCSEC_TO_RAD, ByteLines, EopMeta, EopParseOptions, MAX_ABS_CIP_RAD, ParsedEop,
    PredictionPolicy, check_comment_line, check_data_line, check_dates, check_line, check_ymd_mjd,
    first_non_blank, is_blank, is_blank_line, parse_decimal_opt, parse_flag_opt, parse_i64_field,
    parse_mjd_whole, trim_start_blank, validate_eop_values, validate_id, validate_input, write_eop,
};
use crate::error::EopError;

/// Parses a `finals2000A` file into `out` and returns a borrowed view.
///
/// The parser uses the fixed 1-based columns of the USNO/IERS
/// `readme.finals2000A` specification. Rows with a complete Bulletin B block
/// take priority; otherwise Bulletin A is used with `I`/`P` flag handling.
/// `dX`/`dY` in Bulletin A and B are in milliarcseconds, while `xp`/`yp` are
/// in arcseconds.
///
/// Leading comment/header/blank lines before the first data row are bounded
/// by [`EopParseOptions::max_header_lines`] and may contain ASCII tabs; data
/// rows remain strict and reject all ASCII control characters (including
/// tab).
///
/// # Errors
///
/// Returns [`EopError`] for malformed input, disabled predictions, partial
/// CIP offsets, non-monotonic or gapped dates, physical-range violations, or
/// insufficient capacity in `out`.
pub fn parse_finals2000a_into<'a>(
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
    let mut predicted_rows = 0_usize;
    let mut first_mjd: Option<i64> = None;
    let mut last_mjd: Option<i64> = None;
    let mut previous_mjd: Option<i64> = None;
    let mut cip_state: Option<bool> = None;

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
        let trimmed_start = trim_start_blank(line);

        if !started {
            if first_non_space == b'#' || is_known_header(trimmed_start) {
                check_comment_line(line)?;
                header_lines = header_lines.checked_add(1).ok_or(EopError::InvalidFormat)?;
                if header_lines > opts.max_header_lines {
                    return Err(EopError::InvalidFormat);
                }
                continue;
            }
            if first_non_space == b'#' || !first_non_space.is_ascii_digit() {
                return Err(EopError::InvalidFormat);
            }
            started = true;
        } else if first_non_space == b'#' {
            return Err(EopError::InvalidFormat);
        }
        check_data_line(line)?;

        let mjd = parse_mjd_whole(field(line, 7, 15))?;

        // Calendar fields are optional when absent, but if present they must
        // agree with MJD.
        let y_f = field(line, 0, 2);
        let m_f = field(line, 2, 4);
        let d_f = field(line, 4, 6);
        let any_cal = !is_blank(y_f) || !is_blank(m_f) || !is_blank(d_f);
        if any_cal {
            if is_blank(y_f) || is_blank(m_f) || is_blank(d_f) {
                return Err(EopError::InvalidCalendar);
            }
            let yy = parse_i64_field(y_f).map_err(|_| EopError::InvalidCalendar)?;
            let mm = parse_i64_field(m_f).map_err(|_| EopError::InvalidCalendar)?;
            let dd = parse_i64_field(d_f).map_err(|_| EopError::InvalidCalendar)?;
            if !(0..=99).contains(&yy) || !(1..=12).contains(&mm) || !(1..=31).contains(&dd) {
                return Err(EopError::InvalidCalendar);
            }
            let year = if mjd <= 51_543 {
                (1900_i64)
                    .checked_add(yy)
                    .ok_or(EopError::InvalidCalendar)?
            } else {
                (2000_i64)
                    .checked_add(yy)
                    .ok_or(EopError::InvalidCalendar)?
            };
            let year_i32 = i32::try_from(year).map_err(|_| EopError::InvalidCalendar)?;
            let month = u8::try_from(mm).map_err(|_| EopError::InvalidCalendar)?;
            let day = u8::try_from(dd).map_err(|_| EopError::InvalidCalendar)?;
            check_ymd_mjd(year_i32, month, day, mjd)?;
        }

        // Bulletin B block: all five fields must be present or absent.
        let b_xp = field(line, 134, 144);
        let b_yp = field(line, 144, 154);
        let b_ut1 = field(line, 154, 165);
        let b_dx = field(line, 165, 175);
        let b_dy = field(line, 175, 185);
        let b_count = [b_xp, b_yp, b_ut1, b_dx, b_dy]
            .iter()
            .filter(|f| !is_blank(f))
            .count();

        let (ut1_minus_utc, xp, yp, dx, dy, has_cip, predicted) = if b_count == 5 {
            let xp_arcsec = parse_decimal_opt(b_xp)?.ok_or(EopError::IncompleteRow)?;
            let yp_arcsec = parse_decimal_opt(b_yp)?.ok_or(EopError::IncompleteRow)?;
            let ut1 = parse_decimal_opt(b_ut1)?.ok_or(EopError::IncompleteRow)?;
            let dx_mas = parse_decimal_opt(b_dx)?.ok_or(EopError::IncompleteRow)?;
            let dy_mas = parse_decimal_opt(b_dy)?.ok_or(EopError::IncompleteRow)?;
            (
                ut1,
                xp_arcsec * ARCSEC_TO_RAD,
                yp_arcsec * ARCSEC_TO_RAD,
                dx_mas * 0.001 * ARCSEC_TO_RAD,
                dy_mas * 0.001 * ARCSEC_TO_RAD,
                true,
                false,
            )
        } else if b_count != 0 {
            return Err(EopError::IncompleteRow);
        } else {
            // Bulletin A row.
            let a_xp = field(line, 18, 27);
            let a_yp = field(line, 37, 46);
            let a_ut1 = field(line, 58, 68);
            if is_blank(a_xp) || is_blank(a_yp) || is_blank(a_ut1) {
                return Err(EopError::IncompleteRow);
            }
            let a_dx = field(line, 97, 106);
            let a_dy = field(line, 116, 125);
            let dx_blank = is_blank(a_dx);
            let dy_blank = is_blank(a_dy);
            if dx_blank != dy_blank {
                return Err(EopError::IncompleteRow);
            }
            let flag_pm = parse_flag_opt(field(line, 16, 17))?.ok_or(EopError::IncompleteRow)?;
            let flag_ut1 = parse_flag_opt(field(line, 57, 58))?.ok_or(EopError::IncompleteRow)?;
            let flag_cip_opt = parse_flag_opt(field(line, 95, 96))?;
            let flag_cip = if dx_blank {
                // An absent CIP pair carries no flag; a stray P still marks
                // the row as predicted for policy purposes.
                flag_cip_opt
            } else {
                Some(flag_cip_opt.ok_or(EopError::IncompleteRow)?)
            };
            let predicted_flag = flag_pm || flag_ut1 || flag_cip.unwrap_or(false);
            if predicted_flag && opts.predictions == PredictionPolicy::Reject {
                return Err(EopError::PredictionNotAllowed);
            }
            let xp_arcsec = parse_decimal_opt(a_xp)?.ok_or(EopError::IncompleteRow)?;
            let yp_arcsec = parse_decimal_opt(a_yp)?.ok_or(EopError::IncompleteRow)?;
            let ut1 = parse_decimal_opt(a_ut1)?.ok_or(EopError::IncompleteRow)?;
            let (dx, dy, has_cip) = if dx_blank {
                (0.0, 0.0, false)
            } else {
                let dx_mas = parse_decimal_opt(a_dx)?.ok_or(EopError::IncompleteRow)?;
                let dy_mas = parse_decimal_opt(a_dy)?.ok_or(EopError::IncompleteRow)?;
                (
                    dx_mas * 0.001 * ARCSEC_TO_RAD,
                    dy_mas * 0.001 * ARCSEC_TO_RAD,
                    true,
                )
            };
            (
                ut1,
                xp_arcsec * ARCSEC_TO_RAD,
                yp_arcsec * ARCSEC_TO_RAD,
                dx,
                dy,
                has_cip,
                predicted_flag,
            )
        };

        validate_eop_values(ut1_minus_utc, xp, yp, dx, dy)?;
        // `validate_eop_values` already checks the physical bounds; ensure the
        // exact CIP limit is applied even if constants change independently.
        if dx.abs() > MAX_ABS_CIP_RAD || dy.abs() > MAX_ABS_CIP_RAD {
            return Err(EopError::OutOfRange);
        }

        match cip_state {
            None => cip_state = Some(has_cip),
            Some(previous) if previous != has_cip => return Err(EopError::PartialCipOffsets),
            Some(_) => {}
        }

        check_dates(previous_mjd, mjd, opts.max_gap_mjd)?;
        previous_mjd = Some(mjd);
        if first_mjd.is_none() {
            first_mjd = Some(mjd);
        }
        last_mjd = Some(mjd);

        if predicted {
            predicted_rows = predicted_rows
                .checked_add(1)
                .ok_or(EopError::TooManyLines)?;
        }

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
        has_cip_offsets: cip_state.unwrap_or(false),
        predicted_rows,
        row_count,
        start_mjd,
        end_mjd,
    };
    Ok(ParsedEop { samples, meta, id })
}

fn field(line: &[u8], start: usize, end: usize) -> &[u8] {
    line.get(start..end).unwrap_or(&[])
}

fn is_known_header(trimmed: &[u8]) -> bool {
    let first_token = match trimmed.iter().position(|&b| b == b' ' || b == b'\t') {
        Some(pos) => trimmed.get(..pos).unwrap_or(trimmed),
        None => trimmed,
    };
    if first_token.eq_ignore_ascii_case(b"MJD")
        || first_token.eq_ignore_ascii_case(b"YEAR")
        || first_token.eq_ignore_ascii_case(b"YR")
    {
        return true;
    }
    // Header labels are intentionally limited to the documented keywords;
    // any other alphabetic line is rejected by the caller.
    false
}
