//! Deterministic `OCTCAT1` bank and v6 container writer.
//!
//! The wire layout is documented in `docs/design/v6-small-bodies.md` §1.5
//! (`OCTCAT1` header 256 B, packed SoA entries, sorted key/id indexes, UTF-8
//! string pool) and §1.2 (service section with `bank_kind = 3`,
//! `series_id = 1`, `bank_mode = 1`). Container sealing reuses the shared v6
//! chunked-SHA-256 writer from `container4`.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use crate::catalog::model::{Elements, MAX_INDEX_ENTRIES, Record};
use crate::container4;
use crate::sha256;

/// `OCTCAT1` bank header length.
pub const CATALOG_BANK_HEADER_LEN: usize = 256;
/// `OCTCAT1` magic.
pub const CATALOG_BANK_MAGIC: [u8; 8] = *b"OCTCAT1\0";
/// `OCTCAT1` bank version.
pub const CATALOG_BANK_VERSION: u16 = 1;
/// `OCTCAT1` schema.
pub const CATALOG_SCHEMA: u16 = 1;
/// Header flag: element columns present.
pub const CATALOG_FLAG_HAS_ELEMENTS: u32 = 1 << 0;
/// Entry flag: elements valid.
pub const CATALOG_FLAG_ENTRY_ELEMENTS_VALID: u8 = 1 << 0;
/// Entry flag: name present.
pub const CATALOG_FLAG_ENTRY_HAS_NAME: u8 = 1 << 1;
/// Catalog service id.
pub const CATALOG_SERVICE_ID: u32 = 1;
/// Catalog key index record size.
pub const KEY_ENTRY_LEN: usize = 16;
/// Catalog id index record size.
pub const ID_ENTRY_LEN: usize = 16;

/// Result of building one catalog container.
#[derive(Debug)]
pub struct BuildOutput {
    pub bytes: Vec<u8>,
    pub entry_count: usize,
    pub key_count: usize,
    pub id_count: usize,
    pub has_elements: bool,
    pub bank_len: usize,
    #[allow(dead_code)]
    pub epoch_range: Option<(f64, f64)>,
    pub file_sha256: [u8; 32],
    pub payload_sha256: [u8; 32],
}

impl BuildOutput {
    /// Lowercase hex digest of the complete file.
    #[must_use]
    pub fn file_hash_hex(&self) -> String {
        sha256::to_hex(&self.file_sha256)
    }

    /// Lowercase hex digest of the v6 payload root.
    #[must_use]
    pub fn payload_hash_hex(&self) -> String {
        sha256::to_hex(&self.payload_sha256)
    }
}

struct KeyRecord {
    key: String,
    kind: u8,
    priority: u8,
    body_index: u32,
}

struct IdRecord {
    id: i32,
    body_index: u32,
    kind: u8,
    priority: u8,
}

