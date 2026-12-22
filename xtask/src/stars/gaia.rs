//! Header-aware Gaia CSV/TSV/ECSV subset parser.
//!
//! Gaia `ra`/`dec` are degrees; `parallax` is mas; `pmra`/`pmdec` are
//! `μ_α*`/`μ_δ` in mas/year; `radial_velocity` is km/s (may be empty/NULL/NaN)
//! and `ref_epoch` is a Julian year taken from the column or `--gaia-epoch`.
//! Incomplete astrometric rows (empty/NULL/NaN `parallax`/`pmra`/`pmdec`) are
//! skipped and counted by default or rejected with `--strict`.

use crate::stars::{
    DEG_TO_RAD, MAX_ABS_PARALLAX_ARCSEC, MAX_ABS_PM_RAD_PER_YEAR, MAX_ABS_RV_KM_PER_S,
    MAX_CSV_COLUMNS, MAX_FIELD_BYTES, MAX_GAIA_INPUT_BYTES, MAX_STAR_ENTRIES, MAX_TEXT_LINE_BYTES,
    STAR_CATALOG_GAIA, STAR_FLAG_HAS_RV, StarInput, StarOrigin, StarsError, TAU,
    check_record_domain, epoch_from_julian_year, mas_to_rad,
};

/// Gaia input delimiter mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GaiaDelimiter {
    /// Detect comma vs tab from the header line outside quotes.
    Auto,
    /// Comma-separated CSV (RFC 4180 quotes).
    Csv,
    /// Tab-separated TSV.
    Tsv,
    /// ECSV: `#` YAML/comment preamble, column header line, comma CSV data.
    Ecsv,
}

impl GaiaDelimiter {
    /// Parses a CLI delimiter name.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "auto" => Ok(Self::Auto),
            "csv" => Ok(Self::Csv),
            "tsv" => Ok(Self::Tsv),
            "ecsv" => Ok(Self::Ecsv),
            other => Err(format!(
                "unsupported --gaia-delimiter '{other}' (expected auto, csv, tsv or ecsv)"
            )),
        }
    }

    /// Human-readable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Csv => "csv",
            Self::Tsv => "tsv",
            Self::Ecsv => "ecsv",
        }
    }
}

/// Options controlling Gaia parsing.
#[derive(Clone, Debug, PartialEq)]
pub struct GaiaOptions {
    /// Delimiter mode.
    pub delimiter: GaiaDelimiter,
    /// Optional `--gaia-epoch` Julian year required when `ref_epoch` is absent
    /// from the header and used for empty values/conflict checking.
    pub gaia_epoch: Option<f64>,
    /// Reject incomplete astrometric rows instead of skipping them.
    pub strict: bool,
}

impl Default for GaiaOptions {
    fn default() -> Self {
        Self {
            delimiter: GaiaDelimiter::Auto,
            gaia_epoch: None,
            strict: false,
        }
    }
}

/// Result of parsing a Gaia subset.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedGaia {
    /// Normalized records (in input row order).
    pub records: Vec<StarInput>,
    /// Number of rows skipped because astrometry was incomplete.
    pub skipped_incomplete: usize,
}

#[derive(Clone, Copy, Debug)]
struct HeaderIndices {
    source_id: usize,
    ra: usize,
    dec: usize,
    parallax: usize,
    pmra: usize,
    pmdec: usize,
    radial_velocity: Option<usize>,
    ref_epoch: Option<usize>,
    column_count: usize,
}

const REQUIRED_COLUMNS: [&str; 6] = ["source_id", "ra", "dec", "parallax", "pmra", "pmdec"];

