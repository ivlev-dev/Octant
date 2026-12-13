//! Parsers for the official IMCCE ASCII series files.
//!
//! Two families, both fixed-width ASCII with LF line endings:
//!
//! - VSOP2013/2010: a 58-character series header (`9x,3i3,i7`) and 116-character
//!   term records (`6x,4i3,1x,5i3,1x,4i4,1x,i6,1x,3i3,2a24`);
//! - TOP2013/2010: a free-text header (`... PLANET 5 ... VARIABLE 1 ... T**00
//!   ... term(s)`) and 61..=73-character term records (`1x,i8,2(f22.16,i4)` plus
//!   an unread period field).
//!
//! Coefficients are written in Fortran `D` notation with the `D` replaced by a
//! space, e.g. `"  0.7134020401409140 -06"`. Rewriting that space as `e` gives a
//! valid Rust literal and a single correctly-rounded conversion, which is what
//! the reference `read(...,'(d24.16)')` does.
//!
//! The 17 integer multipliers are folded into one linear phase at parse time,
//! exactly like the reference code (`aa = sum a_i*c0_i; bb = sum a_i*c1_i;
//! arg = aa + bb*t`). Skipping zero multipliers is safe: adding `0.0` does not
//! change the accumulator.

use std::fs;
use std::path::Path;

use crate::planetary::theory::Theory;

/// One term with the phase already projected:
/// `S*sin(phi0 + phi1*t) + C*cos(phi0 + phi1*t)`.
#[derive(Clone, Copy, Debug)]
pub struct Term {
    /// Constant phase (rad).
    pub phi0: f64,
    /// Phase rate (rad per Julian millennium).
    pub phi1: f64,
    /// Sine coefficient.
    pub s: f64,
    /// Cosine coefficient.
    pub c: f64,
}

/// One series of a body: one `(coordinate, alpha)` pair.
#[derive(Clone, Debug)]
pub struct Series {
    /// Coordinate component 1..=6 (`a`, `l`, `k`, `h`, `q`, `p`).
    pub coord: u8,
    /// Time power.
    pub alpha: u8,
    /// Terms in file order (descending amplitude).
    pub terms: Vec<Term>,
    /// Provenance multipliers, present only with `--with-args`.
    pub multipliers: Option<Vec<[i32; 17]>>,
}

/// Parsed series of one body.
#[derive(Clone, Debug)]
pub struct BodyData {
    /// Official planet index 1..=9.
    pub planet: u16,
    /// Series sorted by `(coord, alpha)`.
    pub series: Vec<Series>,
}

impl BodyData {
    /// Total number of terms.
    #[must_use]
    pub fn term_count(&self) -> usize {
        self.series.iter().map(|series| series.terms.len()).sum()
    }
}

/// Everything parsed from one theory.
#[derive(Clone, Debug)]
pub struct Dataset {
    /// Bodies in planet order.
    pub bodies: Vec<BodyData>,
    /// Parsing statistics.
    pub stats: ParseStats,
}

impl Dataset {
    /// Number of sections (non-empty series).
    #[must_use]
    pub fn section_count(&self) -> usize {
        self.bodies
            .iter()
            .flat_map(|body| &body.series)
            .filter(|series| !series.terms.is_empty())
            .count()
    }

    /// Number of terms.
    #[must_use]
    pub fn term_count(&self) -> usize {
        self.bodies.iter().map(BodyData::term_count).sum()
    }

    /// Number of terms of one body.
    #[must_use]
    pub fn body_terms(&self, planet: u16) -> usize {
        self.bodies
            .iter()
            .find(|body| body.planet == planet)
            .map_or(0, BodyData::term_count)
    }
}

/// Parsing statistics.
#[derive(Clone, Debug, Default)]
pub struct ParseStats {
    /// Number of series headers.
    pub series: usize,
    /// Number of empty series skipped by the converter.
    pub empty_series: usize,
    /// Number of terms.
    pub terms: usize,
    /// Bytes read.
    pub bytes: usize,
    /// Highest time power seen.
    pub max_alpha: u8,
    /// Largest absolute integer multiplier.
    pub max_multiplier: i32,
}

