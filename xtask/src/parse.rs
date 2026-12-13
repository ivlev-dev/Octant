//! Strict fixed-width parser for the official VSOP87 series files.
//!
//! Fortran formats:
//!
//! ```text
//! header: 17x,i1,4x,a7,12x,i1,17x,i1,i7
//! term:   1x,4i1,i5,12i3,f15.11,2f18.11,f14.11,f20.11
//! ```
//!
//! Every line is exactly 132 printable ASCII characters (after removing
//! `\n` or `\r\n`); the last column is a padding space. Anything else is a
//! hard error: the converter never guesses.

use std::fs;
use std::path::Path;

use crate::spec::{BodySpec, VariantSpec, raw_file_name};
use crate::validate::{SORT_TOLERANCE, Term, sort_weight, validate_term};

const LINE_WIDTH: usize = 132;

/// One `(coordinate, alpha)` series of one body.
#[derive(Debug)]
pub struct Series {
    /// Coordinate index 1..=3.
    pub coord: u8,
    /// Time exponent 0..=5.
    pub alpha: u8,
    /// Validated terms, in raw-file order.
    pub terms: Vec<Term>,
}

/// Parsed series of one raw file (one variant × one body).
#[derive(Debug)]
pub struct BodyData {
    /// Static body description.
    pub body: &'static BodySpec,
    /// Series in raw-file order.
    pub series: Vec<Series>,
}

/// Parsed data of one variant.
#[derive(Debug)]
pub struct VariantData {
    /// Static variant description.
    pub variant: &'static VariantSpec,
    /// Body data in variant order.
    pub bodies: Vec<BodyData>,
    /// Raw file names that were parsed.
    pub raw_files: Vec<String>,
}

impl VariantData {
    /// Total number of terms across all bodies.
    pub fn term_count(&self) -> usize {
        self.bodies
            .iter()
            .flat_map(|body| &body.series)
            .map(|series| series.terms.len())
            .sum()
    }

    /// Total number of sections across all bodies.
    pub fn section_count(&self) -> usize {
        self.bodies.iter().map(|body| body.series.len()).sum()
    }
}

/// Parses every raw file of one variant.
pub fn parse_variant(raw_dir: &Path, variant: &'static VariantSpec) -> Result<VariantData, String> {
    let mut bodies = Vec::with_capacity(variant.bodies.len());
    let mut raw_files = Vec::with_capacity(variant.bodies.len());

    for body in variant.bodies {
        let name = raw_file_name(variant, body);
        let path = raw_dir.join(&name);
        let data = parse_body_file(&path, variant, body)?;
        if data.series.is_empty() {
            return Err(format!("{}: no series found", path.display()));
        }
        bodies.push(data);
        raw_files.push(name);
    }

    let data = VariantData {
        variant,
        bodies,
        raw_files,
    };

    let terms = data.term_count();
    let sections = data.section_count();
    if sections != variant.expected_sections {
        return Err(format!(
            "variant {}: expected {} sections, parsed {sections}",
            variant.letter, variant.expected_sections
        ));
    }
    if terms != variant.expected_terms {
        return Err(format!(
            "variant {}: expected {} terms, parsed {terms}",
            variant.letter, variant.expected_terms
        ));
    }
    Ok(data)
}

/// Parses and validates one raw file.
pub fn parse_body_file(
    path: &Path,
    variant: &'static VariantSpec,
    body: &'static BodySpec,
) -> Result<BodyData, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if bytes.is_empty() {
        return Err(format!("{}: empty file", path.display()));
    }
    if bytes.starts_with(b"\xEF\xBB\xBF") {
        return Err(format!("{}:1:1: UTF-8 BOM is not allowed", path.display()));
    }

    let mut series: Vec<Series> = Vec::new();
    let mut state = HeaderState::default();
    let mut line_number = 0usize;
    let mut saw_header = false;

    for raw_line in bytes.split(|byte| *byte == b'\n') {
        line_number += 1;
        if raw_line.is_empty() {
            // A single trailing newline yields one empty element.
            continue;
        }
        let line = strip_cr(raw_line);
        validate_line_chars(path, line_number, line)?;

        if is_header(line) {
            saw_header = true;
            finish_series(path, &mut state, &mut series)?;
            state = HeaderState::new(line, path, line_number, variant, body, &series)?;
            continue;
        }

        if !saw_header {
            return Err(at(path, line_number, 1, "term record before any header"));
        }
        parse_term(path, line_number, line, &mut state)?;
    }

    finish_series(path, &mut state, &mut series)?;

    if !saw_header {
        return Err(format!("{}: no header records", path.display()));
    }

    Ok(BodyData { body, series })
}

