//! Fixed-width parser for the six official ELP/MPP02 series files.
//!
//! * Main files: `4i3, 2x, f13.5, 6f12.2` (99 columns).
//! * Perturbation files: four groups headed by `25x, 2i10` (count, time
//!   power), then records `i5, 2d20.13, 16i3` (93 columns); the first 13
//!   multipliers are used, matching `ELPMPP02.for`.

use std::fs;
use std::path::Path;

use crate::elpmpp02::model::{ARCSEC_PER_RAD, DAYS_PER_JULIAN_CENTURY, Variant};

/// One main-problem term in canonical argument order `[D, lp, l, F]`.
#[derive(Clone, Debug)]
pub struct MainTerm {
    /// Multipliers in canonical order `[D, lp, l, F]`.
    pub mult: [i16; 4],
    /// Raw amplitude column.
    pub amplitude: f64,
    /// First five derivative columns `B1..B5` (B6 is ignored by the Fortran).
    pub b: [f64; 5],
}

/// One perturbation term in canonical order (13 arguments).
#[derive(Clone, Debug)]
pub struct PertTerm {
    /// Multipliers in canonical order `[D, lp, l, F, Me..Ne, zeta]`.
    pub mult: [i16; 13],
    /// Sine coefficient `S`.
    pub s: f64,
    /// Cosine coefficient `C`.
    pub c: f64,
}

/// Parsed raw ELP/MPP02 terms.
#[derive(Clone, Debug)]
pub struct Dataset {
    /// Main problem indexed by coordinate `0..3` (longitude, latitude, distance).
    pub main: [Vec<MainTerm>; 3],
    /// Perturbations `pert[coordinate][time_power]`.
    pub pert: [[Vec<PertTerm>; 4]; 3],
}

impl Dataset {
    /// Total number of main-problem terms.
    pub fn main_terms(&self) -> usize {
        self.main.iter().map(Vec::len).sum()
    }

    /// Total number of perturbation terms.
    pub fn pert_terms(&self) -> usize {
        self.pert
            .iter()
            .map(|groups| groups.iter().map(Vec::len).sum::<usize>())
            .sum()
    }
}

/// A section generated from the parsed data.
#[derive(Clone, Debug)]
pub struct SectionTerms {
    /// Coordinate 1..3.
    pub coordinate: u8,
    /// Series id: 1 main, 2..=5 perturbations by time power.
    pub series_id: u16,
    /// Time power alpha.
    pub alpha: u8,
    /// Series kind: 2 sine, 3 cosine.
    pub kind: u8,
    /// Amplitudes (main already calibrated).
    pub amplitudes: Vec<f64>,
    /// Phase offsets B (radians; zeros for main).
    pub phases: Vec<f64>,
    /// Canonical multipliers, `arg_count * count`.
    pub multipliers: Vec<i16>,
    /// Argument count (4 or 13).
    pub arg_count: u8,
}

/// Builds the canonical sections for `variant` from the parsed terms.
pub fn build_sections(dataset: &Dataset, variant: Variant) -> Vec<SectionTerms> {
    let calibration = crate::elpmpp02::model::Calibration::new(variant);
    let mut sections = Vec::new();

    for coordinate in 0..3 {
        let distance = coordinate == 2;
        let main_count = dataset.main[coordinate].len();
        let mut amplitudes = Vec::with_capacity(main_count);
        let mut multipliers = vec![0_i16; main_count * 4];
        for (index, term) in dataset.main[coordinate].iter().enumerate() {
            amplitudes.push(calibration.effective_amplitude(term.amplitude, term.b, distance));
            for (arg, &value) in term.mult.iter().enumerate() {
                multipliers[arg * main_count + index] = value;
            }
        }
        sections.push(SectionTerms {
            coordinate: coordinate as u8 + 1,
            series_id: 1,
            alpha: 0,
            kind: if distance { 3 } else { 2 },
            amplitudes,
            phases: vec![0.0; main_count],
            multipliers,
            arg_count: 4,
        });

        for (it, terms) in dataset.pert[coordinate].iter().enumerate() {
            if terms.is_empty() {
                continue;
            }
            let mut amplitudes = Vec::with_capacity(terms.len());
            let mut phases = Vec::with_capacity(terms.len());
            let mut multipliers = vec![0_i16; terms.len() * 13];
            for (index, term) in terms.iter().enumerate() {
                let amplitude = (term.c * term.c + term.s * term.s).sqrt();
                let mut phase = term.c.atan2(term.s);
                if phase < 0.0 {
                    phase += std::f64::consts::TAU;
                }
                amplitudes.push(amplitude);
                phases.push(phase);
                for (arg, &value) in term.mult.iter().enumerate() {
                    multipliers[arg * terms.len() + index] = value;
                }
            }
            sections.push(SectionTerms {
                coordinate: coordinate as u8 + 1,
                series_id: u16::try_from(2 + it).expect("group fits u16"),
                alpha: it as u8,
                kind: 2,
                amplitudes,
                phases,
                multipliers,
                arg_count: 13,
            });
        }
    }
    sections.sort_by_key(|section| (section.coordinate, section.series_id, section.alpha));
    sections
}