/// Parses Gaia CSV/TSV/ECSV bytes with the supplied options.
pub fn parse(data: &[u8], options: &GaiaOptions) -> Result<ParsedGaia, StarsError> {
    if data.len() as u64 > MAX_GAIA_INPUT_BYTES {
        return Err(StarsError::InputTooLarge {
            path: "gaia".to_string(),
            bytes: data.len() as u64,
            limit: MAX_GAIA_INPUT_BYTES,
        });
    }
    if let Some(year) = options.gaia_epoch {
        if !year.is_finite() {
            return Err(StarsError::Gaia {
                line: 0,
                column: "ref_epoch".to_string(),
                reason: "--gaia-epoch must be a finite year".to_string(),
            });
        }
        if epoch_from_julian_year(year).is_err() {
            return Err(StarsError::OutOfDomain {
                origin: "gaia",
                line: 0,
                field: "ref_epoch",
                value: format!("{year}"),
            });
        }
    }
    let text = std::str::from_utf8(data).map_err(|_| StarsError::GaiaHeader {
        line: 1,
        reason: "input is not valid UTF-8".to_string(),
    })?;
    let text = match text.strip_prefix('\u{feff}') {
        Some(stripped) => stripped,
        None => text,
    };

    let mut records: Vec<StarInput> = Vec::new();
    let mut skipped_incomplete = 0_usize;
    let mut fields: Vec<String> = Vec::new();
    let mut header: Option<HeaderIndices> = None;
    let mut delimiter: Option<u8> = None;
    let mut line_number = 0_u64;
    let mut start = 0_usize;
    let total_len = text.len();
    while start < total_len {
        let newline = text
            .get(start..)
            .and_then(|rest| rest.find('\n'))
            .map(|offset| start + offset);
        let end = match newline {
            Some(position) => position,
            None => total_len,
        };
        let raw_line = text.get(start..end).ok_or_else(|| StarsError::GaiaHeader {
            line: line_number + 1,
            reason: "line bounds are outside the input".to_string(),
        })?;
        let line = if newline.is_some() {
            raw_line.strip_suffix('\r').unwrap_or(raw_line)
        } else {
            raw_line
        };
        line_number = line_number
            .checked_add(1)
            .ok_or_else(|| StarsError::GaiaHeader {
                line: line_number,
                reason: "line counter overflow".to_string(),
            })?;
        if line.len() > MAX_TEXT_LINE_BYTES {
            return Err(StarsError::LineTooLong {
                origin: "gaia",
                line: line_number,
                bytes: line.len(),
                limit: MAX_TEXT_LINE_BYTES,
            });
        }
        if line.trim().is_empty() {
            start = match newline {
                Some(position) => position.saturating_add(1),
                None => total_len,
            };
            continue;
        }
        if header.is_none() {
            if line.starts_with('#') {
                start = match newline {
                    Some(position) => position.saturating_add(1),
                    None => total_len,
                };
                continue;
            }
            let selected = match options.delimiter {
                GaiaDelimiter::Auto => {
                    if count_delimiters(line, b',') >= count_delimiters(line, b'\t') {
                        b','
                    } else {
                        b'\t'
                    }
                }
                GaiaDelimiter::Csv | GaiaDelimiter::Ecsv => b',',
                GaiaDelimiter::Tsv => b'\t',
            };
            delimiter = Some(selected);
            parse_csv_fields(
                line,
                selected,
                MAX_CSV_COLUMNS,
                MAX_FIELD_BYTES,
                &mut fields,
            )
            .map_err(|reason| StarsError::GaiaHeader {
                line: line_number,
                reason,
            })?;
            header = Some(parse_header(
                &fields,
                line_number,
                options.gaia_epoch,
                options.delimiter,
            )?);
            start = match newline {
                Some(position) => position.saturating_add(1),
                None => total_len,
            };
            continue;
        }
        if line.starts_with('#') {
            return Err(StarsError::GaiaHeader {
                line: line_number,
                reason: "comment line is allowed only before the header".to_string(),
            });
        }
        let Some(indices) = header else {
            continue;
        };
        let Some(selected) = delimiter else {
            continue;
        };
        parse_csv_fields(
            line,
            selected,
            MAX_CSV_COLUMNS,
            MAX_FIELD_BYTES,
            &mut fields,
        )
        .map_err(|reason| StarsError::Gaia {
            line: line_number,
            column: "*".to_string(),
            reason,
        })?;
        if fields.len() != indices.column_count {
            return Err(StarsError::Gaia {
                line: line_number,
                column: "*".to_string(),
                reason: format!(
                    "expected {} fields, found {}",
                    indices.column_count,
                    fields.len()
                ),
            });
        }
        if records.len() >= MAX_STAR_ENTRIES {
            return Err(StarsError::TooManyRows {
                rows: records.len().saturating_add(1),
                limit: MAX_STAR_ENTRIES,
            });
        }
        let source_id = parse_source_id(field_at(&fields, indices.source_id), line_number)?;
        let ra_deg = parse_required_float(field_at(&fields, indices.ra), line_number, "ra")?;
        let dec_deg = parse_required_float(field_at(&fields, indices.dec), line_number, "dec")?;
        if !(-90.0..=90.0).contains(&dec_deg) {
            return Err(StarsError::OutOfDomain {
                origin: "gaia",
                line: line_number,
                field: "dec",
                value: format!("{dec_deg}"),
            });
        }
        let mut ra_rad = ra_deg.rem_euclid(360.0) * DEG_TO_RAD;
        if ra_rad >= TAU || !ra_rad.is_finite() {
            ra_rad = 0.0;
        }
        if !(0.0..TAU).contains(&ra_rad) {
            return Err(StarsError::OutOfDomain {
                origin: "gaia",
                line: line_number,
                field: "ra",
                value: format!("{ra_deg}"),
            });
        }
        let mut dec_rad = dec_deg * DEG_TO_RAD;
        dec_rad = dec_rad.clamp(-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2);

        let parallax =
            parse_optional_float(field_at(&fields, indices.parallax), line_number, "parallax")?;
        let pmra = parse_optional_float(field_at(&fields, indices.pmra), line_number, "pmra")?;
        let pmdec = parse_optional_float(field_at(&fields, indices.pmdec), line_number, "pmdec")?;
        let mut missing: Option<&'static str> = None;
        if parallax.is_none() {
            missing = Some("parallax");
        }
        if pmra.is_none() && missing.is_none() {
            missing = Some("pmra");
        }
        if pmdec.is_none() && missing.is_none() {
            missing = Some("pmdec");
        }
        if let Some(field) = missing {
            if options.strict {
                return Err(StarsError::MissingAstrometry {
                    line: line_number,
                    field,
                });
            }
            skipped_incomplete = skipped_incomplete.saturating_add(1);
            start = match newline {
                Some(position) => position.saturating_add(1),
                None => total_len,
            };
            continue;
        }
        let parallax_mas = parallax.ok_or_else(|| StarsError::Gaia {
            line: line_number,
            column: "parallax".to_string(),
            reason: "missing astrometry".to_string(),
        })?;
        let pmra_mas_year = pmra.ok_or_else(|| StarsError::Gaia {
            line: line_number,
            column: "pmra".to_string(),
            reason: "missing astrometry".to_string(),
        })?;
        let pmdec_mas_year = pmdec.ok_or_else(|| StarsError::Gaia {
            line: line_number,
            column: "pmdec".to_string(),
            reason: "missing astrometry".to_string(),
        })?;
        let parallax_arcsec = parallax_mas / 1000.0;
        let pm_ra_cosdec_rad_per_year = mas_to_rad(pmra_mas_year);
        let pm_dec_rad_per_year = mas_to_rad(pmdec_mas_year);
        if parallax_arcsec.abs() > MAX_ABS_PARALLAX_ARCSEC {
            return Err(StarsError::OutOfDomain {
                origin: "gaia",
                line: line_number,
                field: "parallax",
                value: format!("{parallax_mas}"),
            });
        }
        if pm_ra_cosdec_rad_per_year.abs() > MAX_ABS_PM_RAD_PER_YEAR
            || pm_dec_rad_per_year.abs() > MAX_ABS_PM_RAD_PER_YEAR
        {
            return Err(StarsError::OutOfDomain {
                origin: "gaia",
                line: line_number,
                field: "pmra/pmdec",
                value: format!("{pmra_mas_year}/{pmdec_mas_year}"),
            });
        }

        let radial_velocity = match indices.radial_velocity {
            Some(index) => {
                parse_optional_float(field_at(&fields, index), line_number, "radial_velocity")?
            }
            None => None,
        };
        let (radial_velocity_km_per_s, has_rv) = match radial_velocity {
            Some(value) => {
                if value.abs() > MAX_ABS_RV_KM_PER_S {
                    return Err(StarsError::OutOfDomain {
                        origin: "gaia",
                        line: line_number,
                        field: "radial_velocity",
                        value: format!("{value}"),
                    });
                }
                (value, true)
            }
            None => (0.0, false),
        };

        let year = match indices.ref_epoch {
            Some(index) => {
                let raw = field_at(&fields, index).trim();
                let absent = raw.is_empty() || raw.eq_ignore_ascii_case("null");
                if absent {
                    match options.gaia_epoch {
                        Some(option) => option,
                        None => {
                            return Err(StarsError::Gaia {
                                line: line_number,
                                column: "ref_epoch".to_string(),
                                reason: "empty ref_epoch requires --gaia-epoch".to_string(),
                            });
                        }
                    }
                } else {
                    let parsed: f64 = raw.parse().map_err(|_| StarsError::Gaia {
                        line: line_number,
                        column: "ref_epoch".to_string(),
                        reason: format!("invalid epoch '{raw}'"),
                    })?;
                    if !parsed.is_finite() {
                        return Err(StarsError::NonFinite {
                            origin: "gaia",
                            line: line_number,
                            field: "ref_epoch",
                        });
                    }
                    if let Some(option) = options.gaia_epoch {
                        if (parsed - option).abs() > 1e-9 {
                            return Err(StarsError::Gaia {
                                line: line_number,
                                column: "ref_epoch".to_string(),
                                reason: format!(
                                    "ref_epoch {parsed} disagrees with --gaia-epoch {option}"
                                ),
                            });
                        }
                    }
                    parsed
                }
            }
            None => match options.gaia_epoch {
                Some(option) => option,
                None => {
                    return Err(StarsError::Gaia {
                        line: line_number,
                        column: "ref_epoch".to_string(),
                        reason: "missing ref_epoch column requires --gaia-epoch".to_string(),
                    });
                }
            },
        };
        let ref_epoch = epoch_from_julian_year(year).map_err(|reason| StarsError::OutOfDomain {
            origin: "gaia",
            line: line_number,
            field: "ref_epoch",
            value: format!("{year} ({reason})"),
        })?;

        let flags = STAR_CATALOG_GAIA | if has_rv { STAR_FLAG_HAS_RV } else { 0 };
        let record = StarInput {
            source_id,
            ra_rad,
            dec_rad,
            pm_ra_cosdec_rad_per_year,
            pm_dec_rad_per_year,
            parallax_arcsec,
            radial_velocity_km_per_s,
            ref_epoch,
            flags,
            name: None,
            origin: StarOrigin::Gaia,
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
            None => total_len,
        };
    }
    if header.is_none() {
        return Err(StarsError::GaiaHeader {
            line: line_number.max(1),
            reason: "missing header row".to_string(),
        });
    }
    if records.is_empty() {
        return Err(StarsError::NoEntries);
    }
    Ok(ParsedGaia {
        records,
        skipped_incomplete,
    })
}

