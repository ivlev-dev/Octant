//! Standalone v6 container / `OCTAUX1` / `OCTSTR1` star verifier.

use crate::container4;
use crate::sha256;
use crate::stars::error::CheckError;
use crate::stars::writer::{AUX_BANK_VERSION, AUX_HEADER_LEN, AUX_MAGIC};
use crate::stars::{
    AUX_KIND_STAR_CATALOG, AUX_SCHEMA_STAR_CATALOG_V1, BANK_KIND_AUX_TABLE, BANK_MODE_STARS,
    MAX_ABS_PARALLAX_ARCSEC, MAX_ABS_PM_RAD_PER_YEAR, MAX_ABS_RV_KM_PER_S, MAX_STAR_ENTRIES,
    MAX_STAR_EPOCH_DAY, MAX_STAR_NAME_LEN, MAX_STAR_NAME_POOL_BYTES, MIN_STAR_EPOCH_DAY,
    SECONDS_PER_DAY, SERVICE_ID_STARS, STAR_CATALOG_GAIA, STAR_CATALOG_HIPPARCOS,
    STAR_CATALOG_MASK, STAR_FLAG_HAS_NAME, STAR_FLAG_HAS_RV, STAR_PAYLOAD_HEADER_LEN,
    STAR_PAYLOAD_MAGIC, STAR_PAYLOAD_VERSION, StarEpoch, TAU,
};

const MAX_METADATA_BYTES: usize = 1024 * 1024;
const MAX_SECTIONS: u32 = 65_536;
const HEADER_FLAG_METADATA: u32 = container4::HEADER_FLAG_METADATA;
const HEADER_FLAG_INDEX: u32 = container4::HEADER_FLAG_INDEX;
const HEADER_FLAG_CHUNKED_SHA256: u32 = container4::HEADER_FLAG_CHUNKED_SHA256;
const HEADER_FLAGS_KNOWN: u32 = container4::HEADER_FLAGS_KNOWN;
const COLUMN_COUNT: usize = 13;
const COLUMN_SIZES: [u64; COLUMN_COUNT] = [8, 8, 8, 8, 8, 8, 8, 4, 8, 1, 4, 2, 2];

/// Verified star container summary and borrowed views.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct CheckReport<'a> {
    /// Complete file length.
    pub file_bytes: usize,
    /// SHA-256 of the complete file.
    pub file_sha256: [u8; 32],
    /// v6 `total_len`.
    pub total_len: u64,
    /// Number of sections (1 for a star container).
    pub section_count: u32,
    /// Metadata offset (0 when absent).
    pub metadata_offset: u64,
    /// Metadata length.
    pub metadata_len: u64,
    /// Metadata blob when present.
    pub metadata: Option<&'a [u8]>,
    /// v6 payload root hash.
    pub payload_sha256: [u8; 32],
    /// Section validity window (JD TDB).
    pub section_validity: (f64, f64),
    /// Complete `OCTAUX1` bank bytes.
    pub bank: &'a [u8],
    /// `OCTAUX1` row count.
    pub row_count: u32,
    /// `OCTAUX1` aux kind (4).
    pub aux_kind: u16,
    /// `OCTAUX1` schema (1).
    pub aux_schema: u16,
    /// Verified `OCTSTR1` payload view.
    pub payload: StarPayloadView<'a>,
}

#[allow(dead_code)]
impl CheckReport<'_> {
    /// Lowercase hex digest of the complete file.
    #[must_use]
    pub fn file_hash_hex(&self) -> String {
        sha256::to_hex(&self.file_sha256)
    }
}

/// Verified raw `OCTAUX1` star bank.
#[derive(Clone, Debug)]
pub struct RawAuxReport<'a> {
    /// `OCTAUX1` row count.
    pub row_count: u32,
    /// Verified payload view.
    pub payload: StarPayloadView<'a>,
}

/// Validated zero-copy view over an `OCTSTR1` payload.
#[derive(Clone, Copy, Debug)]
pub struct StarPayloadView<'a> {
    /// Exact payload slice.
    pub payload: &'a [u8],
    /// Number of entries.
    pub entry_count: usize,
    /// Payload-relative astrometry offset (128).
    pub astrometry_off: u64,
    /// Astrometry block length.
    pub astrometry_len: u64,
    /// Name pool offset (0 when absent).
    pub name_pool_off: u64,
    /// Name pool length.
    pub name_pool_len: u64,
    /// Minimum `source_id`.
    pub source_id_min: u64,
    /// Maximum `source_id`.
    pub source_id_max: u64,
    /// Number of Hipparcos records.
    pub hipparcos_entries: usize,
    /// Number of Gaia records.
    pub gaia_entries: usize,
    /// Number of other/unspecified records.
    pub other_entries: usize,
    /// Number of records with radial velocity.
    pub rv_entries: usize,
    /// Number of named records.
    pub named_entries: usize,
    starts: [usize; COLUMN_COUNT],
    epoch_min: StarEpoch,
    epoch_max: StarEpoch,
    name_pool: &'a [u8],
}

/// One record view decoded from a validated payload.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarRecordView<'a> {
    /// Record index in `source_id` order.
    pub index: u32,
    /// Catalog identifier.
    pub source_id: u64,
    /// Right ascension ICRS (radians).
    pub ra_rad: f64,
    /// Declination ICRS (radians).
    pub dec_rad: f64,
    /// Proper motion `μ_α*` (rad/year).
    pub pm_ra_cosdec_rad_per_year: f64,
    /// Proper motion `μ_δ` (rad/year).
    pub pm_dec_rad_per_year: f64,
    /// Parallax (arcseconds).
    pub parallax_arcsec: f64,
    /// Radial velocity (km/s).
    pub radial_velocity_km_per_s: f64,
    /// Reference epoch (split TDB).
    pub ref_epoch: StarEpoch,
    /// Record flags.
    pub flags: u8,
    /// Name or `""`.
    pub name: &'a str,
}

impl StarRecordView<'_> {
    /// Whether radial velocity is present.
    #[must_use]
    pub const fn has_rv(&self) -> bool {
        self.flags & STAR_FLAG_HAS_RV != 0
    }

    /// Whether a name is present.
    #[must_use]
    pub const fn has_name(&self) -> bool {
        self.flags & STAR_FLAG_HAS_NAME != 0
    }

    /// Catalog kind (`0` other, `1` Hipparcos, `2` Gaia).
    #[must_use]
    pub const fn catalog_kind(&self) -> u8 {
        (self.flags & STAR_CATALOG_MASK) >> 2
    }
}

impl<'a> StarPayloadView<'a> {
    /// Returns the epoch bounds from the payload header.
    #[must_use]
    pub const fn epoch_bounds(&self) -> (StarEpoch, StarEpoch) {
        (self.epoch_min, self.epoch_max)
    }