/// Parses every file of a theory.
pub fn parse_dataset(raw_dir: &Path, theory: &Theory, with_args: bool) -> Result<Dataset, String> {
    let mut bodies = Vec::with_capacity(theory.planets.len());
    let mut stats = ParseStats::default();

    for &planet in theory.planets {
        let file = theory
            .file_for(planet)
            .ok_or_else(|| format!("{}: no file for planet {planet}", theory.name))?;
        if theory.is_top() {
            continue;
        }
        let body = parse_vsop_file(raw_dir, file, theory, planet, with_args, &mut stats)?;
        bodies.push(body);
    }

    if theory.is_top() {
        let file = theory
            .file_for(theory.planets[0])
            .ok_or_else(|| format!("{}: no TOP file", theory.name))?;
        let mut all = parse_top_file(raw_dir, file, theory, with_args, &mut stats)?;
        for &planet in theory.planets {
            match all.iter().position(|body| body.planet == planet) {
                Some(index) => bodies.push(all.swap_remove(index)),
                None => {
                    return Err(format!(
                        "{}: planet {planet} is missing from {file}",
                        theory.name
                    ));
                }
            }
        }
    }

    if bodies.is_empty() {
        return Err(format!("{}: no bodies parsed", theory.name));
    }
    Ok(Dataset { bodies, stats })
}

/// Parses one VSOP file (one planet).
fn parse_vsop_file(
    raw_dir: &Path,
    file: &str,
    theory: &Theory,
    planet: u16,
    with_args: bool,
    stats: &mut ParseStats,
) -> Result<BodyData, String> {
    let path = raw_dir.join(file);
    let bytes = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    stats.bytes += bytes.len();
    parse_vsop(&bytes, file, theory, planet, with_args, stats)
}

/// Parses the VSOP body of one file.
fn parse_vsop(
    bytes: &[u8],
    file: &str,
    theory: &Theory,
    planet: u16,
    with_args: bool,
    stats: &mut ParseStats,
) -> Result<BodyData, String> {
    let mut series: Vec<Series> = Vec::new();
    let mut index = [[usize::MAX; 21]; 6];
    let mut current: Option<usize> = None;
    let mut declarations = 0_usize;

    for (line_index, line) in Lines::new(bytes).enumerate() {
        let number = line_index + 1;
        if line.is_empty() {
            continue;
        }
        if line.starts_with(b" VSOP") {
            if line.len() < 25 {
                return Err(format!("{file}:{number}: truncated series header"));
            }
            let ip = int(&line[9..12]);
            let iv = int(&line[12..15]);
            let it = int(&line[15..18]);
            let declared = int(&line[18..25]);
            if ip != i32::from(planet) {
                return Err(format!(
                    "{file}:{number}: planet {ip} in a file for planet {planet}"
                ));
            }
            if !(1..=6).contains(&iv) {
                return Err(format!("{file}:{number}: variable {iv} is out of 1..=6"));
            }
            if !(0..=20).contains(&it) {
                return Err(format!("{file}:{number}: time power {it} is out of 0..=20"));
            }
            if declared < 0 {
                return Err(format!("{file}:{number}: negative term count {declared}"));
            }
            declarations += usize::try_from(declared).unwrap_or(0);
            let (iv, it) = (
                usize::try_from(iv).unwrap_or(0),
                usize::try_from(it).unwrap_or(0),
            );
            if index[iv - 1][it] != usize::MAX {
                return Err(format!(
                    "{file}:{number}: duplicate series (variable {iv}, alpha {it})"
                ));
            }
            index[iv - 1][it] = series.len();
            series.push(Series {
                coord: u8::try_from(iv).unwrap_or(0),
                alpha: u8::try_from(it).unwrap_or(0),
                terms: Vec::new(),
                multipliers: with_args.then(Vec::new),
            });
            current = Some(series.len() - 1);
            stats.series += 1;
            stats.max_alpha = stats.max_alpha.max(u8::try_from(it).unwrap_or(0));
            continue;
        }
        if line.len() < 116 {
            return Err(format!(
                "{file}:{number}: term record is {} bytes, expected 116",
                line.len()
            ));
        }
        let Some(slot) = current else {
            return Err(format!("{file}:{number}: term record before any header"));
        };
        let multipliers = vsop_multipliers(line);
        for value in multipliers {
            stats.max_multiplier = stats.max_multiplier.max(value.abs());
        }
        let mut phi0 = 0.0_f64;
        let mut phi1 = 0.0_f64;
        for (position, &value) in multipliers.iter().enumerate() {
            if value != 0 {
                let value = f64::from(value);
                phi0 += value * theory.c0[position];
                phi1 += value * theory.c1[position];
            }
        }
        let s = dec(&line[68..92]);
        let c = dec(&line[92..116]);
        let series = &mut series[slot];
        series.terms.push(Term { phi0, phi1, s, c });
        if let Some(store) = series.multipliers.as_mut() {
            store.push(multipliers);
        }
        stats.terms += 1;
    }

    if series.is_empty() {
        return Err(format!("{file}: no series found"));
    }
    let parsed_terms: usize = series.iter().map(|series| series.terms.len()).sum();
    if parsed_terms != declarations {
        return Err(format!(
            "{file}: parsed {parsed_terms} terms but the headers declare {declarations}"
        ));
    }
    series.sort_by_key(|series| (series.coord, series.alpha));
    stats.empty_series += series
        .iter()
        .filter(|series| series.terms.is_empty())
        .count();
    Ok(BodyData { planet, series })
}

