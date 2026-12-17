//! Conversion of SPK type-2/type-3 segments into a schema-7 `.octant`
//! container with `OCTCHEB1` Chebyshev banks.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::container6::{write_f64, write_u16, write_u32, write_u64};
use crate::sha256;

use super::spk::{self, SpkRecord};

/// Container magic.
const MAGIC: [u8; 8] = *b"OCTANT\0\0";
/// Container format version (`format_version = 3`).
const FORMAT_VERSION: u16 = 3;
/// Header length.
const HEADER_LEN: usize = 128;
/// Section record length.
const SECTION_LEN: usize = 112;
/// Endianness marker.
const ENDIANNESS_MARKER: u32 = 0x0102_0304;
/// `theory_id::JPL_DE`.
const THEORY_ID: u16 = 12;
/// `term_schema = 7` (Chebyshev).
const TERM_SCHEMA: u16 = 7;
/// `SeriesKind::Chebyshev`.
const SERIES_KIND: u8 = 4;
/// `BankMode::Chebyshev`.
const BANK_MODE: u8 = 4;
/// `TimeUnit::TdbSecond`.
const TIME_UNIT: u8 = 3;
/// `Frame::IcrfEquatorialJ2000`.
const FRAME_ICRF_J2000: u8 = 5;
/// `CoordinateSystem::Xyz`.
const COORDINATE_SYSTEM_XYZ: u8 = 1;
/// `Units::KmRad` (positions in km, velocities in km/s).
const UNITS_KM: u16 = 3;
/// `TimeScale::Tdb`.
const TIME_SCALE_TDB: u8 = 1;
/// Chebyshev bank magic.
const CHEBYSHEV_BANK_MAGIC: [u8; 8] = *b"OCTCHEB1";
/// Chebyshev bank revision.
const CHEBYSHEV_BANK_VERSION: u16 = 1;
/// Chebyshev bank header length.
const CHEBYSHEV_BANK_HEADER_LEN: usize = 192;
/// Chebyshev descriptor length.
const CHEBYSHEV_RECORD_LEN: usize = 64;
/// Maximum coefficients per component.
const MAX_COEFFICIENTS: usize = 64;
/// Julian date of J2000.0.
const JD_J2000: f64 = 2_451_545.0;
/// Seconds per day.
const SECONDS_PER_DAY: f64 = 86_400.0;

fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

fn et_to_jd(seconds: f64) -> f64 {
    JD_J2000 + seconds / SECONDS_PER_DAY
}

/// Maps a NAIF target identifier to the canonical Octant body identifier.
///
/// Planet targets (`199`, `299`, `499`, `599`…`999`) and barycentres (`1`…`9`)
/// share the Octant identifier of their planet; `3` is the Earth–Moon
/// barycentre (`9` in Octant), `399` is Earth, `301` is the Moon and `10` is
/// the Sun. Unknown targets (satellites, spacecraft, asteroids) are rejected.
pub fn body_id_for_target(target: i32) -> Option<u16> {
    match target {
        1 | 199 => Some(1),  // Mercury
        2 | 299 => Some(2),  // Venus
        399 => Some(3),      // Earth
        4 | 499 => Some(4),  // Mars
        5 | 599 => Some(5),  // Jupiter
        6 | 699 => Some(6),  // Saturn
        7 | 799 => Some(7),  // Uranus
        8 | 899 => Some(8),  // Neptune
        3 => Some(9),        // Earth-Moon barycentre
        10 => Some(10),      // Sun
        9 | 999 => Some(11), // Pluto
        301 => Some(12),     // Moon
        _ => None,
    }
}

#[derive(Clone, Debug)]
struct Group {
    body_id: u16,
    target: i32,
    center: i32,
    series_id: u16,
    records: Vec<SpkRecord>,
}

#[derive(Clone, Debug)]
struct SectionBuilt {
    body_id: u16,
    series_id: u16,
    target: i32,
    center: i32,
    record_count: u64,
    stored_velocity_records: u64,
    derived_velocity_records: u64,
    validity_start: f64,
    validity_end: f64,
    term_offset: u64,
    term_len: u64,
}

