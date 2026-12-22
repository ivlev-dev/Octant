//! Deterministic `OCTSTR1` + `OCTAUX1` writer and atomic v6 container output.

use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::container4::{self, SectionHeaderV4};
use crate::sha256;
use crate::stars::check;
use crate::stars::{
    AUX_KIND_STAR_CATALOG, AUX_SCHEMA_STAR_CATALOG_V1, BANK_KIND_AUX_TABLE, BANK_MODE_STARS,
    MAX_METADATA_BYTES, MAX_STAR_ENTRIES, MAX_STAR_NAME_POOL_BYTES, SERVICE_ID_STARS,
    STAR_FLAG_HAS_NAME, STAR_PAYLOAD_HEADER_LEN, STAR_PAYLOAD_MAGIC, STAR_PAYLOAD_VERSION,
    StarEpoch, StarInput, StarsError, check_record_domain,
};

/// `OCTAUX1` bank magic.
pub const AUX_MAGIC: [u8; 8] = *b"OCTAUX1\0";
/// `OCTAUX1` bank version.
pub const AUX_BANK_VERSION: u16 = 1;
/// `OCTAUX1` header length.
pub const AUX_HEADER_LEN: usize = 128;

const COLUMN_COUNT: usize = 13;
const COLUMN_SIZES: [u64; COLUMN_COUNT] = [8, 8, 8, 8, 8, 8, 8, 4, 8, 1, 4, 2, 2];

/// Result of encoding one `OCTSTR1` payload.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct PayloadBuild {
    /// Complete payload bytes (exact `data_len`).
    pub payload: Vec<u8>,
    /// Exact payload length.
    pub payload_len: u64,
    /// Number of entries.
    pub entry_count: u32,
    /// Payload-relative astrometry offset (always 128).
    pub astrometry_off: u64,
    /// Astrometry block length (multiple of 64).
    pub astrometry_len: u64,
    /// Name pool offset (0 when there are no names).
    pub name_pool_off: u64,
    /// Name pool length.
    pub name_pool_len: u64,
    /// Minimum record epoch.
    pub epoch_min: StarEpoch,
    /// Maximum record epoch.
    pub epoch_max: StarEpoch,
}

/// Result of encoding one `OCTAUX1` star bank.
#[derive(Clone, Debug)]
pub struct BankBuild {
    /// Complete bank bytes (64-byte aligned).
    pub bank: Vec<u8>,
    /// Bank length (`== section.term_len`).
    pub bank_len: u64,
    /// Number of rows (`== entry_count`).
    pub row_count: u32,
    /// Encoded payload details.
    pub payload: PayloadBuild,
}

/// Result of building one v6 `.octant` container.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct ContainerBuild {
    /// Complete container bytes.
    pub bytes: Vec<u8>,
    /// SHA-256 of the complete file.
    pub file_sha256: [u8; 32],
    /// Root SHA-256 over the chunk digests.
    pub payload_sha256: [u8; 32],
    /// Absolute bank offset inside the container.
    pub bank_offset: u64,
    /// Bank length.
    pub bank_len: u64,
    /// Exact payload length.
    pub payload_len: u64,
    /// Metadata offset (0 when absent).
    pub metadata_offset: u64,
    /// Metadata length.
    pub metadata_len: u64,
    /// Total file length.
    pub total_len: u64,
}

impl ContainerBuild {
    /// Lowercase hex digest of the complete file.
    #[must_use]
    pub fn file_hash_hex(&self) -> String {
        sha256::to_hex(&self.file_sha256)
    }

    /// Lowercase hex digest of the payload root.
    #[must_use]
    pub fn payload_hash_hex(&self) -> String {
        sha256::to_hex(&self.payload_sha256)
    }
}

fn build_error(reason: &str) -> StarsError {
    StarsError::ContainerBuild {
        reason: reason.to_string(),
    }
}

fn align8(value: u64) -> Option<u64> {
    value.checked_add(7).map(|value| value & !7)
}

fn align64(value: u64) -> Option<u64> {
    value.checked_add(63).map(|value| value & !63)
}