#[derive(Default)]
struct HeaderState {
    head: Option<Header>,
    terms: Vec<Term>,
    next_term_number: usize,
    last_weight: Option<f64>,
    version: u8,
    body_code: u8,
}

struct Header {
    coord: u8,
    alpha: u8,
    count: usize,
    line: usize,
}

impl HeaderState {
    fn new(
        line: &[u8],
        path: &Path,
        line_number: usize,
        variant: &VariantSpec,
        body: &BodySpec,
        series: &[Series],
    ) -> Result<Self, String> {
        if line.len() != LINE_WIDTH {
            return Err(at(
                path,
                line_number,
                1,
                &format!(
                    "header line has {} bytes, expected {LINE_WIDTH}",
                    line.len()
                ),
            ));
        }
        if &line[8..15] != b"VERSION" {
            return Err(at(
                path,
                line_number,
                9,
                "malformed header: missing VERSION keyword",
            ));
        }
        if &line[32..40] != b"VARIABLE" {
            return Err(at(
                path,
                line_number,
                33,
                "malformed header: missing VARIABLE keyword",
            ));
        }

        let letter = line[16];
        if letter != variant.letter as u8 {
            return Err(at(
                path,
                line_number,
                17,
                &format!(
                    "variant letter '{}' does not match file variant '{}'",
                    letter as char, variant.letter
                ),
            ));
        }
        let version = digit(line[17])
            .ok_or_else(|| at(path, line_number, 18, "version digit is not an ASCII digit"))?;
        if version != variant.version {
            return Err(at(
                path,
                line_number,
                18,
                &format!(
                    "version digit {version} does not match expected {}",
                    variant.version
                ),
            ));
        }

        let body_name = std::str::from_utf8(&line[22..29])
            .map_err(|_| at(path, line_number, 23, "body name is not ASCII"))?
            .trim_end();
        if body_name != body.name {
            return Err(at(
                path,
                line_number,
                23,
                &format!("body '{body_name}' does not match expected '{}'", body.name),
            ));
        }

        if line[43] != b'(' || line[47] != b')' || &line[44..47] != variant.coord_tag.as_bytes() {
            return Err(at(
                path,
                line_number,
                44,
                &format!(
                    "coordinate tag does not match expected '{}'",
                    variant.coord_tag
                ),
            ));
        }

        let coord = digit(line[41])
            .ok_or_else(|| at(path, line_number, 42, "coordinate index is not a digit"))?;
        if !(1..=3).contains(&coord) {
            return Err(at(
                path,
                line_number,
                42,
                &format!("coordinate index {coord} is outside 1..=3"),
            ));
        }
        let alpha =
            digit(line[59]).ok_or_else(|| at(path, line_number, 60, "alpha is not a digit"))?;
        if alpha > 5 {
            return Err(at(
                path,
                line_number,
                60,
                &format!("alpha {alpha} is outside 0..=5"),
            ));
        }
        let count = parse_integer_field(&line[60..67]).map_err(|message| {
            at(
                path,
                line_number,
                61,
                &format!("invalid term count: {message}"),
            )
        })?;
        if count <= 0 {
            return Err(at(path, line_number, 61, "section has no terms"));
        }
        let count = usize::try_from(count)
            .map_err(|_| at(path, line_number, 61, "term count does not fit in usize"))?;
        const MAX_TERMS_PER_SECTION: usize = 1_000_000;
        if count > MAX_TERMS_PER_SECTION {
            return Err(at(
                path,
                line_number,
                61,
                &format!("term count {count} exceeds the {MAX_TERMS_PER_SECTION} limit"),
            ));
        }

        let text = std::str::from_utf8(line)
            .map_err(|_| at(path, line_number, 1, "header is not ASCII"))?;
        let frame_ok = if variant.frame_id == 2 {
            text.contains("DATE")
        } else {
            text.contains("J2000")
        };
        if !frame_ok {
            return Err(at(
                path,
                line_number,
                68,
                "header frame description does not match the variant",
            ));
        }
        let center = if variant.frame_id == 3 {
            "BARYCENTRIC"
        } else {
            "HELIOCENTRIC"
        };
        if !text.contains(center) {
            return Err(at(
                path,
                line_number,
                68,
                &format!("header does not mention {center}"),
            ));
        }

        let state = HeaderState {
            head: Some(Header {
                coord,
                alpha,
                count,
                line: line_number,
            }),
            terms: Vec::with_capacity(count.min(16_384)),
            next_term_number: 1,
            last_weight: None,
            version,
            body_code: body.code,
        };

        let previous_coord = series.last().map(|series| series.coord);
        let previous_alpha = series.last().map(|series| series.alpha);
        state.validate_order(path, line_number, previous_coord, previous_alpha)?;
        Ok(state)
    }

