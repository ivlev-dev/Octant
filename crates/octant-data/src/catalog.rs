//! Small-body catalog bank (`OCTCAT1`, `bank_kind = 3`).
//!
//! A catalog bank is a 256-byte little-endian header followed by up to four
//! validated blocks:
//!
//! * a packed structure-of-arrays (SoA) entry block (`entry_off`/`entry_len`);
//! * a sorted key index of 16-byte [`CatalogKeyEntry`] records;
//! * a sorted id index of 16-byte [`CatalogIdEntry`] records;
//! * a UTF-8 string pool shared by display names and normalized search keys;
//! * an optional `OCTEXT1` extension block (validated by the shared extension
//!   parser).
//!
//! All block offsets are relative to the start of the bank, blocks are
//! 8-byte aligned (the entry block is 64-byte aligned), and every gap/padding
//! byte between blocks, columns and at the end of the bank must be zero. The
//! parser is allocation-free, performs no `unsafe` and never panics on
//! arbitrary input; errors are reported with typed [`DataError`] variants.
//!
//! # SoA layout
//!
//! Columns are packed in a fixed order in the entry block. For `N =
//! entry_count` the first part is `20 * N` bytes:
//!
//! 1. `spk_id: i32[N]` (strictly positive primary NAIF ID);
//! 2. `legacy_id: i32[N]` (`0` or positive legacy seven-digit ID);
//! 3. `orbit_class: u8[N]` (`0..=5`);
//! 4. `condition_code: u8[N]` (MPC code `0..=9` or `255` unknown);
//! 5. `flags: u8[N]` (bit 0 valid elements, bit 1 has name);
//! 6. `reserved: u8[N]` (zero);
//! 7. `name_off: u32[N]` (offset into the string pool);
//! 8. `name_len: u16[N]`;
//! 9. `reserved: u16[N]` (zero).
//!
//! This part is padded with zero bytes to an 8-byte boundary. When
//! [`CATALOG_FLAG_HAS_ELEMENTS`] is set, eight `f64[N]` columns follow:
//! `epoch_jd_tt`, `semi_major_axis_au`, `eccentricity`, `inclination_rad`,
//! `ascending_node_rad`, `arg_periapsis_rad`, `mean_anomaly_rad` and
//! `mean_motion_rad_day`. All floats must be finite and `eccentricity >= 0`.
//! The exact entry block length is
//! `align8(20 * N) + (HAS_ELEMENTS ? 64 * N : 0)`.
//!
//! # Keys and indexes
//!
//! Stored keys are normalized: ASCII lowercase, leading/trailing ASCII spaces
//! trimmed, internal runs of ASCII spaces collapsed to one, and non-ASCII
//! bytes preserved verbatim. `key_index` is sorted strictly by the normalized
//! key followed by `body_index` and `key_kind`; the id index is sorted strictly
//! by `(id, body_index, id_kind)`. Every referenced name/key must be in the
//! string pool bounds and valid UTF-8 without ASCII control characters; keys
//! must be non-empty and normalized.
//!
//! # Example
//!
//! ```
//! use octant_data::{CatalogBank, DataError};
//!
//! // Arbitrary bytes are rejected with a typed error, never a panic.
//! assert!(matches!(CatalogBank::parse(&[]), Err(DataError::CorruptSection)));
//! ```

use crate::container::{
    CATALOG_BANK_HEADER_LEN, CATALOG_BANK_MAGIC, CATALOG_BANK_VERSION, MAX_RECORDS_PER_BANK,
    Section, read_f64, read_i32, read_u16, read_u32, read_u64,
};
use crate::error::DataError;
use crate::extension::{SUPPORTED_BANK_FEATURES_V6, validate_extension};
use crate::ids::{BankKind, TermSchema};

/// Maximum number of catalog entries accepted in one bank.
///
/// Matches [`MAX_RECORDS_PER_BANK`] (`10_000_000`).
pub const MAX_CATALOG_ENTRIES: u32 = MAX_RECORDS_PER_BANK as u32;

/// Maximum number of records in the key or id index (`50_000_000`).
pub const MAX_CATALOG_INDEX_ENTRIES: u32 = 50_000_000;

/// Maximum byte length of one stored name or key (4 KiB).
pub const MAX_CATALOG_STRING_LEN: usize = 4096;

/// Catalog schema version stored at header offset 14 and in `section.bank_mode`.
pub const CATALOG_SCHEMA: u16 = 1;

/// Catalog header flag bit 0: the eight `f64` element columns are present.
pub const CATALOG_FLAG_HAS_ELEMENTS: u32 = 1 << 0;

/// All defined catalog header flag bits.
pub const CATALOG_FLAGS_KNOWN: u32 = CATALOG_FLAG_HAS_ELEMENTS;

/// Entry flag bit 0: the entry's orbital elements are valid.
pub const CATALOG_ENTRY_FLAG_ELEMENTS_VALID: u8 = 1 << 0;

/// Entry flag bit 1: the entry has a display name.
pub const CATALOG_ENTRY_FLAG_HAS_NAME: u8 = 1 << 1;

/// All defined catalog entry flag bits.
pub const CATALOG_ENTRY_FLAGS_KNOWN: u8 =
    CATALOG_ENTRY_FLAG_ELEMENTS_VALID | CATALOG_ENTRY_FLAG_HAS_NAME;

/// Maximum known `orbit_class` value (`5`, other).
pub const CATALOG_MAX_ORBIT_CLASS: u8 = 5;

/// Maximum known MPC condition code (`9`).
pub const CATALOG_MAX_CONDITION_CODE: u8 = 9;

/// MPC condition code meaning "unknown".
pub const CATALOG_CONDITION_UNKNOWN: u8 = 255;