    /// Returns the name pool bytes (`&[]` when absent).
    #[allow(dead_code)]
    #[must_use]
    pub const fn name_pool(&self) -> &'a [u8] {
        self.name_pool
    }

    /// Returns the `source_id` at `index`, if in range.
    #[must_use]
    pub fn source_id(&self, index: usize) -> Option<u64> {
        if index >= self.entry_count {
            return None;
        }
        let base = *self.starts.first()?;
        let offset = base.checked_add(index.checked_mul(8)?)?;
        read_u64(self.payload, offset)
    }

    fn column_offset(&self, column: usize, index: usize) -> Option<usize> {
        let start = *self.starts.get(column)?;
        let size = *COLUMN_SIZES.get(column)?;
        let size = usize::try_from(size).ok()?;
        start.checked_add(index.checked_mul(size)?)
    }

    /// Decodes record `index`, or returns `None` when out of bounds.
    #[must_use]
    pub fn record(&self, index: usize) -> Option<StarRecordView<'a>> {
        if index >= self.entry_count {
            return None;
        }
        let row = u32::try_from(index).ok()?;
        let source_id = read_u64(self.payload, self.column_offset(0, index)?)?;
        let ra_rad = read_f64(self.payload, self.column_offset(1, index)?)?;
        let dec_rad = read_f64(self.payload, self.column_offset(2, index)?)?;
        let pm_ra_cosdec_rad_per_year = read_f64(self.payload, self.column_offset(3, index)?)?;
        let pm_dec_rad_per_year = read_f64(self.payload, self.column_offset(4, index)?)?;
        let parallax_arcsec = read_f64(self.payload, self.column_offset(5, index)?)?;
        let radial_velocity_km_per_s = read_f64(self.payload, self.column_offset(6, index)?)?;
        let day = read_i32(self.payload, self.column_offset(7, index)?)?;
        let sec = read_f64(self.payload, self.column_offset(8, index)?)?;
        let flags = *self.payload.get(self.column_offset(9, index)?)?;
        let name_off = read_u32(self.payload, self.column_offset(10, index)?)?;
        let name_len = read_u16(self.payload, self.column_offset(11, index)?)?;
        let name = if flags & STAR_FLAG_HAS_NAME != 0 {
            let start = usize::try_from(name_off).ok()?;
            let len = usize::from(name_len);
            let end = start.checked_add(len)?;
            let slice = self.name_pool.get(start..end)?;
            std::str::from_utf8(slice).ok()?
        } else {
            ""
        };
        Some(StarRecordView {
            index: row,
            source_id,
            ra_rad,
            dec_rad,
            pm_ra_cosdec_rad_per_year,
            pm_dec_rad_per_year,
            parallax_arcsec,
            radial_velocity_km_per_s,
            ref_epoch: StarEpoch { day, sec },
            flags,
            name,
        })
    }

    /// Binary search by `source_id` over the sorted column.
    #[must_use]
    pub fn find_by_source_id(&self, source_id: u64) -> Option<StarRecordView<'a>> {
        let mut low = 0_usize;
        let mut high = self.entry_count;
        while low < high {
            let mid = low + (high - low) / 2;
            let value = self.source_id(mid)?;
            if value == source_id {
                return self.record(mid);
            }
            if value < source_id {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        None
    }

    /// Returns an iterator over all records.
    #[allow(dead_code)]
    pub fn iter(&self) -> StarRecordIter<'a> {
        StarRecordIter {
            view: *self,
            index: 0,
        }
    }
}

/// Iterator over validated star records.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct StarRecordIter<'a> {
    view: StarPayloadView<'a>,
    index: usize,
}

impl<'a> Iterator for StarRecordIter<'a> {
    type Item = StarRecordView<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let record = self.view.record(self.index)?;
        self.index += 1;
        Some(record)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.view.entry_count.saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for StarRecordIter<'_> {}
impl std::iter::FusedIterator for StarRecordIter<'_> {}

fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let slice = bytes.get(offset..end)?;
    let array: [u8; 2] = slice.try_into().ok()?;
    Some(u16::from_le_bytes(array))
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = bytes.get(offset..end)?;
    let array: [u8; 4] = slice.try_into().ok()?;
    Some(u32::from_le_bytes(array))
}

fn i32_at(bytes: &[u8], offset: usize) -> Option<i32> {
    u32_at(bytes, offset).map(|value| value as i32)
}

fn u64_at(bytes: &[u8], offset: usize) -> Option<u64> {
    let end = offset.checked_add(8)?;
    let slice = bytes.get(offset..end)?;
    let array: [u8; 8] = slice.try_into().ok()?;
    Some(u64::from_le_bytes(array))
}

fn f64_at(bytes: &[u8], offset: usize) -> Option<f64> {
    let end = offset.checked_add(8)?;
    let slice = bytes.get(offset..end)?;
    let array: [u8; 8] = slice.try_into().ok()?;
    Some(f64::from_le_bytes(array))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    u64_at(bytes, offset)
}

fn read_i32(bytes: &[u8], offset: usize) -> Option<i32> {
    i32_at(bytes, offset)
}

fn read_f64(bytes: &[u8], offset: usize) -> Option<f64> {
    f64_at(bytes, offset)
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    u32_at(bytes, offset)
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    u16_at(bytes, offset)
}

fn align8(value: u64) -> Option<u64> {
    value.checked_add(7).map(|value| value & !7)
}

fn align64(value: u64) -> Option<u64> {
    value.checked_add(63).map(|value| value & !63)
}

fn align_up_u64(value: u64, alignment: u64) -> Option<u64> {
    value
        .checked_add(alignment.checked_sub(1)?)
        .map(|value| value - value % alignment)
}

fn zero_range(bytes: &[u8], start: u64, end: u64) -> Result<(), &'static str> {
    if start > end {
        return Err("zero range is inverted");
    }
    let start = usize::try_from(start).map_err(|_| "zero range start overflow")?;
    let end = usize::try_from(end).map_err(|_| "zero range end overflow")?;
    let slice = bytes.get(start..end).ok_or("zero range bounds")?;
    if slice.iter().any(|byte| *byte != 0) {
        return Err("non-zero padding/reserved bytes");
    }
    Ok(())
}

fn payload_err(reason: &str) -> CheckError {
    CheckError::Payload(reason.to_string())
}

fn aux_err(reason: &str) -> CheckError {
    CheckError::Aux(reason.to_string())
}

fn header_err(reason: &str) -> CheckError {
    CheckError::Header(reason.to_string())
}