    fn validate_order(
        &self,
        path: &Path,
        line_number: usize,
        previous_coord: Option<u8>,
        previous_alpha: Option<u8>,
    ) -> Result<(), String> {
        let Some(header) = &self.head else {
            return Ok(());
        };
        match previous_coord {
            None => Ok(()),
            Some(previous) => {
                if header.coord < previous {
                    return Err(at(
                        path,
                        line_number,
                        42,
                        "coordinate records are not in increasing order",
                    ));
                }
                if header.coord == previous {
                    if let Some(alpha) = previous_alpha {
                        if header.alpha <= alpha {
                            return Err(at(
                                path,
                                line_number,
                                60,
                                "alpha records are not in increasing order",
                            ));
                        }
                    }
                }
                Ok(())
            }
        }
    }
}

fn finish_series(
    path: &Path,
    state: &mut HeaderState,
    series: &mut Vec<Series>,
) -> Result<(), String> {
    let Some(header) = state.head.take() else {
        return Ok(());
    };
    if state.terms.len() != header.count {
        return Err(at(
            path,
            header.line,
            61,
            &format!(
                "header declares {} terms, found {}",
                header.count,
                state.terms.len()
            ),
        ));
    }
    series.push(Series {
        coord: header.coord,
        alpha: header.alpha,
        terms: std::mem::take(&mut state.terms),
    });
    state.last_weight = None;
    state.next_term_number = 1;
    Ok(())
}

fn parse_term(
    path: &Path,
    line_number: usize,
    line: &[u8],
    state: &mut HeaderState,
) -> Result<(), String> {
    if line.len() != LINE_WIDTH {
        return Err(at(
            path,
            line_number,
            1,
            &format!("term line has {} bytes, expected {LINE_WIDTH}", line.len()),
        ));
    }
    if line[0] != b' ' {
        return Err(at(
            path,
            line_number,
            1,
            "term line must start with a space",
        ));
    }
    if line[LINE_WIDTH - 1] != b' ' {
        return Err(at(
            path,
            line_number,
            LINE_WIDTH,
            "term line must end with a padding space",
        ));
    }

    let header = state
        .head
        .as_ref()
        .ok_or_else(|| at(path, line_number, 1, "term record without header"))?;

    let version = digit(line[1]).ok_or_else(|| at(path, line_number, 2, "iv is not a digit"))?;
    let body_code = digit(line[2]).ok_or_else(|| at(path, line_number, 3, "ib is not a digit"))?;
    let coord = digit(line[3]).ok_or_else(|| at(path, line_number, 4, "ic is not a digit"))?;
    let alpha = digit(line[4]).ok_or_else(|| at(path, line_number, 5, "it is not a digit"))?;
    let number = parse_integer_field(&line[5..10]).map_err(|message| {
        at(
            path,
            line_number,
            6,
            &format!("invalid term number: {message}"),
        )
    })?;

    if number != state.next_term_number as i64 {
        return Err(at(
            path,
            line_number,
            6,
            &format!(
                "term number {number} is not the expected {}",
                state.next_term_number
            ),
        ));
    }
    if coord != header.coord {
        return Err(at(
            path,
            line_number,
            4,
            &format!(
                "term coordinate {coord} does not match header {}",
                header.coord
            ),
        ));
    }
    if alpha != header.alpha {
        return Err(at(
            path,
            line_number,
            5,
            &format!("term alpha {alpha} does not match header {}", header.alpha),
        ));
    }
    // Version and body code must match the header that opened this series.
    if version != state.version {
        return Err(at(
            path,
            line_number,
            2,
            &format!(
                "term version {version} does not match header {}",
                state.version
            ),
        ));
    }
    if body_code != state.body_code {
        return Err(at(
            path,
            line_number,
            3,
            &format!(
                "term body code {body_code} does not match header {}",
                state.body_code
            ),
        ));
    }

    let mut multipliers = [0i32; 12];
    for (index, field) in line[10..46].chunks_exact(3).enumerate() {
        let text = std::str::from_utf8(field)
            .map_err(|_| at(path, line_number, 11 + index * 3, "multiplier is not ASCII"))?;
        let value = parse_integer_field(field).map_err(|message| {
            at(
                path,
                line_number,
                11 + index * 3,
                &format!("invalid multiplier: {message}"),
            )
        })?;
        if format!("{value:>3}") != text {
            return Err(at(
                path,
                line_number,
                11 + index * 3,
                "multiplier is not right-aligned in 3 columns",
            ));
        }
        multipliers[index] = i32::try_from(value)
            .map_err(|_| at(path, line_number, 11 + index * 3, "multiplier overflow"))?;
    }

    let s = parse_decimal(&line[46..61])
        .map_err(|message| at(path, line_number, 47, &format!("invalid S: {message}")))?;
    let k = parse_decimal(&line[61..79])
        .map_err(|message| at(path, line_number, 62, &format!("invalid K: {message}")))?;
    let a_file = parse_decimal(&line[79..97])
        .map_err(|message| at(path, line_number, 80, &format!("invalid A: {message}")))?;
    let b = parse_decimal(&line[97..111])
        .map_err(|message| at(path, line_number, 98, &format!("invalid B: {message}")))?;
    let c = parse_decimal(&line[111..131])
        .map_err(|message| at(path, line_number, 112, &format!("invalid C: {message}")))?;

    let weight = sort_weight(s, k);
    if let Some(previous) = state.last_weight {
        if weight > previous + SORT_TOLERANCE {
            return Err(at(
                path,
                line_number,
                47,
                &format!("terms are not sorted by decreasing |S|+|K|: {weight} after {previous}"),
            ));
        }
    }

    let term = validate_term(multipliers, s, k, a_file, b, c)
        .map_err(|message| at(path, line_number, 47, &message))?;

    state.terms.push(term);
    state.last_weight = Some(weight);
    state.next_term_number += 1;
    Ok(())
}