/// Element frame scheme stored at header offset 104 (NAIF).
pub const CATALOG_ELEMENTS_FRAME_SCHEME_NAIF: u8 = 1;

/// Element time scale stored at header offset 105 (TT).
pub const CATALOG_ELEMENTS_TIME_SCALE_TT: u8 = 2;

/// Element NAIF frame id stored at header offset 108 (ECLIPJ2000).
pub const CATALOG_ELEMENTS_FRAME_ID_ECLIPJ2000: i32 = 17;

/// Size of one key-index record in bytes.
pub const CATALOG_KEY_ENTRY_LEN: usize = 16;

/// Size of one id-index record in bytes.
pub const CATALOG_ID_ENTRY_LEN: usize = 16;

/// Service id of a catalog section (`section.series_id`).
pub const CATALOG_SERVICE_ID: u32 = 1;

/// One record of the catalog key index (`key_index_len = key_count * 16`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogKeyEntry {
    /// Byte offset of the normalized key relative to the string pool start.
    pub key_off: u32,
    /// Byte length of the normalized key.
    pub key_len: u16,
    /// Key kind (`0` name, `1` designation, `2` packed MPC, `3` alias).
    pub key_kind: u8,
    /// Resolution priority; greater values win.
    pub priority: u8,
    /// Index into the SoA entry block.
    pub body_index: u32,
    /// Reserved, must be zero.
    pub reserved: u32,
}

/// One record of the catalog id index (`id_index_len = id_count * 16`).
///
/// The record occupies 16 bytes on the wire. The fields decode from offsets
/// `0..12`; the trailing 4 bytes are reserved padding that must be zero.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogIdEntry {
    /// Non-zero identifier (eight-digit SPK, seven-digit legacy, MPC number).
    pub id: i32,
    /// Index into the SoA entry block.
    pub body_index: u32,
    /// Identifier kind (`0` primary SPK, `1` legacy SPK, `2` MPC, `3` other).
    pub id_kind: u8,
    /// Resolution priority; greater values win.
    pub priority: u8,
    /// Reserved, must be zero.
    pub reserved: u16,
}

/// Alias for one id-index record.
pub type CatalogId = CatalogIdEntry;

/// Orbital elements of one catalog entry.
///
/// All values are finite; `eccentricity >= 0` (hyperbolic orbits with
/// `eccentricity >= 1` and negative semi-major axis are preserved).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatalogElements {
    /// Epoch of the elements in JD TT.
    pub epoch_jd_tt: f64,
    /// Semi-major axis in au.
    pub semi_major_axis_au: f64,
    /// Eccentricity (`>= 0`).
    pub eccentricity: f64,
    /// Inclination in radians.
    pub inclination_rad: f64,
    /// Longitude of the ascending node in radians.
    pub ascending_node_rad: f64,
    /// Argument of periapsis in radians.
    pub arg_periapsis_rad: f64,
    /// Mean anomaly in radians.
    pub mean_anomaly_rad: f64,
    /// Mean motion in radians per day.
    pub mean_motion_rad_day: f64,
}

/// Decoded view of one catalog entry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatalogEntry<'a> {
    /// Index of the entry in the SoA block (`body_index`).
    pub index: u32,
    /// Primary NAIF SPK id (`> 0`).
    pub spk_id: i32,
    /// Legacy seven-digit id, or `0` when absent.
    pub legacy_id: i32,
    /// Orbit class (`0..=5`).
    pub orbit_class: u8,
    /// MPC condition code (`0..=9`) or `255` unknown.
    pub condition_code: u8,
    /// Entry flags (bit 0 elements valid, bit 1 has name).
    pub flags: u8,
    /// Display name borrowed from the string pool, or `""` when absent.
    pub name: &'a str,
    /// Validated orbital elements when the bank has elements and the entry
    /// flag [`CATALOG_ENTRY_FLAG_ELEMENTS_VALID`] is set.
    pub elements: Option<CatalogElements>,
}

/// One decoded key-index record with its normalized key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogKey<'a> {
    /// Raw 16-byte key-index record.
    pub entry: CatalogKeyEntry,
    /// Normalized key borrowed from the string pool.
    pub key: &'a str,
}

/// Precomputed offsets of the SoA columns inside the bank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SoaOffsets {
    spk: usize,
    legacy: usize,
    orbit_class: usize,
    condition_code: usize,
    flags: usize,
    reserved_u8: usize,
    name_off: usize,
    name_len: usize,
    reserved_u16: usize,
    elements: Option<usize>,
}

/// Validated zero-copy view over an `OCTCAT1` catalog bank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogBank<'a> {
    bytes: &'a [u8],
    flags: u32,
    entry_count: usize,
    key_count: usize,
    id_count: usize,
    key_index_off: usize,
    id_index_off: usize,
    string_off: usize,
    string_len: usize,
    elements_frame_scheme: u8,
    elements_time_scale: u8,
    elements_frame_id: i32,
    soa: SoaOffsets,
}