/// Reads the 17 fixed-width multipliers of a VSOP term record.
fn vsop_multipliers(line: &[u8]) -> [i32; 17] {
    const COLUMNS: [(usize, usize); 17] = [
        (6, 3),
        (9, 3),
        (12, 3),
        (15, 3),
        (19, 3),
        (22, 3),
        (25, 3),
        (28, 3),
        (31, 3),
        (35, 4),
        (39, 4),
        (43, 4),
        (47, 4),
        (52, 6),
        (59, 3),
        (62, 3),
        (65, 3),
    ];
    let mut out = [0_i32; 17];
    for (slot, &(offset, width)) in COLUMNS.iter().enumerate() {
        if let Some(field) = line.get(offset..offset + width) {
            out[slot] = int(field);
        }
    }
    out
}

/// Parses a TOP file (all planets at once).
fn parse_top_file(
    raw_dir: &Path,
    file: &str,
    theory: &Theory,
    with_args: bool,
    stats: &mut ParseStats,
) -> Result<Vec<BodyData>, String> {
    let path = raw_dir.join(file);
    let bytes = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    stats.bytes += bytes.len();
    parse_top(&bytes, file, theory, with_args, stats)
}

/// Parses the TOP body of one file.
fn parse_top(
    bytes: &[u8],
    file: &str,
    theory: &Theory,
    with_args: bool,
    stats: &mut ParseStats,
) -> Result<Vec<BodyData>, String> {
    let mu = theory.mu();
    let mut bodies: Vec<BodyData> = Vec::new();
    let mut tables: Vec<[[usize; 21]; 6]> = Vec::new();
    let mut current: Option<(usize, usize)> = None;
    let mut declarations: Vec<usize> = Vec::new();

    for (line_index, line) in Lines::new(bytes).enumerate() {
        let number = line_index + 1;
        if line.is_empty() {
            continue;
        }
        if line.starts_with(b" TOP") {
            let text = std::str::from_utf8(line)
                .map_err(|_| format!("{file}:{number}: header is not UTF-8"))?;
            let (ip, iv, it, declared) = parse_top_header(text)
                .ok_or_else(|| format!("{file}:{number}: cannot parse the series header"))?;
            let planet = u16::try_from(ip).map_err(|_| format!("{file}:{number}: bad planet"))?;
            if !theory.planets.contains(&planet) {
                return Err(format!(
                    "{file}:{number}: planet {planet} does not belong to {}",
                    theory.name
                ));
            }
            if !(1..=6).contains(&iv) {
                return Err(format!("{file}:{number}: variable {iv} is out of 1..=6"));
            }
            if !(0..=20).contains(&it) {
                return Err(format!("{file}:{number}: time power {it} is out of 0..=20"));
            }
            let iv_index = usize::try_from(iv).unwrap_or(0);
            let it_index = usize::try_from(it).unwrap_or(0);
            let body_index = match bodies.iter().position(|body| body.planet == planet) {
                Some(index) => index,
                None => {
                    bodies.push(BodyData {
                        planet,
                        series: Vec::new(),
                    });
                    tables.push([[usize::MAX; 21]; 6]);
                    declarations.push(0);
                    bodies.len() - 1
                }
            };
            if tables[body_index][iv_index - 1][it_index] != usize::MAX {
                return Err(format!(
                    "{file}:{number}: duplicate series (planet {planet}, variable {iv}, alpha {it})"
                ));
            }
            declarations[body_index] += usize::try_from(declared).unwrap_or(0);
            tables[body_index][iv_index - 1][it_index] = bodies[body_index].series.len();
            bodies[body_index].series.push(Series {
                coord: u8::try_from(iv).unwrap_or(0),
                alpha: u8::try_from(it).unwrap_or(0),
                terms: Vec::new(),
                multipliers: with_args.then(Vec::new),
            });
            current = Some((body_index, bodies[body_index].series.len() - 1));
            stats.series += 1;
            stats.max_alpha = stats.max_alpha.max(u8::try_from(it).unwrap_or(0));
            continue;
        }
        if line.len() < 61 {
            return Err(format!(
                "{file}:{number}: term record is {} bytes, expected 61..=73",
                line.len()
            ));
        }
        let Some((body_index, series_index)) = current else {
            return Err(format!("{file}:{number}: term record before any header"));
        };
        let multiplier = int(&line[0..9]);
        stats.max_multiplier = stats.max_multiplier.max(multiplier.abs());
        let c = dec(&line[9..35]);
        let s = dec(&line[35..61]);
        let series = &mut bodies[body_index].series[series_index];
        series.terms.push(Term {
            phi0: 0.0,
            phi1: f64::from(multiplier) * mu,
            s,
            c,
        });
        if let Some(store) = series.multipliers.as_mut() {
            let mut row = [0_i32; 17];
            row[0] = multiplier;
            store.push(row);
        }
        stats.terms += 1;
    }

    if bodies.is_empty() {
        return Err(format!("{file}: no series found"));
    }
    for (index, body) in bodies.iter_mut().enumerate() {
        let parsed: usize = body.series.iter().map(|series| series.terms.len()).sum();
        if parsed != declarations[index] {
            return Err(format!(
                "{file}: planet {}: parsed {parsed} terms but the headers declare {}",
                body.planet, declarations[index]
            ));
        }
        body.series
            .sort_by_key(|series| (series.coord, series.alpha));
        stats.empty_series += body
            .series
            .iter()
            .filter(|series| series.terms.is_empty())
            .count();
    }
    Ok(bodies)
}

