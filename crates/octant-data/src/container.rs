//! Parser and validator for the `.octant` container format.
//!
//! The parser is allocation-free and works on an arbitrary byte slice. All
//! multi-byte fields are little-endian and decoded with `from_le_bytes` on
//! unaligned slices, so no pointer casts are required.

use crate::checksum::sha256;
use crate::error::DataError;
use crate::ids::{CoordinateSystem, SeriesKind, TermSchema, TimeScale, Units};

/// Container magic bytes.
pub const MAGIC: [u8; 8] = *b"OCTANT\0\0";

/// Current container format version.
pub const FORMAT_VERSION: u16 = 1;

/// Size of the fixed header in bytes.
pub const HEADER_LEN: usize = 128;

/// Size of one section table record in bytes.
pub const SECTION_LEN: usize = 64;

/// Size of one term record in bytes for schema v1.
pub const TERM_SIZE: usize = 24;

/// Little-endian marker stored in the header.
pub const ENDIANNESS_MARKER: u32 = 0x0102_0304;

/// Offset of the coordinate index inside a section record.
///
/// Writers store the axis index (1 = X/L, 2 = Y/B, 3 = Z/R) in this byte.
pub const COORDINATE_OFFSET: usize = 11;

/// Legacy coordinate index offset accepted by the parser.
///
/// Early containers placed the axis index in this reserved slot. When the
/// primary offset is zero the parser reads this byte instead; if both are zero
/// the section is rejected with [`DataError::BadCoordinate`].
pub const ALTERNATE_COORDINATE_OFFSET: usize = 15;

/// How thoroughly [`Container::parse`] validates the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verify {
    /// Validate all structural invariants but skip the payload digest.
    HeaderOnly,
    /// Validate structure and compare the payload SHA-256 with the header.
    Payload,
}

/// Decoded fixed header of a container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// Container format version.
    pub format_version: u16,
    /// Feature flags (bit 0: metadata present).
    pub flags: u32,
    /// Theory identifier (for example `1` for VSOP87A).
    pub theory_id: u16,
    /// Total file length in bytes.
    pub total_len: u64,
    /// Offset of the section table (always 128).
    pub section_table_offset: u64,
    /// Length of the section table in bytes.
    pub section_table_len: u64,
    /// Number of sections.
    pub section_count: u32,
    /// SHA-256 of `bytes[128..total_len]`.
    pub payload_sha256: [u8; 32],
    /// Offset of optional metadata, or zero.
    pub metadata_offset: u64,
    /// Length of optional metadata, or zero.
    pub metadata_len: u64,
}

impl Header {
    /// Returns whether the container carries a metadata blob.
    #[must_use]
    pub const fn has_metadata(&self) -> bool {
        self.metadata_len != 0
    }
}

/// A decoded section record with its term bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section<'a> {
    /// Global body identifier.
    pub body_id: u16,
    /// Reference frame identifier.
    pub frame: u8,
    /// Coordinate system identifier.
    pub coordinate_system: u8,
    /// Units identifier.
    pub units: u16,
    /// Time scale identifier.
    pub time_scale: u8,
    /// Series kind identifier.
    pub kind: u8,
    /// Term schema identifier.
    pub term_schema: u16,
    /// Power of `T` applied to the whole series.
    pub alpha: u8,
    /// Coordinate index inside the coordinate system (1-based).
    ///
    /// The section record stores it at offset 11; when that byte is zero the
    /// legacy fallback at offset 15 is used. A value of zero in both slots is
    /// rejected with [`DataError::BadCoordinate`].
    pub coordinate: u8,
    /// Size of one term record in bytes.
    pub term_size: u16,
    /// Validity interval start as a Julian date in `time_scale`.
    pub validity_start: f64,
    /// Validity interval end as a Julian date in `time_scale`.
    pub validity_end: f64,
    /// Absolute offset of the first term.
    pub term_offset: u64,
    /// Length of the term block in bytes.
    pub term_len: u64,
    /// Number of term records.
    pub term_count: u64,
    /// Raw term bytes.
    pub terms: &'a [u8],
}