impl<'a> CatalogBank<'a> {
    /// Parses and validates a complete `OCTCAT1` bank slice.
    ///
    /// `bytes` must start at the bank magic and contain exactly the bank
    /// (`bank_len == bytes.len()`, a multiple of 64). This validates the
    /// header, block layout and alignment, gaps/padding, SoA columns, string
    /// pool, key/id indexes and optional TLV extension. It is allocation-free
    /// and never panics on arbitrary input.
    ///
    /// # Errors
    ///
    /// Returns a typed [`DataError`]: [`DataError::UnsupportedBankVersion`],
    /// [`DataError::UnsupportedFeature`], [`DataError::UnsupportedExtensionTag`],
    /// [`DataError::CorruptExtension`], [`DataError::Unaligned`],
    /// [`DataError::InvalidIndex`] or [`DataError::CorruptSection`].
    ///
    /// # Example
    ///
    /// ```
    /// use octant_data::{CatalogBank, DataError};
    ///
    /// assert_eq!(CatalogBank::parse(&[0; 256]).unwrap_err(), DataError::CorruptSection);
    /// ```
    pub fn parse(bytes: &'a [u8]) -> Result<Self, DataError> {
        let (header, mut regions, mut used) = parse_header(bytes)?;
        if let Some((start, end)) = validate_extension(
            bytes,
            header.ext_off,
            header.ext_len,
            CATALOG_BANK_HEADER_LEN,
        )? {
            regions[used] = Region { start, end };
            used += 1;
        }
        check_regions(bytes, &mut regions[..used])?;

        let string_bytes = if header.string_len == 0 {
            &[][..]
        } else {
            let end = header
                .string_off
                .checked_add(header.string_len)
                .ok_or_else(corrupt)?;
            bytes.get(header.string_off..end).ok_or_else(corrupt)?
        };
        validate_string_pool(string_bytes)?;
        let soa = compute_soa_offsets(bytes, &header)?;
        let bank = Self {
            bytes,
            flags: header.flags,
            entry_count: header.entry_count,
            key_count: header.key_count,
            id_count: header.id_count,
            key_index_off: header.key_index_off,
            id_index_off: header.id_index_off,
            string_off: header.string_off,
            string_len: header.string_len,
            elements_frame_scheme: header.elements_frame_scheme,
            elements_time_scale: header.elements_time_scale,
            elements_frame_id: header.elements_frame_id,
            soa,
        };

        validate_entries(&bank, bytes)?;
        validate_key_index(&bank)?;
        validate_id_index(&bank)?;
        Ok(bank)
    }

    /// Parses and validates the catalog bank referenced by `section`.
    ///
    /// The section must have `term_schema = 9`, `bank_kind = 3`, service
    /// fields zero, `series_id = 1`, `bank_mode = 1`, and its `term_count` and
    /// `term_len` must agree with the bank header.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::UnsupportedTermSchema`],
    /// [`DataError::UnsupportedBankKind`], [`DataError::BadBankMode`],
    /// [`DataError::InvalidSection`] or any error of [`CatalogBank::parse`].
    pub fn from_section(section: &Section<'a>) -> Result<Self, DataError> {
        if section.term_schema != TermSchema::UniversalV6.id() {
            return Err(DataError::UnsupportedTermSchema {
                found: section.term_schema,
            });
        }
        if section.bank_kind != BankKind::Catalog.id() {
            return Err(DataError::UnsupportedBankKind {
                found: section.bank_kind,
            });
        }
        if section.body_id != 0
            || section.target != 0
            || section.center != 0
            || section.frame_scheme != 0
            || section.frame_id != 0
            || section.coordinate_system != 0
            || section.coordinate != 0
            || section.units != 0
            || section.time_scale != 0
            || section.kind != 0
            || section.alpha != 0
            || section.flags != 0
        {
            return Err(DataError::InvalidSection);
        }
        if section.series_id != CATALOG_SERVICE_ID {
            return Err(DataError::InvalidSection);
        }
        if section.bank_mode_id() != CATALOG_SCHEMA {
            let found = if section.bank_mode_id() > u16::from(u8::MAX) {
                u8::MAX
            } else {
                section.bank_mode_id() as u8
            };
            return Err(DataError::BadBankMode { found });
        }
        if section.time_unit_id() != 0
            || section.arg_count != 0
            || section.arg_max_power != 0
            || section.arg_set != 0
            || section.param_set != 0
            || section.coef_count != 0
            || section.cal.kind != 0
            || section.cal.count != 0
            || section.has_period
            || section.arg_ids.iter().any(|id| *id != 0)
            || section.cal.param_ids.iter().any(|id| *id != 0)
        {
            return Err(DataError::CorruptSection);
        }
        if section.term_count == 0 || section.term_count > MAX_RECORDS_PER_BANK {
            return Err(DataError::InvalidSection);
        }
        if section.term_len != section.terms.len() as u64 {
            return Err(DataError::CorruptSection);
        }
        let bank = Self::parse(section.terms)?;
        if u64::try_from(bank.entry_count).ok() != Some(section.term_count) {
            return Err(DataError::CorruptSection);
        }
        Ok(bank)
    }

