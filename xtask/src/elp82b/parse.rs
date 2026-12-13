//! Strict fixed-width parser for the 36 official ELP2000-82B series files.
//!
//! The upstream files are ASCII with LF line endings, one variable-length
//! header line and fixed-width data records:
//!
//! ```text
//! layout A (ELP1-3):  4i3, 2x, f13.5, 6(2x, f10.2)         99 columns
//! layout B (ELP4-9, 22-36): 5i3, 1x, f9.5, 1x, f9.5, 1x, f9.3   45 columns
//! layout C (ELP10-21): 11i3, 1x, f9.5, 1x, f9.5, 1x, f9.3    63 columns
//! ```
//!
//! Negative integers are printed flush against their neighbours (` 12  0-12`),
//! so every field is sliced by column, never split on whitespace. Anything that
//! does not match the official layout is a hard error with `file:line:column`.

use std::fs;
use std::path::Path;

use crate::elp82b::calibration;
use crate::elp82b::spec::{self, FileSpec, Layout, TOTAL_TERMS};

/// One parsed term in canonical argument order.
#[derive(Clone, Debug)]
pub struct Term {
    /// Multipliers in the order given by the section's `arg_ids`.
    pub multipliers: Vec<i16>,
    /// Raw amplitude `A` (arcseconds for longitude/latitude, kilometres for distance).
    pub amplitude: f64,
    /// Phase in radians (`0` for the main problem).
    pub phase: f64,
    /// Raw derivative columns `B1..B6` (main problem only).
    pub coefs: Vec<f64>,
    /// Constant calibration offset (always zero for ELP82B).
    pub cal_b: f64,
    /// Partial derivatives `DELNU, DELNP, DELG, DELE, DELEP` (main problem only).
    pub cal_partials: Vec<f64>,
    /// Approximate period in years (layout B/C only; not read by the Fortran).
    pub period: Option<f64>,
}

/// Parsed terms of one raw file.
#[derive(Clone, Debug)]
pub struct SeriesData {
    /// Static file description.
    pub spec: &'static FileSpec,
    /// Terms in raw file order.
    pub terms: Vec<Term>,
}

/// Parsed terms of all 36 files.
#[derive(Clone, Debug)]
pub struct Dataset {
    /// Series in file-number order.
    pub series: Vec<SeriesData>,
}

impl Dataset {
    /// Total number of terms.
    pub fn term_count(&self) -> usize {
        self.series.iter().map(|series| series.terms.len()).sum()
    }

    /// Total number of sections.
    pub fn section_count(&self) -> usize {
        self.series.len()
    }

    /// Number of terms in one group.
    pub fn group_terms(&self, group: spec::Group) -> usize {
        self.series
            .iter()
            .filter(|series| series.spec.group == group)
            .map(|series| series.terms.len())
            .sum()
    }
}

/// Parses all 36 files of the official archive.
pub fn parse_dataset(raw_dir: &Path) -> Result<Dataset, String> {
    let mut series = Vec::with_capacity(spec::FILES.len());
    for file in &spec::FILES {
        let path = raw_dir.join(file.name);
        let terms = parse_file(&path, file)?;
        series.push(SeriesData { spec: file, terms });
    }

    let dataset = Dataset { series };
    validate_counts(&dataset)?;
    Ok(dataset)
}

fn validate_counts(dataset: &Dataset) -> Result<(), String> {
    if dataset.section_count() != spec::TOTAL_SECTIONS {
        return Err(format!(
            "expected {} sections, parsed {}",
            spec::TOTAL_SECTIONS,
            dataset.section_count()
        ));
    }
    if dataset.term_count() != TOTAL_TERMS {
        return Err(format!(
            "expected {TOTAL_TERMS} terms, parsed {}",
            dataset.term_count()
        ));
    }
    let groups = [
        spec::Group::Main,
        spec::Group::EarthFigure,
        spec::Group::Planetary1,
        spec::Group::Planetary2,
        spec::Group::Tidal,
        spec::Group::MoonFigure,
        spec::Group::Relativity,
        spec::Group::SolarEccentricity,
    ];
    for group in groups {
        let expected = spec::group_terms(group);
        let actual = dataset.group_terms(group);
        if actual != expected {
            return Err(format!(
                "group {}: expected {expected} terms, parsed {actual}",
                group.name()
            ));
        }
    }
    Ok(())
}