fn put_slice(dst: &mut [u8], offset: usize, src: &[u8]) -> Result<(), StarsError> {
    let end = offset
        .checked_add(src.len())
        .ok_or_else(|| build_error("write offset overflow"))?;
    let slice = dst
        .get_mut(offset..end)
        .ok_or_else(|| build_error("internal write outside buffer"))?;
    slice.copy_from_slice(src);
    Ok(())
}

fn put_u8(dst: &mut [u8], offset: usize, value: u8) -> Result<(), StarsError> {
    put_slice(dst, offset, &[value])
}

fn put_u16(dst: &mut [u8], offset: usize, value: u16) -> Result<(), StarsError> {
    put_slice(dst, offset, &value.to_le_bytes())
}

fn put_u32(dst: &mut [u8], offset: usize, value: u32) -> Result<(), StarsError> {
    put_slice(dst, offset, &value.to_le_bytes())
}

fn put_i32(dst: &mut [u8], offset: usize, value: i32) -> Result<(), StarsError> {
    put_slice(dst, offset, &value.to_le_bytes())
}

fn put_u64(dst: &mut [u8], offset: usize, value: u64) -> Result<(), StarsError> {
    put_slice(dst, offset, &value.to_le_bytes())
}

fn put_f64(dst: &mut [u8], offset: usize, value: f64) -> Result<(), StarsError> {
    if !value.is_finite() {
        return Err(build_error("non-finite value in payload"));
    }
    put_slice(dst, offset, &value.to_le_bytes())
}

fn column_offset(
    starts: &[u64; COLUMN_COUNT],
    column: usize,
    index: u64,
) -> Result<usize, StarsError> {
    let start = starts
        .get(column)
        .copied()
        .ok_or_else(|| build_error("column index out of range"))?;
    let size = COLUMN_SIZES
        .get(column)
        .copied()
        .ok_or_else(|| build_error("column size out of range"))?;
    let offset = start
        .checked_add(
            index
                .checked_mul(size)
                .ok_or_else(|| build_error("column offset overflow"))?,
        )
        .ok_or_else(|| build_error("column offset overflow"))?;
    usize::try_from(offset).map_err(|_| build_error("column offset exceeds address space"))
}

