//! Independent v6 container and `OCTCAT1` bank verifier/inspector.
//!
//! Because `xtask` is intentionally standalone (no dependency on the library
//! crates), this module mirrors the v6 header/checksum and catalog validation
//! rules from `docs/design/v6-small-bodies.md` and `octant-data`'s
//! `catalog.rs`. Every offset is checked with `get`/`checked_*`, padding bytes
//! must be zero, numeric fields must be finite and indexes must be strictly
//! sorted. It never panics on untrusted bytes.

use crate::catalog::json;
use crate::catalog::model::{Elements, normalize_key};
use crate::container4;
use crate::sha256;

const HEADER_LEN: usize = 128;
const SECTION_LEN: usize = 128;
const BANK_HEADER_LEN: usize = 256;
const MAX_ENTRIES: usize = 10_000_000;
const MAX_SECTIONS: usize = 65_536;
const MAX_INDEX_ENTRIES: usize = 50_000_000;
const MAX_STRING_LEN: usize = 4096;
const MAX_METADATA_LEN: usize = 1024 * 1024;

type SectionKey = (u16, i32, i32, u8, i32, u8, u32, u8);

/// One decoded catalog entry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntryView<'a> {
    pub index: u32,
    pub spk_id: i32,
    pub legacy_id: i32,
    pub orbit_class: u8,
    pub condition_code: u8,
    pub flags: u8,
    pub name: &'a str,
    pub elements: Option<Elements>,
}

/// Resolution result of the tiny inspector resolver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolveError {
    NotFound,
    Ambiguous { candidates: usize },
    AmbiguousName { candidates: usize },
}

/// Validated view over a catalog v6 container.
pub struct CatalogView<'a> {
    bytes: &'a [u8],
    metadata: Option<&'a [u8]>,
    bank: &'a [u8],
    entry_count: usize,
    key_count: usize,
    id_count: usize,
    has_elements: bool,
    entry_off: usize,
    key_index_off: usize,
    id_index_off: usize,
    string_off: usize,
    string_len: usize,
}

/// Summary printed by `xtask catalog verify`.
#[derive(Debug)]
pub struct VerifySummary {
    pub bytes: usize,
    pub entry_count: usize,
    pub key_count: usize,
    pub id_count: usize,
    pub has_elements: bool,
    pub key_len: usize,
    pub metadata_len: usize,
    pub file_sha256: [u8; 32],
}

impl<'a> CatalogView<'a> {
    pub const fn entry_count(&self) -> usize {
        self.entry_count
    }

    #[allow(dead_code)]
    pub const fn key_count(&self) -> usize {
        self.key_count
    }

    #[allow(dead_code)]
    pub const fn id_count(&self) -> usize {
        self.id_count
    }

    #[allow(dead_code)]
    pub const fn has_elements(&self) -> bool {
        self.has_elements
    }

    pub const fn metadata(&self) -> Option<&[u8]> {
        self.metadata
    }

    #[allow(dead_code)]
    pub const fn bank_len(&self) -> usize {
        self.bank.len()
    }

    #[allow(dead_code)]
    pub fn file_sha256(&self) -> [u8; 32] {
        sha256::hash(self.bytes)
    }

    pub fn summary(&self) -> VerifySummary {
        VerifySummary {
            bytes: self.bytes.len(),
            entry_count: self.entry_count,
            key_count: self.key_count,
            id_count: self.id_count,
            has_elements: self.has_elements,
            key_len: self.bank.len(),
            metadata_len: self.metadata.map_or(0, <[u8]>::len),
            file_sha256: sha256::hash(self.bytes),
        }
    }