/// Parses all six files from `raw_dir`.
pub fn parse_dataset(raw_dir: &Path) -> Result<Dataset, String> {
    let main = [
        parse_main(&raw_dir.join("ELP_MAIN.S1"))?,
        parse_main(&raw_dir.join("ELP_MAIN.S2"))?,
        parse_main(&raw_dir.join("ELP_MAIN.S3"))?,
    ];
    let pert = [
        parse_pert(&raw_dir.join("ELP_PERT.S1"))?,
        parse_pert(&raw_dir.join("ELP_PERT.S2"))?,
        parse_pert(&raw_dir.join("ELP_PERT.S3"))?,
    ];
    let dataset = Dataset { main, pert };
    if dataset.main_terms() != 2_645 {
        return Err(format!(
            "expected 2645 main terms, parsed {}",
            dataset.main_terms()
        ));
    }
    if dataset.pert_terms() != 33_256 {
        return Err(format!(
            "expected 33256 perturbation terms, parsed {}",
            dataset.pert_terms()
        ));
    }
    Ok(dataset)
}

fn read_lines(path: &Path) -> Result<Vec<String>, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if bytes.is_empty() {
        return Err(format!("{}:1:1: empty file", path.display()));
    }
    if bytes.starts_with(b"\xEF\xBB\xBF") {
        return Err(format!("{}:1:1: UTF-8 BOM is not allowed", path.display()));
    }
    let mut normalized = Vec::with_capacity(bytes.len());
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b'\r' {
            if bytes.get(index + 1) != Some(&b'\n') {
                return Err(format!(
                    "{}:1:1: bare CR byte is not allowed (only CRLF line endings)",
                    path.display()
                ));
            }
            continue;
        }
        normalized.push(byte);
    }
    if !normalized.iter().all(u8::is_ascii) {
        return Err(format!("{}:1:1: non-ASCII bytes", path.display()));
    }
    let text =
        String::from_utf8(normalized).map_err(|_| format!("{}:1:1: not UTF-8", path.display()))?;
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    Ok(lines.into_iter().map(str::to_string).collect())
}

fn parse_i16(field: &str, label: &str, line: usize, column: usize) -> Result<i16, String> {
    let trimmed = field.trim();
    trimmed
        .parse::<i16>()
        .map_err(|_| format!("{label}:{line}:{column}: '{trimmed}' is not a 16-bit integer"))
}

fn parse_f64(field: &str, label: &str, line: usize, column: usize) -> Result<f64, String> {
    let trimmed = field.trim();
    if trimmed.is_empty() {
        return Err(format!("{label}:{line}:{column}: empty number field"));
    }
    let normalized = trimmed.replace(['D', 'd'], "E");
    let value = normalized.parse::<f64>().map_err(|_| {
        format!("{label}:{line}:{column}: '{trimmed}' is not a floating-point number")
    })?;
    if !value.is_finite() {
        return Err(format!(
            "{label}:{line}:{column}: non-finite number '{trimmed}'"
        ));
    }
    Ok(value)
}

