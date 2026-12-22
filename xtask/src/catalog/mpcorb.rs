//! Streaming, fixed-width `MPCORB.DAT` parser.
//!
//! Layout follows the Minor Planet Center export format
//! (<https://www.minorplanetcenter.net/iau/info/MPOrbitFormat.html>):
//! columns 1-7 packed designation, 9-13 H, 15-19 G, 21-25 packed epoch,
//! 27-35 mean anomaly, 38-46 argument of perihelion, 49-57 ascending node,
//! 60-68 inclination, 71-79 eccentricity, 81-91 mean daily motion, 93-103
//! semi-major axis (all angles/rates in degrees or degrees/day, ecliptic
//! J2000, heliocentric), column 106 uncertainty `U`, columns 167-194 readable
//! designation, 195-202 last-observation date.
//!
//! Only numbered objects yield a valid primary NAIF SPK id in MPCORB
//! (`20_000_000 + number`); unnumbered/provisional records are counted and
//! skipped because NAIF identifiers for them must come from SBDB. Header lines
//! before the first data record are skipped (bounded to 64 lines), malformed
//! records after data starts are typed errors.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use crate::catalog::model::{
    self, CatalogBuilder, Draft, Elements, decode_packed_epoch, id_kind, key_kind,
    legacy_spk_id_for_number, orbit_class, parse_mpc_number, primary_spk_id_for_number, priority,
};

/// Maximum accepted length of one MPCORB line (bytes).
pub const MAX_MPCORB_LINE_LEN: usize = 4096;
/// Maximum accepted MPCORB file size (bytes).
pub const MAX_MPCORB_FILE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Maximum number of leading non-data header lines.
pub const MAX_HEADER_LINES: usize = 64;