    fn string_pool(&self) -> &'a [u8] {
        self.bank
            .get(self.string_off..self.string_off + self.string_len)
            .unwrap_or(&[])
    }

    /// Decodes one entry by index.
    pub fn entry(&self, index: usize) -> Option<EntryView<'a>> {
        if index >= self.entry_count {
            return None;
        }
        let count = self.entry_count;
        let base = self.entry_off;
        let spk_off = base;
        let legacy_off = spk_off + count * 4;
        let class_off = legacy_off + count * 4;
        let cond_off = class_off + count;
        let flags_off = cond_off + count;
        let name_off_col = flags_off + 2 * count;
        let name_len_col = name_off_col + count * 4;
        let spk_id = read_i32(self.bank, spk_off + index * 4)?;
        let legacy_id = read_i32(self.bank, legacy_off + index * 4)?;
        let orbit_class = *self.bank.get(class_off + index)?;
        let condition_code = *self.bank.get(cond_off + index)?;
        let flags = *self.bank.get(flags_off + index)?;
        let name_off_raw = read_u32(self.bank, name_off_col + index * 4)?;
        let name_len = usize::from(read_u16(self.bank, name_len_col + index * 2)?);
        let name_off = usize::try_from(name_off_raw).ok()?;
        let name_bytes = self
            .string_pool()
            .get(name_off..name_off.checked_add(name_len)?)?;
        let name = std::str::from_utf8(name_bytes).ok()?;
        let elements = if self.has_elements && flags & 1 != 0 {
            let aligned = (count.checked_mul(20)? + 7) & !7;
            let elements_base = base.checked_add(aligned)?;
            let stride = count.checked_mul(8)?;
            let read_column = |column: usize| -> Option<f64> {
                let column_off = elements_base.checked_add(column.checked_mul(stride)?)?;
                read_f64(self.bank, column_off.checked_add(index.checked_mul(8)?)?)
            };
            Some(Elements {
                epoch_jd_tt: read_column(0)?,
                semi_major_axis_au: read_column(1)?,
                eccentricity: read_column(2)?,
                inclination_rad: read_column(3)?,
                ascending_node_rad: read_column(4)?,
                arg_periapsis_rad: read_column(5)?,
                mean_anomaly_rad: read_column(6)?,
                mean_motion_rad_day: read_column(7)?,
            })
        } else {
            None
        };
        Some(EntryView {
            index: u32::try_from(index).ok()?,
            spk_id,
            legacy_id,
            orbit_class,
            condition_code,
            flags,
            name,
            elements,
        })
    }

    fn key_record(&self, index: usize) -> Option<(&'a [u8], u8, u8, u32, &'a str)> {
        if index >= self.key_count {
            return None;
        }
        let base = self.key_index_off.checked_add(index.checked_mul(16)?)?;
        let key_off = usize::try_from(read_u32(self.bank, base)?).ok()?;
        let key_len = usize::from(read_u16(self.bank, base + 4)?);
        let kind = *self.bank.get(base + 6)?;
        let priority = *self.bank.get(base + 7)?;
        let body_index = read_u32(self.bank, base + 8)?;
        let key_bytes = {
            let start = self.string_off.checked_add(key_off)?;
            let end = start.checked_add(key_len)?;
            self.bank.get(start..end)?
        };
        let key = std::str::from_utf8(key_bytes).ok()?;
        Some((key_bytes, kind, priority, body_index, key))
    }

    fn id_record(&self, index: usize) -> Option<(i32, u8, u8, u32)> {
        if index >= self.id_count {
            return None;
        }
        let base = self.id_index_off.checked_add(index.checked_mul(16)?)?;
        let id = read_i32(self.bank, base)?;
        let body_index = read_u32(self.bank, base + 4)?;
        let kind = *self.bank.get(base + 8)?;
        let priority = *self.bank.get(base + 9)?;
        Some((id, kind, priority, body_index))
    }

    /// Returns epoch range over entries with valid elements.
    pub fn epoch_range(&self) -> Option<(f64, f64)> {
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for index in 0..self.entry_count {
            if let Some(elements) = self.entry(index).and_then(|entry| entry.elements) {
                min = min.min(elements.epoch_jd_tt);
                max = max.max(elements.epoch_jd_tt);
            }
        }
        (min.is_finite() && max.is_finite()).then_some((min, max))
    }

    /// Resolves a normalized name/designation/alias key.
    pub fn resolve_name(&self, query: &str) -> Result<EntryView<'a>, ResolveError> {
        let Some(normalized) = normalize_key(query) else {
            return Err(ResolveError::NotFound);
        };
        let needle = normalized.as_bytes();
        // Binary search for the first key record with key >= needle.
        let mut low = 0_usize;
        let mut high = self.key_count;
        while low < high {
            let mid = low + (high - low) / 2;
            let Some((key, _, _, _, _)) = self.key_record(mid) else {
                return Err(ResolveError::NotFound);
            };
            if key < needle {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let mut best_priority = None;
        let mut best_bodies: Vec<u32> = Vec::new();
        let mut index = low;
        while index < self.key_count {
            let Some((key, _, priority, body_index, _)) = self.key_record(index) else {
                break;
            };
            if key != needle {
                break;
            }
            match best_priority {
                None => {
                    best_priority = Some(priority);
                    best_bodies.push(body_index);
                }
                Some(best) if priority > best => {
                    best_priority = Some(priority);
                    best_bodies.clear();
                    best_bodies.push(body_index);
                }
                Some(best) if priority == best => {
                    if !best_bodies.contains(&body_index) {
                        best_bodies.push(body_index);
                    }
                }
                Some(_) => {}
            }
            index += 1;
        }
        match best_bodies.as_slice() {
            [] => Err(ResolveError::NotFound),
            [body] => self.entry(*body as usize).ok_or(ResolveError::NotFound),
            bodies => Err(ResolveError::AmbiguousName {
                candidates: bodies.len(),
            }),
        }
    }

    /// Resolves an identifier (primary SPK, legacy SPK, MPC or other).
    pub fn resolve_id(&self, query: i32) -> Result<EntryView<'a>, ResolveError> {
        let mut low = 0_usize;
        let mut high = self.id_count;
        while low < high {
            let mid = low + (high - low) / 2;
            let Some((id, _, _, _)) = self.id_record(mid) else {
                return Err(ResolveError::NotFound);
            };
            if id < query {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let mut best_priority = None;
        let mut best_bodies: Vec<u32> = Vec::new();
        let mut index = low;
        while index < self.id_count {
            let Some((id, _, priority, body_index)) = self.id_record(index) else {
                break;
            };
            if id != query {
                break;
            }
            match best_priority {
                None => {
                    best_priority = Some(priority);
                    best_bodies.push(body_index);
                }
                Some(best) if priority > best => {
                    best_priority = Some(priority);
                    best_bodies.clear();
                    best_bodies.push(body_index);
                }
                Some(best) if priority == best => {
                    if !best_bodies.contains(&body_index) {
                        best_bodies.push(body_index);
                    }
                }
                Some(_) => {}
            }
            index += 1;
        }
        match best_bodies.as_slice() {
            [] => Err(ResolveError::NotFound),
            [body] => self.entry(*body as usize).ok_or(ResolveError::NotFound),
            bodies => Err(ResolveError::Ambiguous {
                candidates: bodies.len(),
            }),
        }
    }

    /// Returns all decoded keys for inspection (bounded by caller's print).
    pub fn keys(&self, limit: usize) -> Vec<(&'a str, u8, u8, u32)> {
        let mut out = Vec::new();
        for index in 0..self.key_count.min(limit) {
            if let Some((_, kind, priority, body, key)) = self.key_record(index) {
                out.push((key, kind, priority, body));
            }
        }
        out
    }
}

/// Verifies a complete `.octant` v6 catalog container and returns a view.
///
/// Besides the header and chunked SHA-256 tree, the section table may contain
/// several service sections (`bank_kind = 3` catalog / `4` auxiliary shell);
/// exactly one `OCTCAT1` catalog section (`series_id = 1`, `bank_mode = 1`) is
/// required, and the catalog bank is validated independently (including its
/// optional `OCTEXT1` extension block and `required_features` mask).
pub fn verify_bytes(bytes: &[u8]) -> Result<CatalogView<'_>, String> {
    if bytes.len() < HEADER_LEN {
        return Err(format!(
            "container is {} bytes, shorter than the 128-byte header",
            bytes.len()
        ));
    }
    if bytes.get(..8) != Some(&b"OCTANT\0\0"[..]) {
        return Err("bad container magic (expected OCTANT\\0\\0)".to_string());
    }
    let version = read_u16(bytes, 8).ok_or("truncated header")?;
    if version != 6 {
        return Err(format!("unsupported format_version {version} (expected 6)"));
    }
    if read_u16(bytes, 10) != Some(128) {
        return Err("header_len must be 128".to_string());
    }
    if read_u32(bytes, 12) != Some(0x0102_0304) {
        return Err("bad endianness marker".to_string());
    }
    let flags = read_u32(bytes, 16).ok_or("truncated flags")?;
    if flags & !0b111 != 0 {
        return Err(format!("unknown header flags 0x{flags:x}"));
    }
    if flags & (1 << 2) == 0 {
        return Err("CHUNKED_SHA256 header flag is required in v6".to_string());
    }
    if read_u16(bytes, 22) != Some(0) {
        return Err("header reserved field 22..24 is non-zero".to_string());
    }
    let total_len = read_u64(bytes, 24).ok_or("truncated total_len")?;
    if total_len != bytes.len() as u64 {
        return Err(format!(
            "total_len {total_len} does not match file size {}",
            bytes.len()
        ));
    }
    if bytes.len() % 64 != 0 {
        return Err("container length is not a multiple of 64".to_string());
    }
    if read_u64(bytes, 32) != Some(128) {
        return Err("section_table_offset must be 128".to_string());
    }
    let table_len = read_u64(bytes, 40).ok_or("truncated section_table_len")?;
    let section_count = read_u32(bytes, 48).ok_or("truncated section_count")? as usize;
    if section_count == 0 || section_count > MAX_SECTIONS {
        return Err(format!(
            "catalog container section_count {section_count} is zero or exceeds {MAX_SECTIONS}"
        ));
    }
    let expected_table_len = u64::try_from(section_count)
        .ok()
        .and_then(|count| count.checked_mul(SECTION_LEN as u64))
        .ok_or("section table length overflow")?;
    if table_len != expected_table_len {
        return Err(format!(
            "section_table_len {table_len} does not match {section_count} sections"
        ));
    }
    let required_features = read_u32(bytes, 52).ok_or("truncated required_features")?;
    if required_features != 0 {
        return Err(format!(
            "unsupported container required_features 0x{required_features:x}"
        ));
    }
    let payload_root = bytes.get(56..88).ok_or("truncated payload root")?;
    let metadata_offset = read_u64(bytes, 88).ok_or("truncated metadata_offset")?;
    let metadata_len = read_u64(bytes, 96).ok_or("truncated metadata_len")?;
    let index_offset = read_u64(bytes, 104).ok_or("truncated index_offset")?;
    let index_len = read_u64(bytes, 112).ok_or("truncated index_len")?;
    let chunk_table_offset = read_u64(bytes, 120).ok_or("truncated chunk_table_offset")?;
    if (flags & 1 != 0) != (metadata_len != 0) || (metadata_offset == 0) != (metadata_len == 0) {
        return Err("metadata flag/offset/len are inconsistent".to_string());
    }
    if (flags & 2 != 0) != (index_len != 0) || (index_offset == 0) != (index_len == 0) {
        return Err("index flag/offset/len are inconsistent".to_string());
    }
    let table_end = 128_u64
        .checked_add(table_len)
        .ok_or("section table end overflow")?;
    if table_end > bytes.len() as u64 {
        return Err("section table exceeds the container".to_string());
    }
    if chunk_table_offset < table_end
        || chunk_table_offset > total_len
        || chunk_table_offset < HEADER_LEN as u64 + 1
        || chunk_table_offset % 64 != 0
    {
        return Err("chunk_table_offset is misaligned or outside the container".to_string());
    }
    if metadata_len != 0 {
        if metadata_len > MAX_METADATA_LEN as u64 {
            return Err("metadata exceeds 1 MiB limit".to_string());
        }
        if metadata_offset % 8 != 0 || metadata_offset < table_end {
            return Err("metadata region is misaligned or overlaps the section table".to_string());
        }
        let end = metadata_offset
            .checked_add(metadata_len)
            .ok_or("metadata end overflow")?;
        if end > chunk_table_offset {
            return Err("metadata region exceeds content".to_string());
        }
    }
    if index_len != 0 {
        if index_offset % 8 != 0 || index_offset < table_end {
            return Err("index region is misaligned or overlaps the section table".to_string());
        }
        let end = index_offset
            .checked_add(index_len)
            .ok_or("index end overflow")?;
        if end > chunk_table_offset {
            return Err("index region exceeds content".to_string());
        }
    }
    if metadata_len != 0 && index_len != 0 {
        let metadata_end = metadata_offset.saturating_add(metadata_len);
        let index_end = index_offset.saturating_add(index_len);
        if metadata_offset < index_end && index_offset < metadata_end {
            return Err("metadata and index regions overlap".to_string());
        }
    }
    // Verify chunked SHA-256 integrity.
    let content = bytes
        .get(HEADER_LEN..chunk_table_offset as usize)
        .ok_or("truncated content")?;
    let hashed_len = content.len() as u64;
    if hashed_len == 0 {
        return Err("empty container payload".to_string());
    }
    let chunk_count = container4::chunk_count_for(hashed_len);
    let chunk_table_len = chunk_count
        .checked_mul(32)
        .ok_or("chunk table size overflow")?;
    let chunk_table_end = chunk_table_offset
        .checked_add(chunk_table_len)
        .ok_or("chunk table end overflow")?;
    let expected_total = chunk_table_end.div_ceil(64) * 64;
    if expected_total != total_len {
        return Err(format!(
            "total_len {total_len} does not match expected chunked length {expected_total}"
        ));
    }
    let table_bytes = bytes
        .get(chunk_table_offset as usize..chunk_table_end as usize)
        .ok_or("truncated chunk digest table")?;
    let digests = container4::chunk_digests(content);
    if digests.len() as u64 != chunk_count {
        return Err("internal chunk count mismatch".to_string());
    }
    for (index, digest) in digests.iter().enumerate() {
        let stored = table_bytes
            .get(index * 32..index * 32 + 32)
            .ok_or("truncated chunk digest")?;
        if stored != digest {
            return Err(format!("chunk digest mismatch at chunk {index}"));
        }
    }
    let root = container4::root_digest(hashed_len, &digests);
    if payload_root != root.as_slice() {
        return Err("payload root SHA-256 mismatch".to_string());
    }
    let tail = bytes
        .get(chunk_table_end as usize..)
        .ok_or("truncated tail")?;
    if tail.iter().any(|byte| *byte != 0) {
        return Err("non-zero trailing padding after chunk table".to_string());
    }

    let metadata = if metadata_len == 0 {
        None
    } else {
        let slice = bytes
            .get(metadata_offset as usize..(metadata_offset + metadata_len) as usize)
            .ok_or("truncated metadata")?;
        let text = std::str::from_utf8(slice).map_err(|_| "metadata is not valid UTF-8")?;
        let parsed = json::parse(text.as_bytes()).map_err(|e| format!("metadata JSON: {e}"))?;
        if !matches!(parsed, json::Value::Object(_)) {
            return Err("metadata JSON must be an object".to_string());
        }
        Some(slice)
    };

    let terms_start = usize::try_from(table_end).map_err(|_| "section table too large")?;
    let mut terms_end = chunk_table_offset;
    if metadata_len != 0 {
        terms_end = terms_end.min(metadata_offset);
    }
    if index_len != 0 {
        terms_end = terms_end.min(index_offset);
    }

    let mut previous_end = terms_start;
    let mut previous_key: Option<SectionKey> = None;
    let mut catalog: Option<(&[u8], BankView)> = None;
    for index in 0..section_count {
        let base = HEADER_LEN + index * SECTION_LEN;
        let raw = bytes
            .get(base..base + SECTION_LEN)
            .ok_or("truncated section record")?;
        let term_schema = read_u16(raw, 8).ok_or("truncated term_schema")?;
        if term_schema != 9 {
            return Err(format!(
                "section {index}: term_schema {term_schema} must be 9"
            ));
        }
        let bank_kind = *raw.get(10).ok_or("truncated bank_kind")?;
        if bank_kind != 3 && bank_kind != 4 {
            return Err(format!(
                "section {index}: unsupported bank_kind {bank_kind} in catalog container"
            ));
        }
        let body_id = read_u16(raw, 0).ok_or("truncated body_id")?;
        let frame_scheme = *raw.get(2).ok_or("truncated frame_scheme")?;
        let coordinate_system = *raw.get(3).ok_or("truncated coordinate_system")?;
        let units = read_u16(raw, 4).ok_or("truncated units")?;
        let time_scale = *raw.get(6).ok_or("truncated time_scale")?;
        let kind = *raw.get(7).ok_or("truncated kind")?;
        let coordinate = *raw.get(11).ok_or("truncated coordinate")?;
        let frame_id = read_i32(raw, 12).ok_or("truncated frame_id")?;
        let target = read_i32(raw, 56).ok_or("truncated target")?;
        let center = read_i32(raw, 60).ok_or("truncated center")?;
        let alpha = *raw.get(70).ok_or("truncated alpha")?;
        let time_unit = *raw.get(71).ok_or("truncated time_unit")?;
        let flags = read_u32(raw, 72).ok_or("truncated section flags")?;
        if body_id != 0
            || frame_scheme != 0
            || coordinate_system != 0
            || units != 0
            || time_scale != 0
            || kind != 0
            || coordinate != 0
            || frame_id != 0
            || target != 0
            || center != 0
            || alpha != 0
            || time_unit != 0
            || flags != 0
        {
            return Err(format!(
                "section {index}: service section has non-zero analytical fields"
            ));
        }
        if raw[76..80].iter().any(|byte| *byte != 0)
            || raw[80..113].iter().any(|byte| *byte != 0)
            || raw[113..128].iter().any(|byte| *byte != 0)
        {
            return Err(format!(
                "section {index}: service section has non-zero reserved fields"
            ));
        }
        let validity_start = read_f64(raw, 16).ok_or("truncated validity_start")?;
        let validity_end = read_f64(raw, 24).ok_or("truncated validity_end")?;
        if !validity_start.is_finite() || !validity_end.is_finite() || validity_start > validity_end
        {
            return Err(format!("section {index}: invalid service validity window"));
        }
        let series_id = read_u32(raw, 64).ok_or("truncated series_id")?;
        if series_id == 0 {
            return Err(format!(
                "section {index}: service series_id must be non-zero"
            ));
        }
        let bank_mode = read_u16(raw, 68).ok_or("truncated bank_mode")?;
        if bank_kind == 3 {
            if series_id != 1 {
                return Err(format!(
                    "section {index}: catalog series_id must be 1, found {series_id}"
                ));
            }
            if bank_mode != 1 {
                return Err(format!(
                    "section {index}: catalog bank_mode must be 1, found {bank_mode}"
                ));
            }
        } else if !(1..=4).contains(&bank_mode) {
            return Err(format!(
                "section {index}: auxiliary service bank_mode {bank_mode} is invalid"
            ));
        }
        let term_offset = read_u64(raw, 32).ok_or("truncated term_offset")?;
        let term_len = read_u64(raw, 40).ok_or("truncated term_len")?;
        let term_count = read_u64(raw, 48).ok_or("truncated term_count")?;
        if term_offset % 64 != 0 || term_offset < table_end {
            return Err(format!(
                "section {index}: term_offset is misaligned or overlaps the section table"
            ));
        }
        if term_len == 0 || term_len % 64 != 0 {
            return Err(format!(
                "section {index}: term_len is zero or not 64-byte aligned"
            ));
        }
        if term_count == 0 || term_count > MAX_ENTRIES as u64 {
            return Err(format!(
                "section {index}: term_count is zero or exceeds limit"
            ));
        }
        let term_end = term_offset
            .checked_add(term_len)
            .ok_or("section term_end overflow")?;
        let offset_usize =
            usize::try_from(term_offset).map_err(|_| "section term_offset too large")?;
        if offset_usize < previous_end {
            return Err(format!("section {index} overlaps the previous section"));
        }
        if term_end > terms_end {
            return Err(format!(
                "section {index}: bank extends past the term region or metadata/index"
            ));
        }
        let key = (
            body_id,
            target,
            center,
            frame_scheme,
            frame_id,
            coordinate,
            series_id,
            alpha,
        );
        if let Some(previous) = previous_key {
            if key <= previous {
                return Err(format!("section {index}: section key is not increasing"));
            }
        }
        previous_key = Some(key);
        previous_end = term_end as usize;
        if bank_kind == 3 {
            if catalog.is_some() {
                return Err("catalog container has more than one OCTCAT1 section".to_string());
            }
            let bank = bytes
                .get(offset_usize..term_end as usize)
                .ok_or("truncated catalog bank")?;
            let bank_view = verify_bank(bank, term_count as usize)?;
            catalog = Some((bank, bank_view));
        }
    }
    let (bank, bank_view) = catalog.ok_or("catalog container has no OCTCAT1 catalog section")?;

    let metadata_end = if metadata_len == 0 {
        0
    } else {
        metadata_offset
            .checked_add(metadata_len)
            .ok_or("metadata end overflow")?
    };
    let index_end = if index_len == 0 {
        0
    } else {
        index_offset
            .checked_add(index_len)
            .ok_or("index end overflow")?
    };
    let content_end = chunk_table_offset.max(metadata_end).max(index_end);
    let start = content_end.max(previous_end as u64);
    if start > chunk_table_offset {
        return Err("container content extends past chunk_table_offset".to_string());
    }
    let tail = chunk_table_offset - start;
    if tail >= 64 {
        return Err("container has more than 63 bytes of trailing content padding".to_string());
    }
    if bytes
        .get(start as usize..chunk_table_offset as usize)
        .is_none_or(|slice| slice.iter().any(|byte| *byte != 0))
    {
        return Err("non-zero trailing content padding".to_string());
    }

    Ok(CatalogView {
        bytes,
        metadata,
        bank,
        entry_count: bank_view.entry_count,
        key_count: bank_view.key_count,
        id_count: bank_view.id_count,
        has_elements: bank_view.has_elements,
        entry_off: bank_view.entry_off,
        key_index_off: bank_view.key_index_off,
        id_index_off: bank_view.id_index_off,
        string_off: bank_view.string_off,
        string_len: bank_view.string_len,
    })
}

