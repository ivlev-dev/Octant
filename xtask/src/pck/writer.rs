//! Deterministic `OCTAUX1` + `OCTPCK1` writer and atomic v6 container output.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::container4::{self, SectionHeaderV4};
use crate::pck::check;
use crate::pck::error::PckConvertError;
use crate::pck::{
    CanonicalSegment, MAX_ABS_EPOCH_ET, MAX_PCK_DEGREE, MAX_PCK_SEGMENTS, MAX_RECORDS_PER_BANK,
    align_up, align64,
};
use crate::sha256;

/// `OCTAUX1` bank magic.
pub const AUX_MAGIC: [u8; 8] = *b"OCTAUX1\0";
/// `OCTAUX1` bank version.
pub const AUX_BANK_VERSION: u16 = 1;
/// `OCTAUX1` header length.
pub const AUX_HEADER_LEN: usize = 128;
/// v6 `bank_kind` for auxiliary tables.
pub const BANK_KIND_AUX_TABLE: u16 = 4;
/// `aux_kind` for PCK orientation banks.
pub const AUX_KIND_PCK: u16 = 3;
/// Supported PCK payload schema.
pub const AUX_SCHEMA_PCK: u16 = 1;
/// Canonical service id for the PCK orientation bank.
pub const SERVICE_ID_PCK: u32 = 4;
/// `section.bank_mode` for PCK orientation (`== aux_kind`).
pub const BANK_MODE_PCK: u16 = 3;
/// `OCTPCK1` payload magic.
pub const PCK_MAGIC: [u8; 8] = *b"OCTPCK1\0";
/// `OCTPCK1` header length.
pub const PCK_HEADER_LEN: usize = 128;
/// `OCTPCK1` payload version.
pub const PCK_PAYLOAD_VERSION: u16 = 1;
/// Descriptor length in bytes.
pub const DESCRIPTOR_LEN: u64 = 64;
/// Representation: Chebyshev Euler angles.
pub const REPRESENTATION_CHEB_EULER: u16 = 1;
/// Angle convention: SPICE 3-1-3 `R = Rz(psi) Rx(theta) Rz(phi)`.
pub const ANGLE_CONVENTION_SPICE_313: u16 = 1;
/// Time scale: TDB seconds past J2000.
pub const TIME_SCALE_TDB: u16 = 1;
/// Angle unit: radians.
pub const ANGLE_UNIT_RADIAN: u16 = 1;
/// Base frame scheme: NAIF.
pub const BASE_FRAME_SCHEME_NAIF: u8 = 1;
/// Maximum metadata size accepted by v6.
pub const MAX_METADATA_BYTES: usize = 1024 * 1024;

/// Layout and descriptive information of one written PCK segment.
#[derive(Clone, Debug, PartialEq)]
pub struct BuiltSegment {
    /// NAIF body id.
    pub body_id: i32,
    /// NAIF frame class id.
    pub frame_class_id: i32,
    /// NAIF base frame id.
    pub base_frame_id: i32,
    /// Segment start ET.
    pub start_et: f64,
    /// Segment end ET.
    pub end_et: f64,
    /// Record interval ET.
    pub interval_et: f64,
    /// Number of records.
    pub record_count: u32,
    /// Canonical storage degree.
    pub degree: u16,
    /// Source degree.
    pub source_degree: u16,
    /// Source PCK type.
    pub pck_type: i32,
    /// Absolute byte offset from payload start.
    pub records_off: u64,
    /// Byte length of the records block.
    pub edges_len: u64,
    /// Segment name from DAF (metadata only).
    pub name: String,
}