fn parse_main(path: &Path) -> Result<Vec<MainTerm>, String> {
    let lines = read_lines(path)?;
    let label = path.display().to_string();
    let header = lines
        .first()
        .ok_or_else(|| format!("{label}:1:1: missing header"))?;
    if header.len() != 35 || !header.starts_with("MAIN PROBLEM.") {
        return Err(format!("{label}:1:1: unexpected main header"));
    }
    let declared = header[25..35]
        .trim()
        .parse::<usize>()
        .map_err(|_| format!("{label}:1:1: bad term count"))?;
    if lines.len() - 1 != declared {
        return Err(format!(
            "{label}:1:1: declared {declared} terms, found {}",
            lines.len() - 1
        ));
    }
    let mut terms = Vec::with_capacity(declared);
    for (index, line) in lines.iter().enumerate().skip(1) {
        let line_number = index + 1;
        if line.len() != 99 {
            return Err(format!(
                "{label}:{line_number}:1: record has {} bytes, expected 99",
                line.len()
            ));
        }
        let mut native = [0_i16; 4];
        for (slot, field) in native.iter_mut().enumerate() {
            let start = slot * 3;
            *field = parse_i16(&line[start..start + 3], &label, line_number, start + 1)?;
        }
        let amplitude = parse_f64(&line[14..27], &label, line_number, 15)?;
        let mut b = [0.0_f64; 5];
        for (slot, value) in b.iter_mut().enumerate() {
            let start = 27 + slot * 12;
            *value = parse_f64(&line[start..start + 12], &label, line_number, start + 1)?;
        }
        // Fortran input order is D, F, l, l'; canonical is D, l', l, F.
        terms.push(MainTerm {
            mult: [native[0], native[3], native[2], native[1]],
            amplitude,
            b,
        });
    }
    Ok(terms)
}

fn parse_pert(path: &Path) -> Result<[Vec<PertTerm>; 4], String> {
    let lines = read_lines(path)?;
    let label = path.display().to_string();
    let mut groups: [Vec<PertTerm>; 4] = std::array::from_fn(|_| Vec::new());
    let mut index = 0_usize;
    while index < lines.len() {
        let header = &lines[index];
        let line_number = index + 1;
        if header.len() != 45 || !header.starts_with("PERTURBATIONS.") {
            return Err(format!(
                "{label}:{line_number}:1: unexpected perturbation header"
            ));
        }
        let count = header[25..35]
            .trim()
            .parse::<usize>()
            .map_err(|_| format!("{label}:{line_number}:26: bad term count"))?;
        let time_power = header[35..45]
            .trim()
            .parse::<usize>()
            .map_err(|_| format!("{label}:{line_number}:36: bad time power"))?;
        if time_power >= 4 {
            return Err(format!(
                "{label}:{line_number}:36: time power {time_power} outside 0..=3"
            ));
        }
        index += 1;
        if index + count > lines.len() {
            return Err(format!(
                "{label}:{line_number}:1: group declares {count} terms, file ends early"
            ));
        }
        let mut terms = Vec::with_capacity(count);
        for offset in 0..count {
            let record = &lines[index + offset];
            let record_line = index + offset + 1;
            if record.len() != 93 {
                return Err(format!(
                    "{label}:{record_line}:1: record has {} bytes, expected 93",
                    record.len()
                ));
            }
            let _sequence = parse_i16(&record[0..5], &label, record_line, 1)?;
            let s = parse_f64(&record[5..25], &label, record_line, 6)?;
            let c = parse_f64(&record[25..45], &label, record_line, 26)?;
            let mut ifi = [0_i16; 13];
            for (slot, value) in ifi.iter_mut().enumerate() {
                let start = 45 + slot * 3;
                *value = parse_i16(&record[start..start + 3], &label, record_line, start + 1)?;
            }
            // Fortran order: D, F, l, l', Me, Ve, T, Ma, J, S, U, N, zeta.
            // Canonical: D, l', l, F, Me, Ve, EM, Ma, J, S, U, N, zeta.
            terms.push(PertTerm {
                mult: [
                    ifi[0], ifi[3], ifi[2], ifi[1], ifi[4], ifi[5], ifi[6], ifi[7], ifi[8], ifi[9],
                    ifi[10], ifi[11], ifi[12],
                ],
                s,
                c,
            });
        }
        index += count;
        groups[time_power] = terms;
    }
    if index != lines.len() {
        return Err(format!("{label}: trailing data"));
    }
    Ok(groups)
}