struct BankView {
    entry_count: usize,
    key_count: usize,
    id_count: usize,
    has_elements: bool,
    entry_off: usize,
    key_index_off: usize,
    id_index_off: usize,
    string_off: usize,
    string_len: usize,
}

/// Verifies an `OCTCAT1` bank slice independently (also used by unit tests).
fn verify_bank(bytes: &[u8], expected_term_count: usize) -> Result<BankView, String> {
    if bytes.len() < BANK_HEADER_LEN || bytes.len() % 64 != 0 {
        return Err("OCTCAT1 bank is too short or not 64-byte aligned".to_string());
    }
    if bytes.get(..8) != Some(&b"OCTCAT1\0"[..]) {
        return Err("bad OCTCAT1 magic".to_string());
    }
    let version = read_u16(bytes, 8).ok_or("truncated bank header")?;
    if version != 1 {
        return Err(format!("unsupported OCTCAT1 bank_version {version}"));
    }
    if read_u16(bytes, 10) != Some(256)
        || read_u16(bytes, 12) != Some(3)
        || read_u16(bytes, 14) != Some(1)
    {
        return Err("invalid OCTCAT1 header_len/bank_kind/schema".to_string());
    }
    let flags = read_u32(bytes, 16).ok_or("truncated bank flags")?;
    if flags & !1 != 0 {
        return Err(format!("unknown OCTCAT1 flags 0x{flags:x}"));
    }
    let has_elements = flags & 1 != 0;
    let entry_count = read_u32(bytes, 20).ok_or("truncated entry_count")? as usize;
    let key_count = read_u32(bytes, 24).ok_or("truncated key_count")? as usize;
    let id_count = read_u32(bytes, 28).ok_or("truncated id_count")? as usize;
    if entry_count == 0 || entry_count > MAX_ENTRIES {
        return Err("OCTCAT1 entry_count is zero or exceeds limit".to_string());
    }
    if key_count > MAX_INDEX_ENTRIES || id_count > MAX_INDEX_ENTRIES {
        return Err("OCTCAT1 index count exceeds limit".to_string());
    }
    if entry_count != expected_term_count {
        return Err(format!(
            "OCTCAT1 entry_count {entry_count} != section term_count {expected_term_count}"
        ));
    }
    let bank_len = read_u64(bytes, 32).ok_or("truncated bank_len")?;
    if bank_len != bytes.len() as u64 {
        return Err("OCTCAT1 bank_len does not match section term_len".to_string());
    }
    let entry_off = usize::try_from(read_u64(bytes, 40).ok_or("truncated entry_off")?)
        .map_err(|_| "entry_off overflow")?;
    let entry_len = usize::try_from(read_u64(bytes, 48).ok_or("truncated entry_len")?)
        .map_err(|_| "entry_len overflow")?;
    let expected_entry_len = entry_count
        .checked_mul(20)
        .and_then(|value| value.checked_add(7).map(|v| v & !7))
        .and_then(|value| {
            if has_elements {
                value.checked_add(entry_count.checked_mul(64)?)
            } else {
                Some(value)
            }
        })
        .ok_or("entry_len overflow")?;
    if entry_len != expected_entry_len {
        return Err(format!(
            "OCTCAT1 entry_len {entry_len} != expected {expected_entry_len}"
        ));
    }
    if entry_off % 64 != 0 || entry_off < BANK_HEADER_LEN {
        return Err("OCTCAT1 entry_off is misaligned or overlaps header".to_string());
    }
    let entry_end = entry_off
        .checked_add(entry_len)
        .ok_or("entry block end overflow")?;
    if entry_end > bytes.len() {
        return Err("OCTCAT1 entry block exceeds bank".to_string());
    }
    let key_index_off = read_u64(bytes, 56).ok_or("truncated key_index_off")?;
    let key_index_len = read_u64(bytes, 64).ok_or("truncated key_index_len")?;
    let expected_key_len = key_count as u64 * 16;
    if key_index_len != expected_key_len {
        return Err("OCTCAT1 key_index_len does not match key_count".to_string());
    }
    let key_region = optional_region(key_index_off, key_index_len, 8, bytes.len())?;
    let id_index_off = read_u64(bytes, 72).ok_or("truncated id_index_off")?;
    let id_index_len = read_u64(bytes, 80).ok_or("truncated id_index_len")?;
    let expected_id_len = id_count as u64 * 16;
    if id_index_len != expected_id_len {
        return Err("OCTCAT1 id_index_len does not match id_count".to_string());
    }
    let id_region = optional_region(id_index_off, id_index_len, 8, bytes.len())?;
    let string_off = read_u64(bytes, 88).ok_or("truncated string_off")?;
    let string_len = read_u64(bytes, 96).ok_or("truncated string_len")?;
    let string_region = optional_region(string_off, string_len, 8, bytes.len())?;
    if bytes.get(104) != Some(&1)
        || bytes.get(105) != Some(&2)
        || read_u16(bytes, 106) != Some(0)
        || read_i32(bytes, 108) != Some(17)
        || read_u32(bytes, 112) != Some(0)
        || read_u32(bytes, 116) != Some(0)
        || bytes
            .get(144..BANK_HEADER_LEN)
            .is_none_or(|slice| slice.iter().any(|byte| *byte != 0))
    {
        return Err("OCTCAT1 element frame/header reserved fields are invalid".to_string());
    }
    let ext_off = read_u64(bytes, 120).ok_or("truncated ext_off")?;
    let ext_len = read_u64(bytes, 128).ok_or("truncated ext_len")?;
    let required_features = read_u64(bytes, 136).ok_or("truncated required_features")?;
    if required_features != 0 {
        return Err(format!(
            "unsupported OCTCAT1 required_features 0x{required_features:x}"
        ));
    }
    let extension = validate_catalog_extension(bytes, ext_off, ext_len)?;
    let mut regions: Vec<(usize, usize)> = vec![(entry_off, entry_end)];
    for region in [key_region, id_region, string_region, extension]
        .into_iter()
        .flatten()
    {
        regions.push(region);
    }
    for i in 0..regions.len() {
        for j in (i + 1)..regions.len() {
            if regions[i].0 < regions[j].1 && regions[j].0 < regions[i].1 {
                return Err("OCTCAT1 regions overlap".to_string());
            }
        }
    }
    regions.sort_by_key(|region| region.0);
    let mut cursor = BANK_HEADER_LEN;
    for (start, end) in &regions {
        if *start < cursor {
            return Err("OCTCAT1 regions overlap or precede header".to_string());
        }
        ensure_zero(bytes, cursor, *start)?;
        cursor = *end;
    }
    ensure_zero(bytes, cursor, bytes.len())?;

    let pool = string_region
        .map(|(start, end)| &bytes[start..end])
        .unwrap_or(&[]);
    if std::str::from_utf8(pool).is_err() {
        return Err("catalog string pool is not valid UTF-8".to_string());
    }
    if pool.iter().any(|byte| *byte < 0x20 || *byte == 0x7f) {
        return Err("catalog string pool contains control characters".to_string());
    }
    let base = entry_off;
    let count = entry_count;
    let spk_off = base;
    let legacy_off = spk_off + count * 4;
    let class_off = legacy_off + count * 4;
    let cond_off = class_off + count;
    let flags_off = cond_off + count;
    let reserved8_off = flags_off + count;
    let name_off_col = reserved8_off + count;
    let name_len_col = name_off_col + count * 4;
    let reserved16_col = name_len_col + count * 2;
    let aligned_base = (count * 20 + 7) & !7;
    if reserved16_col + count * 2 != base + count * 20 {
        return Err("internal SoA column layout mismatch".to_string());
    }
    let elements_base = base + aligned_base;
    ensure_zero(bytes, base + count * 20, elements_base)?;
    if has_elements {
        if elements_base + count * 64 != entry_end {
            return Err("OCTCAT1 element block length mismatch".to_string());
        }
    } else if elements_base != entry_end {
        return Err("OCTCAT1 entry block has unexpected trailing bytes".to_string());
    }

    for index in 0..count {
        let spk_id = read_i32(bytes, spk_off + index * 4).ok_or("truncated spk_id")?;
        if spk_id <= 0 {
            return Err(format!("entry {index}: non-positive SPK id {spk_id}"));
        }
        let legacy_id = read_i32(bytes, legacy_off + index * 4).ok_or("truncated legacy_id")?;
        if legacy_id < 0 {
            return Err(format!("entry {index}: negative legacy id"));
        }
        let orbit_class = *bytes
            .get(class_off + index)
            .ok_or("truncated orbit_class")?;
        if orbit_class > 5 {
            return Err(format!("entry {index}: invalid orbit_class {orbit_class}"));
        }
        let condition = *bytes
            .get(cond_off + index)
            .ok_or("truncated condition_code")?;
        if condition > 9 && condition != 255 {
            return Err(format!("entry {index}: invalid condition_code {condition}"));
        }
        let flags = *bytes
            .get(flags_off + index)
            .ok_or("truncated entry flags")?;
        if flags & !3 != 0 {
            return Err(format!("entry {index}: unknown entry flags 0x{flags:x}"));
        }
        if !has_elements && flags & 1 != 0 {
            return Err(format!(
                "entry {index}: elements flag set in a bank without element columns"
            ));
        }
        if *bytes
            .get(reserved8_off + index)
            .ok_or("truncated reserved")?
            != 0
            || read_u16(bytes, reserved16_col + index * 2).ok_or("truncated reserved")? != 0
        {
            return Err(format!("entry {index}: non-zero entry padding"));
        }
        let name_off =
            read_u32(bytes, name_off_col + index * 4).ok_or("truncated name_off")? as usize;
        let name_len =
            read_u16(bytes, name_len_col + index * 2).ok_or("truncated name_len")? as usize;
        if name_len > MAX_STRING_LEN {
            return Err(format!("entry {index}: name exceeds 4096 bytes"));
        }
        let name_end = name_off
            .checked_add(name_len)
            .ok_or("name bounds overflow")?;
        if pool.get(name_off..name_end).is_none() {
            return Err(format!("entry {index}: name outside string pool"));
        }
        if (flags & 2 != 0) != (name_len > 0) {
            return Err(format!("entry {index}: HAS_NAME flag/length disagree"));
        }
        if has_elements {
            let stride = count * 8;
            let mut values = [0.0_f64; 8];
            for (column, slot) in values.iter_mut().enumerate() {
                let offset = elements_base + column * stride + index * 8;
                let value = read_f64(bytes, offset).ok_or("truncated element column")?;
                if !value.is_finite() {
                    return Err(format!("entry {index}: non-finite element"));
                }
                *slot = value;
            }
            if values[2] < 0.0 {
                return Err(format!("entry {index}: negative eccentricity"));
            }
        }
    }

    if let Some((key_start, _)) = key_region {
        let mut previous: Option<(Vec<u8>, u32, u8)> = None;
        for index in 0..key_count {
            let base = key_start + index * 16;
            let key_off = read_u32(bytes, base).ok_or("truncated key record")? as usize;
            let key_len = read_u16(bytes, base + 4).ok_or("truncated key record")? as usize;
            let kind = *bytes.get(base + 6).ok_or("truncated key record")?;
            let body = read_u32(bytes, base + 8).ok_or("truncated key record")?;
            if read_u32(bytes, base + 12) != Some(0) || kind > 3 {
                return Err(format!("key record {index}: bad reserved/kind"));
            }
            if body as usize >= count {
                return Err(format!("key record {index}: body_index out of range"));
            }
            if key_len == 0 || key_len > MAX_STRING_LEN {
                return Err(format!("key record {index}: invalid key length"));
            }
            let end = key_off.checked_add(key_len).ok_or("key bounds overflow")?;
            let key_bytes = pool
                .get(key_off..end)
                .ok_or_else(|| format!("key record {index}: key outside string pool"))?;
            let key = std::str::from_utf8(key_bytes)
                .map_err(|_| format!("key record {index}: invalid UTF-8"))?;
            if !is_normalized_key(key) {
                return Err(format!("key record {index}: key '{key}' is not normalized"));
            }
            if let Some((prev_key, prev_body, prev_kind)) = &previous {
                let order = key_bytes
                    .cmp(prev_key)
                    .then(body.cmp(prev_body))
                    .then(kind.cmp(prev_kind));
                if order != std::cmp::Ordering::Greater {
                    return Err("key index is not strictly sorted".to_string());
                }
            }
            previous = Some((key_bytes.to_vec(), body, kind));
        }
    }

    if let Some((id_start, _)) = id_region {
        let mut previous: Option<(i32, u32, u8)> = None;
        for index in 0..id_count {
            let base = id_start + index * 16;
            let id = read_i32(bytes, base).ok_or("truncated id record")?;
            let body = read_u32(bytes, base + 4).ok_or("truncated id record")?;
            let kind = *bytes.get(base + 8).ok_or("truncated id record")?;
            let reserved = read_u16(bytes, base + 10).ok_or("truncated id record")?;
            if reserved != 0
                || bytes
                    .get(base + 12..base + 16)
                    .is_none_or(|pad| pad.iter().any(|byte| *byte != 0))
                || id == 0
                || kind > 3
            {
                return Err(format!("id record {index}: bad reserved/id/kind"));
            }
            if body as usize >= count {
                return Err(format!("id record {index}: body_index out of range"));
            }
            if kind == 0 {
                let spk = read_i32(bytes, spk_off + body as usize * 4).ok_or("truncated spk_id")?;
                if id != spk {
                    return Err(format!("id record {index}: primary id mismatch"));
                }
            } else if kind == 1 {
                let legacy =
                    read_i32(bytes, legacy_off + body as usize * 4).ok_or("truncated legacy_id")?;
                if legacy == 0 || id != legacy {
                    return Err(format!("id record {index}: legacy id mismatch"));
                }
            }
            let current = (id, body, kind);
            if let Some(previous) = previous {
                if current <= previous {
                    return Err("id index is not strictly sorted".to_string());
                }
            }
            previous = Some(current);
        }
    }

    let (key_index_off, key_index_len_region) =
        key_region.map_or((0, 0), |(start, end)| (start, end - start));
    let _ = key_index_len_region;
    let (id_index_off, id_index_len_region) =
        id_region.map_or((0, 0), |(start, end)| (start, end - start));
    let _ = id_index_len_region;
    let (string_off, string_len) =
        string_region.map_or((0, 0), |(start, end)| (start, end - start));
    Ok(BankView {
        entry_count,
        key_count,
        id_count,
        has_elements,
        entry_off,
        key_index_off,
        id_index_off,
        string_off,
        string_len,
    })
}