/// Result of building one `OCTAUX1` PCK bank.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct BankBuild {
    /// Complete `OCTAUX1` bank bytes (64-byte aligned length).
    pub bank: Vec<u8>,
    /// Bank length (`== section.term_len`).
    pub bank_len: u64,
    /// Total number of records (`row_count == total_records`).
    pub row_count: u32,
    /// Number of segments.
    pub segment_count: u32,
    /// Overall coverage start ET.
    pub coverage_start_et: f64,
    /// Overall coverage end ET.
    pub coverage_end_et: f64,
    /// PCK payload data offset inside the bank (always 128).
    pub data_off: u64,
    /// Exact PCK payload length.
    pub data_len: u64,
    /// Descriptor block offset inside the payload.
    pub descriptors_off: u64,
    /// Descriptor block length.
    pub descriptors_len: u64,
    /// Records block offset inside the payload.
    pub records_off: u64,
    /// Records block length.
    pub records_len: u64,
    /// Per-segment descriptors/layout.
    pub segments: Vec<BuiltSegment>,
}

/// Result of building a complete v6 `.octant` container.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct ContainerBuild {
    /// Complete container bytes.
    pub bytes: Vec<u8>,
    /// SHA-256 of the complete file.
    pub file_sha256: [u8; 32],
    /// Root SHA-256 over the chunk digests.
    pub payload_sha256: [u8; 32],
    /// Absolute bank offset.
    pub bank_offset: u64,
    /// Metadata offset (0 when absent).
    pub metadata_offset: u64,
    /// Metadata length.
    pub metadata_len: u64,
    /// Total file length.
    pub total_len: u64,
}

impl ContainerBuild {
    /// Lowercase hex digest of the whole container.
    #[must_use]
    pub fn file_hash_hex(&self) -> String {
        sha256::to_hex(&self.file_sha256)
    }
}

fn write_u8_checked(bytes: &mut [u8], offset: usize, value: u8) -> Result<(), PckConvertError> {
    bytes
        .get_mut(offset)
        .map(|slot| *slot = value)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "internal buffer bounds error".to_string(),
        })
}

fn write_u16_checked(bytes: &mut [u8], offset: usize, value: u16) -> Result<(), PckConvertError> {
    let end = offset
        .checked_add(2)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "internal offset overflow".to_string(),
        })?;
    let slice = bytes
        .get_mut(offset..end)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "internal buffer bounds error".to_string(),
        })?;
    slice.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

fn write_u32_checked(bytes: &mut [u8], offset: usize, value: u32) -> Result<(), PckConvertError> {
    let end = offset
        .checked_add(4)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "internal offset overflow".to_string(),
        })?;
    let slice = bytes
        .get_mut(offset..end)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "internal buffer bounds error".to_string(),
        })?;
    slice.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

fn write_i32_checked(bytes: &mut [u8], offset: usize, value: i32) -> Result<(), PckConvertError> {
    write_u32_checked(bytes, offset, value as u32)
}

fn write_u64_checked(bytes: &mut [u8], offset: usize, value: u64) -> Result<(), PckConvertError> {
    let end = offset
        .checked_add(8)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "internal offset overflow".to_string(),
        })?;
    let slice = bytes
        .get_mut(offset..end)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "internal buffer bounds error".to_string(),
        })?;
    slice.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

fn write_f64_checked(bytes: &mut [u8], offset: usize, value: f64) -> Result<(), PckConvertError> {
    if !value.is_finite() {
        return Err(PckConvertError::NonFiniteValue {
            where_: "container write".to_string(),
        });
    }
    let end = offset
        .checked_add(8)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "internal offset overflow".to_string(),
        })?;
    let slice = bytes
        .get_mut(offset..end)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "internal buffer bounds error".to_string(),
        })?;
    slice.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

fn end_tolerance(start: f64, end: f64, interval: f64, count: u32) -> f64 {
    let span = interval * f64::from(count);
    16.0 * f64::EPSILON * start.abs().max(end.abs()).max(span.abs()).max(1.0)
}