/// Parses one raw series file.
pub fn parse_file(path: &Path, file: &'static FileSpec) -> Result<Vec<Term>, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    parse_bytes(&path.display().to_string(), &bytes, file)
}

/// Parses one raw series file from memory.
///
/// `label` is used verbatim in error positions (`label:line:column: message`).
pub fn parse_bytes(
    label: &str,
    bytes: &[u8],
    file: &'static FileSpec,
) -> Result<Vec<Term>, String> {
    if bytes.is_empty() {
        return Err(format!("{label}:1:1: empty file"));
    }
    if bytes.starts_with(b"\xEF\xBB\xBF") {
        return Err(format!("{label}:1:1: UTF-8 BOM is not allowed"));
    }
    if bytes.contains(&b'\r') {
        return Err(format!("{label}:1:1: CR bytes are not allowed (LF only)"));
    }

    let mut lines: Vec<&[u8]> = bytes.split(|byte| *byte == b'\n').collect();
    if lines.last() == Some(&&[][..]) {
        lines.pop();
    }
    if lines.is_empty() {
        return Err(format!("{label}:1:1: empty file"));
    }

    let header = lines[0];
    validate_ascii(label, 1, header)?;
    let header_text = std::str::from_utf8(header)
        .map_err(|_| format!("{label}:1:1: header is not ASCII"))?
        .trim_end();
    if header_text != file.header {
        return Err(format!(
            "{label}:1:1: unexpected header {header_text:?}, expected {:?}",
            file.header
        ));
    }

    let term_lines = lines.len() - 1;
    if term_lines != file.expected_terms {
        return Err(format!(
            "{label}:1:1: expected {} term records, found {term_lines}",
            file.expected_terms
        ));
    }

    let order = spec::canonical_order(file);
    let mut terms = Vec::with_capacity(term_lines);
    for (index, line) in lines.iter().enumerate().skip(1) {
        let line_number = index + 1;
        let term = parse_term(label, line_number, line, file, &order)?;
        terms.push(term);
    }
    Ok(terms)
}

fn parse_term(
    label: &str,
    line_number: usize,
    line: &[u8],
    file: &'static FileSpec,
    order: &[usize],
) -> Result<Term, String> {
    validate_ascii(label, line_number, line)?;
    let width = file.layout.width();
    if line.len() != width {
        return Err(at(
            label,
            line_number,
            1,
            &format!(
                "record has {} bytes, expected {width} for layout {}",
                line.len(),
                file.layout.name()
            ),
        ));
    }

    let (native, amplitude, phase_deg, coefs, period) = match file.layout {
        Layout::A => parse_layout_a(label, line_number, line)?,
        Layout::B => parse_layout_b(label, line_number, line)?,
        Layout::C => parse_layout_c(label, line_number, line)?,
    };

    let arg_count = file.arg_ids.len();
    if native.len() != arg_count {
        return Err(at(
            label,
            line_number,
            1,
            "internal layout/argument count mismatch",
        ));
    }
    let mut multipliers = vec![0i16; arg_count];
    for (position, value) in native.iter().enumerate() {
        let value = i16::try_from(*value).map_err(|_| {
            at(
                label,
                line_number,
                1,
                &format!("multiplier {value} does not fit in i16"),
            )
        })?;
        multipliers[order[position]] = value;
    }

    if let Some(degrees) = phase_deg {
        if !(0.0..=360.0).contains(&degrees) {
            return Err(at(
                label,
                line_number,
                1,
                &format!("phase {degrees} is outside 0..=360 degrees"),
            ));
        }
    }
    if let Some(years) = period {
        if years < 0.0 {
            return Err(at(
                label,
                line_number,
                1,
                &format!("period {years} is negative"),
            ));
        }
    }
    if file.layout != Layout::A && amplitude < 0.0 {
        return Err(at(
            label,
            line_number,
            1,
            &format!("perturbation amplitude {amplitude} is negative"),
        ));
    }

    let (cal_b, cal_partials, coefs) = if file.coef_count > 0 {
        let partials = calibration::partials(&coefs, amplitude, file.coord == 3);
        (0.0, partials.to_vec(), coefs.to_vec())
    } else {
        (0.0, Vec::new(), Vec::new())
    };

    let term = Term {
        multipliers,
        amplitude,
        phase: phase_deg.map_or(0.0, |degrees| degrees * calibration::DEG),
        coefs,
        cal_b,
        cal_partials,
        period,
    };
    validate_term(label, line_number, &term);
    Ok(term)
}