impl<'a> Section<'a> {
    fn decode(bytes: &'a [u8], index: usize) -> Option<Self> {
        let table_offset = index.checked_mul(SECTION_LEN)?.checked_add(HEADER_LEN)?;
        let raw = bytes.get(table_offset..table_offset.checked_add(SECTION_LEN)?)?;

        let body_id = read_u16(raw, 0)?;
        let alpha = *raw.get(10)?;
        let coordinate = match *raw.get(COORDINATE_OFFSET)? {
            0 => *raw.get(ALTERNATE_COORDINATE_OFFSET)?,
            value => value,
        };

        let term_offset = read_u64(raw, 32)?;
        let term_len = read_u64(raw, 40)?;
        let term_count = read_u64(raw, 48)?;
        let start = usize::try_from(term_offset).ok()?;
        let len = usize::try_from(term_len).ok()?;
        let terms = bytes.get(start..start.checked_add(len)?)?;

        Some(Self {
            body_id,
            frame: *raw.get(2)?,
            coordinate_system: *raw.get(3)?,
            units: read_u16(raw, 4)?,
            time_scale: *raw.get(6)?,
            kind: *raw.get(7)?,
            term_schema: read_u16(raw, 8)?,
            alpha,
            coordinate,
            term_size: read_u16(raw, 12)?,
            validity_start: read_f64(raw, 16)?,
            validity_end: read_f64(raw, 24)?,
            term_offset,
            term_len,
            term_count,
            terms,
        })
    }
}

/// Iterator over the sections of a container.
#[derive(Clone, Copy, Debug)]
pub struct Sections<'a> {
    bytes: &'a [u8],
    count: usize,
    index: usize,
}

impl<'a> Iterator for Sections<'a> {
    type Item = Section<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.index >= self.count {
            return None;
        }
        let section = Section::decode(self.bytes, self.index)?;
        self.index += 1;
        Some(section)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.count.saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for Sections<'_> {}

/// A validated view over a `.octant` byte slice.
#[derive(Clone, Copy, Debug)]
pub struct Container<'a> {
    bytes: &'a [u8],
    header: Header,
}

impl<'a> Container<'a> {
    /// Parses and validates a container.
    ///
    /// # Errors
    ///
    /// Returns a [`DataError`] for any structural problem. With
    /// [`Verify::Payload`] the payload SHA-256 is checked as well; the check
    /// can be skipped with [`Verify::HeaderOnly`] when the caller verifies the
    /// whole file by other means.
    pub fn parse(bytes: &'a [u8], verify: Verify) -> Result<Self, DataError> {
        let header = Header::parse(bytes)?;
        let container = Self { bytes, header };
        container.validate_sections()?;

        if verify == Verify::Payload {
            let payload = bytes.get(HEADER_LEN..).ok_or(DataError::InvalidHeader)?;
            let actual = sha256(payload);
            if actual != header.payload_sha256 {
                return Err(DataError::ChecksumMismatch {
                    expected: header.payload_sha256,
                    actual,
                });
            }
        }

        Ok(container)
    }

    /// Returns the decoded header.
    #[must_use]
    pub const fn header(&self) -> &Header {
        &self.header
    }

    /// Returns the original byte slice.
    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the number of sections.
    #[must_use]
    pub fn section_count(&self) -> usize {
        self.header.section_count as usize
    }