/// Validates and decodes an `OCTSTR1` payload slice.
pub fn verify_payload(data: &[u8]) -> Result<StarPayloadView<'_>, CheckError> {
    if data.len() < STAR_PAYLOAD_HEADER_LEN {
        return Err(payload_err("payload is shorter than 128 bytes"));
    }
    if data.get(0..8) != Some(STAR_PAYLOAD_MAGIC.as_slice()) {
        return Err(payload_err("bad OCTSTR1 magic"));
    }
    if u16_at(data, 8) != Some(STAR_PAYLOAD_VERSION) {
        return Err(payload_err("unsupported payload_version"));
    }
    if u16_at(data, 10) != Some(STAR_PAYLOAD_HEADER_LEN as u16) {
        return Err(payload_err("bad payload header_len"));
    }
    if u32_at(data, 12) != Some(0) {
        return Err(payload_err("non-zero payload flags"));
    }
    if u16_at(data, 16) != Some(1) {
        return Err(payload_err("unsupported representation"));
    }
    if u16_at(data, 18) != Some(1) {
        return Err(payload_err("unsupported frame"));
    }
    if u16_at(data, 20) != Some(1) {
        return Err(payload_err("unsupported time_scale"));
    }
    if u16_at(data, 22) != Some(1) {
        return Err(payload_err("unsupported epoch_encoding"));
    }
    let entry_count_raw = u32_at(data, 24).ok_or_else(|| payload_err("truncated entry_count"))?;
    if entry_count_raw == 0
        || usize::try_from(entry_count_raw).map_or(true, |count| count > MAX_STAR_ENTRIES)
    {
        return Err(payload_err("entry_count is out of range"));
    }
    let entry_count =
        usize::try_from(entry_count_raw).map_err(|_| payload_err("entry_count overflow"))?;
    if u32_at(data, 28) != Some(0) {
        return Err(payload_err("non-zero reserved0"));
    }
    if zero_range(data, 88, 128).is_err() {
        return Err(payload_err("non-zero header reserved bytes"));
    }
    let astrometry_off = u64_at(data, 32).ok_or_else(|| payload_err("truncated astrometry_off"))?;
    if astrometry_off != STAR_PAYLOAD_HEADER_LEN as u64 {
        return Err(payload_err("astrometry_off must be 128"));
    }
    let astrometry_len = u64_at(data, 40).ok_or_else(|| payload_err("truncated astrometry_len"))?;
    let name_pool_off = u64_at(data, 48).ok_or_else(|| payload_err("truncated name_pool_off"))?;
    let name_pool_len = u64_at(data, 56).ok_or_else(|| payload_err("truncated name_pool_len"))?;
    let epoch_min_day = i32_at(data, 64).ok_or_else(|| payload_err("truncated epoch_min_day"))?;
    let epoch_max_day = i32_at(data, 68).ok_or_else(|| payload_err("truncated epoch_max_day"))?;
    let epoch_min_sec = f64_at(data, 72).ok_or_else(|| payload_err("truncated epoch_min_sec"))?;
    let epoch_max_sec = f64_at(data, 80).ok_or_else(|| payload_err("truncated epoch_max_sec"))?;
    if !epoch_min_sec.is_finite() {
        return Err(CheckError::NonFinite {
            row: 0,
            field: "epoch_min_sec",
        });
    }
    if !epoch_max_sec.is_finite() {
        return Err(CheckError::NonFinite {
            row: 0,
            field: "epoch_max_sec",
        });
    }
    if !(MIN_STAR_EPOCH_DAY..=MAX_STAR_EPOCH_DAY).contains(&epoch_min_day)
        || !(MIN_STAR_EPOCH_DAY..=MAX_STAR_EPOCH_DAY).contains(&epoch_max_day)
    {
        return Err(payload_err("epoch day is outside the supported range"));
    }
    if !(0.0..SECONDS_PER_DAY).contains(&epoch_min_sec)
        || !(0.0..SECONDS_PER_DAY).contains(&epoch_max_sec)
    {
        return Err(payload_err("epoch seconds are outside [0, 86400)"));
    }
    if epoch_min_day > epoch_max_day
        || (epoch_min_day == epoch_max_day && epoch_min_sec > epoch_max_sec)
    {
        return Err(payload_err("epoch_min is greater than epoch_max"));
    }

    let n = u64::try_from(entry_count).map_err(|_| payload_err("entry_count overflow"))?;
    let mut starts_u64 = [0_u64; COLUMN_COUNT];
    let mut cursor = STAR_PAYLOAD_HEADER_LEN as u64;
    for column in 0..COLUMN_COUNT {
        starts_u64[column] = cursor;
        let size = COLUMN_SIZES[column]
            .checked_mul(n)
            .ok_or_else(|| payload_err("column size overflow"))?;
        let end = cursor
            .checked_add(size)
            .ok_or_else(|| payload_err("column end overflow"))?;
        cursor = if column + 1 < COLUMN_COUNT {
            align8(end).ok_or_else(|| payload_err("column alignment overflow"))?
        } else {
            end
        };
    }
    let astrometry_end = cursor;
    let expected_astrometry_len = align64(astrometry_end)
        .ok_or_else(|| payload_err("astrometry alignment overflow"))?
        .checked_sub(STAR_PAYLOAD_HEADER_LEN as u64)
        .ok_or_else(|| payload_err("astrometry length underflow"))?;
    if astrometry_len != expected_astrometry_len || astrometry_len % 64 != 0 {
        return Err(payload_err(
            "astrometry_len does not match the canonical layout",
        ));
    }
    let name_pool_off_expected = astrometry_len
        .checked_add(STAR_PAYLOAD_HEADER_LEN as u64)
        .ok_or_else(|| payload_err("name pool offset overflow"))?;
    let expected_payload_len = match (name_pool_off, name_pool_len) {
        (0, 0) => name_pool_off_expected,
        (offset, len) if offset != 0 && len != 0 => {
            if offset != name_pool_off_expected {
                return Err(payload_err("name_pool_off must be 128 + astrometry_len"));
            }
            if len > MAX_STAR_NAME_POOL_BYTES as u64 || len > u64::from(u32::MAX) {
                return Err(payload_err("name_pool_len exceeds schema limits"));
            }
            offset
                .checked_add(len)
                .ok_or_else(|| payload_err("name pool end overflow"))?
        }
        _ => return Err(payload_err("name_pool_off/name_pool_len are inconsistent")),
    };
    if data.len() as u64 != expected_payload_len {
        return Err(payload_err(
            "payload length does not equal the exact computed length",
        ));
    }
    for column in 0..COLUMN_COUNT - 1 {
        let size = COLUMN_SIZES[column]
            .checked_mul(n)
            .ok_or_else(|| payload_err("column size overflow"))?;
        let column_end = starts_u64[column]
            .checked_add(size)
            .ok_or_else(|| payload_err("column end overflow"))?;
        let next_start = starts_u64[column + 1];
        if zero_range(data, column_end, next_start).is_err() {
            return Err(payload_err("non-zero padding between columns"));
        }
    }
    if zero_range(data, astrometry_end, name_pool_off_expected).is_err() {
        return Err(payload_err("non-zero tail padding in astrometry block"));
    }
    let mut starts = [0_usize; COLUMN_COUNT];
    for (index, start) in starts_u64.iter().enumerate() {
        let converted = usize::try_from(*start)
            .map_err(|_| payload_err("column offset exceeds address space"))?;
        if let Some(slot) = starts.get_mut(index) {
            *slot = converted;
        }
    }
    let name_pool = if name_pool_len == 0 {
        &[]
    } else {
        let start =
            usize::try_from(name_pool_off).map_err(|_| payload_err("name pool offset overflow"))?;
        let len =
            usize::try_from(name_pool_len).map_err(|_| payload_err("name pool length overflow"))?;
        let end = start
            .checked_add(len)
            .ok_or_else(|| payload_err("name pool bounds overflow"))?;
        data.get(start..end)
            .ok_or_else(|| payload_err("name pool bounds"))?
    };

    let mut previous_source_id: Option<u64> = None;
    let mut source_id_min = 0_u64;
    let mut source_id_max = 0_u64;
    let mut hipparcos_entries = 0_usize;
    let mut gaia_entries = 0_usize;
    let mut other_entries = 0_usize;
    let mut rv_entries = 0_usize;
    let mut named_entries = 0_usize;
    let mut expected_name_off = 0_u32;
    let mut min_day = 0_i32;
    let mut max_day = 0_i32;
    let mut min_sec = 0_f64;
    let mut max_sec = 0_f64;
    for index in 0..entry_count {
        let row = u32::try_from(index).map_err(|_| payload_err("record index overflow"))?;
        let offset = |column: usize| -> Result<usize, CheckError> {
            let start = starts
                .get(column)
                .copied()
                .ok_or_else(|| payload_err("column index"))?;
            let size = usize::try_from(
                COLUMN_SIZES
                    .get(column)
                    .copied()
                    .ok_or_else(|| payload_err("column size"))?,
            )
            .map_err(|_| payload_err("column size overflow"))?;
            start
                .checked_add(
                    index
                        .checked_mul(size)
                        .ok_or_else(|| payload_err("column offset overflow"))?,
                )
                .ok_or_else(|| payload_err("column offset overflow"))
        };
        let source_id =
            read_u64(data, offset(0)?).ok_or_else(|| payload_err("truncated source_id column"))?;
        if source_id == 0 {
            return Err(payload_err("source_id is zero"));
        }
        if let Some(previous) = previous_source_id {
            if source_id <= previous {
                return Err(payload_err(
                    "source_id column is not strictly increasing (duplicate or unsorted)",
                ));
            }
        }
        if index == 0 {
            source_id_min = source_id;
        }
        source_id_max = source_id;
        previous_source_id = Some(source_id);
        let ra =
            read_f64(data, offset(1)?).ok_or_else(|| payload_err("truncated ra_rad column"))?;
        let dec =
            read_f64(data, offset(2)?).ok_or_else(|| payload_err("truncated dec_rad column"))?;
        let pm_ra =
            read_f64(data, offset(3)?).ok_or_else(|| payload_err("truncated pm_ra column"))?;
        let pm_dec =
            read_f64(data, offset(4)?).ok_or_else(|| payload_err("truncated pm_dec column"))?;
        let parallax =
            read_f64(data, offset(5)?).ok_or_else(|| payload_err("truncated parallax column"))?;
        let rv = read_f64(data, offset(6)?)
            .ok_or_else(|| payload_err("truncated radial velocity column"))?;
        let day =
            read_i32(data, offset(7)?).ok_or_else(|| payload_err("truncated epoch_day column"))?;
        let sec =
            read_f64(data, offset(8)?).ok_or_else(|| payload_err("truncated epoch_sec column"))?;
        let flags = *data
            .get(offset(9)?)
            .ok_or_else(|| payload_err("truncated flags column"))?;
        let name_off =
            read_u32(data, offset(10)?).ok_or_else(|| payload_err("truncated name_off column"))?;
        let name_len =
            read_u16(data, offset(11)?).ok_or_else(|| payload_err("truncated name_len column"))?;
        let reserved = read_u16(data, offset(12)?)
            .ok_or_else(|| payload_err("truncated reserved_u16 column"))?;

        let finite_checks = [
            (ra, "ra_rad"),
            (dec, "dec_rad"),
            (pm_ra, "pm_ra_cosdec_rad_per_year"),
            (pm_dec, "pm_dec_rad_per_year"),
            (parallax, "parallax_arcsec"),
            (rv, "radial_velocity_km_per_s"),
            (sec, "ref_epoch_sec_tdb"),
        ];
        for (value, field) in finite_checks {
            if !value.is_finite() {
                return Err(CheckError::NonFinite { row, field });
            }
        }
        if !(0.0..TAU).contains(&ra) {
            return Err(payload_err("ra_rad is outside [0, 2pi)"));
        }
        if dec.abs() > std::f64::consts::FRAC_PI_2 {
            return Err(payload_err("dec_rad is outside [-pi/2, pi/2]"));
        }
        if pm_ra.abs() > MAX_ABS_PM_RAD_PER_YEAR || pm_dec.abs() > MAX_ABS_PM_RAD_PER_YEAR {
            return Err(payload_err("proper motion exceeds 1e-3 rad/year"));
        }
        if parallax.abs() > MAX_ABS_PARALLAX_ARCSEC {
            return Err(payload_err("parallax exceeds 1e4 arcsec"));
        }
        if rv.abs() > MAX_ABS_RV_KM_PER_S {
            return Err(payload_err("radial velocity exceeds 1e5 km/s"));
        }
        if !(MIN_STAR_EPOCH_DAY..=MAX_STAR_EPOCH_DAY).contains(&day) {
            return Err(payload_err(
                "record epoch day is outside the supported range",
            ));
        }
        if !(0.0..SECONDS_PER_DAY).contains(&sec) {
            return Err(payload_err("record epoch seconds are outside [0, 86400)"));
        }
        if flags & !0x0F != 0 {
            return Err(payload_err("record flags contain unknown bits"));
        }
        if flags & STAR_CATALOG_MASK == STAR_CATALOG_MASK {
            return Err(payload_err("record flags use reserved catalog kind 3"));
        }
        if flags & STAR_FLAG_HAS_RV == 0 && rv != 0.0 {
            return Err(payload_err(
                "radial velocity is non-zero while HAS_RV is clear",
            ));
        }
        if reserved != 0 {
            return Err(payload_err("record reserved_u16 is non-zero"));
        }
        if flags & STAR_FLAG_HAS_NAME != 0 {
            if name_len == 0 || usize::from(name_len) > MAX_STAR_NAME_LEN {
                return Err(payload_err("name_len is outside 1..=256"));
            }
            if name_off != expected_name_off {
                return Err(payload_err(
                    "name_off does not match canonical sequential packing",
                ));
            }
            let start = usize::try_from(name_off).map_err(|_| payload_err("name_off overflow"))?;
            let end = start
                .checked_add(usize::from(name_len))
                .ok_or_else(|| payload_err("name range overflow"))?;
            let slice = name_pool
                .get(start..end)
                .ok_or_else(|| payload_err("name lies outside the name pool"))?;
            let text =
                std::str::from_utf8(slice).map_err(|_| payload_err("name is not valid UTF-8"))?;
            if text.chars().any(char::is_control) {
                return Err(payload_err("name contains a control character"));
            }
            expected_name_off = expected_name_off
                .checked_add(u32::from(name_len))
                .ok_or_else(|| payload_err("name offset overflow"))?;
            named_entries = named_entries.saturating_add(1);
        } else if name_off != 0 || name_len != 0 {
            return Err(payload_err(
                "HAS_NAME is clear but name_off/name_len are non-zero",
            ));
        }
        match flags & STAR_CATALOG_MASK {
            STAR_CATALOG_HIPPARCOS => hipparcos_entries = hipparcos_entries.saturating_add(1),
            STAR_CATALOG_GAIA => gaia_entries = gaia_entries.saturating_add(1),
            _ => other_entries = other_entries.saturating_add(1),
        }
        if flags & STAR_FLAG_HAS_RV != 0 {
            rv_entries = rv_entries.saturating_add(1);
        }
        if index == 0 {
            min_day = day;
            min_sec = sec;
            max_day = day;
            max_sec = sec;
        } else {
            if day < min_day || (day == min_day && sec < min_sec) {
                min_day = day;
                min_sec = sec;
            }
            if day > max_day || (day == max_day && sec > max_sec) {
                max_day = day;
                max_sec = sec;
            }
        }
    }
    if u64::from(expected_name_off) != name_pool_len {
        return Err(payload_err("name pool length disagrees with packed names"));
    }
    if min_day != epoch_min_day
        || max_day != epoch_max_day
        || min_sec != epoch_min_sec
        || max_sec != epoch_max_sec
    {
        return Err(payload_err(
            "payload epoch_min/epoch_max disagree with record epochs",
        ));
    }
    Ok(StarPayloadView {
        payload: data,
        entry_count,
        astrometry_off,
        astrometry_len,
        name_pool_off,
        name_pool_len,
        source_id_min,
        source_id_max,
        hipparcos_entries,
        gaia_entries,
        other_entries,
        rv_entries,
        named_entries,
        starts,
        epoch_min: StarEpoch {
            day: epoch_min_day,
            sec: epoch_min_sec,
        },
        epoch_max: StarEpoch {
            day: epoch_max_day,
            sec: epoch_max_sec,
        },
        name_pool,
    })
}