fn validate_term(label: &str, line_number: usize, term: &Term) {
    debug_assert!(term.amplitude.is_finite());
    debug_assert!(term.phase.is_finite());
    debug_assert!(term.cal_b.is_finite());
    for value in &term.coefs {
        debug_assert!(value.is_finite());
    }
    for value in &term.cal_partials {
        debug_assert!(value.is_finite());
    }
    if let Some(period) = term.period {
        debug_assert!(period.is_finite());
    }
    debug_assert!(!term.multipliers.is_empty(), "{label}:{line_number}");
}

type LayoutFields = (Vec<i64>, f64, Option<f64>, Vec<f64>, Option<f64>);

fn parse_layout_a(label: &str, line_number: usize, line: &[u8]) -> Result<LayoutFields, String> {
    let native = parse_ints(label, line_number, line, 0, 4)?;
    require_spaces(label, line_number, line, 12, 2)?;

    let amplitude = parse_decimal(label, line_number, line, 14, 13, "amplitude")?;
    let mut coefs = Vec::with_capacity(6);
    let mut offset = 27;
    for index in 0..6 {
        require_spaces(label, line_number, line, offset, 2)?;
        coefs.push(parse_decimal(
            label,
            line_number,
            line,
            offset + 2,
            10,
            &format!("B{}", index + 1),
        )?);
        offset += 12;
    }
    Ok((native, amplitude, None, coefs, None))
}

fn parse_layout_b(label: &str, line_number: usize, line: &[u8]) -> Result<LayoutFields, String> {
    let native = parse_ints(label, line_number, line, 0, 5)?;
    require_spaces(label, line_number, line, 15, 1)?;
    let phase = parse_decimal(label, line_number, line, 16, 9, "phase")?;
    require_spaces(label, line_number, line, 25, 1)?;
    let amplitude = parse_decimal(label, line_number, line, 26, 9, "amplitude")?;
    require_spaces(label, line_number, line, 35, 1)?;
    let period = parse_decimal(label, line_number, line, 36, 9, "period")?;
    Ok((native, amplitude, Some(phase), Vec::new(), Some(period)))
}

fn parse_layout_c(label: &str, line_number: usize, line: &[u8]) -> Result<LayoutFields, String> {
    let native = parse_ints(label, line_number, line, 0, 11)?;
    require_spaces(label, line_number, line, 33, 1)?;
    let phase = parse_decimal(label, line_number, line, 34, 9, "phase")?;
    require_spaces(label, line_number, line, 43, 1)?;
    let amplitude = parse_decimal(label, line_number, line, 44, 9, "amplitude")?;
    require_spaces(label, line_number, line, 53, 1)?;
    let period = parse_decimal(label, line_number, line, 54, 9, "period")?;
    Ok((native, amplitude, Some(phase), Vec::new(), Some(period)))
}