    /// Returns the section at `index`.
    #[must_use]
    pub fn section(&self, index: usize) -> Option<Section<'a>> {
        if index >= self.section_count() {
            return None;
        }
        Section::decode(self.bytes, index)
    }

    /// Iterates over all sections in table order.
    #[must_use]
    pub fn sections(&self) -> Sections<'a> {
        Sections {
            bytes: self.bytes,
            count: self.section_count(),
            index: 0,
        }
    }

    /// Iterates over the contiguous run of sections belonging to `body_id`.
    ///
    /// The lookup is a binary search over the sorted section table, so it costs
    /// `O(log n + k)` for `k` sections of the body. The returned iterator is
    /// empty when the body is absent.
    #[must_use]
    pub fn sections_for_body(&self, body_id: u16) -> Sections<'a> {
        let start = self.lower_bound_body(body_id);
        let end = self.upper_bound_body(body_id);
        Sections {
            bytes: self.bytes,
            count: end,
            index: start,
        }
    }

    fn raw_body_id(&self, index: usize) -> Option<u16> {
        let offset = index.checked_mul(SECTION_LEN)?.checked_add(HEADER_LEN)?;
        let raw = self.bytes.get(offset..offset.checked_add(SECTION_LEN)?)?;
        read_u16(raw, 0)
    }

    fn lower_bound_body(&self, body_id: u16) -> usize {
        let mut low = 0;
        let mut high = self.section_count();
        while low < high {
            let middle = low + (high - low) / 2;
            match self.raw_body_id(middle) {
                Some(found) if found < body_id => low = middle + 1,
                _ => high = middle,
            }
        }
        low
    }

    fn upper_bound_body(&self, body_id: u16) -> usize {
        let mut low = 0;
        let mut high = self.section_count();
        while low < high {
            let middle = low + (high - low) / 2;
            match self.raw_body_id(middle) {
                Some(found) if found <= body_id => low = middle + 1,
                _ => high = middle,
            }
        }
        low
    }

    /// Finds a section by body, coordinate index and power of `T`.
    #[must_use]
    pub fn find(&self, body_id: u16, coordinate: u8, alpha: u8) -> Option<Section<'a>> {
        self.sections()
            .find(|s| s.body_id == body_id && s.coordinate == coordinate && s.alpha == alpha)
    }

    /// Returns whether any section belongs to `body_id`.
    #[must_use]
    pub fn has_body(&self, body_id: u16) -> bool {
        self.sections_for_body(body_id).next().is_some()
    }

    /// Returns the validity interval of `body_id`, if present.
    #[must_use]
    pub fn body_validity(&self, body_id: u16) -> Option<(f64, f64)> {
        self.sections_for_body(body_id)
            .next()
            .map(|s| (s.validity_start, s.validity_end))
    }

    /// Returns the optional metadata blob.
    #[must_use]
    pub fn metadata(&self) -> Option<&'a [u8]> {
        if self.header.metadata_len == 0 {
            return None;
        }
        let start = usize::try_from(self.header.metadata_offset).ok()?;
        let len = usize::try_from(self.header.metadata_len).ok()?;
        self.bytes.get(start..start.checked_add(len)?)
    }

    fn validate_sections(&self) -> Result<(), DataError> {
        let terms_start = u64::try_from(
            HEADER_LEN
                .checked_add(
                    usize::try_from(self.header.section_table_len)
                        .map_err(|_| DataError::InvalidHeader)?,
                )
                .ok_or(DataError::InvalidHeader)?,
        )
        .map_err(|_| DataError::InvalidHeader)?;

        let terms_end = if self.header.metadata_len == 0 {
            self.header.total_len
        } else {
            self.header.metadata_offset
        };

        if terms_start > terms_end {
            return Err(DataError::SectionOverlap);
        }

        let mut previous: Option<Section<'a>> = None;
        let mut previous_term_end = terms_start;

        for index in 0..self.section_count() {
            let section = self.section(index).ok_or(DataError::InvalidSection)?;

            if section.body_id == 0 {
                return Err(DataError::InvalidSection);
            }

            let coordinate_system = CoordinateSystem::from_id(section.coordinate_system).ok_or(
                DataError::UnsupportedCoordinateSystem {
                    found: section.coordinate_system,
                },
            )?;
            if crate::ids::frame_from_id(section.frame).is_none() {
                return Err(DataError::UnsupportedFrame {
                    found: section.frame,
                });
            }
            Units::from_id(section.units).ok_or(DataError::UnsupportedUnits {
                found: section.units,
            })?;
            TimeScale::from_id(section.time_scale).ok_or(DataError::UnsupportedTimeScale {
                found: section.time_scale,
            })?;
            SeriesKind::from_id(section.kind).ok_or(DataError::UnsupportedSeriesKind {
                found: section.kind,
            })?;
            if TermSchema::from_id(section.term_schema).is_none() {
                return Err(DataError::UnsupportedTermSchema {
                    found: section.term_schema,
                });
            }
            if usize::from(section.term_size) != TERM_SIZE {
                return Err(DataError::UnsupportedTermSize {
                    found: section.term_size,
                });
            }
            if section.alpha > 20 {
                return Err(DataError::InvalidSection);
            }
            if section.coordinate == 0 || section.coordinate > coordinate_system.dimensions() {
                return Err(DataError::BadCoordinate {
                    found: section.coordinate,
                });
            }
            if !section.validity_start.is_finite()
                || !section.validity_end.is_finite()
                || section.validity_start > section.validity_end
            {
                return Err(DataError::InvalidSection);
            }
            if section.term_count == 0 || section.term_len == 0 {
                return Err(DataError::InvalidSection);
            }
            let expected_len = section
                .term_count
                .checked_mul(TERM_SIZE as u64)
                .ok_or(DataError::InvalidSection)?;
            if expected_len != section.term_len {
                return Err(DataError::InvalidSection);
            }
            if section.term_offset % 8 != 0 {
                return Err(DataError::Unaligned);
            }
            if section.term_offset < terms_start {
                return Err(DataError::InvalidSection);
            }
            let section_term_end = section
                .term_offset
                .checked_add(section.term_len)
                .ok_or(DataError::InvalidSection)?;
            if section_term_end > terms_end {
                return Err(DataError::InvalidSection);
            }
            if section.term_offset < previous_term_end {
                return Err(DataError::SectionOverlap);
            }

            if let Some(previous) = previous {
                if section.body_id < previous.body_id {
                    return Err(DataError::InvalidIndex);
                }
                if section.body_id == previous.body_id {
                    if (section.coordinate, section.alpha) <= (previous.coordinate, previous.alpha)
                    {
                        return Err(DataError::InvalidIndex);
                    }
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
                        return Err(DataError::InconsistentValidity {
                            body_id: section.body_id,
                        });
                    }
                }
            }

            for term in section.terms.chunks_exact(TERM_SIZE) {
                let a = read_f64(term, 0).ok_or(DataError::InvalidSection)?;
                let b = read_f64(term, 8).ok_or(DataError::InvalidSection)?;
                let c = read_f64(term, 16).ok_or(DataError::InvalidSection)?;
                if !a.is_finite() || !b.is_finite() || !c.is_finite() {
                    return Err(DataError::NonFiniteTerm {
                        body_id: section.body_id,
                        coordinate: section.coordinate,
                        alpha: section.alpha,
                    });
                }
            }

            previous_term_end = section_term_end;
            previous = Some(section);
        }

        Ok(())
    }
}