fn record_key(record: &SpkRecord) -> (f64, f64) {
    (record.start_seconds(), record.end_seconds())
}

fn compare_records(left: &SpkRecord, right: &SpkRecord) -> std::cmp::Ordering {
    record_key(left)
        .0
        .total_cmp(&record_key(right).0)
        .then_with(|| record_key(left).1.total_cmp(&record_key(right).1))
}

/// Merges `incoming` into `existing` with SPICE-like precedence: a record from
/// the later input supersedes any earlier record whose interval it overlaps
/// (including an identical interval). Adjacent intervals (`end == start`) do
/// not overlap and are both kept.
fn merge_records(existing: &mut Vec<SpkRecord>, mut incoming: Vec<SpkRecord>) {
    incoming.sort_by(compare_records);
    if existing.is_empty() {
        *existing = incoming;
        return;
    }
    existing.sort_by(compare_records);
    let mut kept = Vec::with_capacity(existing.len());
    let mut next_incoming = 0_usize;
    for old in existing.drain(..) {
        let old_start = old.start_seconds();
        let old_end = old.end_seconds();
        while next_incoming < incoming.len() && incoming[next_incoming].end_seconds() <= old_start {
            next_incoming += 1;
        }
        let overlaps = next_incoming < incoming.len()
            && incoming[next_incoming].start_seconds() < old_end
            && old_start < incoming[next_incoming].end_seconds();
        if !overlaps {
            kept.push(old);
        }
    }
    kept.append(&mut incoming);
    kept.sort_by(compare_records);
    *existing = kept;
}