fn check_extension(ext: &[u8]) -> Result<(), CheckError> {
    if ext.len() < 16 || ext.len() % 8 != 0 {
        return Err(aux_err("invalid extension length"));
    }
    if ext.get(0..8) != Some(b"OCTEXT1\0".as_slice()) {
        return Err(aux_err("bad extension magic"));
    }
    if u16_at(ext, 8) != Some(1) {
        return Err(aux_err("bad extension version"));
    }
    let entry_count = usize::from(u16_at(ext, 10).ok_or_else(|| aux_err("truncated extension"))?);
    if u32_at(ext, 12) != Some(0) {
        return Err(aux_err("extension reserved field is non-zero"));
    }
    let mut cursor = 16_usize;
    let mut last_tag: Option<u16> = None;
    for _ in 0..entry_count {
        let header_end = cursor
            .checked_add(8)
            .ok_or_else(|| aux_err("extension cursor overflow"))?;
        let header = ext
            .get(cursor..header_end)
            .ok_or_else(|| aux_err("truncated extension entry"))?;
        let tag = u16_at(header, 0).ok_or_else(|| aux_err("truncated tag"))?;
        let flags = u16_at(header, 2).ok_or_else(|| aux_err("truncated flags"))?;
        let len = u32_at(header, 4).ok_or_else(|| aux_err("truncated len"))?;
        if flags & !1 != 0 {
            return Err(aux_err("unknown extension flags"));
        }
        if flags & 1 != 0 {
            return Err(aux_err("unknown critical extension tag"));
        }
        if last_tag.is_some_and(|previous| previous >= tag) {
            return Err(aux_err("extension tags are not strictly ordered"));
        }
        last_tag = Some(tag);
        let len = usize::try_from(len).map_err(|_| aux_err("extension length overflow"))?;
        let value_end = header_end
            .checked_add(len)
            .ok_or_else(|| aux_err("extension length overflow"))?;
        if value_end > ext.len() {
            return Err(aux_err("extension entry exceeds block"));
        }
        let padded_end = align_up_u64(value_end as u64, 8)
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| aux_err("extension padding overflow"))?;
        if padded_end > ext.len() {
            return Err(aux_err("extension padding exceeds block"));
        }
        zero_range(ext, value_end as u64, padded_end as u64)
            .map_err(|_| aux_err("extension padding is non-zero"))?;
        cursor = padded_end;
    }
    if cursor != ext.len() {
        return Err(aux_err("extension length does not match its entries"));
    }
    Ok(())
}