/// Evaluates one date from parsed terms (used by `check` for Table 8).
pub fn evaluate(dataset: &Dataset, variant: Variant, t: f64) -> ([f64; 3], [f64; 3]) {
    let model = crate::elpmpp02::model::Model::new(variant);
    let calibration = crate::elpmpp02::model::Calibration::new(variant);
    let mut args = [0.0_f64; 13];
    let mut rates = [0.0_f64; 13];
    for (arg, poly) in model.argument_poly.iter().enumerate() {
        let [c0, c1, c2, c3, c4] = *poly;
        args[arg] = c0 + t * (c1 + t * (c2 + t * (c3 + t * c4)));
        rates[arg] = c1 + t * (2.0 * c2 + t * (3.0 * c3 + t * 4.0 * c4));
    }
    let mut spherical = [0.0_f64; 3];
    let mut spherical_rate = [0.0_f64; 3];
    let powers = [1.0, t, t * t, t * t * t];

    for coordinate in 0..3 {
        let distance = coordinate == 2;
        for term in &dataset.main[coordinate] {
            let amplitude = calibration.effective_amplitude(term.amplitude, term.b, distance);
            let mut phase = 0.0;
            let mut phase_rate = 0.0;
            for (slot, &multiplier) in term.mult.iter().enumerate() {
                let m = f64::from(multiplier);
                phase += m * args[slot];
                phase_rate += m * rates[slot];
            }
            let (sin, cos) = phase.sin_cos();
            if distance {
                spherical[coordinate] += amplitude * cos;
                spherical_rate[coordinate] -= amplitude * phase_rate * sin;
            } else {
                spherical[coordinate] += amplitude * sin;
                spherical_rate[coordinate] += amplitude * phase_rate * cos;
            }
        }
        for it in 0..4 {
            for term in &dataset.pert[coordinate][it] {
                let amplitude = (term.c * term.c + term.s * term.s).sqrt();
                let mut phase = term.c.atan2(term.s);
                if phase < 0.0 {
                    phase += std::f64::consts::TAU;
                }
                let mut phase_rate = 0.0;
                for (slot, &multiplier) in term.mult.iter().enumerate() {
                    let m = f64::from(multiplier);
                    phase += m * args[slot];
                    phase_rate += m * rates[slot];
                }
                let (sin, cos) = phase.sin_cos();
                let amplitude_t = amplitude * powers[it];
                let amplitude_rate = if it == 0 {
                    0.0
                } else {
                    amplitude * it as f64 * powers[it - 1]
                };
                spherical[coordinate] += amplitude_t * sin;
                spherical_rate[coordinate] += amplitude_rate * sin + amplitude_t * phase_rate * cos;
            }
        }
    }

    let w = model.w1_poly;
    let w_value = w[0] + t * (w[1] + t * (w[2] + t * (w[3] + t * w[4])));
    let w_rate = w[1] + t * (2.0 * w[2] + t * (3.0 * w[3] + t * 4.0 * w[4]));
    let longitude = spherical[0] / ARCSEC_PER_RAD + w_value;
    let longitude_rate = spherical_rate[0] / ARCSEC_PER_RAD + w_rate;
    let latitude = spherical[1] / ARCSEC_PER_RAD;
    let latitude_rate = spherical_rate[1] / ARCSEC_PER_RAD;
    let distance = spherical[2] * crate::elpmpp02::model::DISTANCE_SCALE;
    let distance_rate = spherical_rate[2] * crate::elpmpp02::model::DISTANCE_SCALE;

    let (sin_l, cos_l) = longitude.sin_cos();
    let (sin_b, cos_b) = latitude.sin_cos();
    let position = [
        distance * cos_b * cos_l,
        distance * cos_b * sin_l,
        distance * sin_b,
    ];
    let velocity = [
        distance_rate * cos_b * cos_l
            - distance * sin_b * latitude_rate * cos_l
            - distance * cos_b * sin_l * longitude_rate,
        distance_rate * cos_b * sin_l - distance * sin_b * latitude_rate * sin_l
            + distance * cos_b * cos_l * longitude_rate,
        distance_rate * sin_b + distance * cos_b * latitude_rate,
    ];

    // Laskar P/Q rotation and its analytic derivative.
    let p = 0.101_803_91e-4
        + t * (0.470_204_39e-6
            + t * (-0.541_736_7e-9 + t * (-0.250_794_8e-11 + t * 0.463_486e-14)));
    let q = -0.113_469_002e-3
        + t * (0.123_726_74e-6 + t * (0.126_541_7e-8 + t * (-0.137_180_8e-11 - t * 0.320_334e-14)));
    let pw = p * t;
    let qw = q * t;
    let pw_rate = p + t
        * (0.470_204_39e-6
            + t * (2.0 * -0.541_736_7e-9 + t * (3.0 * -0.250_794_8e-11 + t * 4.0 * 0.463_486e-14)));
    let qw_rate = q + t
        * (0.123_726_74e-6
            + t * (2.0 * 0.126_541_7e-8 + t * (3.0 * -0.137_180_8e-11 + t * 4.0 * -0.320_334e-14)));
    let s = (1.0 - pw * pw - qw * qw).sqrt();
    let s_rate = -(pw * pw_rate + qw * qw_rate) / s;
    let ra = 2.0 * s;
    let ra_rate = 2.0 * s_rate;
    let pwqw = 2.0 * pw * qw;
    let pw2 = 1.0 - 2.0 * pw * pw;
    let qw2 = 1.0 - 2.0 * qw * qw;
    let pwra = pw * ra;
    let qwra = qw * ra;
    let pw2_rate = -4.0 * pw * pw_rate;
    let qw2_rate = -4.0 * qw * qw_rate;
    let pwqw_rate = 2.0 * (pw_rate * qw + pw * qw_rate);
    let pwra_rate = pw_rate * ra + pw * ra_rate;
    let qwra_rate = qw_rate * ra + qw * ra_rate;

    let rotated = [
        pw2 * position[0] + pwqw * position[1] + pwra * position[2],
        pwqw * position[0] + qw2 * position[1] - qwra * position[2],
        -pwra * position[0] + qwra * position[1] + (pw2 + qw2 - 1.0) * position[2],
    ];
    let rotated_velocity = [
        (pw2 * velocity[0]
            + pwqw * velocity[1]
            + pwra * velocity[2]
            + pw2_rate * position[0]
            + pwqw_rate * position[1]
            + pwra_rate * position[2])
            / DAYS_PER_JULIAN_CENTURY,
        (pwqw * velocity[0] + qw2 * velocity[1] - qwra * velocity[2]
            + pwqw_rate * position[0]
            + qw2_rate * position[1]
            - qwra_rate * position[2])
            / DAYS_PER_JULIAN_CENTURY,
        (-pwra * velocity[0] + qwra * velocity[1] + (pw2 + qw2 - 1.0) * velocity[2]
            - pwra_rate * position[0]
            + qwra_rate * position[1]
            + (pw2_rate + qw2_rate) * position[2])
            / DAYS_PER_JULIAN_CENTURY,
    ];
    (rotated, rotated_velocity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_a_malformed_main_record() {
        let path = std::env::temp_dir().join(format!(
            "octant-elpmpp02-bad-main-{}.txt",
            std::process::id()
        ));
        std::fs::write(&path, "MAIN PROBLEM. LONGITUDE.          1\nshort\n").unwrap();
        let result = parse_main(&path);
        let _ = std::fs::remove_file(&path);
        assert!(result.is_err());
    }

    #[test]
    fn parses_fortran_d_exponents() {
        assert!(
            (parse_f64(" 0.6368794709728D+01", "x", 1, 1).unwrap() - 6.368_794_709_728).abs()
                < 1e-12
        );
        assert!(parse_f64("bad", "x", 1, 1).is_err());
    }
}