/// Builds the complete `.octant` v6 container bytes.
pub fn build(records: &[Record], metadata: &str) -> Result<BuildOutput, String> {
    if records.is_empty() {
        return Err("cannot build a catalog with zero entries".to_string());
    }
    if records.len() > 10_000_000 {
        return Err("catalog entry count exceeds 10,000,000".to_string());
    }
    let entry_count = records.len();
    let mut has_elements = false;
    let mut epoch_min = f64::INFINITY;
    let mut epoch_max = f64::NEG_INFINITY;
    for record in records {
        if record.spk_id <= 0 {
            return Err(format!("invalid primary SPK id {}", record.spk_id));
        }
        if let Some(elements) = &record.elements {
            elements.validate()?;
            has_elements = true;
            epoch_min = epoch_min.min(elements.epoch_jd_tt);
            epoch_max = epoch_max.max(elements.epoch_jd_tt);
        }
    }
    let epoch_range = if has_elements && epoch_min.is_finite() && epoch_max.is_finite() {
        if epoch_min > epoch_max {
            return Err("invalid catalog epoch range".to_string());
        }
        Some((epoch_min, epoch_max))
    } else {
        None
    };

    let mut key_records: Vec<KeyRecord> = Vec::new();
    let mut id_records: Vec<IdRecord> = Vec::new();
    for (body_index, record) in records.iter().enumerate() {
        let body_index = u32::try_from(body_index).map_err(|_| "body index overflow")?;
        for (key, kind, priority) in &record.keys {
            if *kind > 3 {
                return Err(format!("invalid key kind {kind}"));
            }
            if key.is_empty() || key.len() > 4096 {
                return Err("invalid catalog key length".to_string());
            }
            key_records.push(KeyRecord {
                key: key.clone(),
                kind: *kind,
                priority: *priority,
                body_index,
            });
        }
        for (id, kind, priority) in &record.ids {
            if *id <= 0 || *kind > 3 {
                return Err(format!("invalid id-index entry {id}/{kind}"));
            }
            id_records.push(IdRecord {
                id: *id,
                body_index,
                kind: *kind,
                priority: *priority,
            });
        }
    }
    if key_records.len() > MAX_INDEX_ENTRIES || id_records.len() > MAX_INDEX_ENTRIES {
        return Err("catalog index exceeds 50,000,000 entries".to_string());
    }
    key_records.sort_by(|left, right| {
        left.key
            .as_bytes()
            .cmp(right.key.as_bytes())
            .then(left.body_index.cmp(&right.body_index))
            .then(left.kind.cmp(&right.kind))
    });
    id_records.sort_by(|left, right| {
        left.id
            .cmp(&right.id)
            .then(left.body_index.cmp(&right.body_index))
            .then(left.kind.cmp(&right.kind))
    });
    // Duplicate (key, body, kind) or (id, body, kind) triples would violate
    // the validator's strict ordering.
    for pair in key_records.windows(2) {
        if pair[0].key == pair[1].key
            && pair[0].body_index == pair[1].body_index
            && pair[0].kind == pair[1].kind
        {
            return Err(format!(
                "duplicate key-index record for body {} key '{}'",
                pair[0].body_index, pair[0].key
            ));
        }
    }
    for pair in id_records.windows(2) {
        if pair[0].id == pair[1].id
            && pair[0].body_index == pair[1].body_index
            && pair[0].kind == pair[1].kind
        {
            return Err(format!(
                "duplicate id-index record {} for body {}",
                pair[0].id, pair[0].body_index
            ));
        }
    }

    // String pool: display names in body order, then normalized keys in
    // key-index order.
    let mut pool: Vec<u8> = Vec::new();
    let mut name_spans: Vec<(u32, u16)> = Vec::with_capacity(entry_count);
    for record in records {
        if record.name.is_empty() {
            name_spans.push((0, 0));
        } else {
            if record.name.len() > 4096 {
                return Err("display name exceeds 4096 bytes".to_string());
            }
            let off = u32::try_from(pool.len()).map_err(|_| "string pool exceeds 4 GiB")?;
            pool.extend_from_slice(record.name.as_bytes());
            name_spans.push((off, record.name.len() as u16));
        }
    }
    let mut key_spans: Vec<(u32, u16)> = Vec::with_capacity(key_records.len());
    for key in &key_records {
        let off = u32::try_from(pool.len()).map_err(|_| "string pool exceeds 4 GiB")?;
        pool.extend_from_slice(key.key.as_bytes());
        key_spans.push((off, key.key.len() as u16));
    }

    let count = entry_count;
    let base_size = count
        .checked_mul(20)
        .ok_or_else(|| "entry block size overflow".to_string())?;
    let aligned_base = base_size
        .checked_add(7)
        .map(|value| value & !7)
        .ok_or_else(|| "entry block size overflow".to_string())?;
    let element_size = if has_elements {
        count
            .checked_mul(64)
            .ok_or_else(|| "element block size overflow".to_string())?
    } else {
        0
    };
    let entry_len = aligned_base
        .checked_add(element_size)
        .ok_or_else(|| "entry block size overflow".to_string())?;
    let key_index_len = key_records
        .len()
        .checked_mul(KEY_ENTRY_LEN)
        .ok_or_else(|| "key index size overflow".to_string())?;
    let id_index_len = id_records
        .len()
        .checked_mul(ID_ENTRY_LEN)
        .ok_or_else(|| "id index size overflow".to_string())?;
    let entry_off = CATALOG_BANK_HEADER_LEN;
    let entry_end = entry_off
        .checked_add(entry_len)
        .ok_or_else(|| "catalog bank size overflow".to_string())?;

    let mut bank = vec![0_u8; entry_end];
    // Packed SoA base columns.
    let spk_off = entry_off;
    let legacy_off = spk_off + count * 4;
    let class_off = legacy_off + count * 4;
    let cond_off = class_off + count;
    let flags_off = cond_off + count;
    let reserved8_off = flags_off + count;
    let name_off_col = reserved8_off + count;
    let name_len_col = name_off_col + count * 4;
    let reserved16_col = name_len_col + count * 2;
    let elements_base = entry_off + aligned_base;
    for (index, record) in records.iter().enumerate() {
        let (name_off, name_len) = name_spans[index];
        let name_off = name_off.to_le_bytes();
        bank[name_off_col + index * 4..name_off_col + index * 4 + 4].copy_from_slice(&name_off);
        bank[name_len_col + index * 2..name_len_col + index * 2 + 2]
            .copy_from_slice(&name_len.to_le_bytes());
        bank[spk_off + index * 4..spk_off + index * 4 + 4]
            .copy_from_slice(&record.spk_id.to_le_bytes());
        bank[legacy_off + index * 4..legacy_off + index * 4 + 4]
            .copy_from_slice(&record.legacy_id.to_le_bytes());
        bank[class_off + index] = record.orbit_class;
        bank[cond_off + index] = record.condition_code;
        let mut flags = 0_u8;
        if !record.name.is_empty() {
            flags |= CATALOG_FLAG_ENTRY_HAS_NAME;
        }
        if record.elements.is_some() {
            flags |= CATALOG_FLAG_ENTRY_ELEMENTS_VALID;
        }
        bank[flags_off + index] = flags;
        bank[reserved8_off + index] = 0;
        bank[reserved16_col + index * 2..reserved16_col + index * 2 + 2]
            .copy_from_slice(&0_u16.to_le_bytes());
        if has_elements {
            let values = record
                .elements
                .as_ref()
                .map_or([0.0_f64; 8], Elements::columns);
            for (column, value) in values.iter().enumerate() {
                let column_off = elements_base + column * count * 8;
                bank[column_off + index * 8..column_off + index * 8 + 8]
                    .copy_from_slice(&value.to_le_bytes());
            }
        }
    }

    let align8 = |value: usize| -> usize { value.div_ceil(8) * 8 };
    let push_index = |bank: &mut Vec<u8>, bytes: &[u8]| -> (u64, u64) {
        if bytes.is_empty() {
            return (0, 0);
        }
        let off = align8(bank.len());
        bank.resize(off, 0);
        bank.extend_from_slice(bytes);
        (off as u64, bytes.len() as u64)
    };
    let mut key_index_bytes = Vec::with_capacity(key_index_len);
    for (record, (key_off, key_len)) in key_records.iter().zip(&key_spans) {
        key_index_bytes.extend_from_slice(&key_off.to_le_bytes());
        key_index_bytes.extend_from_slice(&key_len.to_le_bytes());
        key_index_bytes.push(record.kind);
        key_index_bytes.push(record.priority);
        key_index_bytes.extend_from_slice(&record.body_index.to_le_bytes());
        key_index_bytes.extend_from_slice(&0_u32.to_le_bytes());
    }
    let (key_index_off, key_index_len_written) = push_index(&mut bank, &key_index_bytes);
    let mut id_index_bytes = Vec::with_capacity(id_index_len);
    for record in &id_records {
        id_index_bytes.extend_from_slice(&record.id.to_le_bytes());
        id_index_bytes.extend_from_slice(&record.body_index.to_le_bytes());
        id_index_bytes.push(record.kind);
        id_index_bytes.push(record.priority);
        id_index_bytes.extend_from_slice(&0_u16.to_le_bytes());
        id_index_bytes.extend_from_slice(&0_u32.to_le_bytes());
    }
    let (id_index_off, id_index_len_written) = push_index(&mut bank, &id_index_bytes);
    let (string_off, string_len) = push_index(&mut bank, &pool);
    let bank_len = bank.len().div_ceil(64) * 64;
    bank.resize(bank_len, 0);

    bank[..8].copy_from_slice(&CATALOG_BANK_MAGIC);
    write_u16(&mut bank, 8, CATALOG_BANK_VERSION)?;
    write_u16(&mut bank, 10, CATALOG_BANK_HEADER_LEN as u16)?;
    write_u16(&mut bank, 12, 3)?;
    write_u16(&mut bank, 14, CATALOG_SCHEMA)?;
    write_u32(
        &mut bank,
        16,
        if has_elements {
            CATALOG_FLAG_HAS_ELEMENTS
        } else {
            0
        },
    )?;
    write_u32(
        &mut bank,
        20,
        u32::try_from(entry_count).map_err(|_| "entry count overflow")?,
    )?;
    write_u32(
        &mut bank,
        24,
        u32::try_from(key_records.len()).map_err(|_| "key count overflow")?,
    )?;
    write_u32(
        &mut bank,
        28,
        u32::try_from(id_records.len()).map_err(|_| "id count overflow")?,
    )?;
    write_u64(&mut bank, 32, bank_len as u64)?;
    write_u64(&mut bank, 40, entry_off as u64)?;
    write_u64(&mut bank, 48, entry_len as u64)?;
    write_u64(&mut bank, 56, key_index_off)?;
    write_u64(&mut bank, 64, key_index_len_written)?;
    write_u64(&mut bank, 72, id_index_off)?;
    write_u64(&mut bank, 80, id_index_len_written)?;
    write_u64(&mut bank, 88, string_off)?;
    write_u64(&mut bank, 96, string_len)?;
    bank[104] = 1; // frame scheme: NAIF
    bank[105] = 2; // time scale: TT
    write_u16(&mut bank, 106, 0)?;
    write_i32(&mut bank, 108, 17)?; // ECLIPJ2000
    write_u32(&mut bank, 112, 0)?;
    write_u32(&mut bank, 116, 0)?;
    write_u64(&mut bank, 120, 0)?; // ext_off
    write_u64(&mut bank, 128, 0)?; // ext_len
    write_u64(&mut bank, 136, 0)?; // required_features
    // 144..256 reserved zero (already zero).

    let bank_offset = container4::HEADER_LEN + container4::SECTION_LEN;
    debug_assert_eq!(bank_offset % 64, 0);
    let bank_end = bank_offset + bank_len;
    let (metadata_offset, metadata_len, content_len) = if metadata.is_empty() {
        (0_usize, 0_usize, bank_end)
    } else {
        if metadata.len() > 1024 * 1024 {
            return Err(format!(
                "container metadata is {} bytes, exceeds 1 MiB limit",
                metadata.len()
            ));
        }
        let offset = align8(bank_end);
        let len = metadata.len();
        let end = offset
            .checked_add(len)
            .ok_or_else(|| "metadata size overflow".to_string())?;
        let content_len = end
            .checked_add(63)
            .map(|value| value & !63)
            .ok_or_else(|| "container size overflow".to_string())?;
        (offset, len, content_len)
    };
    if content_len % 64 != 0 {
        return Err("content length is not 64-byte aligned".to_string());
    }
    let mut bytes = vec![0_u8; content_len];
    bytes[bank_offset..bank_offset + bank_len].copy_from_slice(&bank);
    if metadata_len != 0 {
        bytes[metadata_offset..metadata_offset + metadata_len].copy_from_slice(metadata.as_bytes());
    }
    // Service section record at offset 128.
    let section = container4::HEADER_LEN;
    write_u16(&mut bytes, section + 8, 9)?; // term_schema = UniversalV6
    bytes[section + 10] = 3; // bank_kind = catalog
    let (validity_start, validity_end) = epoch_range.unwrap_or((0.0, 0.0));
    write_f64(&mut bytes, section + 16, validity_start)?;
    write_f64(&mut bytes, section + 24, validity_end)?;
    write_u64(&mut bytes, section + 32, bank_offset as u64)?;
    write_u64(&mut bytes, section + 40, bank_len as u64)?;
    write_u64(&mut bytes, section + 48, entry_count as u64)?;
    write_u32(&mut bytes, section + 64, CATALOG_SERVICE_ID)?;
    write_u16(&mut bytes, section + 68, CATALOG_SCHEMA)?;
    let header = container4::encode_header_v6(
        0,
        1,
        content_len as u64,
        metadata_offset as u64,
        metadata_len as u64,
        0,
        0,
        content_len as u64,
        [0_u8; 32],
    );
    bytes[..container4::HEADER_LEN].copy_from_slice(&header);
    let (payload_sha256, _chunks) = container4::seal_container_v6(&mut bytes)?;
    let file_sha256 = sha256::hash(&bytes);
    Ok(BuildOutput {
        bytes,
        entry_count,
        key_count: key_records.len(),
        id_count: id_records.len(),
        has_elements,
        bank_len,
        epoch_range,
        file_sha256,
        payload_sha256,
    })
}