/// Encodes normalized records as an `OCTSTR1` payload.
///
/// Records must be sorted strictly by `source_id`; duplicates and unsorted
/// input are rejected. Values are validated against the schema domains before
/// any bytes are emitted.
pub fn build_payload(records: &[StarInput]) -> Result<PayloadBuild, StarsError> {
    if records.is_empty() {
        return Err(StarsError::NoEntries);
    }
    if records.len() > MAX_STAR_ENTRIES {
        return Err(StarsError::TooManyRows {
            rows: records.len(),
            limit: MAX_STAR_ENTRIES,
        });
    }
    let entry_count_u32 =
        u32::try_from(records.len()).map_err(|_| build_error("entry count overflow"))?;
    let mut previous_record: Option<&StarInput> = None;
    let mut pool_len = 0_usize;
    let mut min_epoch = StarEpoch { day: 0, sec: 0.0 };
    let mut max_epoch = min_epoch;
    let mut first_record = true;
    for record in records {
        check_record_domain(record)?;
        if let Some(previous) = previous_record {
            if record.source_id == previous.source_id {
                return Err(StarsError::DuplicateSourceId {
                    source_id: record.source_id,
                    first_origin: previous.origin.name(),
                    first_line: previous.line,
                    second_origin: record.origin.name(),
                    second_line: record.line,
                });
            }
            if record.source_id < previous.source_id {
                return Err(StarsError::InvalidRecord {
                    origin: record.origin.name(),
                    line: record.line,
                    reason: "records are not sorted by source_id".to_string(),
                });
            }
        }
        previous_record = Some(record);
        if record.flags & STAR_FLAG_HAS_NAME != 0 {
            let Some(name) = record.name.as_deref() else {
                return Err(StarsError::InvalidRecord {
                    origin: record.origin.name(),
                    line: record.line,
                    reason: "HAS_NAME is set but no name is present".to_string(),
                });
            };
            pool_len = pool_len.checked_add(name.len()).ok_or({
                StarsError::NamePoolTooLarge {
                    bytes: usize::MAX,
                    limit: MAX_STAR_NAME_POOL_BYTES,
                }
            })?;
            if pool_len > MAX_STAR_NAME_POOL_BYTES || pool_len > u32::MAX as usize {
                return Err(StarsError::NamePoolTooLarge {
                    bytes: pool_len,
                    limit: MAX_STAR_NAME_POOL_BYTES,
                });
            }
        }
        let normalized_epoch = StarEpoch {
            day: record.ref_epoch.day,
            sec: if record.ref_epoch.sec == 0.0 {
                0.0
            } else {
                record.ref_epoch.sec
            },
        };
        if first_record {
            min_epoch = normalized_epoch;
            max_epoch = normalized_epoch;
            first_record = false;
        } else {
            if normalized_epoch.day < min_epoch.day
                || (normalized_epoch.day == min_epoch.day && normalized_epoch.sec < min_epoch.sec)
            {
                min_epoch = normalized_epoch;
            }
            if normalized_epoch.day > max_epoch.day
                || (normalized_epoch.day == max_epoch.day && normalized_epoch.sec > max_epoch.sec)
            {
                max_epoch = normalized_epoch;
            }
        }
    }
    let n = u64::try_from(records.len()).map_err(|_| build_error("entry count overflow"))?;
    let mut starts = [0_u64; COLUMN_COUNT];
    let mut cursor = STAR_PAYLOAD_HEADER_LEN as u64;
    for column in 0..COLUMN_COUNT {
        starts[column] = cursor;
        let size = COLUMN_SIZES[column]
            .checked_mul(n)
            .ok_or_else(|| build_error("column size overflow"))?;
        let end = cursor
            .checked_add(size)
            .ok_or_else(|| build_error("column end overflow"))?;
        cursor = if column + 1 < COLUMN_COUNT {
            align8(end).ok_or_else(|| build_error("column alignment overflow"))?
        } else {
            end
        };
    }
    let astrometry_end = cursor;
    let astrometry_len = align64(astrometry_end)
        .ok_or_else(|| build_error("astrometry alignment overflow"))?
        .checked_sub(STAR_PAYLOAD_HEADER_LEN as u64)
        .ok_or_else(|| build_error("astrometry length underflow"))?;
    let astrometry_off = STAR_PAYLOAD_HEADER_LEN as u64;
    let name_pool_off = if pool_len > 0 {
        astrometry_off
            .checked_add(astrometry_len)
            .ok_or_else(|| build_error("name pool offset overflow"))?
    } else {
        0
    };
    let payload_len = if pool_len > 0 {
        name_pool_off
            .checked_add(u64::try_from(pool_len).map_err(|_| build_error("pool length overflow"))?)
            .ok_or_else(|| build_error("payload length overflow"))?
    } else {
        astrometry_off
            .checked_add(astrometry_len)
            .ok_or_else(|| build_error("payload length overflow"))?
    };
    let payload_len_usize =
        usize::try_from(payload_len).map_err(|_| build_error("payload exceeds address space"))?;
    let mut payload = Vec::new();
    payload
        .try_reserve_exact(payload_len_usize)
        .map_err(|_| StarsError::AllocationFailed {
            bytes: payload_len_usize,
        })?;
    payload.resize(payload_len_usize, 0_u8);

    put_slice(&mut payload, 0, &STAR_PAYLOAD_MAGIC)?;
    put_u16(&mut payload, 8, STAR_PAYLOAD_VERSION)?;
    put_u16(
        &mut payload,
        10,
        u16::try_from(STAR_PAYLOAD_HEADER_LEN).map_err(|_| build_error("header length"))?,
    )?;
    put_u32(&mut payload, 12, 0)?;
    put_u16(&mut payload, 16, 1)?;
    put_u16(&mut payload, 18, 1)?;
    put_u16(&mut payload, 20, 1)?;
    put_u16(&mut payload, 22, 1)?;
    put_u32(&mut payload, 24, entry_count_u32)?;
    put_u32(&mut payload, 28, 0)?;
    put_u64(&mut payload, 32, astrometry_off)?;
    put_u64(&mut payload, 40, astrometry_len)?;
    put_u64(&mut payload, 48, name_pool_off)?;
    put_u64(
        &mut payload,
        56,
        u64::try_from(pool_len).map_err(|_| build_error("pool length overflow"))?,
    )?;
    put_i32(&mut payload, 64, min_epoch.day)?;
    put_i32(&mut payload, 68, max_epoch.day)?;
    put_f64(&mut payload, 72, min_epoch.sec)?;
    put_f64(&mut payload, 80, max_epoch.sec)?;

    let pool_start = usize::try_from(name_pool_off).unwrap_or(payload_len_usize);
    let mut name_cursor = 0_usize;
    let mut name_offset = 0_u32;
    for (index, record) in records.iter().enumerate() {
        let i = u64::try_from(index).map_err(|_| build_error("record index overflow"))?;
        put_u64(
            &mut payload,
            column_offset(&starts, 0, i)?,
            record.source_id,
        )?;
        put_f64(&mut payload, column_offset(&starts, 1, i)?, record.ra_rad)?;
        put_f64(&mut payload, column_offset(&starts, 2, i)?, record.dec_rad)?;
        put_f64(
            &mut payload,
            column_offset(&starts, 3, i)?,
            record.pm_ra_cosdec_rad_per_year,
        )?;
        put_f64(
            &mut payload,
            column_offset(&starts, 4, i)?,
            record.pm_dec_rad_per_year,
        )?;
        put_f64(
            &mut payload,
            column_offset(&starts, 5, i)?,
            record.parallax_arcsec,
        )?;
        put_f64(
            &mut payload,
            column_offset(&starts, 6, i)?,
            record.radial_velocity_km_per_s,
        )?;
        put_i32(
            &mut payload,
            column_offset(&starts, 7, i)?,
            record.ref_epoch.day,
        )?;
        let sec = if record.ref_epoch.sec == 0.0 {
            0.0
        } else {
            record.ref_epoch.sec
        };
        put_f64(&mut payload, column_offset(&starts, 8, i)?, sec)?;
        put_u8(&mut payload, column_offset(&starts, 9, i)?, record.flags)?;
        let has_name = record.flags & STAR_FLAG_HAS_NAME != 0;
        if has_name {
            let Some(name) = record.name.as_deref() else {
                return Err(StarsError::InvalidRecord {
                    origin: record.origin.name(),
                    line: record.line,
                    reason: "HAS_NAME is set but no name is present".to_string(),
                });
            };
            let name_len =
                u16::try_from(name.len()).map_err(|_| build_error("name length overflow"))?;
            put_u32(&mut payload, column_offset(&starts, 10, i)?, name_offset)?;
            put_u16(&mut payload, column_offset(&starts, 11, i)?, name_len)?;
            let pool_offset = pool_start
                .checked_add(name_cursor)
                .ok_or_else(|| build_error("name pool offset overflow"))?;
            put_slice(&mut payload, pool_offset, name.as_bytes())?;
            name_cursor = name_cursor
                .checked_add(name.len())
                .ok_or_else(|| build_error("name pool cursor overflow"))?;
            name_offset = name_offset
                .checked_add(u32::from(name_len))
                .ok_or_else(|| build_error("name offset overflow"))?;
        } else {
            put_u32(&mut payload, column_offset(&starts, 10, i)?, 0)?;
            put_u16(&mut payload, column_offset(&starts, 11, i)?, 0)?;
        }
        put_u16(&mut payload, column_offset(&starts, 12, i)?, 0)?;
    }
    if name_cursor != pool_len {
        return Err(build_error("name pool length mismatch during encoding"));
    }

    Ok(PayloadBuild {
        payload,
        payload_len,
        entry_count: entry_count_u32,
        astrometry_off,
        astrometry_len,
        name_pool_off,
        name_pool_len: u64::try_from(pool_len).map_err(|_| build_error("pool overflow"))?,
        epoch_min: min_epoch,
        epoch_max: max_epoch,
    })
}