impl Header {
    fn parse(bytes: &[u8]) -> Result<Self, DataError> {
        if bytes.len() < HEADER_LEN {
            return Err(DataError::Truncated {
                needed: HEADER_LEN,
                available: bytes.len(),
            });
        }

        if bytes.get(..MAGIC.len()) != Some(MAGIC.as_slice()) {
            return Err(DataError::InvalidMagic);
        }

        let format_version = read_u16(bytes, 8).ok_or(DataError::InvalidHeader)?;
        if format_version != FORMAT_VERSION {
            return Err(DataError::UnsupportedVersion {
                found: format_version,
                supported: FORMAT_VERSION,
            });
        }

        if read_u16(bytes, 10) != Some(HEADER_LEN as u16) {
            return Err(DataError::InvalidHeader);
        }
        if read_u32(bytes, 12) != Some(ENDIANNESS_MARKER) {
            return Err(DataError::UnsupportedEndianness);
        }

        let flags = read_u32(bytes, 16).ok_or(DataError::InvalidHeader)?;
        if flags & !1 != 0 {
            return Err(DataError::InvalidHeader);
        }

        let theory_id = read_u16(bytes, 20).ok_or(DataError::InvalidHeader)?;
        if theory_id == 0 || read_u16(bytes, 22) != Some(0) {
            return Err(DataError::InvalidHeader);
        }

        let total_len = read_u64(bytes, 24).ok_or(DataError::InvalidHeader)?;
        if total_len != bytes.len() as u64 {
            return if total_len > bytes.len() as u64 {
                Err(DataError::Truncated {
                    needed: match usize::try_from(total_len) {
                        Ok(value) => value,
                        Err(_) => usize::MAX,
                    },
                    available: bytes.len(),
                })
            } else {
                Err(DataError::InvalidHeader)
            };
        }
        if total_len % 8 != 0 {
            return Err(DataError::Unaligned);
        }

        let section_table_offset = read_u64(bytes, 32).ok_or(DataError::InvalidHeader)?;
        if section_table_offset != HEADER_LEN as u64 {
            return Err(DataError::InvalidHeader);
        }

        let section_count = read_u32(bytes, 48).ok_or(DataError::InvalidHeader)?;
        if section_count == 0 || read_u32(bytes, 52) != Some(0) {
            return Err(DataError::InvalidHeader);
        }

        let section_table_len = read_u64(bytes, 40).ok_or(DataError::InvalidHeader)?;
        let expected_table_len = u64::from(section_count)
            .checked_mul(SECTION_LEN as u64)
            .ok_or(DataError::InvalidHeader)?;
        if section_table_len != expected_table_len {
            return Err(DataError::InvalidHeader);
        }

        let table_end = (HEADER_LEN as u64)
            .checked_add(section_table_len)
            .ok_or(DataError::InvalidHeader)?;
        if table_end > total_len {
            return Err(DataError::Truncated {
                needed: match usize::try_from(table_end) {
                    Ok(value) => value,
                    Err(_) => usize::MAX,
                },
                available: bytes.len(),
            });
        }

        let mut payload_sha256 = [0_u8; 32];
        payload_sha256.copy_from_slice(bytes.get(56..88).ok_or(DataError::InvalidHeader)?);

        let metadata_offset = read_u64(bytes, 88).ok_or(DataError::InvalidHeader)?;
        let metadata_len = read_u64(bytes, 96).ok_or(DataError::InvalidHeader)?;
        if read_u64(bytes, 104) != Some(0)
            || read_u64(bytes, 112) != Some(0)
            || read_u64(bytes, 120) != Some(0)
        {
            return Err(DataError::InvalidHeader);
        }
        if (metadata_offset == 0) != (metadata_len == 0) {
            return Err(DataError::InvalidHeader);
        }
        if (flags & 1 == 1) != (metadata_len != 0) {
            return Err(DataError::InvalidHeader);
        }
        if metadata_len != 0 {
            if metadata_offset % 8 != 0 {
                return Err(DataError::Unaligned);
            }
            if metadata_offset < table_end {
                return Err(DataError::SectionOverlap);
            }
            let metadata_end = metadata_offset
                .checked_add(metadata_len)
                .ok_or(DataError::InvalidHeader)?;
            if metadata_end > total_len {
                return Err(DataError::InvalidHeader);
            }
            let padding = total_len - metadata_end;
            if padding >= 8 {
                return Err(DataError::InvalidHeader);
            }
            if bytes
                .get(metadata_end as usize..)
                .ok_or(DataError::InvalidHeader)?
                .iter()
                .any(|byte| *byte != 0)
            {
                return Err(DataError::InvalidHeader);
            }
        }

        Ok(Self {
            format_version,
            flags,
            theory_id,
            total_len,
            section_table_offset,
            section_table_len,
            section_count,
            payload_sha256,
            metadata_offset,
            metadata_len,
        })
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let raw: [u8; 2] = bytes.get(offset..offset.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_le_bytes(raw))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let raw: [u8; 4] = bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(raw))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    let raw: [u8; 8] = bytes.get(offset..offset.checked_add(8)?)?.try_into().ok()?;
    Some(u64::from_le_bytes(raw))
}