fn check_aux_bank<'a>(bank: &'a [u8]) -> Result<(u32, StarPayloadView<'a>), CheckError> {
    if bank.len() < AUX_HEADER_LEN {
        return Err(aux_err("bank is shorter than 128 bytes"));
    }
    if bank.len() % 64 != 0 {
        return Err(aux_err("bank length is not 64-aligned"));
    }
    if bank.get(0..8) != Some(AUX_MAGIC.as_slice()) {
        return Err(aux_err("bad OCTAUX1 magic"));
    }
    if u16_at(bank, 8) != Some(AUX_BANK_VERSION) {
        return Err(aux_err("unsupported OCTAUX1 bank_version"));
    }
    if u16_at(bank, 10) != Some(AUX_HEADER_LEN as u16) {
        return Err(aux_err("bad OCTAUX1 header_len"));
    }
    if u16_at(bank, 12) != Some(BANK_KIND_AUX_TABLE) {
        return Err(aux_err("bad OCTAUX1 bank_kind"));
    }
    if u16_at(bank, 14) != Some(AUX_KIND_STAR_CATALOG) {
        return Err(aux_err("unsupported aux_kind (expected star catalog 4)"));
    }
    if u16_at(bank, 16) != Some(AUX_SCHEMA_STAR_CATALOG_V1) {
        return Err(aux_err("unsupported star aux_schema (expected 1)"));
    }
    if u16_at(bank, 18) != Some(0) {
        return Err(aux_err("non-zero aux flags"));
    }
    let row_count = u32_at(bank, 20).ok_or_else(|| aux_err("truncated row_count"))?;
    if row_count == 0 || usize::try_from(row_count).map_or(true, |value| value > MAX_STAR_ENTRIES) {
        return Err(aux_err("row_count is out of range"));
    }
    let bank_len = u64_at(bank, 24).ok_or_else(|| aux_err("truncated bank_len"))?;
    if bank_len != bank.len() as u64 || bank_len % 64 != 0 {
        return Err(aux_err("bank_len disagrees with the bank size"));
    }
    let data_off = u64_at(bank, 32).ok_or_else(|| aux_err("truncated data_off"))?;
    let data_len = u64_at(bank, 40).ok_or_else(|| aux_err("truncated data_len"))?;
    if data_off < AUX_HEADER_LEN as u64
        || data_off % 8 != 0
        || data_off >= bank_len
        || data_len == 0
    {
        return Err(aux_err("data_off/data_len is invalid"));
    }
    let data_end = data_off
        .checked_add(data_len)
        .ok_or_else(|| aux_err("data range overflow"))?;
    if data_end > bank_len {
        return Err(aux_err("data range lies outside the bank"));
    }
    let index_off = u64_at(bank, 48).ok_or_else(|| aux_err("truncated aux_index_off"))?;
    let index_len = u64_at(bank, 56).ok_or_else(|| aux_err("truncated aux_index_len"))?;
    if index_off != 0 || index_len != 0 {
        return Err(aux_err("star aux bank must not have aux_index"));
    }
    let ext_off = u64_at(bank, 64).ok_or_else(|| aux_err("truncated ext_off"))?;
    let ext_len = u64_at(bank, 72).ok_or_else(|| aux_err("truncated ext_len"))?;
    let required = u64_at(bank, 80).ok_or_else(|| aux_err("truncated required_features"))?;
    if required != 0 {
        return Err(aux_err("unsupported required_features"));
    }
    if zero_range(bank, 88, 128).is_err() {
        return Err(aux_err("non-zero OCTAUX1 reserved bytes"));
    }
    if (ext_off == 0) != (ext_len == 0) {
        return Err(aux_err("ext_off/ext_len are inconsistent"));
    }
    let mut regions: Vec<(u64, u64)> = Vec::new();
    regions.push((data_off, data_end));
    if ext_off != 0 {
        if ext_off < AUX_HEADER_LEN as u64 || ext_off % 8 != 0 {
            return Err(aux_err("ext_off is invalid"));
        }
        if ext_len < 16 || ext_len % 8 != 0 {
            return Err(aux_err("ext_len is invalid"));
        }
        let ext_end = ext_off
            .checked_add(ext_len)
            .ok_or_else(|| aux_err("extension range overflow"))?;
        if ext_end > bank_len {
            return Err(aux_err("extension lies outside the bank"));
        }
        regions.push((ext_off, ext_end));
    }
    regions.sort_by_key(|entry| entry.0);
    let mut cursor = AUX_HEADER_LEN as u64;
    for (start, end) in &regions {
        if *start < cursor || *end <= *start {
            return Err(aux_err("aux regions overlap"));
        }
        zero_range(bank, cursor, *start)
            .map_err(|_| aux_err("non-zero gap between aux regions"))?;
        cursor = *end;
    }
    zero_range(bank, cursor, bank_len).map_err(|_| aux_err("non-zero OCTAUX1 tail padding"))?;
    if ext_off != 0 {
        let start = usize::try_from(ext_off).map_err(|_| aux_err("extension offset overflow"))?;
        let end = usize::try_from(
            ext_off
                .checked_add(ext_len)
                .ok_or_else(|| aux_err("extension end overflow"))?,
        )
        .map_err(|_| aux_err("extension end overflow"))?;
        let ext = bank
            .get(start..end)
            .ok_or_else(|| aux_err("extension bounds"))?;
        check_extension(ext)?;
    }
    let data_start = usize::try_from(data_off).map_err(|_| aux_err("data offset overflow"))?;
    let data_end_usize = usize::try_from(data_end).map_err(|_| aux_err("data end overflow"))?;
    let data = bank
        .get(data_start..data_end_usize)
        .ok_or_else(|| aux_err("payload bounds"))?;
    let payload = verify_payload(data)?;
    if u64::from(row_count) != payload.entry_count as u64 {
        return Err(aux_err("OCTAUX1 row_count != OCTSTR1 entry_count"));
    }
    Ok((row_count, payload))
}