    /// Returns the number of catalog entries.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.entry_count
    }

    /// Returns whether the catalog has no entries.
    ///
    /// A validated `OCTCAT1` bank always has `entry_count > 0`, so this is
    /// always `false` for values produced by the parser; it is provided for
    /// API symmetry.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.entry_count == 0
    }

    /// Returns the number of catalog entries (same as [`CatalogBank::len`]).
    #[must_use]
    pub const fn entry_count(&self) -> usize {
        self.entry_count
    }

    /// Returns the number of records in the key index.
    #[must_use]
    pub const fn key_count(&self) -> usize {
        self.key_count
    }

    /// Returns the number of records in the id index.
    #[must_use]
    pub const fn id_count(&self) -> usize {
        self.id_count
    }

    /// Returns whether the eight `f64` element columns are present.
    #[must_use]
    pub const fn has_elements(&self) -> bool {
        self.flags & CATALOG_FLAG_HAS_ELEMENTS != 0
    }

    /// Returns the raw catalog header flags.
    #[must_use]
    pub const fn flags(&self) -> u32 {
        self.flags
    }

    /// Returns the NAIF frame scheme of the element columns (`1`).
    #[must_use]
    pub const fn elements_frame_scheme(&self) -> u8 {
        self.elements_frame_scheme
    }

    /// Returns the time scale of the element columns (`2`, TT).
    #[must_use]
    pub const fn elements_time_scale(&self) -> u8 {
        self.elements_time_scale
    }

    /// Returns the NAIF frame id of the element columns (`17`, ECLIPJ2000).
    #[must_use]
    pub const fn elements_frame_id(&self) -> i32 {
        self.elements_frame_id
    }

    /// Returns the raw bank bytes.
    #[must_use]
    pub const fn raw_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the raw UTF-8 string pool bytes.
    #[must_use]
    pub fn string_pool(&self) -> &'a [u8] {
        if self.string_len == 0 {
            return &[];
        }
        let end = self.string_off.saturating_add(self.string_len);
        self.bytes.get(self.string_off..end).unwrap_or(&[])
    }

    /// Returns the decoded entry at `index`, or `None` when out of bounds.
    #[must_use]
    pub fn entry(&self, index: usize) -> Option<CatalogEntry<'a>> {
        if index >= self.entry_count {
            return None;
        }
        let spk_id = read_i32(self.bytes, self.soa.spk.checked_add(index.checked_mul(4)?)?)?;
        let legacy_id = read_i32(
            self.bytes,
            self.soa.legacy.checked_add(index.checked_mul(4)?)?,
        )?;
        let orbit_class = *self.bytes.get(self.soa.orbit_class.checked_add(index)?)?;
        let condition_code = *self
            .bytes
            .get(self.soa.condition_code.checked_add(index)?)?;
        let flags = *self.bytes.get(self.soa.flags.checked_add(index)?)?;
        let name_off_raw = read_u32(
            self.bytes,
            self.soa.name_off.checked_add(index.checked_mul(4)?)?,
        )?;
        let name_len_raw = read_u16(
            self.bytes,
            self.soa.name_len.checked_add(index.checked_mul(2)?)?,
        )?;
        let name_off = usize::try_from(name_off_raw).ok()?;
        let name_len = usize::from(name_len_raw);
        let name_end = name_off.checked_add(name_len)?;
        let name_bytes = self.string_pool().get(name_off..name_end)?;
        let name = core::str::from_utf8(name_bytes).ok()?;
        let elements = if flags & CATALOG_ENTRY_FLAG_ELEMENTS_VALID != 0 {
            self.elements(index)
        } else {
            None
        };
        Some(CatalogEntry {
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

    /// Alias for [`CatalogBank::entry`] used by resolvers.
    #[must_use]
    pub fn entry_by_index(&self, index: usize) -> Option<CatalogEntry<'a>> {
        self.entry(index)
    }

    /// Returns the orbital elements of entry `index` when the bank has element
    /// columns, regardless of the per-entry valid flag.
    #[must_use]
    pub fn elements(&self, index: usize) -> Option<CatalogElements> {
        if index >= self.entry_count {
            return None;
        }
        let base = self.soa.elements?;
        let stride = self.entry_count.checked_mul(8)?;
        let element = |column: usize| -> Option<f64> {
            let column_off = base.checked_add(column.checked_mul(stride)?)?;
            let offset = column_off.checked_add(index.checked_mul(8)?)?;
            read_f64(self.bytes, offset)
        };
        let elements = CatalogElements {
            epoch_jd_tt: element(0)?,
            semi_major_axis_au: element(1)?,
            eccentricity: element(2)?,
            inclination_rad: element(3)?,
            ascending_node_rad: element(4)?,
            arg_periapsis_rad: element(5)?,
            mean_anomaly_rad: element(6)?,
            mean_motion_rad_day: element(7)?,
        };
        Some(elements)
    }

    /// Returns the raw key-index record at `index`, or `None` when out of
    /// bounds.
    #[must_use]
    pub fn raw_key_entry(&self, index: usize) -> Option<CatalogKeyEntry> {
        if index >= self.key_count {
            return None;
        }
        let base = self
            .key_index_off
            .checked_add(index.checked_mul(CATALOG_KEY_ENTRY_LEN)?)?;
        let reserved = read_u32(self.bytes, base.checked_add(12)?)?;
        Some(CatalogKeyEntry {
            key_off: read_u32(self.bytes, base)?,
            key_len: read_u16(self.bytes, base.checked_add(4)?)?,
            key_kind: *self.bytes.get(base.checked_add(6)?)?,
            priority: *self.bytes.get(base.checked_add(7)?)?,
            body_index: read_u32(self.bytes, base.checked_add(8)?)?,
            reserved,
        })
    }

    /// Returns the raw normalized key bytes of key-index record `index`.
    #[must_use]
    pub fn raw_key_bytes(&self, index: usize) -> Option<&'a [u8]> {
        let entry = self.raw_key_entry(index)?;
        let start = usize::try_from(entry.key_off).ok()?;
        let len = usize::from(entry.key_len);
        let end = start.checked_add(len)?;
        self.string_pool().get(start..end)
    }

    /// Returns the normalized key string of a decoded key-index record.
    #[must_use]
    pub fn key_str(&self, entry: &CatalogKeyEntry) -> Option<&'a str> {
        let start = usize::try_from(entry.key_off).ok()?;
        let len = usize::from(entry.key_len);
        let end = start.checked_add(len)?;
        let bytes = self.string_pool().get(start..end)?;
        core::str::from_utf8(bytes).ok()
    }

    /// Returns the decoded key-index record at `index`, or `None` when out of
    /// bounds.
    #[must_use]
    pub fn key(&self, index: usize) -> Option<CatalogKey<'a>> {
        let entry = self.raw_key_entry(index)?;
        let key = self.key_str(&entry)?;
        Some(CatalogKey { entry, key })
    }

    /// Returns the raw id-index record at `index`, or `None` when out of
    /// bounds.
    #[must_use]
    pub fn raw_id_entry(&self, index: usize) -> Option<CatalogIdEntry> {
        if index >= self.id_count {
            return None;
        }
        let base = self
            .id_index_off
            .checked_add(index.checked_mul(CATALOG_ID_ENTRY_LEN)?)?;
        Some(CatalogIdEntry {
            id: read_i32(self.bytes, base)?,
            body_index: read_u32(self.bytes, base.checked_add(4)?)?,
            id_kind: *self.bytes.get(base.checked_add(8)?)?,
            priority: *self.bytes.get(base.checked_add(9)?)?,
            reserved: read_u16(self.bytes, base.checked_add(10)?)?,
        })
    }

    /// Returns the id-index record at `index`, or `None` when out of bounds.
    #[must_use]
    pub fn id(&self, index: usize) -> Option<CatalogId> {
        self.raw_id_entry(index)
    }
}