fn validate_segment(
    index: usize,
    segment: &CanonicalSegment,
    body_id: i32,
) -> Result<(), PckConvertError> {
    if body_id == 0 {
        return Err(PckConvertError::BodyRequired);
    }
    if segment.frame_class_id == 0 {
        return Err(PckConvertError::InvalidSegment {
            segment: index,
            reason: "frame_class_id is zero",
        });
    }
    if segment.base_frame_id != 1 {
        return Err(PckConvertError::UnsupportedBaseFrame {
            found: segment.base_frame_id,
        });
    }
    if segment.degree > MAX_PCK_DEGREE {
        return Err(PckConvertError::DegreeOutOfRange {
            segment: index,
            degree: u64::from(segment.degree),
        });
    }
    if segment.record_count == 0 {
        return Err(PckConvertError::ZeroRecords { segment: index });
    }
    if segment.record_count > MAX_RECORDS_PER_BANK {
        return Err(PckConvertError::TooManyRecords {
            segment: index,
            found: u64::from(segment.record_count),
        });
    }
    if !segment.start_et.is_finite()
        || !segment.end_et.is_finite()
        || !segment.interval_et.is_finite()
        || segment.interval_et <= 0.0
        || segment.start_et.abs() > MAX_ABS_EPOCH_ET
        || segment.end_et.abs() > MAX_ABS_EPOCH_ET
        || segment.interval_et > MAX_ABS_EPOCH_ET
        || segment.start_et >= segment.end_et
    {
        return Err(PckConvertError::InvalidSegment {
            segment: index,
            reason: "invalid segment interval/epoch",
        });
    }
    let expected_end = segment.start_et + segment.interval_et * f64::from(segment.record_count);
    if !expected_end.is_finite()
        || (segment.end_et - expected_end).abs()
            > end_tolerance(
                segment.start_et,
                segment.end_et,
                segment.interval_et,
                segment.record_count,
            )
    {
        return Err(PckConvertError::EpochsMismatch { segment: index });
    }
    let stride = segment.stride();
    let expected_len = usize::try_from(segment.record_count)
        .ok()
        .and_then(|count| count.checked_mul(stride))
        .ok_or(PckConvertError::SizeOverflow { segment: index })?;
    if segment.records.len() != expected_len {
        return Err(PckConvertError::InvalidSegment {
            segment: index,
            reason: "coefficient vector length does not match records*stride",
        });
    }
    for (word_index, &value) in segment.records.iter().enumerate() {
        if !value.is_finite() {
            let record = word_index / stride;
            return Err(PckConvertError::NonFiniteValue {
                where_: format!("segment {index} record {record} coefficient"),
            });
        }
    }
    Ok(())
}