fn parse_ints(
    label: &str,
    line_number: usize,
    line: &[u8],
    start: usize,
    count: usize,
) -> Result<Vec<i64>, String> {
    let mut values = Vec::with_capacity(count);
    for index in 0..count {
        let offset = start + index * 3;
        let field = &line[offset..offset + 3];
        let text = std::str::from_utf8(field)
            .map_err(|_| at(label, line_number, offset + 1, "integer field is not ASCII"))?;
        let value = parse_integer_field(field)
            .map_err(|message| at(label, line_number, offset + 1, &message))?;
        if format!("{value:>3}") != text {
            return Err(at(
                label,
                line_number,
                offset + 1,
                "integer is not right-aligned in three columns",
            ));
        }
        values.push(value);
    }
    Ok(values)
}

fn require_spaces(
    label: &str,
    line_number: usize,
    line: &[u8],
    start: usize,
    count: usize,
) -> Result<(), String> {
    if line[start..start + count].iter().all(|byte| *byte == b' ') {
        Ok(())
    } else {
        Err(at(label, line_number, start + 1, "expected blank columns"))
    }
}

fn parse_decimal(
    label: &str,
    line_number: usize,
    line: &[u8],
    start: usize,
    len: usize,
    what: &str,
) -> Result<f64, String> {
    let field = &line[start..start + len];
    parse_decimal_field(field).map_err(|message| {
        at(
            label,
            line_number,
            start + 1,
            &format!("invalid {what}: {message}"),
        )
    })
}

fn parse_integer_field(field: &[u8]) -> Result<i64, String> {
    let text = std::str::from_utf8(field).map_err(|_| "not ASCII".to_string())?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("empty integer".to_string());
    }
    let digits = trimmed.strip_prefix('-').unwrap_or(trimmed);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("'{trimmed}' is not a plain integer"));
    }
    trimmed
        .parse::<i64>()
        .map_err(|_| format!("'{trimmed}' does not fit in i64"))
}

fn parse_decimal_field(field: &[u8]) -> Result<f64, String> {
    let text = std::str::from_utf8(field).map_err(|_| "not ASCII".to_string())?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("empty number".to_string());
    }
    let unsigned = trimmed.strip_prefix('-').unwrap_or(trimmed);
    let Some((integer, fraction)) = unsigned.split_once('.') else {
        return Err(format!("'{trimmed}' has no decimal point"));
    };
    if integer.is_empty() || fraction.is_empty() {
        return Err(format!("'{trimmed}' has no integer or fractional digits"));
    }
    if !integer.bytes().all(|byte| byte.is_ascii_digit())
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(format!("'{trimmed}' contains non-decimal characters"));
    }
    let value = trimmed
        .parse::<f64>()
        .map_err(|_| format!("'{trimmed}' does not parse as f64"))?;
    if !value.is_finite() {
        return Err(format!("'{trimmed}' is not finite"));
    }
    Ok(value)
}

fn validate_ascii(label: &str, line_number: usize, line: &[u8]) -> Result<(), String> {
    for (index, byte) in line.iter().enumerate() {
        if !(0x20..=0x7e).contains(byte) {
            return Err(at(
                label,
                line_number,
                index + 1,
                &format!("non-printable or non-ASCII byte 0x{byte:02x}"),
            ));
        }
    }
    Ok(())
}