/// Encodes normalized records as a complete `OCTAUX1` star bank.
pub fn build_bank(records: &[StarInput]) -> Result<BankBuild, StarsError> {
    let payload = build_payload(records)?;
    let bank_data_len = u64::try_from(AUX_HEADER_LEN)
        .map_err(|_| build_error("aux header length"))?
        .checked_add(payload.payload_len)
        .ok_or_else(|| build_error("bank data length overflow"))?;
    let bank_len = align64(bank_data_len).ok_or_else(|| build_error("bank length overflow"))?;
    let bank_len_usize =
        usize::try_from(bank_len).map_err(|_| build_error("bank length exceeds address space"))?;
    let mut bank = Vec::new();
    bank.try_reserve_exact(bank_len_usize)
        .map_err(|_| StarsError::AllocationFailed {
            bytes: bank_len_usize,
        })?;
    bank.resize(bank_len_usize, 0_u8);
    put_slice(&mut bank, 0, &AUX_MAGIC)?;
    put_u16(&mut bank, 8, AUX_BANK_VERSION)?;
    put_u16(
        &mut bank,
        10,
        u16::try_from(AUX_HEADER_LEN).map_err(|_| build_error("aux header length"))?,
    )?;
    put_u16(&mut bank, 12, BANK_KIND_AUX_TABLE)?;
    put_u16(&mut bank, 14, AUX_KIND_STAR_CATALOG)?;
    put_u16(&mut bank, 16, AUX_SCHEMA_STAR_CATALOG_V1)?;
    put_u16(&mut bank, 18, 0)?;
    put_u32(&mut bank, 20, payload.entry_count)?;
    put_u64(&mut bank, 24, bank_len)?;
    put_u64(&mut bank, 32, AUX_HEADER_LEN as u64)?;
    put_u64(&mut bank, 40, payload.payload_len)?;
    put_slice(&mut bank, AUX_HEADER_LEN, &payload.payload)?;
    Ok(BankBuild {
        bank,
        bank_len,
        row_count: payload.entry_count,
        payload,
    })
}