fn field_at(fields: &[String], index: usize) -> &str {
    fields.get(index).map(String::as_str).unwrap_or("")
}

fn parse_header(
    fields: &[String],
    line: u64,
    gaia_epoch: Option<f64>,
    delimiter: GaiaDelimiter,
) -> Result<HeaderIndices, StarsError> {
    let mut names: Vec<String> = Vec::new();
    names
        .try_reserve(fields.len())
        .map_err(|_| StarsError::AllocationFailed {
            bytes: fields.len().saturating_mul(std::mem::size_of::<String>()),
        })?;
    for raw in fields {
        let trimmed = raw.trim();
        let without_quotes = trimmed.trim_matches(|ch| ch == '"' || ch == '\'');
        names.push(without_quotes.trim().to_ascii_lowercase());
    }
    let mut indices = HeaderIndices {
        source_id: 0,
        ra: 0,
        dec: 0,
        parallax: 0,
        pmra: 0,
        pmdec: 0,
        radial_velocity: None,
        ref_epoch: None,
        column_count: fields.len(),
    };
    let mut found = [false; 6];
    let mut seen_rv = false;
    let mut seen_epoch = false;
    for (index, name) in names.iter().enumerate() {
        let slot = match name.as_str() {
            "source_id" => Some(0),
            "ra" => Some(1),
            "dec" => Some(2),
            "parallax" => Some(3),
            "pmra" => Some(4),
            "pmdec" => Some(5),
            _ => None,
        };
        if let Some(slot) = slot {
            if let Some(already) = found.get_mut(slot) {
                if *already {
                    return Err(StarsError::GaiaHeader {
                        line,
                        reason: format!("duplicate required column '{name}'"),
                    });
                }
                *already = true;
            }
            match slot {
                0 => indices.source_id = index,
                1 => indices.ra = index,
                2 => indices.dec = index,
                3 => indices.parallax = index,
                4 => indices.pmra = index,
                5 => indices.pmdec = index,
                _ => {}
            }
            continue;
        }
        if name == "radial_velocity" {
            if seen_rv {
                return Err(StarsError::GaiaHeader {
                    line,
                    reason: "duplicate column 'radial_velocity'".to_string(),
                });
            }
            seen_rv = true;
            indices.radial_velocity = Some(index);
        } else if name == "ref_epoch" {
            if seen_epoch {
                return Err(StarsError::GaiaHeader {
                    line,
                    reason: "duplicate column 'ref_epoch'".to_string(),
                });
            }
            seen_epoch = true;
            indices.ref_epoch = Some(index);
        }
    }
    let missing: Vec<&'static str> = REQUIRED_COLUMNS
        .iter()
        .enumerate()
        .filter_map(|(index, name)| {
            if found.get(index).copied().unwrap_or(false) {
                None
            } else {
                Some(*name)
            }
        })
        .collect();
    if !missing.is_empty() {
        return Err(StarsError::MissingColumns { columns: missing });
    }
    if indices.ref_epoch.is_none() && gaia_epoch.is_none() {
        return Err(StarsError::GaiaHeader {
            line,
            reason: format!(
                "missing ref_epoch column requires --gaia-epoch (delimiter mode {})",
                delimiter.name()
            ),
        });
    }
    Ok(indices)
}

