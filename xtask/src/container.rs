//! Reader/writer for the `.octant` v1 container.
//!
//! Layout is specified in `docs/container.md`. All integers are little-endian,
//! all offsets are checked, and the writer is deterministic: the same input
//! always produces the same bytes.
//!
//! Note on the section record: the published table has no coordinate-axis
//! field. v0.1 stores the coordinate kind (1 = XYZ, 2 = LBR) at offset 3 and
//! the component index (1..3) in the reserved byte at offset 11. This matches
//! `octant-data`'s reader, which also accepts offset 15 as a fallback.

use crate::parse::VariantData;
use crate::sha256;
use crate::spec::{BodySpec, VariantSpec, validity};

/// Magic bytes at offset 0.
pub const MAGIC: [u8; 8] = *b"OCTANT\0\0";
/// Container format version.
pub const FORMAT_VERSION: u16 = 1;
/// Header length in bytes.
pub const HEADER_LEN: usize = 128;
/// Section table entry length in bytes.
pub const SECTION_LEN: usize = 64;
/// Term record length in bytes.
pub const TERM_LEN: usize = 24;
/// Endianness marker.
pub const ENDIANNESS_MARKER: u32 = 0x0102_0304;
/// Term schema version.
pub const TERM_SCHEMA: u16 = 1;
/// Units id: AU and radians.
pub const UNITS_AU_RAD: u16 = 1;
/// Time scale id: TDB.
pub const TIME_SCALE_TDB: u8 = 1;
/// Series kind id: cosine series.
pub const KIND_COSINE: u8 = 1;
/// Coordinate-system id offset inside a section record (1 = XYZ, 2 = LBR).
pub const COORDINATE_SYSTEM_OFFSET: usize = 3;
/// Coordinate component index offset inside a section record.
pub const COORDINATE_OFFSET: usize = 11;
/// Alternate coordinate component offset accepted by `octant-data`.
pub const ALTERNATE_COORDINATE_OFFSET: usize = 15;

/// Metadata of one written section.
#[derive(Clone, Debug)]
pub struct SectionInfo {
    /// Body name for reports.
    pub body_name: &'static str,
    /// Global body id.
    pub body_id: u16,
    /// Coordinate component 1..=3.
    pub coord: u8,
    /// Time exponent.
    pub alpha: u8,
    /// Validity start (JD TDB).
    pub validity_start: f64,
    /// Validity end (JD TDB).
    pub validity_end: f64,
    /// Absolute offset of the term block.
    pub term_offset: u64,
    /// Number of terms.
    pub term_count: u64,
}

/// A built container.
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

struct PendingSection<'a> {
    body: &'static BodySpec,
    coord: u8,
    alpha: u8,
    terms: &'a [crate::validate::Term],
}