/// Wraps a star bank in a v6 `.octant` container with metadata and one
/// service section (`bank_kind = 4`, `series_id = 5`, `bank_mode = 4`).
pub fn build_container(
    records: &[StarInput],
    metadata: &str,
) -> Result<ContainerBuild, StarsError> {
    if metadata.len() > MAX_METADATA_BYTES {
        return Err(StarsError::MetadataTooLarge {
            len: metadata.len(),
        });
    }
    if !metadata.is_empty() {
        let parsed = crate::catalog::json::parse(metadata.as_bytes())
            .map_err(|reason| StarsError::InvalidMetadata { reason })?;
        if !matches!(parsed, crate::catalog::json::Value::Object(_)) {
            return Err(StarsError::InvalidMetadata {
                reason: "container metadata must be a JSON object".to_string(),
            });
        }
    }
    let bank = build_bank(records)?;
    if bank.bank_len % 64 != 0 || bank.bank.len() as u64 != bank.bank_len {
        return Err(build_error("bank length is not consistent"));
    }
    let table_len =
        u64::try_from(container4::SECTION_LEN).map_err(|_| build_error("section length"))?;
    let table_end = u64::try_from(container4::HEADER_LEN)
        .map_err(|_| build_error("header length"))?
        .checked_add(table_len)
        .ok_or_else(|| build_error("section table overflow"))?;
    let bank_offset = align64(table_end).ok_or_else(|| build_error("bank offset overflow"))?;
    let bank_end = bank_offset
        .checked_add(bank.bank_len)
        .ok_or_else(|| build_error("bank end overflow"))?;
    let metadata_offset = if metadata.is_empty() {
        0
    } else {
        align8(bank_end).ok_or_else(|| build_error("metadata offset overflow"))?
    };
    let metadata_len =
        u64::try_from(metadata.len()).map_err(|_| build_error("metadata length overflow"))?;
    let content_end_raw = if metadata.is_empty() {
        bank_end
    } else {
        metadata_offset
            .checked_add(metadata_len)
            .ok_or_else(|| build_error("metadata end overflow"))?
    };
    let content_end =
        align64(content_end_raw).ok_or_else(|| build_error("container length overflow"))?;
    let content_len =
        usize::try_from(content_end).map_err(|_| build_error("container exceeds address space"))?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(content_len)
        .map_err(|_| StarsError::AllocationFailed { bytes: content_len })?;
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
    put_slice(&mut bytes, 0, &header)?;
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
        validity_start: bank.payload.epoch_min.jd_tdb(),
        validity_end: bank.payload.epoch_max.jd_tdb(),
        term_offset: bank_offset,
        term_len: bank.bank_len,
        term_count: u64::from(bank.row_count),
        target: 0,
        center: 0,
        series_id: SERVICE_ID_STARS,
        bank_mode: BANK_MODE_STARS,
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
    put_slice(&mut bytes, container4::HEADER_LEN, &section_bytes)?;
    let bank_offset_usize =
        usize::try_from(bank_offset).map_err(|_| build_error("bank offset address space"))?;
    put_slice(&mut bytes, bank_offset_usize, &bank.bank)?;
    if !metadata.is_empty() {
        let metadata_offset_usize = usize::try_from(metadata_offset)
            .map_err(|_| build_error("metadata offset address space"))?;
        put_slice(&mut bytes, metadata_offset_usize, metadata.as_bytes())?;
    }
    let (payload_sha256, _chunk_count) = container4::seal_container_v6(&mut bytes)
        .map_err(|reason| StarsError::ContainerBuild { reason })?;
    let file_sha256 = sha256::hash(&bytes);
    let total_len = u64::try_from(bytes.len()).map_err(|_| build_error("total length overflow"))?;
    Ok(ContainerBuild {
        bytes,
        file_sha256,
        payload_sha256,
        bank_offset,
        bank_len: bank.bank_len,
        payload_len: bank.payload.payload_len,
        metadata_offset,
        metadata_len,
        total_len,
    })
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
) -> Result<(), StarsError> {
    if output.file_name().is_none() {
        return Err(StarsError::Io {
            path: output.display().to_string(),
            reason: "invalid output path".to_string(),
        });
    }
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|error| StarsError::Io {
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
                return Err(StarsError::Io {
                    path: path.display().to_string(),
                    reason: error.to_string(),
                });
            }
        }
    }
    let Some(temp_path) = temp_path else {
        return Err(StarsError::Io {
            path: output.display().to_string(),
            reason: "cannot create a unique temporary file".to_string(),
        });
    };
    let mut guard = TempGuard {
        path: temp_path.clone(),
        armed: true,
    };
    let write_result = (|| -> Result<(), StarsError> {
        let Some(mut handle) = file.take() else {
            return Err(StarsError::Io {
                path: temp_path.display().to_string(),
                reason: "temporary file handle is missing".to_string(),
            });
        };
        handle.write_all(bytes).map_err(|error| StarsError::Io {
            path: temp_path.display().to_string(),
            reason: error.to_string(),
        })?;
        handle.flush().map_err(|error| StarsError::Io {
            path: temp_path.display().to_string(),
            reason: error.to_string(),
        })?;
        handle.sync_all().map_err(|error| StarsError::Io {
            path: temp_path.display().to_string(),
            reason: error.to_string(),
        })?;
        drop(handle);
        let readback = fs::read(&temp_path).map_err(|error| StarsError::Io {
            path: temp_path.display().to_string(),
            reason: error.to_string(),
        })?;
        check::verify_container(&readback).map_err(|error| StarsError::ContainerBuild {
            reason: format!("verification of {} failed: {error}", temp_path.display()),
        })?;
        let actual_sha = sha256::hash(&readback);
        if actual_sha != expected_file_sha256 {
            return Err(StarsError::ContainerBuild {
                reason: format!(
                    "verification of {} failed: SHA-256 changed after write",
                    temp_path.display()
                ),
            });
        }
        fs::rename(&temp_path, output).map_err(|error| StarsError::Io {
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