/// Parses `" ... PLANET 5    VARIABLE 1    T**00    5921 term(s)"`.
fn parse_top_header(text: &str) -> Option<(i32, i32, i32, i32)> {
    let rest = text.split("PLANET").nth(1)?;
    let planet = rest.split_whitespace().next()?.parse().ok()?;
    let rest = text.split("VARIABLE").nth(1)?;
    let variable = rest.split_whitespace().next()?.parse().ok()?;
    let rest = text.split("T**").nth(1)?;
    let mut fields = rest.split_whitespace();
    let alpha = fields.next()?.parse().ok()?;
    let declared = fields.next()?.parse().ok()?;
    Some((planet, variable, alpha, declared))
}

/// Iterates over lines without allocating.
struct Lines<'a> {
    rest: &'a [u8],
}

impl<'a> Lines<'a> {
    /// Wraps a byte slice.
    fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }
}

impl<'a> Iterator for Lines<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        if self.rest.is_empty() {
            return None;
        }
        match self.rest.iter().position(|&byte| byte == b'\n') {
            Some(position) => {
                let line = &self.rest[..position];
                self.rest = &self.rest[position + 1..];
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

/// Parses a fixed-width signed integer; blanks and noise are ignored.
fn int(field: &[u8]) -> i32 {
    let mut value: i64 = 0;
    let mut negative = false;
    let mut seen = false;
    for &byte in field {
        match byte {
            b'-' => negative = true,
            b'+' | b' ' => {}
            b'0'..=b'9' => {
                value = value
                    .saturating_mul(10)
                    .saturating_add(i64::from(byte - b'0'));
                seen = true;
            }
            _ => {}
        }
    }
    if !seen {
        return 0;
    }
    let value = if negative { -value } else { value };
    i32::try_from(value).unwrap_or(0)
}

/// Parses `"<mantissa> <signed exponent>"` (Fortran `D` written as a space).
fn dec(field: &[u8]) -> f64 {
    let mut end = field.len();
    while end > 0 && field[end - 1] == b' ' {
        end -= 1;
    }
    if end == 0 {
        return 0.0;
    }
    let trimmed = &field[..end];
    let Some(split) = trimmed.iter().rposition(|&byte| byte == b' ') else {
        return std::str::from_utf8(trimmed)
            .ok()
            .and_then(|text| text.trim().parse::<f64>().ok())
            .unwrap_or(0.0);
    };
    let mut buffer = [0_u8; 40];
    let mut length = 0_usize;
    for &byte in &trimmed[..split] {
        if byte == b' ' {
            continue;
        }
        if length >= buffer.len() {
            return 0.0;
        }
        buffer[length] = byte;
        length += 1;
    }
    let exponent = &trimmed[split + 1..];
    if length + 1 + exponent.len() > buffer.len() {
        return 0.0;
    }
    buffer[length] = b'e';
    length += 1;
    buffer[length..length + exponent.len()].copy_from_slice(exponent);
    length += exponent.len();
    std::str::from_utf8(&buffer[..length])
        .ok()
        .and_then(|text| text.parse::<f64>().ok())
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_exponents() {
        assert_eq!(dec(b"  0.7134020401409140 -06"), 7.134_020_401_409_14e-7);
        assert_eq!(dec(b"    0.5866440303896215 -03"), 5.866_440_303_896_215e-4);
        assert_eq!(dec(b"  0.1000001017641000 +01"), 1.000_001_017_641);
        assert_eq!(dec(b"  0.0000000000000000 +00"), 0.0);
        assert_eq!(dec(b" -0.1652072785401277 -06"), -1.652_072_785_401_277e-7);
        assert_eq!(dec(b"                  "), 0.0);
    }

    #[test]
    fn integers() {
        assert_eq!(int(b"  12"), 12);
        assert_eq!(int(b" -12"), -12);
        assert_eq!(int(b"     0"), 0);
        assert_eq!(int(b" 507922"), 507_922);
        assert_eq!(int(b"      "), 0);
    }

    #[test]
    fn top_headers() {
        assert_eq!(
            parse_top_header(" TOP2013ELL    PLANET 5    VARIABLE 2    T**01    2131 term(s)"),
            Some((5, 2, 1, 2131))
        );
        assert_eq!(
            parse_top_header(" TOP2010ELL    PLANET 5    VARIABLE 5    T**12       0 term(s)"),
            Some((5, 5, 12, 0))
        );
    }

    #[test]
    fn vsop_columns() {
        let line = b"    2   1 -2  0  0   0  0  0  0  0    0   0   0   0      0   0  0  0  0.7134020401409140 -06 -0.1652072785401277 -06";
        let multipliers = vsop_multipliers(line);
        assert_eq!(&multipliers[..4], &[1, -2, 0, 0]);
        assert_eq!(multipliers[16], 0);
        assert_eq!(dec(&line[68..92]), 7.134_020_401_409_14e-7);
        assert_eq!(dec(&line[92..116]), -1.652_072_785_401_277e-7);
    }
}
