//! Writer and reader for `.octant` v2 containers with `term_schema = 5`.
//!
//! Layout (little-endian, `docs/container.md`):
//!
//! ```text
//! header        128 B, format_version = 2
//! section table 112 B * N
//! banks         64-byte aligned, each:
//!                 header 128 B ("OCTBANK2", offsets, count, flags, length)
//!                 phi0[] f64 * count    (64-byte aligned)
//!                 phi1[] f64 * count
//!                 s[]    f64 * count
//!                 c[]    f64 * count
//!                 m[]    i32 * 17 * count   (optional provenance)
//! metadata      UTF-8 JSON, 8-byte aligned, last
//! ```
//!
//! The writer is deterministic: the same dataset always produces the same
//! bytes.

use crate::planetary::parse::{BodyData, Term};
use crate::planetary::theory::{self, Theory};
use crate::sha256;

/// Container magic.
pub const MAGIC: [u8; 8] = *b"OCTANT\0\0";
/// Header length.
pub const HEADER_LEN: usize = 128;
/// Section record length.
pub const SECTION_LEN: usize = theory::container::SECTION_LEN;
/// Bank magic.
pub const BANK_MAGIC: [u8; 8] = *b"OCTBANK2";
/// Bank header length.
pub const BANK_HEADER_LEN: usize = 128;
/// Bank flag: multiplier plane present.
pub const BANK_FLAG_MULTIPLIERS: u64 = 1;
/// Endianness marker.
pub const ENDIANNESS_MARKER: u32 = 0x0102_0304;

/// Metadata of one written section.
#[derive(Clone, Debug)]
pub struct SectionInfo {
    /// Global body id.
    pub body_id: u16,
    /// Coordinate component 1..=6.
    pub coord: u8,
    /// Time power.
    pub alpha: u8,
    /// Number of terms.
    pub term_count: u64,
    /// Absolute bank offset.
    pub term_offset: u64,
    /// Bank length.
    pub term_len: u64,
    /// Validity start (JD TDB).
    pub validity_start: f64,
    /// Validity end (JD TDB).
    pub validity_end: f64,
}

/// A built container.
#[derive(Debug)]
pub struct BuiltContainer {
    /// Complete file bytes.
    pub bytes: Vec<u8>,
    /// Section table as written.
    pub sections: Vec<SectionInfo>,
    /// SHA-256 of the complete file.
    pub file_sha256: [u8; 32],
    /// SHA-256 of the payload (`bytes[128..]`).
    pub payload_sha256: [u8; 32],
}

impl BuiltContainer {
    /// Lowercase hex digest of the whole file.
    #[must_use]
    pub fn file_hash_hex(&self) -> String {
        sha256::to_hex(&self.file_sha256)
    }

    /// Lowercase hex digest of the payload.
    #[must_use]
    pub fn payload_hash_hex(&self) -> String {
        sha256::to_hex(&self.payload_sha256)
    }

    /// Number of terms over all sections.
    #[must_use]
    pub fn term_count(&self) -> u64 {
        self.sections.iter().map(|section| section.term_count).sum()
    }

    /// Groups the section table by body, in body-id order.
    #[must_use]
    pub fn summaries(&self) -> Vec<BodySummary> {
        let mut out: Vec<BodySummary> = Vec::new();
        for section in &self.sections {
            match out
                .iter_mut()
                .find(|entry| entry.body_id == section.body_id)
            {
                Some(entry) => {
                    entry.sections += 1;
                    entry.terms += section.term_count;
                    entry.max_alpha = entry.max_alpha.max(section.alpha);
                    if !entry.coordinates.contains(&section.coord) {
                        entry.coordinates.push(section.coord);
                    }
                }
                None => out.push(BodySummary {
                    body_id: section.body_id,
                    sections: 1,
                    terms: section.term_count,
                    max_alpha: section.alpha,
                    coordinates: vec![section.coord],
                    validity_start: section.validity_start,
                    validity_end: section.validity_end,
                }),
            }
        }
        out
    }
}

/// Per-body aggregate of a built container.
#[derive(Clone, Debug)]
pub struct BodySummary {
    /// Global body id.
    pub body_id: u16,
    /// Number of sections.
    pub sections: usize,
    /// Number of terms.
    pub terms: u64,
    /// Highest time power.
    pub max_alpha: u8,
    /// Coordinate components present.
    pub coordinates: Vec<u8>,
    /// Validity start (JD TDB).
    pub validity_start: f64,
    /// Validity end (JD TDB).
    pub validity_end: f64,
}