fn parse_source_id(raw: &str, line: u64) -> Result<u64, StarsError> {
    let text = raw.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("null") || text.eq_ignore_ascii_case("nan") {
        return Err(StarsError::Gaia {
            line,
            column: "source_id".to_string(),
            reason: "source_id is empty/null/NaN".to_string(),
        });
    }
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(StarsError::Gaia {
            line,
            column: "source_id".to_string(),
            reason: format!("invalid unsigned integer '{raw}'"),
        });
    }
    let value = text.parse::<u64>().map_err(|_| StarsError::Gaia {
        line,
        column: "source_id".to_string(),
        reason: format!("source_id '{raw}' is out of u64 range"),
    })?;
    if value == 0 {
        return Err(StarsError::OutOfDomain {
            origin: "gaia",
            line,
            field: "source_id",
            value: "0".to_string(),
        });
    }
    Ok(value)
}

fn parse_required_float(raw: &str, line: u64, field: &'static str) -> Result<f64, StarsError> {
    let text = raw.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("null") || text.eq_ignore_ascii_case("nan") {
        return Err(StarsError::Gaia {
            line,
            column: field.to_string(),
            reason: format!("mandatory field '{field}' is empty/null/NaN"),
        });
    }
    let value = text.parse::<f64>().map_err(|_| StarsError::Gaia {
        line,
        column: field.to_string(),
        reason: format!("invalid numeric value '{raw}'"),
    })?;
    if !value.is_finite() {
        return Err(StarsError::NonFinite {
            origin: "gaia",
            line,
            field,
        });
    }
    Ok(value)
}