/// Decoded catalog header plus number of populated layout regions.
struct CatalogHeader {
    flags: u32,
    entry_count: usize,
    key_count: usize,
    id_count: usize,
    entry_off: usize,
    entry_len: usize,
    key_index_off: usize,
    id_index_off: usize,
    string_off: usize,
    string_len: usize,
    elements_frame_scheme: u8,
    elements_time_scale: u8,
    elements_frame_id: i32,
    ext_off: u64,
    ext_len: u64,
}

#[derive(Clone, Copy, Debug)]
struct Region {
    start: usize,
    end: usize,
}

fn corrupt() -> DataError {
    DataError::CorruptSection
}

fn align8(value: usize) -> Option<usize> {
    value.checked_add(7).map(|value| value & !7)
}

fn checked_count(raw: u32, limit: u32) -> Result<usize, DataError> {
    if raw == 0 || raw > limit {
        return Err(corrupt());
    }
    usize::try_from(raw).map_err(|_| corrupt())
}

fn checked_optional_count(raw: u32, limit: u32) -> Result<usize, DataError> {
    if raw > limit {
        return Err(corrupt());
    }
    usize::try_from(raw).map_err(|_| corrupt())
}

fn decode_required_region(
    offset: u64,
    len: u64,
    alignment: usize,
    min_offset: usize,
    bank_len: usize,
) -> Result<(usize, usize), DataError> {
    if len == 0 {
        return Err(corrupt());
    }
    if offset % alignment as u64 != 0 {
        return Err(DataError::Unaligned);
    }
    let start = usize::try_from(offset).map_err(|_| corrupt())?;
    let len = usize::try_from(len).map_err(|_| corrupt())?;
    if start < min_offset {
        return Err(corrupt());
    }
    let end = start.checked_add(len).ok_or(corrupt())?;
    if end > bank_len {
        return Err(corrupt());
    }
    Ok((start, end))
}

fn decode_optional_region(
    offset: u64,
    len: u64,
    alignment: usize,
    min_offset: usize,
    bank_len: usize,
) -> Result<Option<(usize, usize)>, DataError> {
    if len == 0 {
        if offset != 0 {
            return Err(corrupt());
        }
        return Ok(None);
    }
    if offset % alignment as u64 != 0 {
        return Err(DataError::Unaligned);
    }
    let start = usize::try_from(offset).map_err(|_| corrupt())?;
    let len = usize::try_from(len).map_err(|_| corrupt())?;
    if start < min_offset {
        return Err(corrupt());
    }
    let end = start.checked_add(len).ok_or(corrupt())?;
    if end > bank_len {
        return Err(corrupt());
    }
    Ok(Some((start, end)))
}