fn read_f64(bytes: &[u8], offset: usize) -> Option<f64> {
    let raw: [u8; 8] = bytes.get(offset..offset.checked_add(8)?)?.try_into().ok()?;
    Some(f64::from_le_bytes(raw))
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    #[derive(Clone, Copy)]
    struct TestSection {
        body: u16,
        coordinate: u8,
        alpha: u8,
        validity: (f64, f64),
        terms: &'static [(f64, f64, f64)],
    }

    const VALID: (f64, f64) = (2_400_000.0, 2_500_000.0);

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

    fn align8(value: usize) -> usize {
        (value + 7) & !7
    }

    fn build_with(theory: u16, sections: &[TestSection], metadata: &[u8]) -> Vec<u8> {
        let table_len = SECTION_LEN * sections.len();
        let terms_start = HEADER_LEN + table_len;
        let terms_len: usize = sections.iter().map(|s| s.terms.len() * TERM_SIZE).sum();
        let terms_end = terms_start + terms_len;
        let (metadata_offset, metadata_len, total_len) = if metadata.is_empty() {
            (0, 0, terms_end)
        } else {
            let offset = align8(terms_end);
            (offset, metadata.len(), align8(offset + metadata.len()))
        };

        let mut bytes = vec![0_u8; total_len];
        bytes[..8].copy_from_slice(&MAGIC);
        write_u16(&mut bytes, 8, FORMAT_VERSION);
        write_u16(&mut bytes, 10, HEADER_LEN as u16);
        write_u32(&mut bytes, 12, ENDIANNESS_MARKER);
        write_u32(&mut bytes, 16, u32::from(!metadata.is_empty()));
        write_u16(&mut bytes, 20, theory);
        write_u64(&mut bytes, 24, total_len as u64);
        write_u64(&mut bytes, 32, HEADER_LEN as u64);
        write_u64(&mut bytes, 40, table_len as u64);
        write_u32(&mut bytes, 48, sections.len() as u32);

        let mut term_cursor = terms_start;
        for (index, section) in sections.iter().enumerate() {
            let base = HEADER_LEN + index * SECTION_LEN;
            write_u16(&mut bytes, base, section.body);
            bytes[base + 2] = 1;
            bytes[base + 3] = 1;
            write_u16(&mut bytes, base + 4, 1);
            bytes[base + 6] = 1;
            bytes[base + 7] = 1;
            write_u16(&mut bytes, base + 8, 1);
            bytes[base + 10] = section.alpha;
            bytes[base + 11] = section.coordinate;
            write_u16(&mut bytes, base + 12, TERM_SIZE as u16);
            write_f64(&mut bytes, base + 16, section.validity.0);
            write_f64(&mut bytes, base + 24, section.validity.1);
            write_u64(&mut bytes, base + 32, term_cursor as u64);
            write_u64(
                &mut bytes,
                base + 40,
                (section.terms.len() * TERM_SIZE) as u64,
            );
            write_u64(&mut bytes, base + 48, section.terms.len() as u64);
            for term in section.terms {
                write_f64(&mut bytes, term_cursor, term.0);
                write_f64(&mut bytes, term_cursor + 8, term.1);
                write_f64(&mut bytes, term_cursor + 16, term.2);
                term_cursor += TERM_SIZE;
            }
        }

        if !metadata.is_empty() {
            write_u64(&mut bytes, 88, metadata_offset as u64);
            write_u64(&mut bytes, 96, metadata_len as u64);
            bytes[metadata_offset..metadata_offset + metadata.len()].copy_from_slice(metadata);
            write_u32(&mut bytes, 16, 1);
        }

        let digest = sha256(&bytes[HEADER_LEN..]);
        bytes[56..88].copy_from_slice(&digest);
        bytes
    }

    fn build(theory: u16, sections: &[TestSection]) -> Vec<u8> {
        build_with(theory, sections, &[])
    }

    fn one_section() -> TestSection {
        TestSection {
            body: 1,
            coordinate: 1,
            alpha: 0,
            validity: VALID,
            terms: &[(1.0, 0.0, 0.0)],
        }
    }

    #[test]
    fn parses_minimal_container() {
        let bytes = build(1, &[one_section()]);
        let container = Container::parse(&bytes, Verify::Payload).expect("valid container");
        assert_eq!(container.header().format_version, FORMAT_VERSION);
        assert_eq!(container.header().theory_id, 1);
        assert_eq!(container.section_count(), 1);

        let section = container.section(0).expect("section");
        assert_eq!(section.body_id, 1);
        assert_eq!(section.coordinate, 1);
        assert_eq!(section.alpha, 0);
        assert_eq!(section.term_count, 1);
        assert_eq!(section.terms.len(), TERM_SIZE);
        assert_eq!(container.metadata(), None);
        assert!(container.has_body(1));
        assert!(!container.has_body(2));
        assert_eq!(container.body_validity(1), Some(VALID));
        assert!(container.find(1, 1, 0).is_some());
        assert!(container.find(1, 1, 1).is_none());
        assert_eq!(container.sections_for_body(1).count(), 1);
        assert_eq!(container.sections_for_body(9).count(), 0);
    }

    #[test]
    fn parses_metadata() {
        let bytes = build_with(1, &[one_section()], b"hello");
        let container = Container::parse(&bytes, Verify::Payload).expect("valid container");
        assert!(container.header().has_metadata());
        assert_eq!(container.metadata(), Some(b"hello".as_slice()));
    }

    #[test]
    fn header_only_skips_checksum() {
        let mut bytes = build(1, &[one_section()]);
        bytes[56] ^= 0xff;
        assert!(Container::parse(&bytes, Verify::Payload).is_err());
        assert!(Container::parse(&bytes, Verify::HeaderOnly).is_ok());
    }

    #[test]
    fn detects_checksum_mismatch() {
        let mut bytes = build(1, &[one_section()]);
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        let error = Container::parse(&bytes, Verify::Payload).expect_err("checksum must fail");
        assert!(matches!(error, DataError::ChecksumMismatch { .. }));
    }

    #[test]
    fn detects_short_header() {
        let error = Container::parse(&[0_u8; 32], Verify::HeaderOnly).expect_err("short");
        assert!(matches!(error, DataError::Truncated { .. }));
    }

    #[test]
    fn detects_bad_magic_version_endianness() {
        let mut bytes = build(1, &[one_section()]);
        bytes[0] = b'X';
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidMagic)
        ));

        let mut bytes = build(1, &[one_section()]);
        write_u16(&mut bytes, 8, 99);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::UnsupportedVersion { .. })
        ));

        let mut bytes = build(1, &[one_section()]);
        write_u32(&mut bytes, 12, 0x0403_0201);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::UnsupportedEndianness)
        ));
    }

    #[test]
    fn detects_bad_header_lengths() {
        let mut bytes = build(1, &[one_section()]);
        write_u16(&mut bytes, 10, 64);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidHeader)
        ));

        let mut bytes = build(1, &[one_section()]);
        write_u64(&mut bytes, 40, 65);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidHeader)
        ));

        let mut bytes = build(1, &[one_section()]);
        write_u32(&mut bytes, 48, 0);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidHeader)
        ));
    }

    #[test]
    fn detects_total_length_mismatch() {
        let mut bytes = build(1, &[one_section()]);
        let extended = bytes.len() as u64 + 16;
        write_u64(&mut bytes, 24, extended);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::Truncated { .. })
        ));

        let mut bytes = build(1, &[one_section()]);
        let shortened = bytes.len() as u64 - 8;
        write_u64(&mut bytes, 24, shortened);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidHeader)
        ));
    }

    #[test]
    fn detects_bad_section_metadata() {
        for offset in [2_usize, 3, 6, 7] {
            let mut bytes = build(1, &[one_section()]);
            bytes[HEADER_LEN + offset] = 99;
            assert!(Container::parse(&bytes, Verify::HeaderOnly).is_err());
        }
        let mut bytes = build(1, &[one_section()]);
        write_u16(&mut bytes, HEADER_LEN + 4, 99);
        assert!(Container::parse(&bytes, Verify::HeaderOnly).is_err());
        let mut bytes = build(1, &[one_section()]);
        write_u16(&mut bytes, HEADER_LEN + 8, 2);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::UnsupportedTermSchema { .. })
        ));
        let mut bytes = build(1, &[one_section()]);
        write_u16(&mut bytes, HEADER_LEN + 12, 32);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::UnsupportedTermSize { .. })
        ));
    }

    #[test]
    fn detects_bad_alpha_and_coordinate() {
        let mut bytes = build(1, &[one_section()]);
        bytes[HEADER_LEN + 10] = 21;
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidSection)
        ));

        let mut bytes = build(1, &[one_section()]);
        bytes[HEADER_LEN + 11] = 0;
        bytes[HEADER_LEN + 15] = 0;
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::BadCoordinate { found: 0 })
        ));

        let mut bytes = build(1, &[one_section()]);
        bytes[HEADER_LEN + 11] = 4;
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::BadCoordinate { found: 4 })
        ));
    }

    #[test]
    fn rejects_missing_coordinate_in_every_section() {
        let mut sections = Vec::new();
        for coordinate in 1_u8..=3 {
            sections.push(TestSection {
                body: 1,
                coordinate,
                alpha: 0,
                validity: VALID,
                terms: &[(1.0, 0.0, 0.0)],
            });
        }
        let mut bytes = build(1, &sections);
        for index in 0..sections.len() {
            bytes[HEADER_LEN + index * SECTION_LEN + 11] = 0;
            bytes[HEADER_LEN + index * SECTION_LEN + 15] = 0;
        }
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::BadCoordinate { found: 0 })
        ));
    }

    #[test]
    fn accepts_coordinate_in_alternate_slot() {
        let mut bytes = build(1, &[one_section()]);
        bytes[HEADER_LEN + 11] = 0;
        bytes[HEADER_LEN + 15] = 1;
        let container = Container::parse(&bytes, Verify::HeaderOnly).expect("alternate slot");
        assert_eq!(container.section(0).expect("section").coordinate, 1);
    }

    #[test]
    fn detects_invalid_validity() {
        let mut section = one_section();
        section.validity = (f64::NAN, 2_500_000.0);
        let bytes = build(1, &[section]);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidSection)
        ));

        let mut section = one_section();
        section.validity = (2_500_000.0, 2_400_000.0);
        let bytes = build(1, &[section]);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidSection)
        ));
    }

    #[test]
    fn detects_term_length_mismatch() {
        let mut bytes = build(1, &[one_section()]);
        write_u64(&mut bytes, HEADER_LEN + 40, TERM_SIZE as u64 + 8);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidSection)
        ));
    }

    #[test]
    fn detects_unaligned_term_offset() {
        let first = one_section();
        let second = TestSection {
            body: 1,
            coordinate: 1,
            alpha: 1,
            validity: VALID,
            terms: &[(1.0, 0.0, 0.0)],
        };
        let mut bytes = build(1, &[first, second]);
        let terms_start = HEADER_LEN + 2 * SECTION_LEN;
        let unaligned = (terms_start + 1) as u64;
        write_u64(&mut bytes, HEADER_LEN + 32, unaligned);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::Unaligned)
        ));
    }

    #[test]
    fn detects_overlap_and_unsorted_sections() {
        let first = TestSection {
            body: 1,
            coordinate: 1,
            alpha: 0,
            validity: VALID,
            terms: &[(1.0, 0.0, 0.0)],
        };
        let second = TestSection {
            body: 1,
            coordinate: 1,
            alpha: 1,
            validity: VALID,
            terms: &[(1.0, 0.0, 0.0)],
        };

        let bytes = build(1, &[second, first]);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidIndex)
        ));

        let bytes = build(1, &[first, first]);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidIndex)
        ));

        let mut bytes = build(1, &[first, second]);
        let second_offset = HEADER_LEN + SECTION_LEN + 32;
        write_u64(&mut bytes, second_offset, (header_table_end()) as u64);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::SectionOverlap)
        ));
    }

    fn header_table_end() -> usize {
        HEADER_LEN + 2 * SECTION_LEN
    }

    #[test]
    fn detects_inconsistent_body_metadata() {
        let first = TestSection {
            body: 1,
            coordinate: 1,
            alpha: 0,
            validity: VALID,
            terms: &[(1.0, 0.0, 0.0)],
        };
        let second = TestSection {
            body: 1,
            coordinate: 2,
            alpha: 0,
            validity: (2_300_000.0, 2_600_000.0),
            terms: &[(1.0, 0.0, 0.0)],
        };
        let bytes = build(1, &[first, second]);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InconsistentValidity { body_id: 1 })
        ));
    }

    #[test]
    fn detects_non_finite_term() {
        let section = TestSection {
            body: 1,
            coordinate: 1,
            alpha: 0,
            validity: VALID,
            terms: &[(f64::INFINITY, 0.0, 0.0)],
        };
        let bytes = build(1, &[section]);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::NonFiniteTerm { .. })
        ));
    }

    #[test]
    fn detects_metadata_bounds() {
        let mut bytes = build(1, &[one_section()]);
        write_u64(&mut bytes, 88, 128);
        write_u64(&mut bytes, 96, 8);
        write_u32(&mut bytes, 16, 1);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::SectionOverlap) | Err(DataError::InvalidHeader)
        ));
    }

    #[test]
    fn accepts_any_section_order_within_body() {
        let sections = [
            TestSection {
                body: 1,
                coordinate: 1,
                alpha: 0,
                validity: VALID,
                terms: &[(1.0, 0.0, 0.0)],
            },
            TestSection {
                body: 1,
                coordinate: 2,
                alpha: 0,
                validity: VALID,
                terms: &[(2.0, 0.0, 0.0)],
            },
            TestSection {
                body: 1,
                coordinate: 3,
                alpha: 0,
                validity: VALID,
                terms: &[(3.0, 0.0, 0.0)],
            },
        ];
        let bytes = build(1, &sections);
        let container = Container::parse(&bytes, Verify::Payload).expect("valid");
        assert_eq!(container.section_count(), 3);
        assert_eq!(
            container
                .sections()
                .map(|s| s.coordinate)
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
    }

    #[test]
    fn prefixes_never_panic() {
        let bytes = build(1, &[one_section()]);
        for end in 0..=bytes.len() {
            let _ = Container::parse(&bytes[..end], Verify::Payload);
        }
    }

    #[test]
    fn random_bytes_never_panic() {
        let mut state = 0x1234_5678_9abc_def0_u64;
        for length in [0_usize, 1, 7, 63, 127, 128, 129, 256, 1024] {
            let mut bytes = vec![0_u8; length];
            for byte in &mut bytes {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                *byte = state as u8;
            }
            let _ = Container::parse(&bytes, Verify::Payload);
        }
    }
}