/// Reads and converts `inputs` into one schema-7 container at `output`.
///
/// Inputs are processed in the given order; later files take precedence when
/// their segments overlap earlier files. The output is deterministic for the
/// same input bytes and order.
///
/// # Errors
///
/// Returns an error for unreadable/unsupported SPK files, unknown targets,
/// record overlaps that survive merging, and output write failures.
pub fn convert(inputs: &[PathBuf], output: &Path) -> Result<String, String> {
    if inputs.is_empty() {
        return Err("at least one --raw SPK file is required".to_string());
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut sources: Vec<(String, u64, [u8; 32])> = Vec::new();
    let mut total_segments = 0_usize;
    for path in inputs {
        let data = std::fs::read(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let digest = sha256::hash(&data);
        let name = path
            .file_name()
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        sources.push((name, data.len() as u64, digest));
        let segments = spk::parse(&data).map_err(|error| format!("{}: {error}", path.display()))?;
        for segment in segments {
            let body_id = body_id_for_target(segment.target).ok_or_else(|| {
                format!(
                    "{}: target {} is not a supported DE planet/barycentre/Moon/Sun",
                    path.display(),
                    segment.target
                )
            })?;
            let group = match groups
                .iter_mut()
                .find(|group| group.target == segment.target && group.center == segment.center)
            {
                Some(group) => group,
                None => {
                    groups.push(Group {
                        body_id,
                        target: segment.target,
                        center: segment.center,
                        series_id: 0,
                        records: Vec::new(),
                    });
                    groups.last_mut().ok_or("group allocation failed")?
                }
            };
            merge_records(&mut group.records, segment.records);
            total_segments += 1;
        }
    }
    if groups.is_empty() {
        return Err("no SPK segments were found".to_string());
    }
    groups.sort_by(|left, right| {
        (left.body_id, left.target, left.center).cmp(&(right.body_id, right.target, right.center))
    });
    let mut previous_body: Option<u16> = None;
    let mut series = 0_u16;
    for group in &mut groups {
        if previous_body != Some(group.body_id) {
            previous_body = Some(group.body_id);
            series = 0;
        }
        group.series_id = series;
        series += 1;
    }

    let section_count = groups.len();
    let table_len = section_count
        .checked_mul(SECTION_LEN)
        .ok_or("section table length overflow")?;
    let table_end = HEADER_LEN
        .checked_add(table_len)
        .ok_or("section table offset overflow")?;
    let mut out = vec![0_u8; table_end];
    let mut sections: Vec<SectionBuilt> = Vec::with_capacity(section_count);

    for group in &groups {
        if group.records.is_empty() {
            return Err(format!(
                "segment target {} center {} has no Chebyshev records",
                group.target, group.center
            ));
        }
        let bank_offset = align(out.len(), 64);
        out.resize(bank_offset, 0);
        let record_count = group.records.len();
        let records_rel = CHEBYSHEV_BANK_HEADER_LEN;
        let records_len = record_count
            .checked_mul(CHEBYSHEV_RECORD_LEN)
            .ok_or("descriptor table overflow")?;
        let descriptors_start = bank_offset
            .checked_add(records_rel)
            .ok_or("bank offset overflow")?;
        out.resize(
            descriptors_start
                .checked_add(records_len)
                .ok_or("bank size overflow")?,
            0,
        );

        let mut stored_velocity_records = 0_u64;
        let mut derived_velocity_records = 0_u64;
        let mut previous_end: Option<f64> = None;
        let mut first_start = 0.0_f64;
        let mut last_end = 0.0_f64;

        for (index, record) in group.records.iter().enumerate() {
            let start = record.start_seconds();
            let end = record.end_seconds();
            if !record.midpoint.is_finite()
                || !record.radius.is_finite()
                || record.radius <= 0.0
                || !start.is_finite()
                || !end.is_finite()
                || start >= end
            {
                return Err(format!(
                    "segment target {} center {}: record {index} has an invalid interval",
                    group.target, group.center
                ));
            }
            if let Some(previous) = previous_end {
                if start < previous {
                    return Err(format!(
                        "segment target {} center {}: record {index} overlaps its predecessor after merging",
                        group.target, group.center
                    ));
                }
            } else {
                first_start = start;
            }
            previous_end = Some(end);
            last_end = end;

            let component_count = |values: &[Vec<f64>; 3]| -> Result<usize, String> {
                let count = values[0].len();
                if count == 0
                    || count > MAX_COEFFICIENTS
                    || values[1].len() != count
                    || values[2].len() != count
                {
                    return Err(format!(
                        "segment target {} center {}: record {index} has inconsistent component lengths",
                        group.target, group.center
                    ));
                }
                for component in values {
                    if component.iter().any(|value| !value.is_finite()) {
                        return Err(format!(
                            "segment target {} center {}: record {index} contains a non-finite coefficient",
                            group.target, group.center
                        ));
                    }
                }
                Ok(count)
            };
            let pos_count = component_count(&record.position)?;
            let vel_count = match &record.velocity {
                Some(velocity) => {
                    stored_velocity_records += 1;
                    component_count(velocity)?
                }
                None => {
                    derived_velocity_records += 1;
                    0
                }
            };
            if pos_count != record.position[0].len() {
                return Err("position coefficient count mismatch".to_string());
            }

            let pos_offset = align(out.len(), 64);
            out.resize(pos_offset, 0);
            for component in &record.position {
                for value in component {
                    out.extend_from_slice(&value.to_le_bytes());
                }
            }
            let pos_relative = u64::try_from(
                pos_offset
                    .checked_sub(bank_offset)
                    .ok_or("coefficient offset underflow")?,
            )
            .map_err(|_| "coefficient offset overflow")?;
            let (vel_relative, vel_coefficients) = if let Some(velocity) = &record.velocity {
                let vel_offset = align(out.len(), 64);
                out.resize(vel_offset, 0);
                for component in velocity {
                    for value in component {
                        out.extend_from_slice(&value.to_le_bytes());
                    }
                }
                let relative = u64::try_from(
                    vel_offset
                        .checked_sub(bank_offset)
                        .ok_or("velocity offset underflow")?,
                )
                .map_err(|_| "velocity offset overflow")?;
                (
                    relative,
                    u64::try_from(vel_count).map_err(|_| "velocity count overflow")?,
                )
            } else {
                (0, 0)
            };

            let descriptor = descriptors_start
                .checked_add(
                    index
                        .checked_mul(CHEBYSHEV_RECORD_LEN)
                        .ok_or("descriptor offset overflow")?,
                )
                .ok_or("descriptor offset overflow")?;
            write_f64(&mut out, descriptor, record.midpoint);
            write_f64(&mut out, descriptor + 8, record.radius);
            write_u64(&mut out, descriptor + 16, pos_relative);
            write_u64(&mut out, descriptor + 24, vel_relative);
            write_u32(
                &mut out,
                descriptor + 32,
                u32::try_from(pos_count).map_err(|_| "coefficient count overflow")?,
            );
            write_u32(
                &mut out,
                descriptor + 36,
                u32::try_from(vel_coefficients).map_err(|_| "coefficient count overflow")?,
            );
        }

        let bank_end = align(out.len(), 64);
        out.resize(bank_end, 0);
        let bank_len = bank_end
            .checked_sub(bank_offset)
            .ok_or("bank length underflow")?;
        let bank = &mut out[bank_offset..bank_end];
        bank[..8].copy_from_slice(&CHEBYSHEV_BANK_MAGIC);
        write_u16(bank, 8, CHEBYSHEV_BANK_VERSION);
        write_u16(bank, 10, CHEBYSHEV_BANK_HEADER_LEN as u16);
        write_u32(bank, 12, 0);
        bank[16..20].copy_from_slice(&group.target.to_le_bytes());
        bank[20..24].copy_from_slice(&group.center.to_le_bytes());
        write_u64(bank, 24, record_count as u64);
        write_u64(bank, 32, records_rel as u64);
        write_u64(bank, 40, records_len as u64);
        write_u64(bank, 48, bank_len as u64);

        sections.push(SectionBuilt {
            body_id: group.body_id,
            series_id: group.series_id,
            target: group.target,
            center: group.center,
            record_count: record_count as u64,
            stored_velocity_records,
            derived_velocity_records,
            validity_start: et_to_jd(first_start),
            validity_end: et_to_jd(last_end),
            term_offset: bank_offset as u64,
            term_len: bank_len as u64,
        });
    }

    let metadata_offset = align(out.len(), 8);
    out.resize(metadata_offset, 0);
    let metadata = build_metadata(&sources, &sections, total_segments);
    let metadata_bytes = metadata.into_bytes();
    let metadata_len = metadata_bytes.len();
    out.extend_from_slice(&metadata_bytes);
    let total_len = align(out.len(), 8);
    out.resize(total_len, 0);
    if total_len > u64::MAX as usize || metadata_offset > u64::MAX as usize {
        return Err("container is too large".to_string());
    }

    for (index, section) in sections.iter().enumerate() {
        let base = HEADER_LEN + index * SECTION_LEN;
        write_u16(&mut out, base, section.body_id);
        out[base + 2] = FRAME_ICRF_J2000;
        out[base + 3] = COORDINATE_SYSTEM_XYZ;
        write_u16(&mut out, base + 4, UNITS_KM);
        out[base + 6] = TIME_SCALE_TDB;
        out[base + 7] = SERIES_KIND;
        write_u16(&mut out, base + 8, TERM_SCHEMA);
        out[base + 10] = 0;
        out[base + 11] = 1;
        write_u16(&mut out, base + 12, 0);
        write_f64(&mut out, base + 16, section.validity_start);
        write_f64(&mut out, base + 24, section.validity_end);
        write_u64(&mut out, base + 32, section.term_offset);
        write_u64(&mut out, base + 40, section.term_len);
        write_u64(&mut out, base + 48, section.record_count);
        write_u16(&mut out, base + 97, section.series_id);
        out[base + 99] = TIME_UNIT;
        out[base + 100] = BANK_MODE;
    }

    let payload = sha256::hash(&out[HEADER_LEN..]);
    out[..8].copy_from_slice(&MAGIC);
    write_u16(&mut out, 8, FORMAT_VERSION);
    write_u16(&mut out, 10, HEADER_LEN as u16);
    write_u32(&mut out, 12, ENDIANNESS_MARKER);
    write_u32(&mut out, 16, 1);
    write_u16(&mut out, 20, THEORY_ID);
    write_u64(&mut out, 24, total_len as u64);
    write_u64(&mut out, 32, HEADER_LEN as u64);
    write_u64(&mut out, 40, table_len as u64);
    write_u32(&mut out, 48, section_count as u32);
    out[56..88].copy_from_slice(&payload);
    write_u64(&mut out, 88, metadata_offset as u64);
    write_u64(&mut out, 96, metadata_len as u64);

    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        }
    }
    std::fs::write(output, &out)
        .map_err(|error| format!("cannot write {}: {error}", output.display()))?;

    let mut report = String::new();
    let _ = writeln!(report, "JPL DE container written: {}", output.display());
    let _ = writeln!(
        report,
        "  format_version=3 term_schema=7 theory_id={THEORY_ID} sections={section_count}"
    );
    let _ = writeln!(report, "  bytes: {}", out.len());
    let _ = writeln!(report, "  sha256: {}", sha256::to_hex(&sha256::hash(&out)));
    let total_records: u64 = sections.iter().map(|section| section.record_count).sum();
    let _ = writeln!(
        report,
        "  records: {total_records} (stored velocity: {}, derivative velocity: {})",
        sections
            .iter()
            .map(|section| section.stored_velocity_records)
            .sum::<u64>(),
        sections
            .iter()
            .map(|section| section.derived_velocity_records)
            .sum::<u64>()
    );
    for source in &sources {
        let _ = writeln!(
            report,
            "  source: {} ({} bytes, sha256 {})",
            source.0,
            source.1,
            sha256::to_hex(&source.2)
        );
    }
    for section in &sections {
        let _ = writeln!(
            report,
            "  section: body={} series={} target={} center={} records={} JD {:.6}..{:.6} bank={}+{}",
            section.body_id,
            section.series_id,
            section.target,
            section.center,
            section.record_count,
            section.validity_start,
            section.validity_end,
            section.term_offset,
            section.term_len
        );
    }
    Ok(report)
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch.is_control() => {
                let _ = write!(out, "\\u{:04x}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
    out
}

fn build_metadata(
    sources: &[(String, u64, [u8; 32])],
    sections: &[SectionBuilt],
    input_segments: usize,
) -> String {
    let mut out = String::new();
    out.push_str("{\"format\":\"jpl-de-v1\",\"generator\":\"octant xtask jpl convert\",");
    let _ = write!(
        out,
        "\"theory_id\":{THEORY_ID},\"term_schema\":{TERM_SCHEMA},\"format_version\":{FORMAT_VERSION},\
         \"bank_magic\":\"OCTCHEB1\",\"bank_version\":{CHEBYSHEV_BANK_VERSION},\
         \"frame\":\"ICRF/J2000 equatorial\",\"units\":\"km, km/s\",\"time_scale\":\"TDB\",\
         \"input_segments\":{input_segments},\"sources\":["
    );
    for (index, (name, bytes, digest)) in sources.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"file\":\"{}\",\"bytes\":{bytes},\"sha256\":\"{}\"}}",
            json_escape(name),
            sha256::to_hex(digest)
        );
    }
    out.push_str("],\"segments\":[");
    for (index, section) in sections.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"body_id\":{},\"series_id\":{},\"target\":{},\"center\":{},\"records\":{},\
             \"stored_velocity_records\":{},\"derived_velocity_records\":{},\
             \"validity_start_jd\":{:.12},\"validity_end_jd\":{:.12}}}",
            section.body_id,
            section.series_id,
            section.target,
            section.center,
            section.record_count,
            section.stored_velocity_records,
            section.derived_velocity_records,
            section.validity_start,
            section.validity_end
        );
    }
    out.push_str("]}");
    out
}