/// Builds the container for one theory.
pub fn build(
    theory: &Theory,
    bodies: &[BodyData],
    metadata: &str,
) -> Result<BuiltContainer, String> {
    let mut planned: Vec<(u16, &crate::planetary::parse::Series)> = Vec::new();
    for body in bodies {
        let body_id = theory::body_from_planet(body.planet);
        if body_id == 0 {
            return Err(format!("planet {} has no body id", body.planet));
        }
        for series in &body.series {
            // The official TOP2010 file really contains 18 empty series
            // (`0 term(s)`); the reference Fortran skips them (`nt.eq.0`).
            if series.terms.is_empty() {
                continue;
            }
            planned.push((body_id, series));
        }
    }
    if planned.is_empty() {
        return Err(format!("{}: nothing to write", theory.name));
    }
    planned.sort_by_key(|(body_id, series)| (*body_id, series.coord, series.alpha));
    for pair in planned.windows(2) {
        let left = (pair[0].0, pair[0].1.coord, pair[0].1.alpha);
        let right = (pair[1].0, pair[1].1.coord, pair[1].1.alpha);
        if left == right {
            return Err(format!(
                "duplicate section for body {}, coordinate {}, alpha {}",
                left.0, left.1, left.2
            ));
        }
    }

    let section_count = planned.len();
    let table_len = section_count
        .checked_mul(SECTION_LEN)
        .ok_or_else(|| "section table length overflow".to_string())?;
    let mut cursor = HEADER_LEN
        .checked_add(table_len)
        .ok_or_else(|| "section table offset overflow".to_string())?;

    let mut layouts = Vec::with_capacity(section_count);
    for (_, series) in &planned {
        cursor = align(cursor, 64);
        let length = bank_len(series.terms.len(), series.multipliers.is_some());
        layouts.push((cursor, length));
        cursor = cursor
            .checked_add(length)
            .ok_or_else(|| "term bank length overflow".to_string())?;
    }

    let metadata_offset = align(cursor, 8);
    let metadata_len = align(metadata.len(), 8);
    let total_len = metadata_offset
        .checked_add(metadata_len)
        .ok_or_else(|| "container length overflow".to_string())?;
    if total_len % 8 != 0 {
        return Err(format!("container length {total_len} is not 8-aligned"));
    }

    // Bodies are validated in one pass so that every section of a body shares
    // the same validity window.
    let mut windows = Vec::with_capacity(theory.planets.len());
    for &planet in theory.planets {
        if bodies.iter().any(|body| body.planet == planet) {
            windows.push((theory::body_from_planet(planet), theory.validity(planet)));
        }
    }

    let mut bytes = vec![0_u8; total_len];
    write_header(
        &mut bytes,
        theory,
        section_count,
        total_len,
        table_len,
        metadata_offset,
        metadata_len,
    )?;

    let mut sections = Vec::with_capacity(section_count);
    for (index, (body_id, series)) in planned.iter().enumerate() {
        let (offset, length) = layouts[index];
        let table = HEADER_LEN + index * SECTION_LEN;
        let (start, end) = windows
            .iter()
            .find(|(id, _)| id == body_id)
            .map(|(_, window)| *window)
            .ok_or_else(|| format!("no validity window for body {body_id}"))?;
        let term_count = u64::try_from(series.terms.len())
            .map_err(|_| "term count does not fit in u64".to_string())?;

        write_u16(&mut bytes, table, *body_id);
        bytes[table + 2] = theory::container::FRAME;
        bytes[table + 3] = theory::container::COORDINATE_SYSTEM;
        write_u16(&mut bytes, table + 4, theory::container::UNITS);
        bytes[table + 6] = theory::container::TIME_SCALE;
        bytes[table + 7] = theory::container::KIND;
        write_u16(&mut bytes, table + 8, theory::container::TERM_SCHEMA);
        bytes[table + 10] = series.alpha;
        bytes[table + 11] = series.coord;
        // term_size stays zero for the SoA bank.
        write_u16(&mut bytes, table + 12, 0);
        bytes[table + 14] = 0;
        bytes[table + 15] = 0;
        write_f64(&mut bytes, table + 16, start);
        write_f64(&mut bytes, table + 24, end);
        write_u64(&mut bytes, table + 32, u64::try_from(offset).unwrap_or(0));
        write_u64(&mut bytes, table + 40, u64::try_from(length).unwrap_or(0));
        write_u64(&mut bytes, table + 48, term_count);

        let extension = table + 64;
        bytes[extension] = theory.arg_count;
        bytes[extension + 1] = 0;
        bytes[extension + 2] = theory.arg_set;
        bytes[extension + 3] = theory.param_set;
        bytes[extension + 4..extension + 21].copy_from_slice(&theory.arg_ids);
        bytes[extension + 21] = theory::container::ARG_MAX_POWER;
        bytes[extension + 22] = 0;
        bytes[extension + 23] = 0;
        bytes[extension + 24] = 0;
        bytes[extension + 25..extension + 33].fill(0);
        write_u16(&mut bytes, table + 97, theory::container::SERIES_ID);

        write_bank(
            &mut bytes[offset..offset + length],
            &series.terms,
            series.multipliers.as_deref(),
        )?;

        sections.push(SectionInfo {
            body_id: *body_id,
            coord: series.coord,
            alpha: series.alpha,
            term_count,
            term_offset: u64::try_from(offset).unwrap_or(0),
            term_len: u64::try_from(length).unwrap_or(0),
            validity_start: start,
            validity_end: end,
        });
    }

    let bank_end = sections
        .last()
        .map(|section| section.term_offset + section.term_len)
        .ok_or_else(|| "container has no sections".to_string())?;
    if bank_end != metadata_offset as u64 {
        return Err(format!(
            "internal error: banks end at {bank_end}, metadata starts at {metadata_offset}"
        ));
    }

    bytes[metadata_offset..metadata_offset + metadata.len()].copy_from_slice(metadata.as_bytes());

    let payload_sha256 = sha256::hash(&bytes[HEADER_LEN..]);
    bytes[56..88].copy_from_slice(&payload_sha256);
    let file_sha256 = sha256::hash(&bytes);

    Ok(BuiltContainer {
        bytes,
        sections,
        file_sha256,
        payload_sha256,
    })
}