fn parse_header(bytes: &[u8]) -> Result<(CatalogHeader, [Region; 5], usize), DataError> {
    if bytes.len() < CATALOG_BANK_HEADER_LEN || bytes.len() % 64 != 0 {
        return Err(corrupt());
    }
    let header = bytes.get(..CATALOG_BANK_HEADER_LEN).ok_or_else(corrupt)?;
    if header.get(..8) != Some(CATALOG_BANK_MAGIC.as_slice()) {
        return Err(corrupt());
    }
    let version = read_u16(header, 8).ok_or_else(corrupt)?;
    if version != CATALOG_BANK_VERSION {
        return Err(DataError::UnsupportedBankVersion { found: version });
    }
    if read_u16(header, 10) != Some(CATALOG_BANK_HEADER_LEN as u16)
        || read_u16(header, 12) != Some(3)
    {
        return Err(corrupt());
    }
    let schema = read_u16(header, 14).ok_or_else(corrupt)?;
    if schema != CATALOG_SCHEMA {
        let found = if schema > u16::from(u8::MAX) {
            u8::MAX
        } else {
            schema as u8
        };
        return Err(DataError::BadBankMode { found });
    }
    let flags = read_u32(header, 16).ok_or_else(corrupt)?;
    if flags & !CATALOG_FLAGS_KNOWN != 0 {
        return Err(DataError::BadBankFlags {
            found: u64::from(flags),
        });
    }
    let has_elements = flags & CATALOG_FLAG_HAS_ELEMENTS != 0;

    let entry_count_raw = read_u32(header, 20).ok_or_else(corrupt)?;
    let entry_count = checked_count(entry_count_raw, MAX_CATALOG_ENTRIES)?;
    let key_count_raw = read_u32(header, 24).ok_or_else(corrupt)?;
    let key_count = checked_optional_count(key_count_raw, MAX_CATALOG_INDEX_ENTRIES)?;
    let id_count_raw = read_u32(header, 28).ok_or_else(corrupt)?;
    let id_count = checked_optional_count(id_count_raw, MAX_CATALOG_INDEX_ENTRIES)?;

    let bank_len_raw = read_u64(header, 32).ok_or_else(corrupt)?;
    if usize::try_from(bank_len_raw).ok() != Some(bytes.len()) {
        return Err(corrupt());
    }

    let expected_entry_len = entry_count
        .checked_mul(20)
        .and_then(align8)
        .and_then(|base| {
            if has_elements {
                base.checked_add(entry_count.checked_mul(64)?)
            } else {
                Some(base)
            }
        })
        .ok_or_else(corrupt)?;
    let entry_off_raw = read_u64(header, 40).ok_or_else(corrupt)?;
    let entry_len_raw = read_u64(header, 48).ok_or_else(corrupt)?;
    let entry_len = usize::try_from(entry_len_raw).map_err(|_| corrupt())?;
    if entry_len != expected_entry_len {
        return Err(corrupt());
    }
    let (entry_off, _) = decode_required_region(
        entry_off_raw,
        entry_len_raw,
        64,
        CATALOG_BANK_HEADER_LEN,
        bytes.len(),
    )?;

    let key_index_off_raw = read_u64(header, 56).ok_or_else(corrupt)?;
    let key_index_len_raw = read_u64(header, 64).ok_or_else(corrupt)?;
    let expected_key_len = u64::try_from(key_count)
        .ok()
        .and_then(|count| count.checked_mul(CATALOG_KEY_ENTRY_LEN as u64))
        .ok_or_else(corrupt)?;
    if key_index_len_raw != expected_key_len {
        return Err(corrupt());
    }
    let key_region = decode_optional_region(
        key_index_off_raw,
        key_index_len_raw,
        8,
        CATALOG_BANK_HEADER_LEN,
        bytes.len(),
    )?;

    let id_index_off_raw = read_u64(header, 72).ok_or_else(corrupt)?;
    let id_index_len_raw = read_u64(header, 80).ok_or_else(corrupt)?;
    let expected_id_len = u64::try_from(id_count)
        .ok()
        .and_then(|count| count.checked_mul(CATALOG_ID_ENTRY_LEN as u64))
        .ok_or_else(corrupt)?;
    if id_index_len_raw != expected_id_len {
        return Err(corrupt());
    }
    let id_region = decode_optional_region(
        id_index_off_raw,
        id_index_len_raw,
        8,
        CATALOG_BANK_HEADER_LEN,
        bytes.len(),
    )?;

    let string_off_raw = read_u64(header, 88).ok_or_else(corrupt)?;
    let string_len_raw = read_u64(header, 96).ok_or_else(corrupt)?;
    let string_len = usize::try_from(string_len_raw).map_err(|_| corrupt())?;
    let string_region = decode_optional_region(
        string_off_raw,
        string_len_raw,
        8,
        CATALOG_BANK_HEADER_LEN,
        bytes.len(),
    )?;

    let elements_frame_scheme = *header.get(104).ok_or_else(corrupt)?;
    let elements_time_scale = *header.get(105).ok_or_else(corrupt)?;
    if elements_frame_scheme != CATALOG_ELEMENTS_FRAME_SCHEME_NAIF
        || elements_time_scale != CATALOG_ELEMENTS_TIME_SCALE_TT
        || read_u16(header, 106) != Some(0)
        || read_i32(header, 108) != Some(CATALOG_ELEMENTS_FRAME_ID_ECLIPJ2000)
        || read_u32(header, 112) != Some(0)
        || read_u32(header, 116) != Some(0)
        || header
            .get(144..CATALOG_BANK_HEADER_LEN)
            .is_none_or(|reserved| reserved.iter().any(|byte| *byte != 0))
    {
        return Err(corrupt());
    }

    let ext_off = read_u64(header, 120).ok_or_else(corrupt)?;
    let ext_len = read_u64(header, 128).ok_or_else(corrupt)?;
    let required_features = read_u64(header, 136).ok_or_else(corrupt)?;
    let unsupported = required_features & !SUPPORTED_BANK_FEATURES_V6;
    if unsupported != 0 {
        return Err(DataError::UnsupportedFeature {
            feature: unsupported,
        });
    }

    let mut regions = [Region { start: 0, end: 0 }; 5];
    let mut used = 0;
    regions[used] = Region {
        start: entry_off,
        end: entry_off.checked_add(entry_len).ok_or_else(corrupt)?,
    };
    used += 1;
    for (start, end) in [key_region, id_region, string_region].into_iter().flatten() {
        regions[used] = Region { start, end };
        used += 1;
    }

    let header_out = CatalogHeader {
        flags,
        entry_count,
        key_count,
        id_count,
        entry_off,
        entry_len,
        key_index_off: key_region.map_or(0, |(start, _)| start),
        id_index_off: id_region.map_or(0, |(start, _)| start),
        string_off: string_region.map_or(0, |(start, _)| start),
        string_len,
        elements_frame_scheme,
        elements_time_scale,
        elements_frame_id: CATALOG_ELEMENTS_FRAME_ID_ECLIPJ2000,
        ext_off,
        ext_len,
    };
    Ok((header_out, regions, used))
}

fn check_regions(bytes: &[u8], regions: &mut [Region]) -> Result<(), DataError> {
    for i in 0..regions.len() {
        for j in (i + 1)..regions.len() {
            let a = regions[i];
            let b = regions[j];
            if a.start < b.end && b.start < a.end {
                return Err(corrupt());
            }
        }
    }
    for i in 1..regions.len() {
        let mut j = i;
        while j > 0 && regions[j - 1].start > regions[j].start {
            regions.swap(j - 1, j);
            j -= 1;
        }
    }
    let mut cursor = CATALOG_BANK_HEADER_LEN;
    for region in regions.iter() {
        if region.start < cursor {
            return Err(corrupt());
        }
        ensure_zero(bytes, cursor, region.start)?;
        cursor = region.end;
    }
    ensure_zero(bytes, cursor, bytes.len())
}

fn ensure_zero(bytes: &[u8], start: usize, end: usize) -> Result<(), DataError> {
    if start > end {
        return Err(corrupt());
    }
    if start == end {
        return Ok(());
    }
    let slice = bytes.get(start..end).ok_or_else(corrupt)?;
    if slice.iter().any(|byte| *byte != 0) {
        return Err(corrupt());
    }
    Ok(())
}