/// Parses one MPCORB data line into a catalog draft, or `Ok(None)` for an
/// unnumbered/provisional object that has no primary SPK id in MPCORB.
pub fn parse_record_line(line: &str) -> Result<Option<Draft>, String> {
    let bytes = line.as_bytes();
    if bytes.len() < 103 {
        return Err(format!(
            "MPCORB record is {} bytes, shorter than 103-byte element field",
            bytes.len()
        ));
    }
    if bytes.iter().any(|byte| *byte < 0x20 || *byte == 0x7f) {
        return Err("MPCORB record contains a control character".to_string());
    }
    let field = |start: usize, end: usize, name: &str| -> Result<&str, String> {
        let slice = bytes
            .get(start..end)
            .ok_or_else(|| format!("MPCORB record is too short for {name}"))?;
        std::str::from_utf8(slice).map_err(|_| format!("MPCORB {name} is not valid UTF-8"))
    };
    let packed = field(0, 7, "designation")?;
    let Some(number) = parse_numbered_packed(packed) else {
        return Ok(None);
    };
    let parse_num = |start: usize, end: usize, name: &str| -> Result<f64, String> {
        let raw = field(start, end, name)?.trim();
        if raw.is_empty() {
            return Err(format!("MPCORB {name} is empty"));
        }
        let value: f64 = raw
            .parse()
            .map_err(|_| format!("MPCORB {name} '{raw}' is not a number"))?;
        if !value.is_finite() {
            return Err(format!("MPCORB {name} '{raw}' is not finite"));
        }
        Ok(value)
    };
    let epoch_raw = field(20, 25, "epoch")?.trim();
    let epoch_jd_tt = decode_packed_epoch(epoch_raw)?;
    let mean_anomaly_deg = parse_num(25, 35, "mean anomaly")?;
    let peri_deg = parse_num(37, 46, "argument of perihelion")?;
    let node_deg = parse_num(48, 57, "ascending node")?;
    let incl_deg = parse_num(59, 68, "inclination")?;
    let eccentricity = parse_num(70, 79, "eccentricity")?;
    let mean_motion_deg_day = parse_num(80, 91, "mean motion")?;
    let semi_major_axis_au = parse_num(92, 103, "semi-major axis")?;
    if eccentricity < 0.0 {
        return Err("MPCORB eccentricity is negative".to_string());
    }
    if !(0.0..=180.0).contains(&incl_deg) {
        return Err(format!("MPCORB inclination {incl_deg} is outside [0, 180]"));
    }
    let condition_code = match bytes.get(105).copied() {
        Some(byte @ b'0'..=b'9') => byte - b'0',
        _ => 255,
    };
    let readable = if bytes.len() >= 194 {
        field(166, 194, "readable designation")?.trim().to_string()
    } else {
        String::new()
    };

    let spk_id = primary_spk_id_for_number(number)?;
    let legacy_id = legacy_spk_id_for_number(number)?;
    let mut draft = Draft::new(spk_id, Some(orbit_class::ASTEROID))?
        .with_legacy(legacy_id)?
        .with_condition(condition_code)?;
    let mut display_name = readable.clone();
    if display_name.is_empty() {
        display_name = format!("({number})");
    }
    draft.set_name(&display_name)?;
    draft.elements = Some(Elements {
        epoch_jd_tt,
        semi_major_axis_au,
        eccentricity,
        inclination_rad: incl_deg.to_radians(),
        ascending_node_rad: node_deg.to_radians(),
        arg_periapsis_rad: peri_deg.to_radians(),
        mean_anomaly_rad: mean_anomaly_deg.to_radians(),
        mean_motion_rad_day: mean_motion_deg_day.to_radians(),
    });

    draft.add_key(packed, key_kind::PACKED_MPC, priority::PACKED_MPC)?;
    let number_text = number.to_string();
    draft.add_key(&number_text, key_kind::DESIGNATION, priority::NUMBER)?;
    draft.add_key(&display_name, key_kind::NAME, priority::NAME_PRIMARY)?;
    // Derive conventional lookup keys from the MPC readable designation
    // `(<number>) <name>`; nothing is invented beyond that field.
    if let Some(rest) = readable_name_body(&readable) {
        if !rest.is_empty() {
            draft.add_key(rest, key_kind::NAME, priority::NAME_DERIVED)?;
            let with_number = format!("{number} {rest}");
            draft.add_key(&with_number, key_kind::NAME, priority::NAME_DERIVED)?;
            let with_paren = format!("({number}) {rest}");
            if normalize_compare(&with_paren, &display_name) {
                draft.add_key(&with_paren, key_kind::DESIGNATION, priority::DESIGNATION)?;
            }
        }
    }
    draft.add_id(spk_id, id_kind::PRIMARY_SPK, priority::ID_PRIMARY)?;
    draft.add_id(legacy_id, id_kind::LEGACY_SPK, priority::ID_LEGACY)?;
    if let Ok(mpc_id) = i32::try_from(number) {
        draft.add_id(mpc_id, id_kind::MPC, priority::ID_MPC)?;
    }
    Ok(Some(draft))
}

fn normalize_compare(a: &str, b: &str) -> bool {
    model::normalize_key(a) != model::normalize_key(b)
}

/// Returns `name` from `(number) name` / `(number)name` readable designations.
fn readable_name_body(readable: &str) -> Option<&str> {
    let trimmed = readable.trim();
    let rest = trimmed.strip_prefix('(')?;
    let close = rest.find(')')?;
    let number = rest.get(..close)?;
    parse_mpc_number(number)?;
    let tail = rest.get(close + 1..)?.trim();
    if tail.is_empty() { None } else { Some(tail) }
}

fn parse_numbered_packed(field: &str) -> Option<u32> {
    let bytes = field.as_bytes();
    if bytes.len() < 5 {
        return None;
    }
    if bytes
        .get(5..)
        .is_some_and(|tail| tail.iter().any(|byte| *byte != b' '))
    {
        return None;
    }
    let head = bytes.get(..5)?;
    if head.iter().all(u8::is_ascii_digit) {
        let text = std::str::from_utf8(head).ok()?;
        let number: u32 = text.parse().ok()?;
        return (number > 0).then_some(number);
    }
    let first = head[0];
    let digit = match first {
        b'A'..=b'Z' => u32::from(first - b'A') + 10,
        b'a'..=b'z' => u32::from(first - b'a') + 36,
        _ => return None,
    };
    if !head[1..].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let suffix = std::str::from_utf8(&head[1..]).ok()?.parse::<u32>().ok()?;
    let number = digit.checked_mul(10_000)?.checked_add(suffix)?;
    (number > 0).then_some(number)
}