/// Builds the complete `OCTAUX1` PCK bank from canonical segments.
///
/// Segments must already be sorted by `(frame_class_id, start_et)` and must
/// not overlap within a frame class. `class_bodies` maps each frame class id
/// to its NAIF body id.
pub fn build_bank(
    segments: &[CanonicalSegment],
    class_bodies: &BTreeMap<i32, i32>,
) -> Result<BankBuild, PckConvertError> {
    let segment_count_u64 =
        u64::try_from(segments.len()).map_err(|_| PckConvertError::SizeOverflow { segment: 0 })?;
    if segments.is_empty() {
        return Err(PckConvertError::BadSummary {
            segment: 0,
            reason: "no PCK segments to write",
        });
    }
    if segment_count_u64 > u64::from(MAX_PCK_SEGMENTS) {
        return Err(PckConvertError::TooManyRecords {
            segment: 0,
            found: segment_count_u64,
        });
    }
    let segment_count =
        u32::try_from(segments.len()).map_err(|_| PckConvertError::SizeOverflow { segment: 0 })?;
    let mut previous: Option<(i32, i32, i32, i32, f64, f64)> = None;
    let mut total_records: u64 = 0;
    let mut coverage_start = f64::INFINITY;
    let mut coverage_end = f64::NEG_INFINITY;
    let mut resolved_bodies: Vec<i32> = Vec::with_capacity(segments.len());

    for (index, segment) in segments.iter().enumerate() {
        let body_id =
            *class_bodies
                .get(&segment.frame_class_id)
                .ok_or(PckConvertError::TfMismatch {
                    reason: format!(
                        "no body id resolved for frame class {}",
                        segment.frame_class_id
                    ),
                })?;
        validate_segment(index, segment, body_id)?;
        if let Some((prev_class, prev_body, prev_base, _, prev_start, prev_end)) = previous {
            if segment.frame_class_id < prev_class {
                return Err(PckConvertError::InvalidSegment {
                    segment: index,
                    reason: "frame class ids are not strictly ordered",
                });
            }
            if segment.frame_class_id == prev_class {
                if body_id != prev_body || segment.base_frame_id != prev_base {
                    return Err(PckConvertError::InvalidSegment {
                        segment: index,
                        reason: "segments of one frame class disagree on body/base frame",
                    });
                }
                if segment.start_et < prev_end {
                    return Err(PckConvertError::OverlappingPckSegments {
                        frame_class_id: segment.frame_class_id,
                    });
                }
                if segment.start_et <= prev_start {
                    return Err(PckConvertError::InvalidSegment {
                        segment: index,
                        reason: "segments of one frame class are not ordered by start_et",
                    });
                }
            }
        }
        previous = Some((
            segment.frame_class_id,
            body_id,
            segment.base_frame_id,
            segment.pck_type,
            segment.start_et,
            segment.end_et,
        ));
        total_records = total_records
            .checked_add(u64::from(segment.record_count))
            .ok_or(PckConvertError::SizeOverflow { segment: index })?;
        coverage_start = coverage_start.min(segment.start_et);
        coverage_end = coverage_end.max(segment.end_et);
        resolved_bodies.push(body_id);
    }
    if total_records == 0 || total_records > u64::from(MAX_RECORDS_PER_BANK) {
        return Err(PckConvertError::TooManyRecords {
            segment: 0,
            found: total_records,
        });
    }
    let row_count = u32::try_from(total_records).map_err(|_| PckConvertError::TooManyRecords {
        segment: 0,
        found: total_records,
    })?;
    if !coverage_start.is_finite()
        || !coverage_end.is_finite()
        || coverage_start >= coverage_end
        || coverage_start.abs() > MAX_ABS_EPOCH_ET
        || coverage_end.abs() > MAX_ABS_EPOCH_ET
    {
        return Err(PckConvertError::InvalidSegment {
            segment: 0,
            reason: "invalid overall coverage",
        });
    }

    let descriptors_off = u64::from(PCK_HEADER_LEN as u32);
    let descriptors_len = segment_count_u64
        .checked_mul(DESCRIPTOR_LEN)
        .ok_or(PckConvertError::SizeOverflow { segment: 0 })?;
    let records_header_off = descriptors_off
        .checked_add(descriptors_len)
        .ok_or(PckConvertError::SizeOverflow { segment: 0 })?;
    let mut cursor = records_header_off;
    let mut layouts: Vec<(u64, u64)> = Vec::with_capacity(segments.len());
    let mut built_segments: Vec<BuiltSegment> = Vec::with_capacity(segments.len());
    for (index, segment) in segments.iter().enumerate() {
        cursor = align64(cursor);
        let stride = (segment.stride() as u64)
            .checked_mul(8)
            .ok_or(PckConvertError::SizeOverflow { segment: index })?;
        let seg_len = u64::from(segment.record_count)
            .checked_mul(stride)
            .ok_or(PckConvertError::SizeOverflow { segment: index })?;
        let end = cursor
            .checked_add(seg_len)
            .ok_or(PckConvertError::SizeOverflow { segment: index })?;
        layouts.push((cursor, seg_len));
        built_segments.push(BuiltSegment {
            body_id: resolved_bodies[index],
            frame_class_id: segment.frame_class_id,
            base_frame_id: segment.base_frame_id,
            start_et: segment.start_et,
            end_et: segment.end_et,
            interval_et: segment.interval_et,
            record_count: segment.record_count,
            degree: segment.degree,
            source_degree: segment.source_degree,
            pck_type: segment.pck_type,
            records_off: cursor,
            edges_len: seg_len,
            name: segment.name.clone(),
        });
        cursor = end;
    }
    let data_len = cursor;
    let records_len = data_len
        .checked_sub(records_header_off)
        .ok_or(PckConvertError::SizeOverflow { segment: 0 })?;
    let payload_len_usize =
        usize::try_from(data_len).map_err(|_| PckConvertError::SizeOverflow { segment: 0 })?;
    let bank_data_end = usize::from(AUX_HEADER_LEN as u16)
        .checked_add(payload_len_usize)
        .ok_or(PckConvertError::SizeOverflow { segment: 0 })?;
    let bank_len_usize = align_up(bank_data_end, 64);
    let bank_len =
        u64::try_from(bank_len_usize).map_err(|_| PckConvertError::SizeOverflow { segment: 0 })?;
    let mut bank = Vec::new();
    bank.try_reserve_exact(bank_len_usize)
        .map_err(|_| PckConvertError::AllocationFailed {
            bytes: bank_len_usize,
        })?;
    bank.resize(bank_len_usize, 0_u8);

    // OCTAUX1 header.
    bank.get_mut(0..8)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "OCTAUX1 header bounds".to_string(),
        })?
        .copy_from_slice(&AUX_MAGIC);
    write_u16_checked(&mut bank, 8, AUX_BANK_VERSION)?;
    write_u16_checked(&mut bank, 10, AUX_HEADER_LEN as u16)?;
    write_u16_checked(&mut bank, 12, BANK_KIND_AUX_TABLE)?;
    write_u16_checked(&mut bank, 14, AUX_KIND_PCK)?;
    write_u16_checked(&mut bank, 16, AUX_SCHEMA_PCK)?;
    write_u16_checked(&mut bank, 18, 0)?;
    write_u32_checked(&mut bank, 20, row_count)?;
    write_u64_checked(&mut bank, 24, bank_len)?;
    let data_off = u64::from(AUX_HEADER_LEN as u32);
    write_u64_checked(&mut bank, 32, data_off)?;
    write_u64_checked(&mut bank, 40, data_len)?;
    // aux_index_off/len, ext_off/len, required_features and reserved stay zero.

    let payload_abs = usize::from(AUX_HEADER_LEN as u16);
    let payload = bank
        .get_mut(payload_abs..payload_abs + payload_len_usize)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "OCTPCK1 payload bounds".to_string(),
        })?;
    payload
        .get_mut(0..8)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "OCTPCK1 header bounds".to_string(),
        })?
        .copy_from_slice(&PCK_MAGIC);
    write_u16_checked(payload, 8, PCK_PAYLOAD_VERSION)?;
    write_u16_checked(payload, 10, PCK_HEADER_LEN as u16)?;
    write_u32_checked(payload, 12, 0)?;
    write_u16_checked(payload, 16, REPRESENTATION_CHEB_EULER)?;
    write_u16_checked(payload, 18, ANGLE_CONVENTION_SPICE_313)?;
    write_u16_checked(payload, 20, TIME_SCALE_TDB)?;
    write_u16_checked(payload, 22, ANGLE_UNIT_RADIAN)?;
    write_u32_checked(payload, 24, segment_count)?;
    write_u32_checked(payload, 28, row_count)?;
    write_f64_checked(payload, 32, coverage_start)?;
    write_f64_checked(payload, 40, coverage_end)?;
    write_u64_checked(payload, 48, descriptors_off)?;
    write_u64_checked(payload, 56, descriptors_len)?;
    write_u64_checked(payload, 64, records_header_off)?;
    write_u64_checked(payload, 72, records_len)?;

    for (index, (segment, &(records_off, _seg_len))) in
        segments.iter().zip(layouts.iter()).enumerate()
    {
        let descriptor_off = usize::try_from(descriptors_off)
            .ok()
            .and_then(|value| value.checked_add(index.checked_mul(DESCRIPTOR_LEN as usize)?))
            .ok_or(PckConvertError::SizeOverflow { segment: index })?;
        let base = descriptor_off;
        write_i32_checked(payload, base, resolved_bodies[index])?;
        write_i32_checked(payload, base + 4, segment.frame_class_id)?;
        write_i32_checked(payload, base + 8, segment.base_frame_id)?;
        write_u8_checked(payload, base + 12, BASE_FRAME_SCHEME_NAIF)?;
        write_u8_checked(payload, base + 13, 0)?;
        write_u16_checked(payload, base + 14, 0)?;
        write_f64_checked(payload, base + 16, segment.start_et)?;
        write_f64_checked(payload, base + 24, segment.end_et)?;
        write_f64_checked(payload, base + 32, segment.interval_et)?;
        write_u64_checked(payload, base + 40, records_off)?;
        write_u32_checked(payload, base + 48, segment.record_count)?;
        write_u16_checked(payload, base + 52, segment.degree)?;
        write_u16_checked(payload, base + 54, 0)?;
        write_u64_checked(payload, base + 56, 0)?;
    }

    for (index, (segment, &(records_off, seg_len))) in
        segments.iter().zip(layouts.iter()).enumerate()
    {
        let start = usize::try_from(records_off)
            .map_err(|_| PckConvertError::SizeOverflow { segment: index })?;
        let len = usize::try_from(seg_len)
            .map_err(|_| PckConvertError::SizeOverflow { segment: index })?;
        let end = start
            .checked_add(len)
            .ok_or(PckConvertError::SizeOverflow { segment: index })?;
        let out = payload
            .get_mut(start..end)
            .ok_or(PckConvertError::ContainerBuild {
                reason: "records block lies outside the payload".to_string(),
            })?;
        let mut offset = 0_usize;
        for &value in &segment.records {
            if !value.is_finite() {
                return Err(PckConvertError::NonFiniteValue {
                    where_: format!("segment {index} coefficient write"),
                });
            }
            let slice = out
                .get_mut(offset..offset + 8)
                .ok_or(PckConvertError::ContainerBuild {
                    reason: "records block write out of bounds".to_string(),
                })?;
            slice.copy_from_slice(&value.to_le_bytes());
            offset += 8;
        }
    }

    Ok(BankBuild {
        bank,
        bank_len,
        row_count,
        segment_count,
        coverage_start_et: coverage_start,
        coverage_end_et: coverage_end,
        data_off,
        data_len,
        descriptors_off,
        descriptors_len,
        records_off: records_header_off,
        records_len,
        segments: built_segments,
    })
}