/// Builds the container for one variant.
pub fn build(data: &VariantData) -> Result<BuiltContainer, String> {
    let mut pending: Vec<PendingSection<'_>> = Vec::new();
    for body in &data.bodies {
        for series in &body.series {
            pending.push(PendingSection {
                body: body.body,
                coord: series.coord,
                alpha: series.alpha,
                terms: &series.terms,
            });
        }
    }

    pending.sort_by_key(|section| (section.body.body_id, section.coord, section.alpha));
    for pair in pending.windows(2) {
        let left = (pair[0].body.body_id, pair[0].coord, pair[0].alpha);
        let right = (pair[1].body.body_id, pair[1].coord, pair[1].alpha);
        if left == right {
            return Err(format!(
                "duplicate section for body_id {}, coordinate {}, alpha {}",
                left.0, left.1, left.2
            ));
        }
    }

    let section_count = pending.len();
    let total_terms: usize = pending.iter().map(|section| section.terms.len()).sum();
    let table_len = section_count
        .checked_mul(SECTION_LEN)
        .ok_or_else(|| "section table length overflow".to_string())?;
    let terms_start = HEADER_LEN
        .checked_add(table_len)
        .ok_or_else(|| "terms offset overflow".to_string())?;
    let terms_len = total_terms
        .checked_mul(TERM_LEN)
        .ok_or_else(|| "term block length overflow".to_string())?;
    let total_len = terms_start
        .checked_add(terms_len)
        .ok_or_else(|| "container length overflow".to_string())?;
    if total_len % 8 != 0 {
        return Err(format!("container length {total_len} is not 8-aligned"));
    }

    let mut bytes = vec![0u8; total_len];
    write_header_prefix(
        &mut bytes,
        data.variant,
        section_count,
        total_len as u64,
        table_len,
    );

    let mut sections = Vec::with_capacity(section_count);
    let mut term_offset = terms_start;
    for (index, section) in pending.iter().enumerate() {
        let (start, end) = validity(section.body);
        let table_offset = HEADER_LEN + index * SECTION_LEN;
        let term_count = section.terms.len() as u64;
        let term_len = term_count * TERM_LEN as u64;

        write_u16(&mut bytes, table_offset, section.body.body_id);
        bytes[table_offset + 2] = data.variant.frame_id;
        bytes[table_offset + COORDINATE_SYSTEM_OFFSET] = data.variant.coord_id;
        write_u16(&mut bytes, table_offset + 4, UNITS_AU_RAD);
        bytes[table_offset + 6] = TIME_SCALE_TDB;
        bytes[table_offset + 7] = KIND_COSINE;
        write_u16(&mut bytes, table_offset + 8, TERM_SCHEMA);
        bytes[table_offset + 10] = section.alpha;
        bytes[table_offset + COORDINATE_OFFSET] = section.coord;
        write_u16(&mut bytes, table_offset + 12, TERM_LEN as u16);
        write_f64(&mut bytes, table_offset + 16, start);
        write_f64(&mut bytes, table_offset + 24, end);
        write_u64(&mut bytes, table_offset + 32, term_offset as u64);
        write_u64(&mut bytes, table_offset + 40, term_len);
        write_u64(&mut bytes, table_offset + 48, term_count);

        for term in section.terms {
            write_f64(&mut bytes, term_offset, term.a);
            write_f64(&mut bytes, term_offset + 8, term.b);
            write_f64(&mut bytes, term_offset + 16, term.c);
            term_offset += TERM_LEN;
        }

        sections.push(SectionInfo {
            body_name: section.body.name,
            body_id: section.body.body_id,
            coord: section.coord,
            alpha: section.alpha,
            validity_start: start,
            validity_end: end,
            term_offset: (term_offset - section.terms.len() * TERM_LEN) as u64,
            term_count,
        });
    }

    debug_assert_eq!(term_offset, total_len);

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

fn write_header_prefix(
    bytes: &mut [u8],
    variant: &VariantSpec,
    section_count: usize,
    total_len: u64,
    table_len: usize,
) {
    bytes[0..8].copy_from_slice(&MAGIC);
    write_u16(bytes, 8, FORMAT_VERSION);
    write_u16(bytes, 10, HEADER_LEN as u16);
    write_u32(bytes, 12, ENDIANNESS_MARKER);
    write_u32(bytes, 16, 0);
    write_u16(bytes, 20, variant.theory_id);
    write_u64(bytes, 24, total_len);
    write_u64(bytes, 32, HEADER_LEN as u64);
    write_u64(bytes, 40, table_len as u64);
    write_u32(bytes, 48, section_count as u32);
    // payload_sha256 is filled in after the payload exists.
    write_u64(bytes, 88, 0);
    write_u64(bytes, 96, 0);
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

/// Parsed header of a container.
#[derive(Clone, Debug)]
pub struct HeaderView {
    /// Theory id.
    pub theory_id: u16,
    /// Total file length.
    pub total_len: u64,
    /// Number of sections.
    pub section_count: u32,
    /// Payload digest.
    pub payload_sha256: [u8; 32],
}

/// Parsed section of a container.
#[derive(Clone, Debug)]
pub struct SectionView {
    /// Global body id.
    pub body_id: u16,
    /// Frame id.
    pub frame: u8,
    /// Coordinate system id (1 = XYZ, 2 = LBR).
    pub coordinate_system: u8,
    /// Coordinate component index 1..=3.
    pub coordinate: u8,
    /// Units id.
    pub units: u16,
    /// Time scale id.
    pub time_scale: u8,
    /// Series kind id.
    pub kind: u8,
    /// Term schema.
    pub term_schema: u16,
    /// Time exponent.
    pub alpha: u8,
    /// Term record size.
    pub term_size: u16,
    /// Validity start.
    pub validity_start: f64,
    /// Validity end.
    pub validity_end: f64,
    /// Absolute term offset.
    pub term_offset: u64,
    /// Term block length.
    pub term_len: u64,
    /// Number of terms.
    pub term_count: u64,
}

/// Parsed container view.
#[derive(Clone, Debug)]
pub struct ContainerView {
    /// Header fields.
    pub header: HeaderView,
    /// Sections in file order.
    pub sections: Vec<SectionView>,
}

/// Structurally validates a container and verifies its payload checksum.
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
    let version = read_u16(bytes, 8)?;
    if version != FORMAT_VERSION {
        return Err(format!("unsupported format version {version}"));
    }
    let header_len = read_u16(bytes, 10)? as usize;
    if header_len != HEADER_LEN {
        return Err(format!("header_len is {header_len}, expected {HEADER_LEN}"));
    }
    if read_u32(bytes, 12)? != ENDIANNESS_MARKER {
        return Err("invalid endianness marker".to_string());
    }
    let theory_id = read_u16(bytes, 20)?;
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
    let mut previous_key: Option<(u16, u8, u8)> = None;
    let mut previous_section: Option<SectionView> = None;
    let mut previous_end = terms_start;

    for index in 0..section_count as usize {
        let offset = HEADER_LEN + index * SECTION_LEN;
        let coordinate = match *bytes
            .get(offset + COORDINATE_OFFSET)
            .ok_or_else(|| "truncated section record".to_string())?
        {
            0 => *bytes
                .get(offset + ALTERNATE_COORDINATE_OFFSET)
                .ok_or_else(|| "truncated section record".to_string())?,
            value => value,
        };
        let section = SectionView {
            body_id: read_u16(bytes, offset)?,
            frame: bytes[offset + 2],
            coordinate_system: bytes[offset + COORDINATE_SYSTEM_OFFSET],
            coordinate,
            units: read_u16(bytes, offset + 4)?,
            time_scale: bytes[offset + 6],
            kind: bytes[offset + 7],
            term_schema: read_u16(bytes, offset + 8)?,
            alpha: bytes[offset + 10],
            term_size: read_u16(bytes, offset + 12)?,
            validity_start: read_f64(bytes, offset + 16)?,
            validity_end: read_f64(bytes, offset + 24)?,
            term_offset: read_u64(bytes, offset + 32)?,
            term_len: read_u64(bytes, offset + 40)?,
            term_count: read_u64(bytes, offset + 48)?,
        };

        if section.body_id == 0 {
            return Err(format!("section {index}: body_id is zero"));
        }
        if !(1..=3).contains(&section.frame) {
            return Err(format!("section {index}: unknown frame {}", section.frame));
        }
        if !(1..=3).contains(&section.coordinate_system) {
            return Err(format!(
                "section {index}: coordinate system {} is outside 1..=3",
                section.coordinate_system
            ));
        }
        if !(1..=3).contains(&section.coordinate) {
            return Err(format!(
                "section {index}: coordinate {} is outside 1..=3",
                section.coordinate
            ));
        }
        if !(1..=3).contains(&section.units) {
            return Err(format!("section {index}: unknown units {}", section.units));
        }
        if !(1..=3).contains(&section.time_scale) {
            return Err(format!(
                "section {index}: unknown time scale {}",
                section.time_scale
            ));
        }
        if section.kind != KIND_COSINE {
            return Err(format!(
                "section {index}: unknown series kind {}",
                section.kind
            ));
        }
        if section.term_schema != TERM_SCHEMA {
            return Err(format!(
                "section {index}: unsupported term schema {}",
                section.term_schema
            ));
        }
        if section.term_size != TERM_LEN as u16 {
            return Err(format!(
                "section {index}: term_size is {}, expected {TERM_LEN}",
                section.term_size
            ));
        }
        if section.alpha > 20 {
            return Err(format!(
                "section {index}: alpha {} is too large",
                section.alpha
            ));
        }
        if !section.validity_start.is_finite() || !section.validity_end.is_finite() {
            return Err(format!("section {index}: non-finite validity"));
        }
        if section.validity_start > section.validity_end {
            return Err(format!("section {index}: validity start is after end"));
        }
        if section.term_count == 0 {
            return Err(format!("section {index}: no terms"));
        }
        let expected_term_len = section
            .term_count
            .checked_mul(section.term_size as u64)
            .ok_or_else(|| format!("section {index}: term length overflow"))?;
        if section.term_len != expected_term_len {
            return Err(format!(
                "section {index}: term_len {} does not match term_count * term_size {expected_term_len}",
                section.term_len
            ));
        }
        if section.term_offset % 8 != 0 {
            return Err(format!(
                "section {index}: term_offset {} is not 8-aligned",
                section.term_offset
            ));
        }
        if section.term_offset < terms_start {
            return Err(format!(
                "section {index}: term_offset {} overlaps the section table",
                section.term_offset
            ));
        }
        let section_end = section
            .term_offset
            .checked_add(section.term_len)
            .ok_or_else(|| format!("section {index}: term range overflow"))?;
        if section_end > terms_end {
            return Err(format!(
                "section {index}: term range ends at {section_end}, limit {terms_end}"
            ));
        }
        if section.term_offset < previous_end {
            return Err(format!("section {index}: term ranges overlap"));
        }
        previous_end = section_end;

        let key = (section.body_id, section.coordinate, section.alpha);
        if let Some(previous) = previous_key {
            if key <= previous {
                return Err(format!(
                    "section {index}: key {key:?} is not strictly greater than {previous:?}"
                ));
            }
        }
        if let Some(previous) = &previous_section {
            if previous.body_id == section.body_id {
                let same_metadata = section.frame == previous.frame
                    && section.coordinate_system == previous.coordinate_system
                    && section.units == previous.units
                    && section.time_scale == previous.time_scale
                    && section.kind == previous.kind
                    && section.term_schema == previous.term_schema
                    && section.term_size == previous.term_size
                    && section.validity_start.to_bits() == previous.validity_start.to_bits()
                    && section.validity_end.to_bits() == previous.validity_end.to_bits();
                if !same_metadata {
                    return Err(format!(
                        "section {index}: metadata differs from the previous section of body {}",
                        section.body_id
                    ));
                }
            }
        }
        previous_key = Some(key);
        previous_section = Some(section.clone());
        sections.push(section);
    }

    Ok(ContainerView {
        header: HeaderView {
            theory_id,
            total_len,
            section_count,
            payload_sha256,
        },
        sections,
    })
}

fn read_digest(bytes: &[u8], offset: usize) -> Result<[u8; 32], String> {
    let slice = bytes
        .get(offset..offset + 32)
        .ok_or_else(|| "truncated digest".to_string())?;
    let mut digest = [0u8; 32];
    digest.copy_from_slice(slice);
    Ok(digest)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, String> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| format!("truncated u16 at offset {offset}"))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| format!("truncated u32 at offset {offset}"))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, String> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or_else(|| format!("truncated u64 at offset {offset}"))?;
    let mut array = [0u8; 8];
    array.copy_from_slice(slice);
    Ok(u64::from_le_bytes(array))
}

fn read_f64(bytes: &[u8], offset: usize) -> Result<f64, String> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or_else(|| format!("truncated f64 at offset {offset}"))?;
    let mut array = [0u8; 8];
    array.copy_from_slice(slice);
    Ok(f64::from_le_bytes(array))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_short_input() {
        assert!(parse(&[0u8; 16]).is_err());
    }

    #[test]
    fn rejects_bad_magic() {
        let mut bytes = vec![0u8; HEADER_LEN];
        bytes[0..8].copy_from_slice(b"NOTOCTNT");
        assert!(parse(&bytes).is_err());
    }
}