/// Bank length for `count` terms, including padding to 64 bytes.
#[must_use]
pub fn bank_len(count: usize, with_multipliers: bool) -> usize {
    let mut length = BANK_HEADER_LEN;
    for _ in 0..4 {
        length = align(length, 64);
        length += count * 8;
    }
    if with_multipliers {
        length = align(length, 64);
        length += count * 17 * 4;
    }
    align(length, 64)
}

fn write_bank(
    buffer: &mut [u8],
    terms: &[Term],
    multipliers: Option<&[[i32; 17]]>,
) -> Result<(), String> {
    if let Some(rows) = multipliers {
        if rows.len() != terms.len() {
            return Err(format!(
                "bank has {} terms but {} multiplier rows",
                terms.len(),
                rows.len()
            ));
        }
    }
    let count = terms.len();
    let mut cursor = BANK_HEADER_LEN;
    let mut plane = |bytes: usize| -> usize {
        cursor = align(cursor, 64);
        let start = cursor;
        cursor += bytes;
        start
    };
    let phi0_off = plane(count * 8);
    let phi1_off = plane(count * 8);
    let s_off = plane(count * 8);
    let c_off = plane(count * 8);
    let m_off = if multipliers.is_some() {
        plane(count * 17 * 4)
    } else {
        0
    };

    buffer[0..8].copy_from_slice(&BANK_MAGIC);
    write_u64(buffer, 8, u64::try_from(count).unwrap_or(0));
    write_u64(buffer, 16, u64::try_from(phi0_off).unwrap_or(0));
    write_u64(buffer, 24, u64::try_from(phi1_off).unwrap_or(0));
    write_u64(buffer, 32, u64::try_from(s_off).unwrap_or(0));
    write_u64(buffer, 40, u64::try_from(c_off).unwrap_or(0));
    write_u64(buffer, 48, u64::try_from(m_off).unwrap_or(0));
    write_u64(
        buffer,
        56,
        if multipliers.is_some() {
            BANK_FLAG_MULTIPLIERS
        } else {
            0
        },
    );
    write_u64(buffer, 64, u64::try_from(buffer.len()).unwrap_or(0));
    // 72..128 stays zero.

    for (index, term) in terms.iter().enumerate() {
        write_f64(buffer, phi0_off + index * 8, term.phi0);
        write_f64(buffer, phi1_off + index * 8, term.phi1);
        write_f64(buffer, s_off + index * 8, term.s);
        write_f64(buffer, c_off + index * 8, term.c);
    }
    if let Some(rows) = multipliers {
        for (index, row) in rows.iter().enumerate() {
            for (argument, &value) in row.iter().enumerate() {
                let at = m_off + (argument * count + index) * 4;
                buffer[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
    }
    Ok(())
}

fn write_header(
    bytes: &mut [u8],
    theory: &Theory,
    section_count: usize,
    total_len: usize,
    table_len: usize,
    metadata_offset: usize,
    metadata_len: usize,
) -> Result<(), String> {
    bytes[0..8].copy_from_slice(&MAGIC);
    write_u16(bytes, 8, theory::container::FORMAT_VERSION);
    write_u16(bytes, 10, u16::try_from(HEADER_LEN).unwrap_or(0));
    write_u32(bytes, 12, ENDIANNESS_MARKER);
    write_u32(bytes, 16, if metadata_len == 0 { 0 } else { 1 });
    write_u16(bytes, 20, theory.theory_id);
    write_u64(
        bytes,
        24,
        u64::try_from(total_len).map_err(|_| "container length overflow".to_string())?,
    );
    write_u64(bytes, 32, u64::try_from(HEADER_LEN).unwrap_or(0));
    write_u64(
        bytes,
        40,
        u64::try_from(table_len).map_err(|_| "section table length overflow".to_string())?,
    );
    write_u32(
        bytes,
        48,
        u32::try_from(section_count).map_err(|_| "too many sections".to_string())?,
    );
    write_u64(
        bytes,
        88,
        u64::try_from(metadata_offset).map_err(|_| "metadata offset overflow".to_string())?,
    );
    write_u64(
        bytes,
        96,
        u64::try_from(metadata_len).map_err(|_| "metadata length overflow".to_string())?,
    );
    Ok(())
}

/// Parsed header of a container.
#[derive(Clone, Debug)]
pub struct HeaderView {
    /// `format_version`.
    pub format_version: u16,
    /// `theory_id`.
    pub theory_id: u16,
    /// Total length.
    pub total_len: u64,
    /// Number of sections.
    pub section_count: u32,
    /// Payload digest stored in the header.
    pub payload_sha256: [u8; 32],
    /// Metadata offset (0 when absent).
    pub metadata_offset: u64,
    /// Metadata length.
    pub metadata_len: u64,
}

/// Parsed bank.
#[derive(Clone, Copy, Debug)]
pub struct BankView {
    /// Number of terms.
    pub count: u64,
    /// Offset of the `phi0` plane relative to the bank.
    pub phi0: u64,
    /// Offset of the `phi1` plane relative to the bank.
    pub phi1: u64,
    /// Offset of the sine plane relative to the bank.
    pub s: u64,
    /// Offset of the cosine plane relative to the bank.
    pub c: u64,
    /// Bank flags (bit 0: multiplier plane present).
    pub flags: u64,
}

/// Parsed section.
#[derive(Clone, Debug)]
pub struct SectionView {
    /// Body id.
    pub body_id: u16,
    /// Frame id.
    pub frame: u8,
    /// Coordinate system id.
    pub coordinate_system: u8,
    /// Coordinate component.
    pub coordinate: u8,
    /// Units id.
    pub units: u16,
    /// Time scale id.
    pub time_scale: u8,
    /// Series kind id.
    pub kind: u8,
    /// Term schema id.
    pub term_schema: u16,
    /// Time power.
    pub alpha: u8,
    /// Term record size (zero for banks).
    pub term_size: u16,
    /// Validity start.
    pub validity_start: f64,
    /// Validity end.
    pub validity_end: f64,
    /// Bank offset.
    pub term_offset: u64,
    /// Bank length.
    pub term_len: u64,
    /// Term count.
    pub term_count: u64,
    /// Argument count.
    pub arg_count: u8,
    /// Coefficient count.
    pub coef_count: u8,
    /// Argument set id.
    pub arg_set: u8,
    /// Parameter set id.
    pub param_set: u8,
    /// Argument identifiers.
    pub arg_ids: [u8; 17],
    /// Highest argument power.
    pub arg_max_power: u8,
    /// Calibration kind.
    pub cal_kind: u8,
    /// Calibration parameter count.
    pub cal_count: u8,
    /// Period flag.
    pub has_period: u8,
    /// Series id.
    pub series_id: u16,
    /// Bank layout.
    pub bank: BankView,
}

/// Parsed container.
#[derive(Debug)]
pub struct ContainerView {
    /// Header fields.
    pub header: HeaderView,
    /// Sections in file order.
    pub sections: Vec<SectionView>,
}

/// Parses and structurally validates a container.
///
/// The checks mirror `octant-data`'s v2 reader so that a container accepted
/// here is accepted by the library.
pub fn parse(bytes: &[u8]) -> Result<ContainerView, String> {
    if bytes.len() < HEADER_LEN {
        return Err("file is shorter than the header".to_string());
    }
    if bytes[0..8] != MAGIC {
        return Err("bad magic".to_string());
    }
    let format_version = read_u16(bytes, 8).ok_or("truncated header")?;
    if format_version != theory::container::FORMAT_VERSION {
        return Err(format!("unsupported format_version {format_version}"));
    }
    let header_len = read_u16(bytes, 10).ok_or("truncated header")?;
    if usize::from(header_len) != HEADER_LEN {
        return Err(format!("header_len is {header_len}"));
    }
    if read_u32(bytes, 12) != Some(ENDIANNESS_MARKER) {
        return Err("bad endianness marker".to_string());
    }
    let theory_id = read_u16(bytes, 20).ok_or("truncated header")?;
    let total_len = read_u64(bytes, 24).ok_or("truncated header")?;
    if usize::try_from(total_len).ok() != Some(bytes.len()) {
        return Err(format!("total_len {total_len} does not match the file"));
    }
    if read_u64(bytes, 32) != Some(HEADER_LEN as u64) {
        return Err("section_table_offset is not 128".to_string());
    }
    let table_len = read_u64(bytes, 40).ok_or("truncated header")?;
    let section_count = read_u32(bytes, 48).ok_or("truncated header")?;
    if section_count == 0 {
        return Err("container has no sections".to_string());
    }
    let expected_table = u64::from(section_count)
        .checked_mul(SECTION_LEN as u64)
        .ok_or("section table length overflow")?;
    if table_len != expected_table {
        return Err(format!(
            "section_table_len {table_len} does not match {section_count} sections"
        ));
    }
    let mut payload_sha256 = [0_u8; 32];
    payload_sha256.copy_from_slice(&bytes[56..88]);
    let metadata_offset = read_u64(bytes, 88).ok_or("truncated header")?;
    let metadata_len = read_u64(bytes, 96).ok_or("truncated header")?;

    let terms_start = HEADER_LEN + usize::try_from(table_len).map_err(|_| "table too large")?;
    let terms_end = if metadata_offset == 0 {
        bytes.len()
    } else {
        usize::try_from(metadata_offset).map_err(|_| "metadata offset too large")?
    };
    if terms_end > bytes.len() {
        return Err("metadata offset is beyond the file".to_string());
    }
    if metadata_offset != 0 {
        if metadata_offset % 8 != 0 {
            return Err("metadata offset is not 8-aligned".to_string());
        }
        let end = usize::try_from(metadata_offset + metadata_len)
            .map_err(|_| "metadata length overflow")?;
        if end != bytes.len() {
            return Err("metadata does not end at the end of the file".to_string());
        }
    } else if metadata_len != 0 {
        return Err("metadata length set without a metadata offset".to_string());
    }

    let mut sections = Vec::with_capacity(section_count as usize);
    let mut previous_key: Option<(u16, u8, u8)> = None;
    let mut previous_end = terms_start;
    for index in 0..section_count as usize {
        let offset = HEADER_LEN + index * SECTION_LEN;
        let raw = bytes
            .get(offset..offset + SECTION_LEN)
            .ok_or("section table is truncated")?;
        let coordinate = match raw[11] {
            0 => raw[15],
            value => value,
        };
        let mut arg_ids = [0_u8; 17];
        arg_ids.copy_from_slice(&raw[68..85]);
        let section = SectionView {
            body_id: read_u16(raw, 0).ok_or("truncated section")?,
            frame: raw[2],
            coordinate_system: raw[3],
            units: read_u16(raw, 4).ok_or("truncated section")?,
            time_scale: raw[6],
            kind: raw[7],
            term_schema: read_u16(raw, 8).ok_or("truncated section")?,
            alpha: raw[10],
            coordinate,
            term_size: read_u16(raw, 12).ok_or("truncated section")?,
            validity_start: read_f64(raw, 16).ok_or("truncated section")?,
            validity_end: read_f64(raw, 24).ok_or("truncated section")?,
            term_offset: read_u64(raw, 32).ok_or("truncated section")?,
            term_len: read_u64(raw, 40).ok_or("truncated section")?,
            term_count: read_u64(raw, 48).ok_or("truncated section")?,
            arg_count: raw[64],
            coef_count: raw[65],
            arg_set: raw[66],
            param_set: raw[67],
            arg_ids,
            arg_max_power: raw[85],
            cal_kind: raw[86],
            cal_count: raw[87],
            has_period: raw[88],
            series_id: read_u16(raw, 97).ok_or("truncated section")?,
            bank: BankView {
                count: 0,
                phi0: 0,
                phi1: 0,
                s: 0,
                c: 0,
                flags: 0,
            },
        };
        validate_section(&section, bytes.len())?;

        let start = usize::try_from(section.term_offset).map_err(|_| "bank offset too large")?;
        let length = usize::try_from(section.term_len).map_err(|_| "bank length too large")?;
        if start < previous_end {
            return Err(format!("section {index} overlaps the previous one"));
        }
        if start + length > terms_end {
            return Err(format!("section {index} extends past the term region"));
        }
        let key = (section.body_id, section.coordinate, section.alpha);
        if let Some(previous) = previous_key {
            if key <= previous {
                return Err(format!("section key {key:?} is not increasing"));
            }
        }
        previous_key = Some(key);
        previous_end = start + length;

        let bank = &bytes[start..start + length];
        let bank_view = parse_bank(bank, section.term_count)?;
        sections.push(SectionView {
            bank: bank_view,
            ..section
        });
    }

    Ok(ContainerView {
        header: HeaderView {
            format_version,
            theory_id,
            total_len,
            section_count,
            payload_sha256,
            metadata_offset,
            metadata_len,
        },
        sections,
    })
}

fn validate_section(section: &SectionView, file_len: usize) -> Result<(), String> {
    if section.body_id == 0 {
        return Err("section has body_id 0".to_string());
    }
    if section.frame != theory::container::FRAME {
        return Err(format!("unexpected frame {}", section.frame));
    }
    if section.coordinate_system != theory::container::COORDINATE_SYSTEM {
        return Err(format!(
            "unexpected coordinate_system {}",
            section.coordinate_system
        ));
    }
    if section.units != theory::container::UNITS {
        return Err(format!("unexpected units {}", section.units));
    }
    if section.time_scale != theory::container::TIME_SCALE {
        return Err(format!("unexpected time_scale {}", section.time_scale));
    }
    if section.kind != theory::container::KIND {
        return Err(format!("unexpected kind {}", section.kind));
    }
    if section.term_schema != theory::container::TERM_SCHEMA {
        return Err(format!("unexpected term_schema {}", section.term_schema));
    }
    if section.term_size != 0 {
        return Err("term_size must be zero for a term bank".to_string());
    }
    if section.coordinate == 0 || section.coordinate > 6 {
        return Err(format!("coordinate {} is out of 1..=6", section.coordinate));
    }
    if section.alpha > 20 {
        return Err(format!("alpha {} is out of 0..=20", section.alpha));
    }
    if !section.validity_start.is_finite()
        || !section.validity_end.is_finite()
        || section.validity_start > section.validity_end
    {
        return Err("invalid validity window".to_string());
    }
    if section.term_count == 0 || section.term_len == 0 {
        return Err("empty section".to_string());
    }
    if section.term_offset % 8 != 0 {
        return Err("bank offset is not 8-aligned".to_string());
    }
    if section.term_offset.saturating_add(section.term_len) > file_len as u64 {
        return Err("bank is out of bounds".to_string());
    }
    if section.coef_count != 0 {
        return Err("coef_count must be zero".to_string());
    }
    if section.arg_max_power > 4 {
        return Err(format!("arg_max_power {}", section.arg_max_power));
    }
    if section.arg_set > 6 {
        return Err(format!("arg_set {}", section.arg_set));
    }
    if section.param_set > 6 {
        return Err(format!("param_set {}", section.param_set));
    }
    if section.cal_kind != 0 || section.cal_count != 0 {
        return Err("calibration must be absent".to_string());
    }
    if section.has_period != 0 {
        return Err("period field must be absent".to_string());
    }
    if section.series_id != theory::container::SERIES_ID {
        return Err(format!("unexpected series_id {}", section.series_id));
    }
    let used = usize::from(section.arg_count);
    if used > 17 {
        return Err(format!("arg_count {}", section.arg_count));
    }
    for (index, &id) in section.arg_ids.iter().enumerate() {
        if index < used {
            if id >= 19 {
                return Err(format!("argument id {id} is unknown"));
            }
            if section.arg_ids[..index].contains(&id) {
                return Err(format!("duplicate argument id {id}"));
            }
        } else if id != 0 {
            return Err("unused argument id must be zero".to_string());
        }
    }
    Ok(())
}

fn parse_bank(bank: &[u8], term_count: u64) -> Result<BankView, String> {
    if bank.len() < BANK_HEADER_LEN {
        return Err("bank is shorter than its header".to_string());
    }
    if bank[0..8] != BANK_MAGIC {
        return Err("bad bank magic".to_string());
    }
    if read_u64(bank, 8) != Some(term_count) {
        return Err("bank count does not match the section".to_string());
    }
    let flags = read_u64(bank, 56).ok_or("truncated bank")?;
    if flags & !BANK_FLAG_MULTIPLIERS != 0 {
        return Err(format!("unknown bank flags {flags:#x}"));
    }
    let len = read_u64(bank, 64).ok_or("truncated bank")?;
    if usize::try_from(len).ok() != Some(bank.len()) {
        return Err("bank length does not match the section".to_string());
    }
    if bank.len() % 8 != 0 {
        return Err("bank length is not 8-aligned".to_string());
    }
    if bank[72..BANK_HEADER_LEN].iter().any(|&byte| byte != 0) {
        return Err("reserved bank header bytes are not zero".to_string());
    }
    let count = usize::try_from(term_count).map_err(|_| "term count too large")?;

    let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(5);
    let mut plane = |offset: u64, items: usize| -> Result<(), String> {
        let start = usize::try_from(offset).map_err(|_| "plane offset too large")?;
        if start % 8 != 0 || start < BANK_HEADER_LEN {
            return Err("plane offset is not 8-aligned".to_string());
        }
        let end = start
            .checked_add(items.checked_mul(8).ok_or("plane size overflow")?)
            .ok_or("plane end overflow")?;
        if end > bank.len() {
            return Err("plane is out of bounds".to_string());
        }
        ranges.push((start, end));
        Ok(())
    };

    let phi0 = read_u64(bank, 16).ok_or("truncated bank")?;
    let phi1 = read_u64(bank, 24).ok_or("truncated bank")?;
    let s = read_u64(bank, 32).ok_or("truncated bank")?;
    let c = read_u64(bank, 40).ok_or("truncated bank")?;
    plane(phi0, count)?;
    plane(phi1, count)?;
    plane(s, count)?;
    plane(c, count)?;
    let m = read_u64(bank, 48).ok_or("truncated bank")?;
    if flags & BANK_FLAG_MULTIPLIERS == 0 {
        if m != 0 {
            return Err("m_off is set without the flag".to_string());
        }
    } else {
        let start = usize::try_from(m).map_err(|_| "m offset too large")?;
        if start % 8 != 0 || start < BANK_HEADER_LEN {
            return Err("multiplier plane offset is not 8-aligned".to_string());
        }
        let items = count.checked_mul(17).ok_or("multiplier size overflow")?;
        let end = start
            .checked_add(items.checked_mul(4).ok_or("multiplier size overflow")?)
            .ok_or("multiplier end overflow")?;
        if end > bank.len() {
            return Err("multiplier plane is out of bounds".to_string());
        }
        ranges.push((start, end));
    }
    ranges.sort_unstable();
    for pair in ranges.windows(2) {
        if pair[0].1 > pair[1].0 {
            return Err("planes overlap".to_string());
        }
    }
    let end = ranges.last().map_or(BANK_HEADER_LEN, |range| range.1);
    if bank.len() - end >= 64 {
        return Err("bank has more than 63 bytes of trailing padding".to_string());
    }

    Ok(BankView {
        count: term_count,
        phi0,
        phi1,
        s,
        c,
        flags,
    })
}

/// True when any section of the container carries the multiplier plane.
///
/// Used by `check` and `dump` to detect the `--with-args` layout of an
/// existing container without asking for the flag again.
#[must_use]
pub fn uses_multipliers(bytes: &[u8]) -> bool {
    let Some(count) = read_u32(bytes, 48) else {
        return false;
    };
    for index in 0..count as usize {
        let table = HEADER_LEN + index * SECTION_LEN;
        let Some(offset) = read_u64(bytes, table + 32) else {
            return false;
        };
        let Ok(bank) = usize::try_from(offset) else {
            return false;
        };
        if read_u64(bytes, bank + 56).is_some_and(|flags| flags & BANK_FLAG_MULTIPLIERS != 0) {
            return true;
        }
    }
    false
}

/// Decodes the multiplier plane of a section, when present.
#[must_use]
pub fn read_multipliers(bytes: &[u8], section: &SectionView) -> Option<Vec<[i32; 17]>> {
    if section.bank.flags & BANK_FLAG_MULTIPLIERS == 0 {
        return None;
    }
    let start = usize::try_from(section.term_offset).ok()?;
    let length = usize::try_from(section.term_len).ok()?;
    let bank = bytes.get(start..start.checked_add(length)?)?;
    let offset = usize::try_from(read_u64(bank, 48)?).ok()?;
    let count = usize::try_from(section.bank.count).ok()?;
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let mut row = [0_i32; 17];
        for (argument, slot) in row.iter_mut().enumerate() {
            let at = offset + (argument * count + index) * 4;
            let slice = bank.get(at..at + 4)?;
            *slot = i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]);
        }
        out.push(row);
    }
    Some(out)
}

