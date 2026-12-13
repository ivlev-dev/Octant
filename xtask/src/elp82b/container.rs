//! Reader and writer for the `.octant` version 2 container with an SoA term
//! bank (`term_schema = 3`).
//!
//! Layout follows the v0.2 architecture, §5.7:
//!
//! - 128-byte header, `format_version = 2`, `theory_id = 10` (ELP2000-82B);
//! - 112-byte section records with `series_id` and the multi-argument
//!   extension;
//! - one 80-byte `OCTBANK\0` header per section followed by 8-aligned SoA
//!   arrays (`a`, `b`, `m`, `coef`, `cal_b`, `cal_partials`, `period`).
//!
//! Everything is little-endian, every offset is checked, and the writer is
//! deterministic: the same dataset always produces the same bytes.

use crate::elp82b::parse::Dataset;
use crate::elp82b::spec::{self, ARG_SET_ID, PARAM_SET_ID};
use crate::sha256;

/// Magic bytes at offset 0.
pub const MAGIC: [u8; 8] = *b"OCTANT\0\0";
/// Container format version.
pub const FORMAT_VERSION: u16 = 2;
/// Header length in bytes.
pub const HEADER_LEN: usize = 128;
/// Section table entry length in bytes.
pub const SECTION_LEN: usize = 112;
/// Bank header length in bytes.
pub const BANK_HEADER_LEN: u64 = 80;
/// Bank magic, eight bytes.
pub const BANK_MAGIC: [u8; 8] = *b"OCTBANK\0";
/// Endianness marker.
pub const ENDIANNESS_MARKER: u32 = 0x0102_0304;

const OFFSET_TERM_SCHEMA: usize = 8;
const OFFSET_ALPHA: usize = 10;
const OFFSET_COORDINATE: usize = 11;
const OFFSET_SERIES_ID: usize = 97;

/// Layout of the arrays inside one term bank.
#[derive(Clone, Copy, Debug, Default)]
pub struct BankView {
    /// Bank length in bytes.
    pub len: u64,
    /// Offset of the amplitude array.
    pub a_off: u64,
    /// Offset of the phase array.
    pub b_off: u64,
    /// Offset of the VSOP-style C array (zero for ELP).
    pub c_off: u64,
    /// Offset of the argument-major multiplier array.
    pub m_off: u64,
    /// Offset of the coefficient array.
    pub coef_off: u64,
    /// Offset of the constant calibration array.
    pub cal_b_off: u64,
    /// Offset of the calibration partial-derivative array.
    pub cal_partials_off: u64,
    /// Offset of the period array.
    pub period_off: u64,
}

/// Metadata of one written section.
#[derive(Clone, Debug)]
pub struct SectionInfo {
    /// Series id (`1..=36`).
    pub series_id: u16,
    /// Raw file name.
    pub file: &'static str,
    /// Coordinate component.
    pub coord: u8,
    /// Amplitude time power.
    pub t_power: u8,
    /// Series kind id.
    pub kind: u8,
    /// Argument ids.
    pub arg_ids: &'static [u8],
    /// Highest argument power.
    pub arg_max_power: u8,
    /// Number of derivative coefficients.
    pub coef_count: u8,
    /// Number of calibration partials.
    pub cal_count: u8,
    /// Whether the terms carry a period.
    pub has_period: bool,
    /// Number of terms.
    pub term_count: u64,
    /// Absolute bank offset.
    pub term_offset: u64,
    /// Bank length.
    pub term_len: u64,
    /// Bank array layout.
    pub bank: BankView,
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
    pub fn file_hash_hex(&self) -> String {
        sha256::to_hex(&self.file_sha256)
    }

    /// Lowercase hex digest of the payload.
    pub fn payload_hash_hex(&self) -> String {
        sha256::to_hex(&self.payload_sha256)
    }
}