/// Validates a standalone raw `OCTAUX1` star bank (no v6 envelope).
pub fn verify_raw_aux_bank(bank: &[u8]) -> Result<RawAuxReport<'_>, CheckError> {
    let (row_count, payload) = check_aux_bank(bank)?;
    Ok(RawAuxReport { row_count, payload })
}

type SectionKey = (u16, i32, i32, u8, i32, u8, u32, u8);

fn section_key(raw: &[u8]) -> Result<SectionKey, CheckError> {
    Ok((
        u16_at(raw, 0).ok_or_else(|| header_err("truncated section"))?,
        i32_at(raw, 56).ok_or_else(|| header_err("truncated section"))?,
        i32_at(raw, 60).ok_or_else(|| header_err("truncated section"))?,
        *raw.get(2).ok_or_else(|| header_err("truncated section"))?,
        i32_at(raw, 12).ok_or_else(|| header_err("truncated section"))?,
        *raw.get(11).ok_or_else(|| header_err("truncated section"))?,
        u32_at(raw, 64).ok_or_else(|| header_err("truncated section"))?,
        *raw.get(70).ok_or_else(|| header_err("truncated section"))?,
    ))
}

/// Verifies a complete v6 `.octant` star container including chunked SHA-256,
/// metadata JSON, section invariants, `OCTAUX1` and `OCTSTR1` layout/records.
pub fn verify_container(bytes: &[u8]) -> Result<CheckReport<'_>, CheckError> {
    if bytes.len() < 128 {
        return Err(header_err("truncated header"));
    }
    if bytes.get(0..8) != Some(container4::MAGIC.as_slice()) {
        return Err(CheckError::BadMagic);
    }
    let version = u16_at(bytes, 8).ok_or_else(|| header_err("truncated header"))?;
    if version != container4::FORMAT_VERSION {
        return Err(CheckError::BadVersion { found: version });
    }
    if u16_at(bytes, 10) != Some(128) {
        return Err(header_err("bad header_len"));
    }
    if u32_at(bytes, 12) != Some(container4::ENDIANNESS_MARKER) {
        return Err(header_err("bad endianness marker"));
    }
    let flags = u32_at(bytes, 16).ok_or_else(|| header_err("truncated flags"))?;
    if flags & !HEADER_FLAGS_KNOWN != 0 {
        return Err(CheckError::BadFlags { found: flags });
    }
    if flags & HEADER_FLAG_CHUNKED_SHA256 == 0 {
        return Err(CheckError::BadFlags { found: flags });
    }
    if u16_at(bytes, 20) != Some(0) || u16_at(bytes, 22) != Some(0) {
        return Err(header_err("non-zero header theory_id/reserved field"));
    }
    if u32_at(bytes, 52) != Some(0) {
        return Err(header_err("unsupported required_features"));
    }
    let total_len = u64_at(bytes, 24).ok_or_else(|| header_err("truncated total_len"))?;
    if total_len != bytes.len() as u64 {
        return Err(CheckError::Length {
            expected: total_len,
            found: bytes.len() as u64,
        });
    }
    if total_len % 64 != 0 {
        return Err(CheckError::Unaligned("total_len"));
    }
    if u64_at(bytes, 32) != Some(128) {
        return Err(header_err("section_table_offset must be 128"));
    }
    let section_count = u32_at(bytes, 48).ok_or_else(|| header_err("truncated section_count"))?;
    if section_count == 0 || section_count > MAX_SECTIONS {
        return Err(header_err("section_count is out of range"));
    }
    let table_len = u64_at(bytes, 40).ok_or_else(|| header_err("truncated table_len"))?;
    if table_len != u64::from(section_count) * 128 {
        return Err(header_err("section_table_len mismatch"));
    }
    let table_end = 128_u64
        .checked_add(table_len)
        .ok_or_else(|| header_err("table end overflow"))?;
    if table_end > total_len {
        return Err(header_err("section table exceeds total_len"));
    }
    let metadata_offset =
        u64_at(bytes, 88).ok_or_else(|| header_err("truncated metadata_offset"))?;
    let metadata_len = u64_at(bytes, 96).ok_or_else(|| header_err("truncated metadata_len"))?;
    let index_offset = u64_at(bytes, 104).ok_or_else(|| header_err("truncated index_offset"))?;
    let index_len = u64_at(bytes, 112).ok_or_else(|| header_err("truncated index_len"))?;
    let chunk_table_offset =
        u64_at(bytes, 120).ok_or_else(|| header_err("truncated chunk_table_offset"))?;
    if (metadata_offset == 0) != (metadata_len == 0)
        || (flags & HEADER_FLAG_METADATA != 0) != (metadata_len != 0)
    {
        return Err(header_err("metadata flags/offsets disagree"));
    }
    if (index_offset == 0) != (index_len == 0)
        || (flags & HEADER_FLAG_INDEX != 0) != (index_len != 0)
    {
        return Err(header_err("index flags/offsets disagree"));
    }
    if chunk_table_offset % 64 != 0 || chunk_table_offset < 129 || chunk_table_offset > total_len {
        return Err(header_err("invalid chunk_table_offset"));
    }
    let hashed_len = chunk_table_offset - 128;
    let chunk_count = hashed_len.div_ceil(container4::CHUNK_SIZE as u64);
    if chunk_count == 0 {
        return Err(header_err("zero chunk count"));
    }
    let chunk_table_len = chunk_count
        .checked_mul(container4::CHUNK_DIGEST_LEN as u64)
        .ok_or_else(|| header_err("chunk table overflow"))?;
    let chunk_table_end = chunk_table_offset
        .checked_add(chunk_table_len)
        .ok_or_else(|| header_err("chunk table overflow"))?;
    let expected_total =
        align_up_u64(chunk_table_end, 64).ok_or_else(|| header_err("total length overflow"))?;
    if expected_total != total_len {
        return Err(header_err("total_len disagrees with chunk table"));
    }
    let padding = bytes
        .get(chunk_table_end as usize..total_len as usize)
        .ok_or_else(|| header_err("chunk padding bounds"))?;
    if padding.iter().any(|byte| *byte != 0) {
        return Err(header_err("non-zero trailing padding"));
    }
    if table_end > chunk_table_offset {
        return Err(header_err("section table overlaps content end"));
    }

    let hashed = bytes
        .get(128..chunk_table_offset as usize)
        .ok_or_else(|| header_err("hashed content bounds"))?;
    let digests = container4::chunk_digests(hashed);
    if digests.len() as u64 != chunk_count {
        return Err(CheckError::ChecksumMismatch);
    }
    for (index, digest) in digests.iter().enumerate() {
        let offset = chunk_table_offset as usize + index * 32;
        let stored = bytes
            .get(offset..offset + 32)
            .ok_or_else(|| header_err("chunk digest bounds"))?;
        if stored != digest.as_slice() {
            return Err(CheckError::ChecksumMismatch);
        }
    }
    let root = container4::root_digest(hashed_len, &digests);
    let stored_root = bytes
        .get(56..88)
        .ok_or_else(|| header_err("payload hash bounds"))?;
    if stored_root != root.as_slice() {
        return Err(CheckError::ChecksumMismatch);
    }
    let mut payload_sha256 = [0_u8; 32];
    payload_sha256.copy_from_slice(stored_root);

    let validate_special = |offset: u64, len: u64| -> Result<u64, CheckError> {
        if len == 0 {
            return Ok(0);
        }
        if offset % 8 != 0 {
            return Err(CheckError::Unaligned("metadata/index offset"));
        }
        if offset < table_end {
            return Err(header_err("metadata/index overlaps section table"));
        }
        let end = offset
            .checked_add(len)
            .ok_or_else(|| header_err("metadata/index range overflow"))?;
        if end > chunk_table_offset {
            return Err(header_err("metadata/index lies outside content"));
        }
        Ok(end)
    };
    let metadata_end = validate_special(metadata_offset, metadata_len)?;
    let index_end = validate_special(index_offset, index_len)?;
    if metadata_len != 0
        && index_len != 0
        && metadata_offset < index_end
        && index_offset < metadata_end
    {
        return Err(CheckError::Header("metadata and index overlap".to_string()));
    }
    let metadata = if metadata_len != 0 {
        if metadata_len > MAX_METADATA_BYTES as u64 {
            return Err(CheckError::Metadata("exceeds 1 MiB".to_string()));
        }
        let slice = bytes
            .get(metadata_offset as usize..metadata_end as usize)
            .ok_or_else(|| CheckError::Metadata("bounds".to_string()))?;
        let text = std::str::from_utf8(slice)
            .map_err(|_| CheckError::Metadata("not valid UTF-8".to_string()))?;
        let parsed = crate::catalog::json::parse(text.as_bytes()).map_err(CheckError::Metadata)?;
        if !matches!(parsed, crate::catalog::json::Value::Object(_)) {
            return Err(CheckError::Metadata("must be a JSON object".to_string()));
        }
        Some(slice)
    } else {
        None
    };

    if section_count != 1 {
        return Err(CheckError::Section(
            "star container must contain exactly one service section".to_string(),
        ));
    }
    let section_raw = bytes
        .get(128..256)
        .ok_or_else(|| header_err("truncated section"))?;
    let key = section_key(section_raw)?;
    if key.0 != 0
        || key.1 != 0
        || key.2 != 0
        || key.3 != 0
        || key.4 != 0
        || key.5 != 0
        || key.6 != SERVICE_ID_STARS
        || key.7 != 0
    {
        return Err(CheckError::Section(
            "unexpected service section key".to_string(),
        ));
    }
    let body_id = u16_at(section_raw, 0).ok_or_else(|| header_err("truncated section"))?;
    let frame_scheme = *section_raw
        .get(2)
        .ok_or_else(|| header_err("truncated section"))?;
    let coordinate_system = *section_raw
        .get(3)
        .ok_or_else(|| header_err("truncated section"))?;
    let units = u16_at(section_raw, 4).ok_or_else(|| header_err("truncated section"))?;
    let time_scale = *section_raw
        .get(6)
        .ok_or_else(|| header_err("truncated section"))?;
    let kind = *section_raw
        .get(7)
        .ok_or_else(|| header_err("truncated section"))?;
    let term_schema = u16_at(section_raw, 8).ok_or_else(|| header_err("truncated section"))?;
    let bank_kind = *section_raw
        .get(10)
        .ok_or_else(|| header_err("truncated section"))?;
    let coordinate = *section_raw
        .get(11)
        .ok_or_else(|| header_err("truncated section"))?;
    let frame_id = i32_at(section_raw, 12).ok_or_else(|| header_err("truncated section"))?;
    let validity_start = f64_at(section_raw, 16).ok_or_else(|| header_err("truncated section"))?;
    let validity_end = f64_at(section_raw, 24).ok_or_else(|| header_err("truncated section"))?;
    let term_offset = u64_at(section_raw, 32).ok_or_else(|| header_err("truncated section"))?;
    let term_len = u64_at(section_raw, 40).ok_or_else(|| header_err("truncated section"))?;
    let term_count = u64_at(section_raw, 48).ok_or_else(|| header_err("truncated section"))?;
    let target = i32_at(section_raw, 56).ok_or_else(|| header_err("truncated section"))?;
    let center = i32_at(section_raw, 60).ok_or_else(|| header_err("truncated section"))?;
    let series_id = u32_at(section_raw, 64).ok_or_else(|| header_err("truncated section"))?;
    let bank_mode = u16_at(section_raw, 68).ok_or_else(|| header_err("truncated section"))?;
    let alpha = *section_raw
        .get(70)
        .ok_or_else(|| header_err("truncated section"))?;
    let time_unit = *section_raw
        .get(71)
        .ok_or_else(|| header_err("truncated section"))?;
    let section_flags = u32_at(section_raw, 72).ok_or_else(|| header_err("truncated section"))?;
    if body_id != 0
        || frame_scheme != 0
        || coordinate_system != 0
        || units != 0
        || time_scale != 0
        || kind != 0
        || coordinate != 0
        || frame_id != 0
        || term_schema != container4::TERM_SCHEMA
        || bank_kind != BANK_KIND_AUX_TABLE as u8
        || target != 0
        || center != 0
        || series_id != SERVICE_ID_STARS
        || bank_mode != BANK_MODE_STARS
        || alpha != 0
        || time_unit != 0
        || section_flags != 0
    {
        return Err(CheckError::Section(
            "service section fields are not canonical".to_string(),
        ));
    }
    if zero_range(section_raw, 76, 128).is_err() {
        return Err(CheckError::Section(
            "non-zero section reserved fields".to_string(),
        ));
    }
    if !validity_start.is_finite() || !validity_end.is_finite() || validity_start > validity_end {
        return Err(CheckError::Section("invalid section validity".to_string()));
    }
    if term_count == 0 || usize::try_from(term_count).map_or(true, |count| count > MAX_STAR_ENTRIES)
    {
        return Err(CheckError::Section(
            "term_count is out of range".to_string(),
        ));
    }
    if term_offset % 64 != 0 || term_len % 64 != 0 || term_len == 0 {
        return Err(CheckError::Unaligned("section bank"));
    }
    if term_offset < table_end || term_offset >= chunk_table_offset {
        return Err(CheckError::Section(
            "bank offset is out of range".to_string(),
        ));
    }
    let term_end = term_offset
        .checked_add(term_len)
        .ok_or_else(|| CheckError::Section("bank end overflow".to_string()))?;
    if term_end > chunk_table_offset {
        return Err(CheckError::Section("bank lies outside content".to_string()));
    }
    let mut covered: Vec<(u64, u64)> = vec![(term_offset, term_end)];
    if metadata_len != 0 {
        covered.push((metadata_offset, metadata_end));
    }
    if index_len != 0 {
        covered.push((index_offset, index_end));
    }
    covered.sort_by_key(|entry| entry.0);
    let mut cursor = table_end;
    for (start, end) in &covered {
        if *start < cursor {
            return Err(CheckError::Header(
                "bank/metadata/index regions overlap".to_string(),
            ));
        }
        zero_range(bytes, cursor, *start)
            .map_err(|_| header_err("non-zero gap between container regions"))?;
        cursor = *end;
    }
    zero_range(bytes, cursor, chunk_table_offset)
        .map_err(|_| header_err("non-zero tail before chunk table"))?;

    let bank = bytes
        .get(term_offset as usize..term_end as usize)
        .ok_or_else(|| CheckError::Section("bank bounds".to_string()))?;
    if bank.len() as u64 != term_len {
        return Err(CheckError::Section("bank length mismatch".to_string()));
    }
    let (row_count, payload) = check_aux_bank(bank)?;
    if u64::from(row_count) != term_count {
        return Err(CheckError::Section(
            "section term_count != OCTAUX1 row_count".to_string(),
        ));
    }
    let epoch_start_jd = payload.epoch_min.jd_tdb();
    let epoch_end_jd = payload.epoch_max.jd_tdb();
    if (validity_start - epoch_start_jd).abs() > 1e-8 || (validity_end - epoch_end_jd).abs() > 1e-8
    {
        return Err(CheckError::ValidityMismatch {
            start_jd: validity_start,
            end_jd: validity_end,
            epoch_start_jd,
            epoch_end_jd,
        });
    }
    let file_sha256 = sha256::hash(bytes);
    Ok(CheckReport {
        file_bytes: bytes.len(),
        file_sha256,
        total_len,
        section_count,
        metadata_offset,
        metadata_len,
        metadata,
        payload_sha256,
        section_validity: (validity_start, validity_end),
        bank,
        row_count,
        aux_kind: AUX_KIND_STAR_CATALOG,
        aux_schema: AUX_SCHEMA_STAR_CATALOG_V1,
        payload,
    })
}