/// Decodes the four planes of a bank.
#[must_use]
pub fn read_planes(bytes: &[u8], section: &SectionView) -> [Vec<f64>; 4] {
    let start = section.term_offset as usize;
    let bank = &bytes[start..start + section.term_len as usize];
    let count = section.bank.count as usize;
    let read = |offset: u64| -> Vec<f64> {
        let offset = offset as usize;
        (0..count)
            .map(|index| {
                let at = offset + index * 8;
                f64::from_le_bytes(bank[at..at + 8].try_into().unwrap_or([0; 8]))
            })
            .collect()
    };
    [
        read(section.bank.phi0),
        read(section.bank.phi1),
        read(section.bank.s),
        read(section.bank.c),
    ]
}

#[must_use]
fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}
fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}
fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}
fn write_f64(bytes: &mut [u8], offset: usize, value: f64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    bytes
        .get(offset..offset + 2)
        .map(|slice| u16::from_le_bytes([slice[0], slice[1]]))
}
fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    bytes
        .get(offset..offset + 4)
        .map(|slice| u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}
fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    let slice = bytes.get(offset..offset + 8)?;
    Some(u64::from_le_bytes(slice.try_into().ok()?))
}
fn read_f64(bytes: &[u8], offset: usize) -> Option<f64> {
    let slice = bytes.get(offset..offset + 8)?;
    Some(f64::from_le_bytes(slice.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planetary::parse::Series;

    fn term() -> Term {
        Term {
            phi0: 1.0,
            phi1: 2.0,
            s: 3.0,
            c: 4.0,
        }
    }

    fn body(planet: u16, series: Vec<Series>) -> BodyData {
        BodyData { planet, series }
    }

    fn series(coord: u8, alpha: u8, count: usize) -> Series {
        Series {
            coord,
            alpha,
            terms: vec![term(); count],
            multipliers: None,
        }
    }

    #[test]
    fn bank_layout_is_stable() {
        assert_eq!(bank_len(0, false), 128);
        assert_eq!(bank_len(1, false), 384);
        assert_eq!(bank_len(8, false), 384);
        assert_eq!(bank_len(16, false), 640);
        assert_eq!(bank_len(1, true), 512);
        assert_eq!(bank_len(8, true), 960);
        for count in [0, 1, 7, 8, 9, 1000] {
            assert_eq!(bank_len(count, false) % 64, 0);
            assert_eq!(bank_len(count, true) % 64, 0);
        }
    }

    #[test]
    fn empty_series_are_skipped() {
        let theory = &crate::planetary::theory::TOP2010;
        let bodies = vec![
            body(5, vec![series(1, 0, 3), series(2, 0, 0)]),
            body(6, vec![series(1, 0, 2)]),
        ];
        let built = build(theory, &bodies, "{}").expect("build");
        assert_eq!(built.sections.len(), 2);
        assert_eq!(built.term_count(), 5);
        assert!(parse(&built.bytes).is_ok());
    }

    #[test]
    fn high_alpha_is_preserved() {
        let theory = &crate::planetary::theory::VSOP2013;
        let bodies = vec![body(5, vec![series(1, 20, 4)])];
        let built = build(theory, &bodies, "{}").expect("build");
        let view = parse(&built.bytes).expect("parse");
        assert_eq!(view.sections[0].alpha, 20);
        assert_eq!(view.sections[0].body_id, 5);
        assert_eq!(view.sections[0].arg_set, 3);
    }

    #[test]
    fn container_round_trips() {
        let theory = &crate::planetary::theory::VSOP2013;
        let bodies = vec![
            body(1, vec![series(1, 0, 2), series(2, 0, 1)]),
            body(9, vec![series(3, 0, 1)]),
        ];
        let built = build(theory, &bodies, "{\"a\":1}\n").expect("build");
        let view = parse(&built.bytes).expect("parse");
        assert_eq!(view.header.theory_id, theory.theory_id);
        assert_eq!(view.sections.len(), 3);
        let expected = sha256::hash(&built.bytes[HEADER_LEN..]);
        assert_eq!(view.header.payload_sha256, expected);
        // Determinism.
        let again = build(theory, &bodies, "{\"a\":1}\n").expect("build");
        assert_eq!(built.bytes, again.bytes);
    }

    #[test]
    fn section_extension_matches_the_theory() {
        for theory in crate::planetary::theory::ALL {
            let planet = theory.planets[0];
            let bodies = vec![body(planet, vec![series(1, 0, 3)])];
            let built = build(theory, &bodies, "{}").expect("build");
            let view = parse(&built.bytes).expect("parse");
            let section = &view.sections[0];
            assert_eq!(section.arg_set, theory.arg_set, "{}", theory.name);
            assert_eq!(section.param_set, theory.param_set, "{}", theory.name);
            assert_eq!(section.arg_count, theory.arg_count, "{}", theory.name);
            let used = usize::from(theory.arg_count);
            assert_eq!(&section.arg_ids[..used], &theory.arg_ids[..used]);
            assert!(section.arg_ids[used..].iter().all(|&id| id == 0));
            assert_eq!(section.arg_max_power, 1);
            assert_eq!(section.coordinate_system, 3);
            assert_eq!(section.units, 2);
            assert_eq!(section.kind, 2);
            assert_eq!(section.term_schema, 5);
            assert_eq!(section.series_id, 0);
        }
    }

    #[test]
    fn multiplier_plane_is_optional_and_valid() {
        let theory = &crate::planetary::theory::VSOP2013;
        let mut with_args = series(1, 0, 2);
        with_args.multipliers = Some(vec![[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]; 2]);
        let bodies = vec![body(1, vec![with_args])];
        let built = build(theory, &bodies, "{}").expect("build");
        let view = parse(&built.bytes).expect("parse");
        assert_eq!(view.sections[0].bank.flags & BANK_FLAG_MULTIPLIERS, 1);
        // A mismatched row count is rejected.
        let mut broken = series(1, 0, 3);
        broken.multipliers = Some(vec![[0; 17]; 2]);
        assert!(build(theory, &[body(1, vec![broken])], "{}").is_err());
    }

    #[test]
    fn multiplier_plane_is_detected() {
        let theory = &crate::planetary::theory::VSOP2013;
        let plain = build(theory, &[body(1, vec![series(1, 0, 2)])], "{}").expect("build");
        assert!(!uses_multipliers(&plain.bytes));
        let plain_view = parse(&plain.bytes).expect("parse");
        assert!(read_multipliers(&plain.bytes, &plain_view.sections[0]).is_none());

        let mut with = series(1, 0, 2);
        let mut first = [0_i32; 17];
        first[0] = 1;
        first[1] = -2;
        let mut second = [0_i32; 17];
        second[16] = 5;
        with.multipliers = Some(vec![first, second]);
        let args = build(theory, &[body(1, vec![with])], "{}").expect("build");
        assert!(uses_multipliers(&args.bytes));
        let view = parse(&args.bytes).expect("parse");
        let rows = read_multipliers(&args.bytes, &view.sections[0]).expect("plane");
        assert_eq!(rows, vec![first, second]);
    }

    #[test]
    fn duplicate_sections_are_rejected() {
        let theory = &crate::planetary::theory::VSOP2013;
        let bodies = vec![body(1, vec![series(1, 0, 1), series(1, 0, 2)])];
        assert!(build(theory, &bodies, "{}").is_err());
    }

    #[test]
    fn corrupt_payload_is_detected() {
        let theory = &crate::planetary::theory::VSOP2013;
        let bodies = vec![body(1, vec![series(1, 0, 2)])];
        let mut built = build(theory, &bodies, "{}").expect("build");
        let last = built.bytes.len() - 1;
        built.bytes[last] ^= 0xff;
        // Structure still parses; the payload digest is the caller's check.
        let view = parse(&built.bytes).expect("parse");
        assert_ne!(
            view.header.payload_sha256,
            sha256::hash(&built.bytes[HEADER_LEN..])
        );
    }
}
