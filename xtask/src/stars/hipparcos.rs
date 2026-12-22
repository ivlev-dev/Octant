//! Parser for the raw CDS I/311 `hip2.dat` fixed-width catalog.
//!
//! Each line is exactly 276 printable ASCII bytes (LF or CRLF terminated).
//! `RArad`/`DErad` are stored in radians in the raw CDS file; `Plx` is in mas;
//! `pmRA` is `μ_α* = cos(δ) dα/dt` in mas/year and `pmDE` is `μ_δ` in mas/year.
//! Hipparcos-2 contains no radial velocity, so every record is emitted with
//! `HAS_RV = 0` and `rv = 0.0`. The reference epoch is the canonical J1991.25
//! split TDB value `(-3196, 48600.0)`.

use crate::stars::{
    EPOCH_J1991_25, MAX_HIPPARCOS_INPUT_BYTES, MAX_STAR_ENTRIES, MAX_TEXT_LINE_BYTES,
    STAR_CATALOG_HIPPARCOS, STAR_FLAG_HAS_NAME, StarInput, StarOrigin, StarsError,
    check_record_domain, mas_to_rad,
};

/// Fixed line length of `hip2.dat` in bytes.
pub const HIP2_LINE_LEN: usize = 276;

/// Parses a complete raw `hip2.dat` byte buffer.
///
/// All lines must be exactly 276 printable ASCII bytes; empty/short/long lines,
/// non-ASCII/control bytes, malformed numbers and out-of-domain values are
/// rejected with typed errors that include the 1-based line number.
pub fn parse(data: &[u8], include_names: bool) -> Result<Vec<StarInput>, StarsError> {
    if data.len() as u64 > MAX_HIPPARCOS_INPUT_BYTES {
        return Err(StarsError::InputTooLarge {
            path: "hip2.dat".to_string(),
            bytes: data.len() as u64,
            limit: MAX_HIPPARCOS_INPUT_BYTES,
        });
    }
    let mut records: Vec<StarInput> = Vec::new();
    let mut start = 0_usize;
    let mut line_number = 0_u64;
    while start < data.len() {
        let newline = data
            .get(start..)
            .and_then(|rest| rest.iter().position(|byte| *byte == b'\n'))
            .map(|offset| start + offset);
        let end = newline.unwrap_or(data.len());
        let mut line = data.get(start..end).ok_or_else(|| StarsError::Hipparcos {
            line: line_number + 1,
            field: "line",
            reason: "line bounds are outside the input".to_string(),
        })?;
        if newline.is_some() && line.last() == Some(&b'\r') {
            line =
                line.get(..line.len().saturating_sub(1))
                    .ok_or_else(|| StarsError::Hipparcos {
                        line: line_number + 1,
                        field: "line",
                        reason: "line bounds are outside the input".to_string(),
                    })?;
        }
        line_number = line_number
            .checked_add(1)
            .ok_or_else(|| StarsError::Hipparcos {
                line: line_number,
                field: "line",
                reason: "line counter overflow".to_string(),
            })?;
        if line.len() > MAX_TEXT_LINE_BYTES {
            return Err(StarsError::LineTooLong {
                origin: "hipparcos",
                line: line_number,
                bytes: line.len(),
                limit: MAX_TEXT_LINE_BYTES,
            });
        }
        if line.len() != HIP2_LINE_LEN {
            return Err(StarsError::Hipparcos {
                line: line_number,
                field: "line",
                reason: format!(
                    "expected exactly {HIP2_LINE_LEN} bytes, found {}",
                    line.len()
                ),
            });
        }
        if line.iter().any(|byte| !(0x20..=0x7e).contains(byte)) {
            return Err(StarsError::Hipparcos {
                line: line_number,
                field: "line",
                reason: "non-ASCII or control byte in fixed-width record".to_string(),
            });
        }
        if records.len() >= MAX_STAR_ENTRIES {
            return Err(StarsError::TooManyRows {
                rows: records.len().saturating_add(1),
                limit: MAX_STAR_ENTRIES,
            });
        }

        let hip_field = field(line, 0, 6, line_number, "HIP")?;
        if hip_field.is_empty() || !hip_field.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(StarsError::Hipparcos {
                line: line_number,
                field: "HIP",
                reason: format!("invalid unsigned integer '{hip_field}'"),
            });
        }
        let hip = hip_field
            .parse::<u64>()
            .map_err(|_| StarsError::Hipparcos {
                line: line_number,
                field: "HIP",
                reason: format!("invalid Hipparcos identifier '{hip_field}'"),
            })?;
        if hip == 0 {
            return Err(StarsError::OutOfDomain {
                origin: "hipparcos",
                line: line_number,
                field: "HIP",
                value: "0".to_string(),
            });
        }

        let ra_text = field(line, 15, 28, line_number, "RArad")?;
        let dec_text = field(line, 29, 42, line_number, "DErad")?;
        let plx_text = field(line, 43, 50, line_number, "Plx")?;
        let pmra_text = field(line, 51, 59, line_number, "pmRA")?;
        let pmdec_text = field(line, 60, 68, line_number, "pmDE")?;

        let ra_rad = parse_number(ra_text, line_number, "RArad")?;
        let dec_rad = parse_number(dec_text, line_number, "DErad")?;
        let plx_mas = parse_number(plx_text, line_number, "Plx")?;
        let pmra_mas_year = parse_number(pmra_text, line_number, "pmRA")?;
        let pmdec_mas_year = parse_number(pmdec_text, line_number, "pmDE")?;

        let parallax_arcsec = plx_mas / 1000.0;
        let pm_ra_cosdec_rad_per_year = mas_to_rad(pmra_mas_year);
        let pm_dec_rad_per_year = mas_to_rad(pmdec_mas_year);

        let flags = STAR_CATALOG_HIPPARCOS | if include_names { STAR_FLAG_HAS_NAME } else { 0 };
        let name = include_names.then(|| format!("HIP {hip}"));
        let record = StarInput {
            source_id: hip,
            ra_rad,
            dec_rad,
            pm_ra_cosdec_rad_per_year,
            pm_dec_rad_per_year,
            parallax_arcsec,
            radial_velocity_km_per_s: 0.0,
            ref_epoch: EPOCH_J1991_25,
            flags,
            name,
            origin: StarOrigin::Hipparcos,
            line: line_number,
        };
        check_record_domain(&record)?;
        records
            .try_reserve(1)
            .map_err(|_| StarsError::AllocationFailed {
                bytes: records.len().saturating_add(1) * std::mem::size_of::<StarInput>(),
            })?;
        records.push(record);

        start = match newline {
            Some(position) => position.saturating_add(1),
            None => data.len(),
        };
    }
    if records.is_empty() {
        return Err(StarsError::NoEntries);
    }
    Ok(records)
}

fn field<'a>(
    line: &'a [u8],
    start: usize,
    end: usize,
    line_number: u64,
    name: &'static str,
) -> Result<&'a str, StarsError> {
    let slice = line.get(start..end).ok_or_else(|| StarsError::Hipparcos {
        line: line_number,
        field: name,
        reason: "field slice is outside the record".to_string(),
    })?;
    let text = std::str::from_utf8(slice).map_err(|_| StarsError::Hipparcos {
        line: line_number,
        field: name,
        reason: "field is not valid UTF-8/ASCII".to_string(),
    })?;
    Ok(text.trim())
}

fn parse_number(raw: &str, line: u64, field: &'static str) -> Result<f64, StarsError> {
    if raw.is_empty() {
        return Err(StarsError::Hipparcos {
            line,
            field,
            reason: "empty numeric field".to_string(),
        });
    }
    let value = raw.parse::<f64>().map_err(|_| StarsError::Hipparcos {
        line,
        field,
        reason: format!("invalid numeric value '{raw}'"),
    })?;
    if !value.is_finite() {
        return Err(StarsError::NonFinite {
            origin: "hipparcos",
            line,
            field,
        });
    }
    Ok(value)
}