/// Wraps a PCK bank in a v6 `.octant` container with metadata and one service
/// section (`bank_kind = 4`, `series_id = 4`, `bank_mode = 3`, `term_schema = 9`).
pub fn build_container(
    bank: &BankBuild,
    metadata: &str,
) -> Result<ContainerBuild, PckConvertError> {
    if metadata.len() > MAX_METADATA_BYTES {
        return Err(PckConvertError::MetadataTooLarge {
            len: metadata.len(),
        });
    }
    if !metadata.is_empty() {
        let parsed = crate::catalog::json::parse(metadata.as_bytes())
            .map_err(|reason| PckConvertError::ManifestInvalid { reason })?;
        if !matches!(parsed, crate::catalog::json::Value::Object(_)) {
            return Err(PckConvertError::ManifestInvalid {
                reason: "container metadata must be a JSON object".to_string(),
            });
        }
    }
    if bank.bank_len % 64 != 0 || bank.bank.len() as u64 != bank.bank_len {
        return Err(PckConvertError::ContainerBuild {
            reason: "bank length is not consistent".to_string(),
        });
    }
    let table_len = u64::from(container4::SECTION_LEN as u32);
    let table_end = u64::from(container4::HEADER_LEN as u32)
        .checked_add(table_len)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "section table overflow".to_string(),
        })?;
    let bank_offset = align64(table_end);
    let bank_end =
        bank_offset
            .checked_add(bank.bank_len)
            .ok_or(PckConvertError::ContainerBuild {
                reason: "bank end overflow".to_string(),
            })?;
    let metadata_offset = if metadata.is_empty() {
        0
    } else {
        align_up_u64(bank_end, 8)
    };
    let metadata_len =
        u64::try_from(metadata.len()).map_err(|_| PckConvertError::ContainerBuild {
            reason: "metadata length overflow".to_string(),
        })?;
    let content_end_raw = if metadata.is_empty() {
        bank_end
    } else {
        metadata_offset
            .checked_add(metadata_len)
            .ok_or(PckConvertError::ContainerBuild {
                reason: "metadata end overflow".to_string(),
            })?
    };
    let content_end = align_up_u64(content_end_raw, 64);
    let content_len =
        usize::try_from(content_end).map_err(|_| PckConvertError::ContainerBuild {
            reason: "container length exceeds address space".to_string(),
        })?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(content_len)
        .map_err(|_| PckConvertError::AllocationFailed { bytes: content_len })?;
    bytes.resize(content_len, 0_u8);
    let header = container4::encode_header_v6(
        0,
        1,
        content_end,
        metadata_offset,
        metadata_len,
        0,
        0,
        content_end,
        [0_u8; 32],
    );
    bytes
        .get_mut(0..container4::HEADER_LEN)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "header bounds".to_string(),
        })?
        .copy_from_slice(&header);
    let validity_start = crate::pck::et_to_jd(bank.coverage_start_et);
    let validity_end = crate::pck::et_to_jd(bank.coverage_end_et);
    let section = SectionHeaderV4 {
        body_id: 0,
        frame_scheme: 0,
        coordinate_system: 0,
        units: 0,
        time_scale: 0,
        kind: 0,
        bank_kind: BANK_KIND_AUX_TABLE as u8,
        coordinate: 0,
        frame_id: 0,
        validity_start,
        validity_end,
        term_offset: bank_offset,
        term_len: bank.bank_len,
        term_count: u64::from(bank.row_count),
        target: 0,
        center: 0,
        series_id: SERVICE_ID_PCK,
        bank_mode: BANK_MODE_PCK,
        alpha: 0,
        time_unit: 0,
        flags: 0,
        arg_count: 0,
        coef_count: 0,
        arg_set: 0,
        param_set: 0,
        arg_ids: [0; 17],
        arg_max_power: 0,
        cal_kind: 0,
        cal_count: 0,
        has_period: 0,
        cal_param_ids: [0; 8],
    };
    let section_bytes = container4::encode_section_v4(&section);
    bytes
        .get_mut(container4::HEADER_LEN..container4::HEADER_LEN + container4::SECTION_LEN)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "section table bounds".to_string(),
        })?
        .copy_from_slice(&section_bytes);
    let bank_offset_usize =
        usize::try_from(bank_offset).map_err(|_| PckConvertError::ContainerBuild {
            reason: "bank offset exceeds address space".to_string(),
        })?;
    let bank_end_usize =
        usize::try_from(bank_end).map_err(|_| PckConvertError::ContainerBuild {
            reason: "bank end exceeds address space".to_string(),
        })?;
    bytes
        .get_mut(bank_offset_usize..bank_end_usize)
        .ok_or(PckConvertError::ContainerBuild {
            reason: "bank bounds".to_string(),
        })?
        .copy_from_slice(&bank.bank);
    if !metadata.is_empty() {
        let start =
            usize::try_from(metadata_offset).map_err(|_| PckConvertError::ContainerBuild {
                reason: "metadata offset exceeds address space".to_string(),
            })?;
        let end = start
            .checked_add(metadata.len())
            .ok_or(PckConvertError::ContainerBuild {
                reason: "metadata bounds overflow".to_string(),
            })?;
        bytes
            .get_mut(start..end)
            .ok_or(PckConvertError::ContainerBuild {
                reason: "metadata bounds".to_string(),
            })?
            .copy_from_slice(metadata.as_bytes());
    }
    let (payload_sha256, _chunk_count) = container4::seal_container_v6(&mut bytes)
        .map_err(|reason| PckConvertError::ContainerBuild { reason })?;
    let file_sha256 = sha256::hash(&bytes);
    let total_len = u64::try_from(bytes.len()).map_err(|_| PckConvertError::ContainerBuild {
        reason: "container length overflow".to_string(),
    })?;
    Ok(ContainerBuild {
        bytes,
        file_sha256,
        payload_sha256,
        bank_offset,
        metadata_offset,
        metadata_len,
        total_len,
    })
}