fn parse_optional_float(
    raw: &str,
    line: u64,
    field: &'static str,
) -> Result<Option<f64>, StarsError> {
    let text = raw.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("null") || text.eq_ignore_ascii_case("nan") {
        return Ok(None);
    }
    let value = text.parse::<f64>().map_err(|_| StarsError::Gaia {
        line,
        column: field.to_string(),
        reason: format!("invalid numeric value '{raw}'"),
    })?;
    if !value.is_finite() {
        return Err(StarsError::NonFinite {
            origin: "gaia",
            line,
            field,
        });
    }
    Ok(Some(value))
}

fn count_delimiters(line: &str, delimiter: u8) -> usize {
    let bytes = line.as_bytes();
    let mut in_quotes = false;
    let mut count = 0_usize;
    let mut index = 0_usize;
    while let Some(&byte) = bytes.get(index) {
        if byte == b'"' {
            if in_quotes && bytes.get(index.saturating_add(1)) == Some(&b'"') {
                index = index.saturating_add(2);
                continue;
            }
            in_quotes = !in_quotes;
        } else if byte == delimiter && !in_quotes {
            count = count.saturating_add(1);
        }
        index = index.saturating_add(1);
    }
    count
}

/// Parses one CSV/TSV record into reusable field buffers.
fn parse_csv_fields(
    line: &str,
    delimiter: u8,
    max_fields: usize,
    max_field_bytes: usize,
    out: &mut Vec<String>,
) -> Result<(), String> {
    out.clear();
    let bytes = line.as_bytes();
    let mut pos = 0_usize;
    loop {
        if out.len() >= max_fields {
            return Err(format!("too many fields (limit {max_fields})"));
        }
        let mut value = String::new();
        if bytes.get(pos) == Some(&b'"') {
            pos = pos.saturating_add(1);
            let mut closed = false;
            while pos < bytes.len() {
                let tail = line.get(pos..).ok_or_else(|| "field bounds".to_string())?;
                let Some(ch) = tail.chars().next() else {
                    break;
                };
                if ch == '"' {
                    pos = pos.saturating_add(1);
                    if bytes.get(pos) == Some(&b'"') {
                        pos = pos.saturating_add(1);
                        value.push('"');
                        if value.len() > max_field_bytes {
                            return Err(format!("field exceeds limit {max_field_bytes} bytes"));
                        }
                    } else {
                        closed = true;
                        break;
                    }
                } else {
                    if ch == '\0' || (ch.is_control() && ch != '\t') {
                        return Err("control character in quoted field".to_string());
                    }
                    value.push(ch);
                    pos = pos.saturating_add(ch.len_utf8());
                    if value.len() > max_field_bytes {
                        return Err(format!("field exceeds limit {max_field_bytes} bytes"));
                    }
                }
            }
            if !closed {
                return Err("unterminated quoted field".to_string());
            }
            match bytes.get(pos) {
                None => {
                    out.push(value);
                    break;
                }
                Some(&byte) if byte == delimiter => {
                    pos = pos.saturating_add(1);
                    out.push(value);
                    if pos == bytes.len() {
                        if out.len() >= max_fields {
                            return Err(format!("too many fields (limit {max_fields})"));
                        }
                        out.push(String::new());
                        break;
                    }
                    continue;
                }
                Some(_) => {
                    return Err("unexpected character after closing quote".to_string());
                }
            }
        } else {
            while pos < bytes.len() {
                let byte = bytes.get(pos).copied().unwrap_or(0);
                if byte == delimiter {
                    break;
                }
                let tail = line.get(pos..).ok_or_else(|| "field bounds".to_string())?;
                let Some(ch) = tail.chars().next() else {
                    break;
                };
                if ch == '"' {
                    return Err("unexpected quote in unquoted field".to_string());
                }
                if ch == '\0' || (ch.is_control() && ch != '\t') {
                    return Err("control character in field".to_string());
                }
                value.push(ch);
                pos = pos.saturating_add(ch.len_utf8());
                if value.len() > max_field_bytes {
                    return Err(format!("field exceeds limit {max_field_bytes} bytes"));
                }
            }
            out.push(value);
            match bytes.get(pos) {
                None => break,
                Some(&byte) if byte == delimiter => {
                    pos = pos.saturating_add(1);
                    if pos == bytes.len() {
                        if out.len() >= max_fields {
                            return Err(format!("too many fields (limit {max_fields})"));
                        }
                        out.push(String::new());
                        break;
                    }
                }
                Some(_) => return Err("CSV delimiter mismatch".to_string()),
            }
        }
    }
    Ok(())
}