/// Writes `bytes` to `path` atomically via `<path>.part` in the same directory.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if path.file_name().is_none() {
        return Err(format!("{}: invalid output path", path.display()));
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
        }
    }
    let mut part = path.as_os_str().to_os_string();
    part.push(".part");
    let part = std::path::PathBuf::from(part);
    let write_result = (|| -> Result<(), String> {
        let mut file =
            File::create(&part).map_err(|error| format!("{}: {error}", part.display()))?;
        file.write_all(bytes)
            .map_err(|error| format!("{}: {error}", part.display()))?;
        file.sync_all()
            .map_err(|error| format!("{}: {error}", part.display()))?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = fs::remove_file(&part);
        return Err(error);
    }
    fs::rename(&part, path).map_err(|error| {
        let _ = fs::remove_file(&part);
        format!("{}: {error}", path.display())
    })
}

fn write_u16(bytes: &mut [u8], offset: usize, value: u16) -> Result<(), String> {
    let slice = bytes
        .get_mut(offset..offset + 2)
        .ok_or_else(|| "internal write bounds error".to_string())?;
    slice.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

fn write_u32(bytes: &mut [u8], offset: usize, value: u32) -> Result<(), String> {
    let slice = bytes
        .get_mut(offset..offset + 4)
        .ok_or_else(|| "internal write bounds error".to_string())?;
    slice.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

fn write_i32(bytes: &mut [u8], offset: usize, value: i32) -> Result<(), String> {
    let slice = bytes
        .get_mut(offset..offset + 4)
        .ok_or_else(|| "internal write bounds error".to_string())?;
    slice.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

fn write_u64(bytes: &mut [u8], offset: usize, value: u64) -> Result<(), String> {
    let slice = bytes
        .get_mut(offset..offset + 8)
        .ok_or_else(|| "internal write bounds error".to_string())?;
    slice.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

fn write_f64(bytes: &mut [u8], offset: usize, value: f64) -> Result<(), String> {
    let slice = bytes
        .get_mut(offset..offset + 8)
        .ok_or_else(|| "internal write bounds error".to_string())?;
    slice.copy_from_slice(&value.to_le_bytes());
    Ok(())
}