fn at(label: &str, line: usize, column: usize, message: &str) -> String {
    format!("{label}:{line}:{column}: {message}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elp82b::spec::{FILES, Layout};

    fn spec(number: u8) -> &'static FileSpec {
        &FILES[usize::from(number) - 1]
    }

    fn term(file: &'static FileSpec, line_number: usize, line: &[u8]) -> Result<Term, String> {
        let order = spec::canonical_order(file);
        parse_term("ELP", line_number, line, file, &order)
    }

    #[test]
    fn parses_layout_a() {
        let file = spec(1);
        let first = term(
            file,
            2,
            b"  0  0  1  0    22639.55000        0.00        0.00   412529.61        0.00        0.00        0.00",
        )
        .unwrap();
        assert_eq!(first.multipliers, vec![0, 0, 1, 0]);
        assert!((first.amplitude - 22_639.55).abs() < 1e-12);
        assert_eq!(first.phase, 0.0);
        assert_eq!(first.coefs.len(), 6);
        assert_eq!(first.coefs[2], 412_529.61);
        assert!(first.period.is_none());
        assert_eq!(first.cal_partials.len(), 5);

        let second = term(
            file,
            3,
            b"  0  0  0  2     -411.60287      168.48   -18433.81     -121.62        0.40       -0.18        0.00",
        )
        .unwrap();
        assert!(second.amplitude < 0.0);
        assert_eq!(second.coefs[0], 168.48);
    }

    #[test]
    fn parses_layout_b_and_reorders_zeta() {
        let file = spec(4);
        let line = b"  0  0  0  0  1 270.00000   0.00003     0.075";
        assert_eq!(line.len(), Layout::B.width());
        let parsed = term(file, 2, line).unwrap();
        assert_eq!(parsed.multipliers, vec![0, 0, 0, 1, 0]);
        assert!((parsed.phase - 270.0f64.to_radians()).abs() < 1e-15);
        assert_eq!(parsed.period, Some(0.075));

        let parsed = term(file, 2, b"  1  2  3  4  5 180.00000   1.00000    18.600").unwrap();
        assert_eq!(parsed.multipliers, vec![2, 3, 4, 5, 1]);
    }

    #[test]
    fn parses_layout_c_and_reorders_planetary_arguments() {
        let file = spec(10);
        let line = b"  0  0  0  0  0  0  0  0  0  0  2 359.99831   0.00020     0.037";
        assert_eq!(line.len(), Layout::C.width());
        let parsed = term(file, 2, line).unwrap();
        // Native `F` (last column) maps to canonical index 2.
        assert_eq!(parsed.multipliers, vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0]);

        let file = spec(16);
        let line = b"  1  2  3  4  5  6  7  8  9 10 11 359.00000   0.00010     0.100";
        let parsed = term(file, 2, line).unwrap();
        // Canonical: D, l', l, F, Me, Ve, EM, Ma, Ju, Sa, Ur.
        assert_eq!(parsed.multipliers, vec![8, 9, 10, 11, 1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn rejects_wrong_header() {
        let file = spec(1);
        let bytes = b"MAIN PROBLEM. LATITUDE(SINE)\n";
        let error = parse_bytes("ELP1", bytes, file).unwrap_err();
        assert!(error.contains("unexpected header"), "{error}");
    }

    #[test]
    fn rejects_wrong_record_count_and_short_records() {
        let file = spec(1);
        let header = "MAIN PROBLEM. LONGITUDE(SINE)\n";
        let short = format!("{header}  0  0  1  0    22639.55000\n");
        let error = parse_bytes("ELP1", short.as_bytes(), file).unwrap_err();
        assert!(error.contains("expected 1023 term records"), "{error}");

        let error = term(
            file,
            2,
            b"  0  0  1  0    22639.55000        0.00        0.00   412529.61        0.00        0.00       0.00",
        )
        .unwrap_err();
        assert!(error.contains("record has 98 bytes"), "{error}");
    }

    #[test]
    fn rejects_non_ascii_nan_and_bad_integer_alignment() {
        let file = spec(4);
        let nan = b"  0  0  0  0  1 270.00000       NaN     0.075";
        let error = term(file, 2, nan).unwrap_err();
        assert!(error.contains("invalid amplitude"), "{error}");

        let error = term(file, 2, b"  0  0  0  0  1 270.00000   0.000\xff3     0.075").unwrap_err();
        assert!(error.contains("non-printable"), "{error}");

        let error = term(file, 2, b" 0   0  0  0  1 270.00000   0.00003     0.075").unwrap_err();
        assert!(error.contains("right-aligned"), "{error}");
    }

    #[test]
    fn rejects_bad_phase_and_period() {
        let file = spec(4);
        let error = term(file, 2, b"  0  0  0  0  1 400.00000   0.00003     0.075").unwrap_err();
        assert!(error.contains("outside 0..=360"), "{error}");

        let error = term(file, 2, b"  0  0  0  0  1 270.00000   0.00003    -0.075").unwrap_err();
        assert!(error.contains("period"), "{error}");
    }
}