fn align_up_u64(value: u64, alignment: u64) -> u64 {
    value.div_ceil(alignment) * alignment
}

struct TempGuard {
    path: PathBuf,
    armed: bool,
}

impl Drop for TempGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Writes `bytes` atomically through a unique temporary file in the target
/// directory, re-verifies the complete v6 container from disk and renames it.
pub fn write_atomic_verified(
    output: &Path,
    bytes: &[u8],
    expected_file_sha256: [u8; 32],
) -> Result<(), PckConvertError> {
    if output.file_name().is_none() {
        return Err(PckConvertError::Io {
            path: output.display().to_string(),
            reason: "invalid output path".to_string(),
        });
    }
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|error| PckConvertError::Io {
                path: parent.display().to_string(),
                reason: error.to_string(),
            })?;
        }
    }
    let mut temp_path: Option<PathBuf> = None;
    let mut file: Option<File> = None;
    for attempt in 0..1000_u32 {
        let mut candidate = output.as_os_str().to_os_string();
        candidate.push(format!(".tmp{}-{attempt}", std::process::id()));
        let path = PathBuf::from(candidate);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(handle) => {
                temp_path = Some(path);
                file = Some(handle);
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(PckConvertError::Io {
                    path: path.display().to_string(),
                    reason: error.to_string(),
                });
            }
        }
    }
    let Some(temp_path) = temp_path else {
        return Err(PckConvertError::Io {
            path: output.display().to_string(),
            reason: "cannot create a unique temporary file".to_string(),
        });
    };
    let mut guard = TempGuard {
        path: temp_path.clone(),
        armed: true,
    };
    let write_result = (|| -> Result<(), PckConvertError> {
        let Some(mut handle) = file.take() else {
            return Err(PckConvertError::Io {
                path: temp_path.display().to_string(),
                reason: "temporary file handle is missing".to_string(),
            });
        };
        handle
            .write_all(bytes)
            .map_err(|error| PckConvertError::Io {
                path: temp_path.display().to_string(),
                reason: error.to_string(),
            })?;
        handle.flush().map_err(|error| PckConvertError::Io {
            path: temp_path.display().to_string(),
            reason: error.to_string(),
        })?;
        handle.sync_all().map_err(|error| PckConvertError::Io {
            path: temp_path.display().to_string(),
            reason: error.to_string(),
        })?;
        drop(handle);
        let readback = fs::read(&temp_path).map_err(|error| PckConvertError::Io {
            path: temp_path.display().to_string(),
            reason: error.to_string(),
        })?;
        check::verify_container(&readback).map_err(|error| PckConvertError::ContainerBuild {
            reason: format!("verification of {} failed: {error}", temp_path.display()),
        })?;
        let actual_sha = sha256::hash(&readback);
        if actual_sha != expected_file_sha256 {
            return Err(PckConvertError::ContainerBuild {
                reason: format!(
                    "verification of {} failed: SHA-256 changed after write",
                    temp_path.display()
                ),
            });
        }
        fs::rename(&temp_path, output).map_err(|error| PckConvertError::Io {
            path: output.display().to_string(),
            reason: error.to_string(),
        })?;
        if let Some(parent) = output.parent() {
            if !parent.as_os_str().is_empty() {
                if let Ok(dir) = File::open(parent) {
                    let _ = dir.sync_all();
                }
            }
        }
        guard.armed = false;
        Ok(())
    })();
    if let Err(error) = write_result {
        drop(guard);
        return Err(error);
    }
    Ok(())
}