/// Returns whether a line looks like a data record (all numeric element fields
/// parse) rather than header text.
fn looks_like_data(line: &str) -> bool {
    let bytes = line.as_bytes();
    if bytes.len() < 103 || bytes.iter().any(|byte| *byte < 0x20 || *byte == 0x7f) {
        return false;
    }
    if bytes[7] != b' ' {
        return false;
    }
    if bytes[..7].iter().all(|byte| *byte == b' ') {
        return false;
    }
    let ranges = [
        (25_usize, 35_usize),
        (37, 46),
        (48, 57),
        (59, 68),
        (70, 79),
        (80, 91),
        (92, 103),
    ];
    ranges.iter().all(|&(start, end)| {
        let Some(slice) = bytes.get(start..end) else {
            return false;
        };
        let Ok(text) = std::str::from_utf8(slice) else {
            return false;
        };
        let raw = text.trim();
        !raw.is_empty() && raw.parse::<f64>().is_ok_and(f64::is_finite)
    })
}

/// Parses an MPCORB file into the builder.
pub fn parse_file(path: &Path, builder: &mut CatalogBuilder) -> Result<(), String> {
    let file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let metadata = file
        .metadata()
        .map_err(|error| format!("{}: {error}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("{}: not a regular file", path.display()));
    }
    if metadata.len() > MAX_MPCORB_FILE_BYTES {
        return Err(format!(
            "{}: {} bytes exceeds MPCORB size limit {MAX_MPCORB_FILE_BYTES}",
            path.display(),
            metadata.len()
        ));
    }
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    let mut line_number = 0_usize;
    let mut header_lines = 0_usize;
    let mut started = false;
    let mut stats_skipped = 0_usize;
    loop {
        line.clear();
        let read = read_line_limited(&mut reader, &mut line, MAX_MPCORB_LINE_LEN)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if read == 0 {
            break;
        }
        line_number += 1;
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        if line.is_empty() {
            continue;
        }
        let text = std::str::from_utf8(&line).map_err(|_| {
            format!(
                "{}:{line_number}: MPCORB line is not valid UTF-8",
                path.display()
            )
        })?;
        if text.bytes().all(|byte| byte == b' ') {
            continue;
        }
        if !looks_like_data(text) {
            if started {
                return Err(format!(
                    "{}:{line_number}: malformed MPCORB data line",
                    path.display()
                ));
            }
            header_lines += 1;
            if header_lines > MAX_HEADER_LINES {
                return Err(format!(
                    "{}:{line_number}: no MPCORB data record found within {MAX_HEADER_LINES} header lines",
                    path.display()
                ));
            }
            continue;
        }
        started = true;
        match parse_record_line(text)
            .map_err(|error| format!("{}:{line_number}: {error}", path.display()))?
        {
            Some(draft) => builder
                .insert_mpcorb(draft)
                .map_err(|error| format!("{}:{line_number}: {error}", path.display()))?,
            None => stats_skipped += 1,
        }
    }
    builder.mpcorb_unnumbered_skipped += stats_skipped;
    if !started {
        return Err(format!("{}: no MPCORB data records found", path.display()));
    }
    Ok(())
}

/// Reads one line up to `max_len` bytes without unbounded allocation.
pub fn read_line_limited<R: BufRead>(
    reader: &mut R,
    out: &mut Vec<u8>,
    max_len: usize,
) -> Result<usize, String> {
    let mut total = 0_usize;
    loop {
        let buf = reader.fill_buf().map_err(|error| error.to_string())?;
        if buf.is_empty() {
            return Ok(total);
        }
        if let Some(pos) = buf.iter().position(|byte| *byte == b'\n') {
            if total + pos > max_len {
                return Err(format!("line exceeds {max_len} byte limit"));
            }
            out.extend_from_slice(&buf[..=pos]);
            reader.consume(pos + 1);
            return Ok(total + pos + 1);
        }
        let available = buf.len();
        if total + available > max_len {
            return Err(format!("line exceeds {max_len} byte limit"));
        }
        out.extend_from_slice(buf);
        reader.consume(available);
        total += available;
    }
}