fn validate_string_pool(pool: &[u8]) -> Result<(), DataError> {
    if core::str::from_utf8(pool).is_err() {
        return Err(corrupt());
    }
    if pool.iter().any(|byte| *byte < 0x20 || *byte == 0x7f) {
        return Err(corrupt());
    }
    Ok(())
}

fn compute_soa_offsets(bytes: &[u8], header: &CatalogHeader) -> Result<SoaOffsets, DataError> {
    let base = header.entry_off;
    let count = header.entry_count;
    let spk = base;
    let legacy = spk
        .checked_add(count.checked_mul(4).ok_or_else(corrupt)?)
        .ok_or_else(corrupt)?;
    let orbit_class = legacy
        .checked_add(count.checked_mul(4).ok_or_else(corrupt)?)
        .ok_or_else(corrupt)?;
    let condition_code = orbit_class.checked_add(count).ok_or_else(corrupt)?;
    let flags = condition_code.checked_add(count).ok_or_else(corrupt)?;
    let reserved_u8 = flags.checked_add(count).ok_or_else(corrupt)?;
    let name_off = reserved_u8.checked_add(count).ok_or_else(corrupt)?;
    let name_len = name_off
        .checked_add(count.checked_mul(4).ok_or_else(corrupt)?)
        .ok_or_else(corrupt)?;
    let reserved_u16 = name_len
        .checked_add(count.checked_mul(2).ok_or_else(corrupt)?)
        .ok_or_else(corrupt)?;
    let base_end = reserved_u16
        .checked_add(count.checked_mul(2).ok_or_else(corrupt)?)
        .ok_or_else(corrupt)?;
    let expected_base_end = base
        .checked_add(count.checked_mul(20).ok_or_else(corrupt)?)
        .ok_or_else(corrupt)?;
    if base_end != expected_base_end {
        return Err(corrupt());
    }
    let elements_start = base
        .checked_add(count.checked_mul(20).and_then(align8).ok_or_else(corrupt)?)
        .ok_or_else(corrupt)?;
    ensure_zero(bytes, base_end, elements_start)?;
    let elements = if header.flags & CATALOG_FLAG_HAS_ELEMENTS != 0 {
        let expected_end = elements_start
            .checked_add(count.checked_mul(64).ok_or_else(corrupt)?)
            .ok_or_else(corrupt)?;
        if expected_end != base.checked_add(header.entry_len).ok_or_else(corrupt)? {
            return Err(corrupt());
        }
        Some(elements_start)
    } else {
        if elements_start != base.checked_add(header.entry_len).ok_or_else(corrupt)? {
            return Err(corrupt());
        }
        None
    };
    Ok(SoaOffsets {
        spk,
        legacy,
        orbit_class,
        condition_code,
        flags,
        reserved_u8,
        name_off,
        name_len,
        reserved_u16,
        elements,
    })
}

fn validate_entries(bank: &CatalogBank<'_>, bytes: &[u8]) -> Result<(), DataError> {
    let count = bank.entry_count;
    let pool = bank.string_pool();
    let has_elements = bank.has_elements();
    let element_base = bank.soa.elements;
    let element_stride = count.checked_mul(8).ok_or_else(corrupt)?;
    for index in 0..count {
        let spk_id = read_i32(
            bytes,
            bank.soa
                .spk
                .checked_add(index.checked_mul(4).ok_or_else(corrupt)?)
                .ok_or_else(corrupt)?,
        )
        .ok_or_else(corrupt)?;
        if spk_id <= 0 {
            return Err(corrupt());
        }
        let legacy_id = read_i32(
            bytes,
            bank.soa
                .legacy
                .checked_add(index.checked_mul(4).ok_or_else(corrupt)?)
                .ok_or_else(corrupt)?,
        )
        .ok_or_else(corrupt)?;
        if legacy_id < 0 {
            return Err(corrupt());
        }
        let orbit_class = *bytes
            .get(
                bank.soa
                    .orbit_class
                    .checked_add(index)
                    .ok_or_else(corrupt)?,
            )
            .ok_or_else(corrupt)?;
        if orbit_class > CATALOG_MAX_ORBIT_CLASS {
            return Err(corrupt());
        }
        let condition_code = *bytes
            .get(
                bank.soa
                    .condition_code
                    .checked_add(index)
                    .ok_or_else(corrupt)?,
            )
            .ok_or_else(corrupt)?;
        if condition_code > CATALOG_MAX_CONDITION_CODE
            && condition_code != CATALOG_CONDITION_UNKNOWN
        {
            return Err(corrupt());
        }
        let flags = *bytes
            .get(bank.soa.flags.checked_add(index).ok_or_else(corrupt)?)
            .ok_or_else(corrupt)?;
        if flags & !CATALOG_ENTRY_FLAGS_KNOWN != 0 {
            return Err(corrupt());
        }
        if !has_elements && flags & CATALOG_ENTRY_FLAG_ELEMENTS_VALID != 0 {
            return Err(corrupt());
        }
        let reserved_u8 = *bytes
            .get(
                bank.soa
                    .reserved_u8
                    .checked_add(index)
                    .ok_or_else(corrupt)?,
            )
            .ok_or_else(corrupt)?;
        if reserved_u8 != 0 {
            return Err(corrupt());
        }
        let name_off_raw = read_u32(
            bytes,
            bank.soa
                .name_off
                .checked_add(index.checked_mul(4).ok_or_else(corrupt)?)
                .ok_or_else(corrupt)?,
        )
        .ok_or_else(corrupt)?;
        let name_len_raw = read_u16(
            bytes,
            bank.soa
                .name_len
                .checked_add(index.checked_mul(2).ok_or_else(corrupt)?)
                .ok_or_else(corrupt)?,
        )
        .ok_or_else(corrupt)?;
        let reserved_u16 = read_u16(
            bytes,
            bank.soa
                .reserved_u16
                .checked_add(index.checked_mul(2).ok_or_else(corrupt)?)
                .ok_or_else(corrupt)?,
        )
        .ok_or_else(corrupt)?;
        if reserved_u16 != 0 {
            return Err(corrupt());
        }
        let name_off = usize::try_from(name_off_raw).map_err(|_| corrupt())?;
        let name_len = usize::from(name_len_raw);
        if name_len > MAX_CATALOG_STRING_LEN {
            return Err(corrupt());
        }
        let name_end = name_off.checked_add(name_len).ok_or_else(corrupt)?;
        let name_bytes = pool.get(name_off..name_end).ok_or_else(corrupt)?;
        if core::str::from_utf8(name_bytes).is_err() {
            return Err(corrupt());
        }
        let has_name = flags & CATALOG_ENTRY_FLAG_HAS_NAME != 0;
        if has_name != (name_len > 0) {
            return Err(corrupt());
        }
        if let Some(elements_base) = element_base {
            let mut values = [0.0_f64; 8];
            for (column, value) in values.iter_mut().enumerate() {
                let column_off = elements_base
                    .checked_add(column.checked_mul(element_stride).ok_or_else(corrupt)?)
                    .ok_or_else(corrupt)?;
                let offset = column_off
                    .checked_add(index.checked_mul(8).ok_or_else(corrupt)?)
                    .ok_or_else(corrupt)?;
                let read = read_f64(bytes, offset).ok_or_else(corrupt)?;
                if !read.is_finite() {
                    return Err(corrupt());
                }
                *value = read;
            }
            if values[2] < 0.0 {
                return Err(corrupt());
            }
        }
    }
    Ok(())
}