/// Builds the ELP2000-82B container.
pub fn build(dataset: &Dataset, validity: (f64, f64)) -> Result<BuiltContainer, String> {
    if dataset.series.is_empty() {
        return Err("dataset has no series".to_string());
    }
    if !validity.0.is_finite() || !validity.1.is_finite() || validity.0 > validity.1 {
        return Err("invalid validity window".to_string());
    }

    let mut order: Vec<usize> = (0..dataset.series.len()).collect();
    order.sort_by_key(|index| {
        let file = dataset.series[*index].spec;
        (file.coord, file.number, file.t_power)
    });
    for pair in order.windows(2) {
        let left = &dataset.series[pair[0]].spec;
        let right = &dataset.series[pair[1]].spec;
        if (left.coord, left.number, left.t_power) == (right.coord, right.number, right.t_power) {
            return Err(format!(
                "duplicate section key for {} and {}",
                left.name, right.name
            ));
        }
    }

    let mut layouts = Vec::with_capacity(order.len());
    for index in &order {
        let series = &dataset.series[*index];
        validate_series(series)?;
        layouts.push(bank_layout(series)?);
    }

    let section_count = order.len();
    let table_len = section_count
        .checked_mul(SECTION_LEN)
        .ok_or_else(|| "section table length overflow".to_string())?;
    let terms_start = HEADER_LEN
        .checked_add(table_len)
        .ok_or_else(|| "terms offset overflow".to_string())?;
    let mut total_len = terms_start as u64;
    for layout in &layouts {
        total_len = total_len
            .checked_add(layout.len)
            .ok_or_else(|| "container length overflow".to_string())?;
    }
    if total_len % 8 != 0 {
        return Err(format!("container length {total_len} is not 8-aligned"));
    }
    let total_len_usize =
        usize::try_from(total_len).map_err(|_| "container does not fit in memory".to_string())?;

    let mut bytes = vec![0u8; total_len_usize];
    write_header(&mut bytes, section_count, total_len, table_len)?;

    let mut sections = Vec::with_capacity(section_count);
    let mut bank_offset = terms_start as u64;
    for (table_index, index) in order.iter().enumerate() {
        let series = &dataset.series[*index];
        let layout = layouts[table_index];
        let term_count = series.terms.len() as u64;
        let section_offset = HEADER_LEN + table_index * SECTION_LEN;
        let file = series.spec;

        let bank_start = usize::try_from(bank_offset)
            .map_err(|_| "bank offset does not fit in usize".to_string())?;
        write_bank(&mut bytes, bank_start, series, layout)?;

        write_u16(&mut bytes, section_offset, spec::BODY_ID);
        bytes[section_offset + 2] = spec::FRAME_ID;
        bytes[section_offset + 3] = spec::COORDINATE_SYSTEM_ID;
        write_u16(&mut bytes, section_offset + 4, spec::UNITS_ID);
        bytes[section_offset + 6] = spec::TIME_SCALE_ID;
        bytes[section_offset + 7] = file.trig.kind_id();
        write_u16(
            &mut bytes,
            section_offset + OFFSET_TERM_SCHEMA,
            spec::TERM_SCHEMA_SOA,
        );
        bytes[section_offset + OFFSET_ALPHA] = file.t_power;
        bytes[section_offset + OFFSET_COORDINATE] = file.coord;
        // term_size is zero for the SoA bank.
        write_u16(&mut bytes, section_offset + 12, 0);
        bytes[section_offset + 14] = 0;
        bytes[section_offset + 15] = 0;
        write_f64(&mut bytes, section_offset + 16, validity.0);
        write_f64(&mut bytes, section_offset + 24, validity.1);
        write_u64(&mut bytes, section_offset + 32, bank_offset);
        write_u64(&mut bytes, section_offset + 40, layout.len);
        write_u64(&mut bytes, section_offset + 48, term_count);
        // 56..64 reserved.

        let extension = section_offset + 64;
        bytes[extension] = file.arg_ids.len() as u8;
        bytes[extension + 1] = file.coef_count;
        bytes[extension + 2] = ARG_SET_ID;
        bytes[extension + 3] = PARAM_SET_ID;
        bytes[extension + 4..extension + 21].fill(0);
        for (position, id) in file.arg_ids.iter().enumerate() {
            bytes[extension + 4 + position] = *id;
        }
        bytes[extension + 21] = file.arg_max_power;
        let cal_count = file.cal_count;
        bytes[extension + 22] = if cal_count > 0 { 1 } else { 0 };
        bytes[extension + 23] = cal_count;
        bytes[extension + 24] = if file.has_period { 1 } else { 0 };
        bytes[extension + 25..extension + 33].fill(0);
        for (position, id) in crate::elp82b::calibration::PARAM_IDS
            .iter()
            .take(usize::from(cal_count))
            .enumerate()
        {
            bytes[extension + 25 + position] = *id;
        }
        write_u16(
            &mut bytes,
            section_offset + OFFSET_SERIES_ID,
            u16::from(file.number),
        );

        sections.push(SectionInfo {
            series_id: u16::from(file.number),
            file: file.name,
            coord: file.coord,
            t_power: file.t_power,
            kind: file.trig.kind_id(),
            arg_ids: file.arg_ids,
            arg_max_power: file.arg_max_power,
            coef_count: file.coef_count,
            cal_count: file.cal_count,
            has_period: file.has_period,
            term_count,
            term_offset: bank_offset,
            term_len: layout.len,
            bank: BankView {
                len: layout.len,
                a_off: layout.a_off,
                b_off: layout.b_off,
                c_off: 0,
                m_off: layout.m_off,
                coef_off: layout.coef_off,
                cal_b_off: layout.cal_b_off,
                cal_partials_off: layout.cal_partials_off,
                period_off: layout.period_off,
            },
            validity_start: validity.0,
            validity_end: validity.1,
        });

        bank_offset = bank_offset
            .checked_add(layout.len)
            .ok_or_else(|| "bank offset overflow".to_string())?;
    }
    if bank_offset != total_len {
        return Err(format!(
            "internal error: banks end at {bank_offset}, total_len is {total_len}"
        ));
    }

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

fn validate_series(series: &crate::elp82b::parse::SeriesData) -> Result<(), String> {
    let file = series.spec;
    if series.terms.is_empty() {
        return Err(format!("{}: series has no terms", file.name));
    }
    let arg_count = file.arg_ids.len();
    for (index, term) in series.terms.iter().enumerate() {
        if term.multipliers.len() != arg_count {
            return Err(format!(
                "{}: term {} has {} multipliers, expected {arg_count}",
                file.name,
                index + 1,
                term.multipliers.len()
            ));
        }
        if term.coefs.len() != usize::from(file.coef_count) {
            return Err(format!(
                "{}: term {} has {} coefficients, expected {}",
                file.name,
                index + 1,
                term.coefs.len(),
                file.coef_count
            ));
        }
        if term.cal_partials.len() != usize::from(file.cal_count) {
            return Err(format!(
                "{}: term {} has {} calibration partials, expected {}",
                file.name,
                index + 1,
                term.cal_partials.len(),
                file.cal_count
            ));
        }
        if file.has_period != term.period.is_some() {
            return Err(format!(
                "{}: term {} has an inconsistent period field",
                file.name,
                index + 1
            ));
        }
        if !term.amplitude.is_finite() || !term.phase.is_finite() || !term.cal_b.is_finite() {
            return Err(format!(
                "{}: term {} has a non-finite value",
                file.name,
                index + 1
            ));
        }
        if term.coefs.iter().any(|value| !value.is_finite())
            || term.cal_partials.iter().any(|value| !value.is_finite())
            || term.period.is_some_and(|value| !value.is_finite())
        {
            return Err(format!(
                "{}: term {} has a non-finite coefficient",
                file.name,
                index + 1
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct BankLayout {
    len: u64,
    a_off: u64,
    b_off: u64,
    m_off: u64,
    coef_off: u64,
    cal_b_off: u64,
    cal_partials_off: u64,
    period_off: u64,
}

fn bank_layout(series: &crate::elp82b::parse::SeriesData) -> Result<BankLayout, String> {
    let count = series.terms.len() as u64;
    let arg_count = series.spec.arg_ids.len() as u64;
    let coef_count = u64::from(series.spec.coef_count);
    let cal_count = u64::from(series.spec.cal_count);
    let mut cursor = BANK_HEADER_LEN;

    let a_off = allocate(&mut cursor, count * 8)?;
    let b_off = allocate(&mut cursor, count * 8)?;
    let m_off = allocate(&mut cursor, arg_count * count * 2)?;
    let coef_off = if coef_count > 0 {
        allocate(&mut cursor, coef_count * count * 8)?
    } else {
        0
    };
    let cal_b_off = if cal_count > 0 {
        allocate(&mut cursor, count * 8)?
    } else {
        0
    };
    let cal_partials_off = if cal_count > 0 {
        allocate(&mut cursor, cal_count * count * 8)?
    } else {
        0
    };
    let period_off = if series.spec.has_period {
        allocate(&mut cursor, count * 8)?
    } else {
        0
    };
    let len = align8(cursor)?;

    Ok(BankLayout {
        len,
        a_off,
        b_off,
        m_off,
        coef_off,
        cal_b_off,
        cal_partials_off,
        period_off,
    })
}

fn allocate(cursor: &mut u64, bytes: u64) -> Result<u64, String> {
    *cursor = align8(*cursor)?;
    let start = *cursor;
    *cursor = cursor
        .checked_add(bytes)
        .ok_or_else(|| "bank array length overflow".to_string())?;
    Ok(start)
}

fn align8(value: u64) -> Result<u64, String> {
    value
        .checked_add(7)
        .map(|value| value & !7)
        .ok_or_else(|| "alignment overflow".to_string())
}

fn write_bank(
    bytes: &mut [u8],
    start: usize,
    series: &crate::elp82b::parse::SeriesData,
    layout: BankLayout,
) -> Result<(), String> {
    let count = series.terms.len();
    let arg_count = series.spec.arg_ids.len();
    let coef_count = usize::from(series.spec.coef_count);
    let cal_count = usize::from(series.spec.cal_count);
    let end = start
        .checked_add(
            usize::try_from(layout.len).map_err(|_| "bank does not fit in usize".to_string())?,
        )
        .ok_or_else(|| "bank end overflow".to_string())?;
    if end > bytes.len() {
        return Err("bank extends past the container".to_string());
    }
    bytes[start..start + 8].copy_from_slice(&BANK_MAGIC);
    let header = start;
    write_u64(bytes, header + 8, layout.a_off);
    write_u64(bytes, header + 16, layout.b_off);
    write_u64(bytes, header + 24, 0);
    write_u64(bytes, header + 32, layout.m_off);
    write_u64(bytes, header + 40, layout.coef_off);
    write_u64(bytes, header + 48, layout.cal_b_off);
    write_u64(bytes, header + 56, layout.cal_partials_off);
    write_u64(bytes, header + 64, layout.period_off);
    write_u64(bytes, header + 72, 0);

    let a = start + layout.a_off as usize;
    let b = start + layout.b_off as usize;
    let m = start + layout.m_off as usize;
    for (index, term) in series.terms.iter().enumerate() {
        write_f64(bytes, a + index * 8, term.amplitude);
        write_f64(bytes, b + index * 8, term.phase);
    }
    for argument in 0..arg_count {
        for (index, term) in series.terms.iter().enumerate() {
            write_i16(
                bytes,
                m + (argument * count + index) * 2,
                term.multipliers[argument],
            );
        }
    }
    if coef_count > 0 {
        let base = start + layout.coef_off as usize;
        for coefficient in 0..coef_count {
            for (index, term) in series.terms.iter().enumerate() {
                write_f64(
                    bytes,
                    base + (coefficient * count + index) * 8,
                    term.coefs[coefficient],
                );
            }
        }
    }
    if cal_count > 0 {
        let cal_b = start + layout.cal_b_off as usize;
        for (index, term) in series.terms.iter().enumerate() {
            write_f64(bytes, cal_b + index * 8, term.cal_b);
        }
        let partials = start + layout.cal_partials_off as usize;
        for parameter in 0..cal_count {
            for (index, term) in series.terms.iter().enumerate() {
                write_f64(
                    bytes,
                    partials + (parameter * count + index) * 8,
                    term.cal_partials[parameter],
                );
            }
        }
    }
    if series.spec.has_period {
        let base = start + layout.period_off as usize;
        for (index, term) in series.terms.iter().enumerate() {
            let period = term
                .period
                .ok_or_else(|| "missing period in a series that requires one".to_string())?;
            write_f64(bytes, base + index * 8, period);
        }
    }
    Ok(())
}

fn write_header(
    bytes: &mut [u8],
    section_count: usize,
    total_len: u64,
    table_len: usize,
) -> Result<(), String> {
    let section_count =
        u32::try_from(section_count).map_err(|_| "too many sections".to_string())?;
    bytes[0..8].copy_from_slice(&MAGIC);
    write_u16(bytes, 8, FORMAT_VERSION);
    write_u16(bytes, 10, HEADER_LEN as u16);
    write_u32(bytes, 12, ENDIANNESS_MARKER);
    write_u32(bytes, 16, 0);
    write_u16(bytes, 20, spec::THEORY_ID);
    write_u64(bytes, 24, total_len);
    write_u64(bytes, 32, HEADER_LEN as u64);
    write_u64(bytes, 40, table_len as u64);
    write_u32(bytes, 48, section_count);
    write_u64(bytes, 88, 0);
    write_u64(bytes, 96, 0);
    Ok(())
}

/// Parsed header.
#[derive(Clone, Debug)]
pub struct HeaderView {
    /// Format version.
    pub format_version: u16,
    /// Theory id.
    pub theory_id: u16,
    /// Total file length.
    pub total_len: u64,
    /// Number of sections.
    pub section_count: u32,
    /// Payload digest.
    pub payload_sha256: [u8; 32],
}

/// Parsed section.
#[derive(Clone, Debug)]
pub struct SectionView {
    /// Series id.
    pub series_id: u16,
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
    /// Series kind.
    pub kind: u8,
    /// Term schema.
    pub term_schema: u16,
    /// Amplitude time power.
    pub alpha: u8,
    /// Term record size (zero for SoA).
    pub term_size: u16,
    /// Validity start.
    pub validity_start: f64,
    /// Validity end.
    pub validity_end: f64,
    /// Absolute bank offset.
    pub term_offset: u64,
    /// Bank length.
    pub term_len: u64,
    /// Number of terms.
    pub term_count: u64,
    /// Argument count.
    pub arg_count: u8,
    /// Coefficient count.
    pub coef_count: u8,
    /// Argument set.
    pub arg_set: u8,
    /// Parameter set.
    pub param_set: u8,
    /// Argument ids (first `arg_count` entries are meaningful).
    pub arg_ids: [u8; 17],
    /// Highest argument power.
    pub arg_max_power: u8,
    /// Calibration kind.
    pub cal_kind: u8,
    /// Calibration parameter count.
    pub cal_count: u8,
    /// Whether the terms carry a period.
    pub has_period: bool,
    /// Calibration parameter ids.
    pub cal_param_ids: [u8; 8],
    /// Bank array layout.
    pub bank: BankView,
}

/// Parsed container.
#[derive(Clone, Debug)]
pub struct ContainerView {
    /// Header fields.
    pub header: HeaderView,
    /// Sections in file order.
    pub sections: Vec<SectionView>,
}

/// Structurally validates a v2 container and verifies its payload checksum.
pub fn parse(bytes: &[u8]) -> Result<ContainerView, String> {
    if bytes.len() < HEADER_LEN {
        return Err(format!(
            "container is {} bytes, shorter than the {HEADER_LEN}-byte header",
            bytes.len()
        ));
    }
    if bytes[0..8] != MAGIC {
        return Err("invalid magic".to_string());
    }
    let format_version = read_u16(bytes, 8)?;
    if format_version != FORMAT_VERSION {
        return Err(format!("unsupported format version {format_version}"));
    }
    let header_len = usize::from(read_u16(bytes, 10)?);
    if header_len != HEADER_LEN {
        return Err(format!("header_len is {header_len}, expected {HEADER_LEN}"));
    }
    if read_u32(bytes, 12)? != ENDIANNESS_MARKER {
        return Err("invalid endianness marker".to_string());
    }
    let theory_id = read_u16(bytes, 20)?;
    if theory_id != spec::THEORY_ID {
        return Err(format!(
            "theory_id is {theory_id}, expected {}",
            spec::THEORY_ID
        ));
    }
    let total_len = read_u64(bytes, 24)?;
    if total_len != bytes.len() as u64 {
        return Err(format!(
            "total_len is {total_len}, file is {} bytes",
            bytes.len()
        ));
    }
    if total_len % 8 != 0 {
        return Err(format!("total_len {total_len} is not 8-aligned"));
    }
    let table_offset = read_u64(bytes, 32)?;
    if table_offset != HEADER_LEN as u64 {
        return Err(format!(
            "section_table_offset is {table_offset}, expected {HEADER_LEN}"
        ));
    }
    let table_len = read_u64(bytes, 40)?;
    let section_count = read_u32(bytes, 48)?;
    if section_count == 0 {
        return Err("section_count is zero".to_string());
    }
    let expected_table_len = u64::from(section_count)
        .checked_mul(SECTION_LEN as u64)
        .ok_or_else(|| "section table length overflow".to_string())?;
    if table_len != expected_table_len {
        return Err(format!(
            "section_table_len is {table_len}, expected {expected_table_len}"
        ));
    }
    let terms_start = (HEADER_LEN as u64)
        .checked_add(table_len)
        .ok_or_else(|| "terms start overflow".to_string())?;
    if terms_start > total_len {
        return Err("section table extends past the end of the file".to_string());
    }

    let payload_sha256 = read_digest(bytes, 56)?;
    let actual_payload = sha256::hash(&bytes[HEADER_LEN..]);
    if payload_sha256 != actual_payload {
        return Err(format!(
            "payload SHA-256 mismatch: header {}, actual {}",
            sha256::to_hex(&payload_sha256),
            sha256::to_hex(&actual_payload)
        ));
    }

    let metadata_offset = read_u64(bytes, 88)?;
    let metadata_len = read_u64(bytes, 96)?;
    if (metadata_offset == 0) != (metadata_len == 0) {
        return Err("metadata_offset and metadata_len are inconsistent".to_string());
    }
    let terms_end = if metadata_len == 0 {
        total_len
    } else {
        if metadata_offset % 8 != 0 {
            return Err("metadata_offset is not 8-aligned".to_string());
        }
        if metadata_offset < terms_start {
            return Err("metadata overlaps the section table".to_string());
        }
        let end = metadata_offset
            .checked_add(metadata_len)
            .ok_or_else(|| "metadata end overflow".to_string())?;
        if end != total_len {
            return Err(format!("metadata ends at {end}, total_len is {total_len}"));
        }
        metadata_offset
    };

    let mut sections = Vec::with_capacity(section_count as usize);
    let mut previous_key: Option<(u16, u8, u16, u8)> = None;
    let mut previous_end = terms_start;
    let mut common: Option<SectionView> = None;

    for index in 0..section_count as usize {
        let offset = HEADER_LEN + index * SECTION_LEN;
        let section = read_section(bytes, offset, terms_start, terms_end)?;
        let key = (
            section.body_id,
            section.coordinate,
            section.series_id,
            section.alpha,
        );
        if let Some(previous) = previous_key {
            if key <= previous {
                return Err(format!(
                    "section {index}: key {key:?} is not strictly greater than {previous:?}"
                ));
            }
        }
        if section.term_offset < previous_end {
            return Err(format!("section {index}: term ranges overlap"));
        }
        if section.term_offset % 8 != 0 {
            return Err(format!("section {index}: bank offset is not 8-aligned"));
        }
        previous_end = section
            .term_offset
            .checked_add(section.term_len)
            .ok_or_else(|| format!("section {index}: bank range overflow"))?;

        if let Some(first) = &common {
            if section.body_id != first.body_id
                || section.frame != first.frame
                || section.coordinate_system != first.coordinate_system
                || section.units != first.units
                || section.time_scale != first.time_scale
                || section.validity_start.to_bits() != first.validity_start.to_bits()
                || section.validity_end.to_bits() != first.validity_end.to_bits()
            {
                return Err(format!(
                    "section {index}: metadata differs from the first section"
                ));
            }
        } else {
            common = Some(section.clone());
        }

        previous_key = Some(key);
        sections.push(section);
    }

    Ok(ContainerView {
        header: HeaderView {
            format_version,
            theory_id,
            total_len,
            section_count,
            payload_sha256,
        },
        sections,
    })
}

fn read_section(
    bytes: &[u8],
    offset: usize,
    terms_start: u64,
    terms_end: u64,
) -> Result<SectionView, String> {
    let body_id = read_u16(bytes, offset)?;
    if body_id != spec::BODY_ID {
        return Err(format!(
            "section at {offset}: body_id is {body_id}, expected {}",
            spec::BODY_ID
        ));
    }
    let frame = byte(bytes, offset + 2)?;
    if frame != spec::FRAME_ID {
        return Err(format!("section at {offset}: unknown frame {frame}"));
    }
    let coordinate_system = byte(bytes, offset + 3)?;
    if coordinate_system != spec::COORDINATE_SYSTEM_ID {
        return Err(format!(
            "section at {offset}: unknown coordinate system {coordinate_system}"
        ));
    }
    let units = read_u16(bytes, offset + 4)?;
    if units != spec::UNITS_ID {
        return Err(format!("section at {offset}: unknown units {units}"));
    }
    let time_scale = byte(bytes, offset + 6)?;
    if time_scale != spec::TIME_SCALE_ID {
        return Err(format!(
            "section at {offset}: unknown time scale {time_scale}"
        ));
    }
    let kind = byte(bytes, offset + 7)?;
    if kind != spec::KIND_SINE && kind != spec::KIND_COSINE {
        return Err(format!("section at {offset}: unknown series kind {kind}"));
    }
    let term_schema = read_u16(bytes, offset + OFFSET_TERM_SCHEMA)?;
    if term_schema != spec::TERM_SCHEMA_SOA {
        return Err(format!(
            "section at {offset}: unsupported term schema {term_schema}"
        ));
    }
    let alpha = byte(bytes, offset + OFFSET_ALPHA)?;
    let coordinate = byte(bytes, offset + OFFSET_COORDINATE)?;
    if !(1..=3).contains(&coordinate) {
        return Err(format!(
            "section at {offset}: coordinate {coordinate} is outside 1..=3"
        ));
    }
    let term_size = read_u16(bytes, offset + 12)?;
    if term_size != 0 {
        return Err(format!(
            "section at {offset}: term_size is {term_size}, expected 0 for SoA"
        ));
    }
    let validity_start = read_f64(bytes, offset + 16)?;
    let validity_end = read_f64(bytes, offset + 24)?;
    if !validity_start.is_finite() || !validity_end.is_finite() {
        return Err(format!("section at {offset}: non-finite validity"));
    }
    if validity_start > validity_end {
        return Err(format!("section at {offset}: validity start is after end"));
    }
    let term_offset = read_u64(bytes, offset + 32)?;
    let term_len = read_u64(bytes, offset + 40)?;
    let term_count = read_u64(bytes, offset + 48)?;
    if term_count == 0 {
        return Err(format!("section at {offset}: no terms"));
    }
    if term_len < BANK_HEADER_LEN || term_len % 8 != 0 {
        return Err(format!(
            "section at {offset}: invalid bank length {term_len}"
        ));
    }
    if term_offset < terms_start || term_offset % 8 != 0 {
        return Err(format!(
            "section at {offset}: invalid bank offset {term_offset}"
        ));
    }
    let bank_end = term_offset
        .checked_add(term_len)
        .ok_or_else(|| format!("section at {offset}: bank range overflow"))?;
    if bank_end > terms_end {
        return Err(format!(
            "section at {offset}: bank ends at {bank_end}, limit {terms_end}"
        ));
    }

    let extension = offset + 64;
    let arg_count = byte(bytes, extension)?;
    let coef_count = byte(bytes, extension + 1)?;
    let arg_set = byte(bytes, extension + 2)?;
    let param_set = byte(bytes, extension + 3)?;
    if arg_set != ARG_SET_ID {
        return Err(format!("section at {offset}: unknown arg_set {arg_set}"));
    }
    if param_set != PARAM_SET_ID {
        return Err(format!(
            "section at {offset}: unknown param_set {param_set}"
        ));
    }
    let mut arg_ids = [0u8; 17];
    arg_ids.copy_from_slice(slice(bytes, extension + 4, 17)?);
    let arg_max_power = byte(bytes, extension + 21)?;
    let cal_kind = byte(bytes, extension + 22)?;
    let cal_count = byte(bytes, extension + 23)?;
    let has_period = byte(bytes, extension + 24)?;
    if has_period > 1 {
        return Err(format!(
            "section at {offset}: invalid has_period {has_period}"
        ));
    }
    let mut cal_param_ids = [0u8; 8];
    cal_param_ids.copy_from_slice(slice(bytes, extension + 25, 8)?);
    let series_id = read_u16(bytes, offset + OFFSET_SERIES_ID)?;

    let file = spec::file(series_id as u8)
        .ok_or_else(|| format!("section at {offset}: unknown series id {series_id}"))?;
    if u16::from(file.number) != series_id {
        return Err(format!(
            "section at {offset}: series id {series_id} is out of range"
        ));
    }
    if file.coord != coordinate
        || file.t_power != alpha
        || file.trig.kind_id() != kind
        || file.arg_max_power != arg_max_power
        || file.coef_count != coef_count
        || file.cal_count != cal_count
        || file.has_period != (has_period == 1)
    {
        return Err(format!(
            "section at {offset}: fields do not match series {}",
            file.name
        ));
    }
    if usize::from(arg_count) != file.arg_ids.len() {
        return Err(format!(
            "section at {offset}: arg_count {arg_count} does not match {}",
            file.arg_ids.len()
        ));
    }
    for (position, id) in file.arg_ids.iter().enumerate() {
        if arg_ids[position] != *id {
            return Err(format!(
                "section at {offset}: arg_ids do not match series {}",
                file.name
            ));
        }
    }
    if arg_ids[usize::from(arg_count)..].iter().any(|id| *id != 0) {
        return Err(format!("section at {offset}: unused arg_ids are not zero"));
    }
    if usize::from(cal_count) > crate::elp82b::calibration::PARAM_IDS.len() {
        return Err(format!(
            "section at {offset}: cal_count {cal_count} is too large"
        ));
    }
    let expected_cal_kind = if cal_count == 0 { 0 } else { 1 };
    if cal_kind != expected_cal_kind {
        return Err(format!(
            "section at {offset}: cal_kind {cal_kind} is inconsistent with cal_count {cal_count}"
        ));
    }
    for (position, id) in cal_param_ids
        .iter()
        .take(usize::from(cal_count))
        .enumerate()
    {
        if *id != crate::elp82b::calibration::PARAM_IDS[position] {
            return Err(format!(
                "section at {offset}: cal_param_ids are not the ELP82B set"
            ));
        }
    }
    if cal_param_ids[usize::from(cal_count)..]
        .iter()
        .any(|id| *id != 0)
    {
        return Err(format!(
            "section at {offset}: unused cal_param_ids are not zero"
        ));
    }

    let bank = read_bank(
        bytes,
        term_offset,
        term_len,
        term_count,
        arg_count,
        coef_count,
        cal_count,
        has_period == 1,
    )?;

    Ok(SectionView {
        series_id,
        body_id,
        frame,
        coordinate_system,
        coordinate,
        units,
        time_scale,
        kind,
        term_schema,
        alpha,
        term_size,
        validity_start,
        validity_end,
        term_offset,
        term_len,
        term_count,
        arg_count,
        coef_count,
        arg_set,
        param_set,
        arg_ids,
        arg_max_power,
        cal_kind,
        cal_count,
        has_period: has_period == 1,
        cal_param_ids,
        bank,
    })
}

#[allow(clippy::too_many_arguments)]
fn read_bank(
    bytes: &[u8],
    bank_offset: u64,
    bank_len: u64,
    count: u64,
    arg_count: u8,
    coef_count: u8,
    cal_count: u8,
    has_period: bool,
) -> Result<BankView, String> {
    let bank_start = usize::try_from(bank_offset)
        .map_err(|_| "bank offset does not fit in usize".to_string())?;
    let bank_end = bank_offset
        .checked_add(bank_len)
        .ok_or_else(|| "bank end overflow".to_string())?;
    if bank_end > bytes.len() as u64 {
        return Err("bank extends past the end of the file".to_string());
    }
    if slice(bytes, bank_start, 8)? != &BANK_MAGIC[..] {
        return Err(format!("bank at {bank_offset}: invalid magic"));
    }
    let a_off = read_u64(bytes, bank_start + 8)?;
    let b_off = read_u64(bytes, bank_start + 16)?;
    let c_off = read_u64(bytes, bank_start + 24)?;
    let m_off = read_u64(bytes, bank_start + 32)?;
    let coef_off = read_u64(bytes, bank_start + 40)?;
    let cal_b_off = read_u64(bytes, bank_start + 48)?;
    let cal_partials_off = read_u64(bytes, bank_start + 56)?;
    let period_off = read_u64(bytes, bank_start + 64)?;

    let mut ranges: Vec<(u64, u64)> = Vec::new();
    push_array(
        &mut ranges,
        bank_offset,
        bank_len,
        a_off,
        count,
        8,
        "a",
        true,
    )?;
    push_array(
        &mut ranges,
        bank_offset,
        bank_len,
        b_off,
        count,
        8,
        "b",
        true,
    )?;
    push_array(
        &mut ranges,
        bank_offset,
        bank_len,
        c_off,
        count,
        8,
        "c",
        c_off != 0,
    )?;
    push_array(
        &mut ranges,
        bank_offset,
        bank_len,
        m_off,
        checked_mul(count, u64::from(arg_count))?,
        2,
        "m",
        true,
    )?;
    push_array(
        &mut ranges,
        bank_offset,
        bank_len,
        coef_off,
        checked_mul(count, u64::from(coef_count))?,
        8,
        "coef",
        coef_count > 0,
    )?;
    push_array(
        &mut ranges,
        bank_offset,
        bank_len,
        cal_b_off,
        count,
        8,
        "cal_b",
        cal_count > 0,
    )?;
    push_array(
        &mut ranges,
        bank_offset,
        bank_len,
        cal_partials_off,
        checked_mul(count, u64::from(cal_count))?,
        8,
        "cal_partials",
        cal_count > 0,
    )?;
    push_array(
        &mut ranges,
        bank_offset,
        bank_len,
        period_off,
        count,
        8,
        "period",
        has_period,
    )?;

    ranges.sort_unstable();
    let mut previous_end = BANK_HEADER_LEN;
    for (start, end) in &ranges {
        if *start < previous_end {
            return Err(format!("bank at {bank_offset}: arrays overlap"));
        }
        previous_end = *end;
    }
    if bank_len < previous_end {
        return Err(format!(
            "bank at {bank_offset}: bank length {bank_len} is shorter than its arrays"
        ));
    }

    let absolute = |relative: u64| -> Result<usize, String> {
        usize::try_from(
            bank_offset
                .checked_add(relative)
                .ok_or_else(|| "bank array offset overflow".to_string())?,
        )
        .map_err(|_| "bank array offset does not fit in usize".to_string())
    };
    check_finite(bytes, absolute(a_off)?, count, "a")?;
    check_finite(bytes, absolute(b_off)?, count, "b")?;
    if c_off != 0 {
        check_finite(bytes, absolute(c_off)?, count, "c")?;
    }
    if coef_count > 0 {
        check_finite(
            bytes,
            absolute(coef_off)?,
            checked_mul(count, u64::from(coef_count))?,
            "coef",
        )?;
    }
    if cal_count > 0 {
        check_finite(bytes, absolute(cal_b_off)?, count, "cal_b")?;
        check_finite(
            bytes,
            absolute(cal_partials_off)?,
            checked_mul(count, u64::from(cal_count))?,
            "cal_partials",
        )?;
    }
    if has_period {
        check_finite(bytes, absolute(period_off)?, count, "period")?;
    }

    Ok(BankView {
        len: bank_len,
        a_off,
        b_off,
        c_off,
        m_off,
        coef_off,
        cal_b_off,
        cal_partials_off,
        period_off,
    })
}

fn checked_mul(left: u64, right: u64) -> Result<u64, String> {
    left.checked_mul(right)
        .ok_or_else(|| "bank array size overflow".to_string())
}

#[allow(clippy::too_many_arguments)]
fn push_array(
    ranges: &mut Vec<(u64, u64)>,
    bank_offset: u64,
    bank_len: u64,
    offset: u64,
    elements: u64,
    size: u64,
    name: &str,
    present: bool,
) -> Result<(), String> {
    if !present {
        if offset != 0 {
            return Err(format!(
                "bank at {bank_offset}: {name} is present but not expected"
            ));
        }
        return Ok(());
    }
    if offset == 0 {
        return Err(format!("bank at {bank_offset}: {name} array is missing"));
    }
    if offset % 8 != 0 {
        return Err(format!("bank at {bank_offset}: {name} is not 8-aligned"));
    }
    let bytes_len = checked_mul(elements, size)?;
    let end = offset
        .checked_add(bytes_len)
        .ok_or_else(|| format!("bank at {bank_offset}: {name} end overflow"))?;
    if offset < BANK_HEADER_LEN || end > bank_len {
        return Err(format!(
            "bank at {bank_offset}: {name} array is outside the bank"
        ));
    }
    if bytes_len > 0 {
        ranges.push((offset, end));
    }
    Ok(())
}

/// One decoded term, used by `dump` and tests.
#[derive(Clone, Debug)]
pub struct TermView {
    /// Multipliers in section order.
    pub multipliers: Vec<i16>,
    /// Raw amplitude.
    pub amplitude: f64,
    /// Phase in radians.
    pub phase: f64,
    /// Derivative coefficients.
    pub coefs: Vec<f64>,
    /// Constant calibration offset.
    pub cal_b: f64,
    /// Calibration partials.
    pub cal_partials: Vec<f64>,
    /// Period in years.
    pub period: Option<f64>,
}

/// Decodes all terms of a validated section.
pub fn read_terms(bytes: &[u8], section: &SectionView) -> Result<Vec<TermView>, String> {
    let count = usize::try_from(section.term_count)
        .map_err(|_| "term count does not fit in usize".to_string())?;
    let base = usize::try_from(section.term_offset)
        .map_err(|_| "bank offset does not fit in usize".to_string())?;
    let arg_count = usize::from(section.arg_count);
    let coef_count = usize::from(section.coef_count);
    let cal_count = usize::from(section.cal_count);
    let mut terms = Vec::with_capacity(count);
    for index in 0..count {
        let a = base + section.bank.a_off as usize + index * 8;
        let b = base + section.bank.b_off as usize + index * 8;
        let mut multipliers = Vec::with_capacity(arg_count);
        for argument in 0..arg_count {
            let offset = base + section.bank.m_off as usize + (argument * count + index) * 2;
            multipliers.push(read_i16(bytes, offset)?);
        }
        let mut coefs = Vec::with_capacity(coef_count);
        for coefficient in 0..coef_count {
            let offset = base + section.bank.coef_off as usize + (coefficient * count + index) * 8;
            coefs.push(read_f64(bytes, offset)?);
        }
        let mut cal_partials = Vec::with_capacity(cal_count);
        for parameter in 0..cal_count {
            let offset =
                base + section.bank.cal_partials_off as usize + (parameter * count + index) * 8;
            cal_partials.push(read_f64(bytes, offset)?);
        }
        let cal_b = if cal_count > 0 {
            read_f64(bytes, base + section.bank.cal_b_off as usize + index * 8)?
        } else {
            0.0
        };
        let period = if section.has_period {
            Some(read_f64(
                bytes,
                base + section.bank.period_off as usize + index * 8,
            )?)
        } else {
            None
        };
        terms.push(TermView {
            multipliers,
            amplitude: read_f64(bytes, a)?,
            phase: read_f64(bytes, b)?,
            coefs,
            cal_b,
            cal_partials,
            period,
        });
    }
    Ok(terms)
}

fn check_finite(bytes: &[u8], offset: usize, count: u64, name: &str) -> Result<(), String> {
    let count = usize::try_from(count).map_err(|_| "array is too large".to_string())?;
    for index in 0..count {
        let value = read_f64(bytes, offset + index * 8)?;
        if !value.is_finite() {
            return Err(format!("{name} array contains a non-finite value"));
        }
    }
    Ok(())
}

fn byte(bytes: &[u8], offset: usize) -> Result<u8, String> {
    bytes
        .get(offset)
        .copied()
        .ok_or_else(|| format!("truncated byte at offset {offset}"))
}

fn slice(bytes: &[u8], offset: usize, len: usize) -> Result<&[u8], String> {
    bytes
        .get(offset..offset + len)
        .ok_or_else(|| format!("truncated field at offset {offset}"))
}

fn read_digest(bytes: &[u8], offset: usize) -> Result<[u8; 32], String> {
    let slice = slice(bytes, offset, 32)?;
    let mut digest = [0u8; 32];
    digest.copy_from_slice(slice);
    Ok(digest)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, String> {
    let slice = slice(bytes, offset, 2)?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let slice = slice(bytes, offset, 4)?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, String> {
    let slice = slice(bytes, offset, 8)?;
    let mut array = [0u8; 8];
    array.copy_from_slice(slice);
    Ok(u64::from_le_bytes(array))
}

fn read_i16(bytes: &[u8], offset: usize) -> Result<i16, String> {
    let slice = slice(bytes, offset, 2)?;
    Ok(i16::from_le_bytes([slice[0], slice[1]]))
}

fn read_f64(bytes: &[u8], offset: usize) -> Result<f64, String> {
    let slice = slice(bytes, offset, 8)?;
    let mut array = [0u8; 8];
    array.copy_from_slice(slice);
    Ok(f64::from_le_bytes(array))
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

fn write_i16(bytes: &mut [u8], offset: usize, value: i16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_f64(bytes: &mut [u8], offset: usize, value: f64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elp82b::parse::{Dataset, SeriesData, Term};
    use crate::elp82b::spec::FILES;

    fn dataset() -> Dataset {
        let mut series = Vec::new();
        for number in 4u8..=6 {
            let file = &FILES[usize::from(number) - 1];
            let term = Term {
                multipliers: vec![0, 0, 0, 1, 0],
                amplitude: 0.25,
                phase: 1.5,
                coefs: Vec::new(),
                cal_b: 0.0,
                cal_partials: Vec::new(),
                period: Some(0.075),
            };
            series.push(SeriesData {
                spec: file,
                terms: vec![term],
            });
        }
        Dataset { series }
    }

    #[test]
    fn roundtrips_and_is_deterministic() {
        let dataset = dataset();
        let validity = crate::elp82b::spec::validity();
        let first = build(&dataset, validity).unwrap();
        let second = build(&dataset, validity).unwrap();
        assert_eq!(first.bytes, second.bytes);
        assert_eq!(first.file_sha256, second.file_sha256);

        let view = parse(&first.bytes).unwrap();
        assert_eq!(view.header.format_version, 2);
        assert_eq!(view.header.theory_id, 10);
        assert_eq!(view.header.section_count, 3);
        assert_eq!(view.sections.len(), 3);
        assert!(view.sections.iter().all(|section| section.term_count == 1));
        for section in &view.sections {
            assert_eq!(section.term_offset % 8, 0);
            assert_eq!(section.term_len % 8, 0);
            assert_eq!(section.bank.a_off % 8, 0);
            assert_eq!(section.bank.m_off % 8, 0);
            let terms = read_terms(&first.bytes, section).unwrap();
            assert_eq!(terms.len(), 1);
            assert_eq!(terms[0].multipliers, vec![0, 0, 0, 1, 0]);
            assert_eq!(terms[0].period, Some(0.075));
        }
    }

    #[test]
    fn rejects_truncation_and_corruption() {
        let dataset = dataset();
        let built = build(&dataset, crate::elp82b::spec::validity()).unwrap();

        for length in [0, 16, HEADER_LEN, built.bytes.len() - 1] {
            assert!(parse(&built.bytes[..length]).is_err());
        }

        let mut corrupted = built.bytes.clone();
        let index = corrupted.len() - 4;
        corrupted[index] ^= 0x01;
        let error = parse(&corrupted).unwrap_err();
        assert!(error.contains("payload SHA-256 mismatch"), "{error}");

        let mut magic = built.bytes.clone();
        magic[0] = b'X';
        assert!(parse(&magic).is_err());

        let mut version = built.bytes.clone();
        version[8] = 1;
        assert!(parse(&version).is_err());
    }

    #[test]
    fn rejects_nan_terms_before_writing() {
        let mut dataset = dataset();
        dataset.series[0].terms[0].amplitude = f64::NAN;
        let error = build(&dataset, crate::elp82b::spec::validity()).unwrap_err();
        assert!(error.contains("non-finite"), "{error}");
    }

    #[test]
    fn rejects_non_finite_values_in_a_bank() {
        let mut dataset = dataset();
        let built = build(&dataset, crate::elp82b::spec::validity()).unwrap();
        let view = parse(&built.bytes).unwrap();
        let section = &view.sections[0];
        let mut corrupted = built.bytes.clone();
        let offset = section.term_offset as usize + section.bank.a_off as usize;
        corrupted[offset..offset + 8].copy_from_slice(&f64::NAN.to_le_bytes());
        // The checksum is part of the header, so recompute the payload digest
        // to exercise the finite-number check rather than the checksum.
        let payload = sha256::hash(&corrupted[HEADER_LEN..]);
        corrupted[56..88].copy_from_slice(&payload);
        let error = parse(&corrupted).unwrap_err();
        assert!(error.contains("non-finite"), "{error}");

        dataset.series.clear();
        assert!(build(&dataset, crate::elp82b::spec::validity()).is_err());
    }

    #[test]
    fn rejects_bad_bank_length() {
        let dataset = dataset();
        let built = build(&dataset, crate::elp82b::spec::validity()).unwrap();
        let mut corrupted = built.bytes.clone();
        // Section 0 term_len is at 128 + 40.
        corrupted[128 + 40..128 + 48].copy_from_slice(&7u64.to_le_bytes());
        let payload = sha256::hash(&corrupted[HEADER_LEN..]);
        corrupted[56..88].copy_from_slice(&payload);
        assert!(parse(&corrupted).is_err());
    }
}