/// Test helper: verifies an `OCTCAT1` bank and discards the private layout.
#[cfg(test)]
pub(crate) fn verify_bank_only(bytes: &[u8], expected_term_count: usize) -> Result<(), String> {
    verify_bank(bytes, expected_term_count).map(|_| ())
}

fn is_normalized_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    if bytes.is_empty() || bytes.first() == Some(&b' ') || bytes.last() == Some(&b' ') {
        return false;
    }
    let mut previous_space = false;
    for byte in bytes {
        if byte.is_ascii_uppercase() {
            return false;
        }
        if *byte == b' ' {
            if previous_space {
                return false;
            }
            previous_space = true;
        } else {
            previous_space = false;
        }
        if *byte < 0x20 || *byte == 0x7f {
            return false;
        }
    }
    true
}

fn validate_catalog_extension(
    bank: &[u8],
    ext_off: u64,
    ext_len: u64,
) -> Result<Option<(usize, usize)>, String> {
    if ext_off == 0 && ext_len == 0 {
        return Ok(None);
    }
    if ext_off == 0 || ext_len == 0 || ext_off % 8 != 0 || ext_len % 8 != 0 {
        return Err("OCTCAT1 extension offset/length are invalid".to_string());
    }
    let start = usize::try_from(ext_off).map_err(|_| "OCTCAT1 extension offset overflow")?;
    let len = usize::try_from(ext_len).map_err(|_| "OCTCAT1 extension length overflow")?;
    if start < BANK_HEADER_LEN {
        return Err("OCTCAT1 extension overlaps the bank header".to_string());
    }
    let end = start
        .checked_add(len)
        .ok_or("OCTCAT1 extension end overflow")?;
    let ext = bank
        .get(start..end)
        .ok_or("OCTCAT1 extension lies outside the bank")?;
    if ext.len() < 16 {
        return Err("OCTCAT1 extension block is truncated".to_string());
    }
    if ext.get(..8) != Some(&b"OCTEXT1\0"[..]) {
        return Err("bad OCTEXT1 extension magic".to_string());
    }
    let version = read_u16(ext, 8).ok_or("truncated OCTEXT1 header")?;
    if version != 1 {
        return Err(format!("unsupported OCTEXT1 version {version}"));
    }
    let entry_count = read_u16(ext, 10).ok_or("truncated OCTEXT1 entry_count")?;
    if read_u32(ext, 12) != Some(0) {
        return Err("OCTEXT1 reserved field is non-zero".to_string());
    }
    let mut cursor = 16_usize;
    let mut previous_tag: Option<u16> = None;
    for _ in 0..entry_count {
        let header = ext
            .get(cursor..cursor + 8)
            .ok_or("truncated OCTEXT1 entry header")?;
        let tag = read_u16(header, 0).ok_or("truncated OCTEXT1 tag")?;
        let entry_flags = read_u16(header, 2).ok_or("truncated OCTEXT1 flags")?;
        let value_len = read_u32(header, 4).ok_or("truncated OCTEXT1 length")? as usize;
        if entry_flags & !1 != 0 {
            return Err(format!("OCTEXT1 entry has unknown flags 0x{entry_flags:x}"));
        }
        if let Some(previous) = previous_tag {
            if tag <= previous {
                return Err("OCTEXT1 tags are not strictly increasing".to_string());
            }
        }
        previous_tag = Some(tag);
        let value_start = cursor
            .checked_add(8)
            .ok_or("OCTEXT1 entry header overflow")?;
        let value_end = value_start
            .checked_add(value_len)
            .ok_or("OCTEXT1 entry value overflow")?;
        let padded_end = value_end
            .checked_add(7)
            .map(|value| value & !7)
            .ok_or("OCTEXT1 entry padding overflow")?;
        if padded_end > ext.len() {
            return Err("OCTEXT1 entry extends past the extension block".to_string());
        }
        if ext
            .get(value_end..padded_end)
            .is_none_or(|padding| padding.iter().any(|byte| *byte != 0))
        {
            return Err("OCTEXT1 entry padding is non-zero".to_string());
        }
        if entry_flags & 1 != 0 {
            return Err(format!("unsupported critical OCTEXT1 tag {tag}"));
        }
        cursor = padded_end;
    }
    if cursor != ext.len() {
        return Err("OCTEXT1 block has trailing bytes".to_string());
    }
    Ok(Some((start, end)))
}