fn validate_normalized_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    if bytes.first() == Some(&b' ') || bytes.last() == Some(&b' ') {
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

fn validate_key_index<'a>(bank: &CatalogBank<'a>) -> Result<(), DataError> {
    let pool = bank.string_pool();
    let mut previous: Option<(&'a [u8], u32, u8)> = None;
    for index in 0..bank.key_count {
        let entry = bank.raw_key_entry(index).ok_or_else(corrupt)?;
        if entry.reserved != 0 || entry.key_kind > 3 {
            return Err(corrupt());
        }
        if usize::try_from(entry.body_index)
            .ok()
            .is_none_or(|body| body >= bank.entry_count)
        {
            return Err(corrupt());
        }
        let key_len = usize::from(entry.key_len);
        if key_len == 0 || key_len > MAX_CATALOG_STRING_LEN {
            return Err(corrupt());
        }
        let key_off = usize::try_from(entry.key_off).map_err(|_| corrupt())?;
        let key_end = key_off.checked_add(key_len).ok_or_else(corrupt)?;
        let key_bytes = pool.get(key_off..key_end).ok_or_else(corrupt)?;
        let key = core::str::from_utf8(key_bytes).map_err(|_| corrupt())?;
        if !validate_normalized_key(key) {
            return Err(corrupt());
        }
        if let Some((previous_key, previous_body, previous_kind)) = previous {
            let order = key_bytes
                .cmp(previous_key)
                .then(entry.body_index.cmp(&previous_body))
                .then(entry.key_kind.cmp(&previous_kind));
            if order != core::cmp::Ordering::Greater {
                return Err(DataError::InvalidIndex);
            }
        }
        previous = Some((key_bytes, entry.body_index, entry.key_kind));
    }
    Ok(())
}

fn validate_id_index(bank: &CatalogBank<'_>) -> Result<(), DataError> {
    let mut previous: Option<(i32, u32, u8)> = None;
    for index in 0..bank.id_count {
        let entry = bank.raw_id_entry(index).ok_or_else(corrupt)?;
        let record_start = bank
            .id_index_off
            .checked_add(
                index
                    .checked_mul(CATALOG_ID_ENTRY_LEN)
                    .ok_or_else(corrupt)?,
            )
            .ok_or_else(corrupt)?;
        if bank
            .bytes
            .get(
                record_start.checked_add(12).ok_or_else(corrupt)?
                    ..record_start.checked_add(16).ok_or_else(corrupt)?,
            )
            .is_none_or(|padding| padding.iter().any(|byte| *byte != 0))
        {
            return Err(corrupt());
        }
        if entry.reserved != 0 || entry.id == 0 || entry.id_kind > 3 {
            return Err(corrupt());
        }
        let body = usize::try_from(entry.body_index).map_err(|_| corrupt())?;
        if body >= bank.entry_count {
            return Err(corrupt());
        }
        if entry.id_kind == 0 {
            let spk_id = read_i32(
                bank.bytes,
                bank.soa
                    .spk
                    .checked_add(body.checked_mul(4).ok_or_else(corrupt)?)
                    .ok_or_else(corrupt)?,
            )
            .ok_or_else(corrupt)?;
            if entry.id != spk_id {
                return Err(corrupt());
            }
        }
        if entry.id_kind == 1 {
            let legacy_id = read_i32(
                bank.bytes,
                bank.soa
                    .legacy
                    .checked_add(body.checked_mul(4).ok_or_else(corrupt)?)
                    .ok_or_else(corrupt)?,
            )
            .ok_or_else(corrupt)?;
            if legacy_id == 0 || entry.id != legacy_id {
                return Err(corrupt());
            }
        }
        let current = (entry.id, entry.body_index, entry.id_kind);
        if let Some(previous) = previous {
            if current <= previous {
                return Err(DataError::InvalidIndex);
            }
        }
        previous = Some(current);
    }
    Ok(())
}