fn validate_line_chars(path: &Path, line_number: usize, line: &[u8]) -> Result<(), String> {
    for (index, byte) in line.iter().enumerate() {
        if !(0x20..=0x7e).contains(byte) {
            return Err(at(
                path,
                line_number,
                index + 1,
                &format!("non-printable or non-ASCII byte 0x{byte:02x}"),
            ));
        }
    }
    Ok(())
}

fn strip_cr(line: &[u8]) -> &[u8] {
    match line.split_last() {
        Some((b'\r', rest)) => rest,
        _ => line,
    }
}

fn is_header(line: &[u8]) -> bool {
    line.len() > 18 && line.get(8..15) == Some(b"VERSION")
}

fn digit(byte: u8) -> Option<u8> {
    byte.is_ascii_digit().then(|| byte - b'0')
}

fn parse_integer_field(field: &[u8]) -> Result<i64, String> {
    let text = std::str::from_utf8(field).map_err(|_| "not ASCII".to_string())?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("empty integer".to_string());
    }
    let mut chars = trimmed.chars();
    let first = chars.next().unwrap_or('\0');
    let negative = first == '-';
    let digits = if negative { chars.as_str() } else { trimmed };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("'{trimmed}' is not a plain integer"));
    }
    trimmed
        .parse::<i64>()
        .map_err(|_| format!("'{trimmed}' does not fit in i64"))
}

fn parse_decimal(field: &[u8]) -> Result<f64, String> {
    let text = std::str::from_utf8(field).map_err(|_| "not ASCII".to_string())?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("empty number".to_string());
    }
    let unsigned = trimmed.strip_prefix('-').unwrap_or(trimmed);
    let Some((integer, fraction)) = unsigned.split_once('.') else {
        return Err(format!("'{trimmed}' has no decimal point"));
    };
    if integer.is_empty() && fraction.is_empty() {
        return Err(format!("'{trimmed}' has no digits"));
    }
    if !integer.bytes().all(|byte| byte.is_ascii_digit())
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(format!("'{trimmed}' contains non-decimal characters"));
    }
    if fraction.is_empty() {
        return Err(format!("'{trimmed}' has no fractional digits"));
    }
    let value = trimmed
        .parse::<f64>()
        .map_err(|_| format!("'{trimmed}' does not parse as f64"))?;
    if !value.is_finite() {
        return Err(format!("'{trimmed}' is not finite"));
    }
    Ok(value)
}

fn at(path: &Path, line: usize, column: usize, message: &str) -> String {
    format!("{}:{line}:{column}: {message}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_integers() {
        assert_eq!(parse_integer_field(b"  -12").unwrap(), -12);
        assert_eq!(parse_integer_field(b"    7").unwrap(), 7);
        assert!(parse_integer_field(b"    ").is_err());
        assert!(parse_integer_field(b"  1.0").is_err());
    }

    #[test]
    fn parses_plain_decimals() {
        assert_eq!(parse_decimal(b"  0.00228797162").unwrap(), 0.00228797162);
        assert_eq!(parse_decimal(b" -0.00000000046").unwrap(), -0.00000000046);
        assert!(parse_decimal(b"  1e5").is_err());
        assert!(parse_decimal(b"  1.").is_err());
        assert!(parse_decimal(b"  NaN").is_err());
    }

    #[test]
    fn recognises_headers() {
        assert!(is_header(
            b" VSOP87 VERSION A1    MERCURY   VARIABLE 1 (XYZ)       *T**0   1449 TERMS    ..."
        ));
        assert!(!is_header(
            b" 1110    1  1  0  0  0  0  0  0  0  0  0  0  0  0.0"
        ));
    }
}