fn optional_region(
    offset: u64,
    len: u64,
    alignment: u64,
    bank_len: usize,
) -> Result<Option<(usize, usize)>, String> {
    if len == 0 {
        if offset != 0 {
            return Err("OPTIONAL region has zero length but non-zero offset".to_string());
        }
        return Ok(None);
    }
    if offset % alignment != 0 || offset < BANK_HEADER_LEN as u64 {
        return Err("optional catalog region is misaligned or overlaps header".to_string());
    }
    let start = usize::try_from(offset).map_err(|_| "region offset overflow")?;
    let len = usize::try_from(len).map_err(|_| "region length overflow")?;
    let end = start.checked_add(len).ok_or("region end overflow")?;
    if end > bank_len {
        return Err("optional catalog region exceeds bank".to_string());
    }
    Ok(Some((start, end)))
}

fn ensure_zero(bytes: &[u8], start: usize, end: usize) -> Result<(), String> {
    if start > end {
        return Err("invalid padding range".to_string());
    }
    let slice = bytes.get(start..end).ok_or("padding range outside bank")?;
    if slice.iter().any(|byte| *byte != 0) {
        return Err("non-zero padding in catalog bank".to_string());
    }
    Ok(())
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn read_i32(bytes: &[u8], offset: usize) -> Option<i32> {
    Some(i32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

fn read_f64(bytes: &[u8], offset: usize) -> Option<f64> {
    Some(f64::from_le_bytes(
        bytes.get(offset..offset + 8)?.try_into().ok()?,
    ))
}
