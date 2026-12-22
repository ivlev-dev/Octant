//! Star catalog auxiliary payload (`aux_kind = 4`, `aux_schema = 1`,
//! `OCTSTR1`).
//!
//! A star catalog bank is an [`crate::AuxBank`] (`OCTAUX1`, `bank_kind = 4`,
//! `aux_kind = 4`, `series_id = 5`) whose payload is a 128-byte `OCTSTR1`
//! header followed by a fixed, 8-byte-aligned structure-of-arrays astrometry
//! block and an optional canonical UTF-8 name pool. Records are sorted by
//! strictly increasing `source_id`; the identifier column is contiguous, so
//! lookup is a plain binary search without an auxiliary index.
//!
//! The payload layout is:
//!
//! * 128-byte `OCTSTR1` header (`magic = "OCTSTR1\0"`, version `1`,
//!   representation/frame/time scale/epoch encoding `1`, entry count, layout
//!   offsets, epoch bounds);
//! * 13 fixed columns (`source_id`, `ra_rad`, `dec_rad`,
//!   `pm_ra_cosdec_rad_per_year`, `pm_dec_rad_per_year`, `parallax_arcsec`,
//!   `radial_velocity_km_per_s`, `ref_epoch_day_tdb`, `ref_epoch_sec_tdb`,
//!   `flags`, `name_off`, `name_len`, `reserved_u16`), each column aligned to
//!   8 bytes with zero padding between columns and to 64 bytes at the end of
//!   the block;
//! * optional name pool directly after the astrometry block, laid out
//!   contiguously in record order and containing only non-empty UTF-8 names of
//!   at most [`MAX_STAR_NAME_LEN`] bytes without control characters.
//!
//! The parser is allocation-free, uses only safe checked arithmetic and
//! little-endian `from_le_bytes` decoding, and returns typed [`DataError`]
//! variants for arbitrary input. No `unsafe` is used here.
//!
//! # Error mapping
//!
//! | Condition | Error |
//! |---|---|
//! | unknown `aux_kind` | [`DataError::UnsupportedAuxKind`] |
//! | known `aux_kind` with unsupported `aux_schema` | [`DataError::UnsupportedAuxSchema`] |
//! | malformed header, offsets, layout, padding, overlaps, flags, sorting, ranges, names, epochs | [`DataError::CorruptAuxBank`] |
//! | `NaN`/`±Inf` in a payload `f64` | [`DataError::NonFiniteAuxValue`] |
//! | unknown `OCTAUX1` flags bit | [`DataError::BadBankFlags`] |
//! | unknown `required_features` bit | [`DataError::UnsupportedFeature`] |
//! | critical unknown TLV tag or malformed extension | [`DataError::UnsupportedExtensionTag`] / [`DataError::CorruptExtension`] |
//!
//! # `NonFiniteAuxValue` field codes for star catalog banks
//!
//! `aux_kind` is `4`, `row` is the record index (`0` for header fields), and
//! `field` is one of:
//!
//! | Code | Field | Constant |
//! |---:|---|---|
//! | `0` | record `ra_rad` | [`AUX_FIELD_STAR_RA`] |
//! | `1` | record `dec_rad` | [`AUX_FIELD_STAR_DEC`] |
//! | `2` | record `pm_ra_cosdec_rad_per_year` | [`AUX_FIELD_STAR_PM_RA`] |
//! | `3` | record `pm_dec_rad_per_year` | [`AUX_FIELD_STAR_PM_DEC`] |
//! | `4` | record `parallax_arcsec` | [`AUX_FIELD_STAR_PARALLAX`] |
//! | `5` | record `radial_velocity_km_per_s` | [`AUX_FIELD_STAR_RV`] |
//! | `6` | record `ref_epoch_sec_tdb` | [`AUX_FIELD_STAR_EPOCH_SEC`] |
//! | `7` | header `epoch_min_sec` | [`AUX_FIELD_STAR_EPOCH_MIN_SEC`] |
//! | `8` | header `epoch_max_sec` | [`AUX_FIELD_STAR_EPOCH_MAX_SEC`] |
//!
//! PCK orientation banks (`aux_kind = 3`) use field codes `0..=7` documented
//! in the [`crate::aux`] module; the code space is interpreted together with
//! `aux_kind`.
//!
//! # Example
//!
//! ```
//! use octant_data::{DataError, STAR_PAYLOAD_MAGIC, StarCatalogBank};
//!
//! assert_eq!(STAR_PAYLOAD_MAGIC, *b"OCTSTR1\0");
//! assert_eq!(
//!     StarCatalogBank::parse(&[]).unwrap_err(),
//!     DataError::CorruptAuxBank
//! );
//! ```

use crate::aux::AUX_KIND_STAR_CATALOG;
use crate::container::{read_f64, read_i32, read_u16, read_u32, read_u64};
use crate::error::DataError;

/// Supported `aux_schema` of [`crate::AUX_KIND_STAR_CATALOG`] (fixed SoA).
pub const AUX_SCHEMA_STAR_CATALOG_V1: u16 = 1;

/// Magic bytes of the star catalog payload (`OCTSTR1`).
pub const STAR_PAYLOAD_MAGIC: [u8; 8] = *b"OCTSTR1\0";

/// Revision stored at payload offset 8.
pub const STAR_PAYLOAD_VERSION: u16 = 1;

/// Size of the star catalog payload header in bytes.
pub const STAR_PAYLOAD_HEADER_LEN: usize = 128;

/// Maximum number of star records in one catalog bank (`10_000_000`).
pub const MAX_STAR_ENTRIES: u32 = 10_000_000;

/// Maximum length of one star name in UTF-8 bytes.
pub const MAX_STAR_NAME_LEN: usize = 256;

/// Maximum total size of the star name pool in bytes (`64 MiB`).
pub const MAX_STAR_NAME_POOL_BYTES: usize = 64 * 1024 * 1024;

/// Minimum `ref_epoch_day_tdb` (same as `octant_time::MIN_DAY`).
pub const MIN_STAR_EPOCH_DAY: i32 = -2_483_283;

/// Maximum `ref_epoch_day_tdb` (same as `octant_time::MAX_DAY`).
pub const MAX_STAR_EPOCH_DAY: i32 = 2_921_939;

/// Maximum absolute proper motion component in radians per Julian year.
pub const MAX_ABS_PM_RAD_PER_YEAR: f64 = 1.0e-3;

/// Maximum absolute parallax in arcseconds.
pub const MAX_ABS_PARALLAX_ARCSEC: f64 = 1.0e4;

/// Maximum absolute radial velocity in km/s.
pub const MAX_ABS_RV_KM_PER_S: f64 = 1.0e5;

/// Record flag bit 0: `radial_velocity_km_per_s` is present.
///
/// When the bit is clear, `radial_velocity_km_per_s` must be `0.0` (`-0.0` is
/// accepted as numerically zero).
pub const STAR_FLAG_HAS_RV: u8 = 1 << 0;

/// Record flag bit 1: the record has a non-empty name in the name pool.
pub const STAR_FLAG_HAS_NAME: u8 = 1 << 1;

/// Bit position of the two-bit catalog kind field in record flags.
pub const STAR_CATALOG_SHIFT: u8 = 2;

/// Mask of the two-bit catalog kind field in record flags.
pub const STAR_CATALOG_MASK: u8 = 0b11 << 2;

/// Catalog kind `0`: other or unspecified.
pub const STAR_CATALOG_OTHER: u8 = 0;

/// Catalog kind bits: Hipparcos (`HIP`).
pub const STAR_CATALOG_HIPPARCOS: u8 = 1 << 2;

/// Catalog kind bits: Gaia `source_id`.
pub const STAR_CATALOG_GAIA: u8 = 2 << 2;

/// All record flag bits defined by star schema 1.
pub const STAR_FLAGS_KNOWN: u8 = 0x0F;

/// `NonFiniteAuxValue::field`: record `ra_rad`.
pub const AUX_FIELD_STAR_RA: u8 = 0;
/// `NonFiniteAuxValue::field`: record `dec_rad`.
pub const AUX_FIELD_STAR_DEC: u8 = 1;
/// `NonFiniteAuxValue::field`: record `pm_ra_cosdec_rad_per_year`.
pub const AUX_FIELD_STAR_PM_RA: u8 = 2;
/// `NonFiniteAuxValue::field`: record `pm_dec_rad_per_year`.
pub const AUX_FIELD_STAR_PM_DEC: u8 = 3;
/// `NonFiniteAuxValue::field`: record `parallax_arcsec`.
pub const AUX_FIELD_STAR_PARALLAX: u8 = 4;
/// `NonFiniteAuxValue::field`: record `radial_velocity_km_per_s`.
pub const AUX_FIELD_STAR_RV: u8 = 5;
/// `NonFiniteAuxValue::field`: record `ref_epoch_sec_tdb`.
pub const AUX_FIELD_STAR_EPOCH_SEC: u8 = 6;
/// `NonFiniteAuxValue::field`: header `epoch_min_sec`.
pub const AUX_FIELD_STAR_EPOCH_MIN_SEC: u8 = 7;
/// `NonFiniteAuxValue::field`: header `epoch_max_sec`.
pub const AUX_FIELD_STAR_EPOCH_MAX_SEC: u8 = 8;

const REPRESENTATION_ICRS_SOA1: u16 = 1;
const FRAME_ICRS_BCRS: u16 = 1;
const TIME_SCALE_TDB: u16 = 1;
const EPOCH_ENCODING_SPLIT_JD_TDB: u16 = 1;

const COLUMN_COUNT: usize = 13;
const COLUMN_SOURCE_ID: usize = 0;
const COLUMN_RA: usize = 1;
const COLUMN_DEC: usize = 2;
const COLUMN_PM_RA: usize = 3;
const COLUMN_PM_DEC: usize = 4;
const COLUMN_PARALLAX: usize = 5;
const COLUMN_RV: usize = 6;
const COLUMN_EPOCH_DAY: usize = 7;
const COLUMN_EPOCH_SEC: usize = 8;
const COLUMN_FLAGS: usize = 9;
const COLUMN_NAME_OFF: usize = 10;
const COLUMN_NAME_LEN: usize = 11;
const COLUMN_RESERVED: usize = 12;

/// Sizes in bytes of the 13 fixed SoA columns in schema order.
const COLUMN_SIZES: [usize; COLUMN_COUNT] = [8, 8, 8, 8, 8, 8, 8, 4, 8, 1, 4, 2, 2];

/// TDB epoch in split representation matching `Epoch<Tdb>`: day relative to
/// 2000-01-01 00:00 (MJD 51544) and seconds of day in `[0, 86_400)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarEpoch {
    /// Day number (`0` is 2000-01-01 00:00, i.e. JD 2_451_544.5).
    pub day: i32,
    /// Seconds of day in `[0, 86_400)`.
    pub sec: f64,
}

impl StarEpoch {
    /// Returns the epoch as a Julian date in TDB:
    /// `2_451_544.5 + day + sec / 86_400.0`.
    #[must_use]
    pub fn jd_tdb(self) -> f64 {
        2_451_544.5 + f64::from(self.day) + self.sec / 86_400.0
    }
}

/// Decoded star catalog record with a zero-copy name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarRecord<'a> {
    /// Zero-based record index in the catalog.
    pub index: u32,
    /// Positive, strictly increasing source identifier (`HIP` or Gaia id).
    pub source_id: u64,
    /// Right ascension in radians, ICRS, in `[0, 2π)`.
    pub ra_rad: f64,
    /// Declination in radians, ICRS, in `[-π/2, π/2]`.
    pub dec_rad: f64,
    /// Proper motion in right ascension (`μ_α* = cos(δ)·dα/dt`) in
    /// radians per Julian year.
    pub pm_ra_cosdec_rad_per_year: f64,
    /// Proper motion in declination in radians per Julian year.
    pub pm_dec_rad_per_year: f64,
    /// Parallax in arcseconds (negative and zero values are allowed).
    pub parallax_arcsec: f64,
    /// Radial velocity in km/s (`0.0` unless [`Self::has_rv`] is set).
    pub radial_velocity_km_per_s: f64,
    /// Reference epoch as split TDB day/seconds.
    pub ref_epoch: StarEpoch,
    /// Raw record flags (`STAR_FLAG_*` and `STAR_CATALOG_*`).
    pub flags: u8,
    /// Name from the pool, or `""` when `HAS_NAME` is clear.
    pub name: &'a str,
}

impl StarRecord<'_> {
    /// Returns whether the record carries a measured radial velocity.
    #[must_use]
    pub const fn has_rv(&self) -> bool {
        self.flags & STAR_FLAG_HAS_RV != 0
    }

    /// Returns whether the record has a name in the pool.
    #[must_use]
    pub const fn has_name(&self) -> bool {
        self.flags & STAR_FLAG_HAS_NAME != 0
    }

    /// Returns the catalog kind (`0` other, `1` Hipparcos, `2` Gaia).
    #[must_use]
    pub const fn catalog_kind(&self) -> u8 {
        (self.flags & STAR_CATALOG_MASK) >> STAR_CATALOG_SHIFT
    }
}

/// Validated zero-copy view over a star catalog payload (`OCTSTR1`).
///
/// Construct it with [`StarCatalogBank::parse`], [`crate::AuxBank::star_catalog`],
/// [`crate::Section::star_catalog`] or [`crate::Container::star_catalog`]. The
/// view never allocates and does not depend on `std`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarCatalogBank<'a> {
    data: &'a [u8],
    count: usize,
    columns: [usize; COLUMN_COUNT],
    name_pool: &'a [u8],
    epoch_min: StarEpoch,
    epoch_max: StarEpoch,
}

impl Eq for StarCatalogBank<'_> {}

impl<'a> StarCatalogBank<'a> {
    /// Parses and validates a complete star catalog payload (`OCTSTR1`).
    ///
    /// The slice must start at the payload header and contain exactly the
    /// declared payload length (no trailing padding). The header, astrometry
    /// block layout and zero padding, record ordering, field finiteness and
    /// domains, flags, canonical name pool, UTF-8/control characters and epoch
    /// bounds are all validated. The parser never allocates and never panics.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::CorruptAuxBank`] for structural or domain
    /// violations and [`DataError::NonFiniteAuxValue`] (with `aux_kind = 4`
    /// and the field codes documented in the crate module) for `NaN` or
    /// `±Inf` values.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_data::{DataError, StarCatalogBank};
    ///
    /// assert_eq!(
    ///     StarCatalogBank::parse(&[0_u8; 128]).unwrap_err(),
    ///     DataError::CorruptAuxBank
    /// );
    /// ```
    pub fn parse(data: &'a [u8]) -> Result<Self, DataError> {
        if data.len() < STAR_PAYLOAD_HEADER_LEN {
            return Err(DataError::CorruptAuxBank);
        }
        if data.get(..8) != Some(STAR_PAYLOAD_MAGIC.as_slice())
            || read_u16(data, 8) != Some(STAR_PAYLOAD_VERSION)
            || read_u16(data, 10) != Some(STAR_PAYLOAD_HEADER_LEN as u16)
            || read_u32(data, 12) != Some(0)
            || read_u16(data, 16) != Some(REPRESENTATION_ICRS_SOA1)
            || read_u16(data, 18) != Some(FRAME_ICRS_BCRS)
            || read_u16(data, 20) != Some(TIME_SCALE_TDB)
            || read_u16(data, 22) != Some(EPOCH_ENCODING_SPLIT_JD_TDB)
            || read_u32(data, 28) != Some(0)
        {
            return Err(DataError::CorruptAuxBank);
        }
        if data
            .get(88..STAR_PAYLOAD_HEADER_LEN)
            .is_none_or(|reserved| reserved.iter().any(|byte| *byte != 0))
        {
            return Err(DataError::CorruptAuxBank);
        }

        let entry_count_raw = read_u32(data, 24).ok_or(DataError::CorruptAuxBank)?;
        if entry_count_raw == 0 || entry_count_raw > MAX_STAR_ENTRIES {
            return Err(DataError::CorruptAuxBank);
        }
        let count = usize::try_from(entry_count_raw).map_err(|_| DataError::CorruptAuxBank)?;

        let astrometry_off = read_u64(data, 32).ok_or(DataError::CorruptAuxBank)?;
        let astrometry_len = read_u64(data, 40).ok_or(DataError::CorruptAuxBank)?;
        if astrometry_off != STAR_PAYLOAD_HEADER_LEN as u64 {
            return Err(DataError::CorruptAuxBank);
        }
        let layout = compute_layout(count).ok_or(DataError::CorruptAuxBank)?;
        let expected_astrometry_len =
            u64::try_from(layout.astrometry_len).map_err(|_| DataError::CorruptAuxBank)?;
        if astrometry_len != expected_astrometry_len {
            return Err(DataError::CorruptAuxBank);
        }

        let name_pool_off = read_u64(data, 48).ok_or(DataError::CorruptAuxBank)?;
        let name_pool_len = read_u64(data, 56).ok_or(DataError::CorruptAuxBank)?;
        let pool_off_expected = STAR_PAYLOAD_HEADER_LEN
            .checked_add(layout.astrometry_len)
            .ok_or(DataError::CorruptAuxBank)?;
        let (expected_payload_len, name_pool_off_usize, name_pool_len_usize) =
            if name_pool_off == 0 && name_pool_len == 0 {
                (pool_off_expected, 0_usize, 0_usize)
            } else if name_pool_off != 0 && name_pool_len != 0 {
                if name_pool_len > MAX_STAR_NAME_POOL_BYTES as u64
                    || name_pool_len > u64::from(u32::MAX)
                {
                    return Err(DataError::CorruptAuxBank);
                }
                let off = usize::try_from(name_pool_off).map_err(|_| DataError::CorruptAuxBank)?;
                if off != pool_off_expected {
                    return Err(DataError::CorruptAuxBank);
                }
                let len = usize::try_from(name_pool_len).map_err(|_| DataError::CorruptAuxBank)?;
                if len > MAX_STAR_NAME_POOL_BYTES {
                    return Err(DataError::CorruptAuxBank);
                }
                let end = off.checked_add(len).ok_or(DataError::CorruptAuxBank)?;
                (end, off, len)
            } else {
                return Err(DataError::CorruptAuxBank);
            };
        if data.len() != expected_payload_len {
            return Err(DataError::CorruptAuxBank);
        }

        let epoch_min_day = read_i32(data, 64).ok_or(DataError::CorruptAuxBank)?;
        let epoch_max_day = read_i32(data, 68).ok_or(DataError::CorruptAuxBank)?;
        if !(MIN_STAR_EPOCH_DAY..=MAX_STAR_EPOCH_DAY).contains(&epoch_min_day)
            || !(MIN_STAR_EPOCH_DAY..=MAX_STAR_EPOCH_DAY).contains(&epoch_max_day)
        {
            return Err(DataError::CorruptAuxBank);
        }
        let epoch_min_sec = read_f64(data, 72).ok_or(DataError::CorruptAuxBank)?;
        if !epoch_min_sec.is_finite() {
            return Err(non_finite_aux(0, AUX_FIELD_STAR_EPOCH_MIN_SEC));
        }
        let epoch_max_sec = read_f64(data, 80).ok_or(DataError::CorruptAuxBank)?;
        if !epoch_max_sec.is_finite() {
            return Err(non_finite_aux(0, AUX_FIELD_STAR_EPOCH_MAX_SEC));
        }
        if !valid_epoch_sec(epoch_min_sec)
            || !valid_epoch_sec(epoch_max_sec)
            || epoch_min_day > epoch_max_day
            || (epoch_min_day == epoch_max_day && epoch_min_sec > epoch_max_sec)
        {
            return Err(DataError::CorruptAuxBank);
        }

        let name_pool = if name_pool_len_usize == 0 {
            data.get(..0).ok_or(DataError::CorruptAuxBank)?
        } else {
            let end = name_pool_off_usize
                .checked_add(name_pool_len_usize)
                .ok_or(DataError::CorruptAuxBank)?;
            data.get(name_pool_off_usize..end)
                .ok_or(DataError::CorruptAuxBank)?
        };

        // Every alignment gap between columns and the tail up to the 64-byte
        // boundary of the astrometry block must be zero.
        for (column, size) in COLUMN_SIZES.iter().copied().enumerate() {
            let start = *layout
                .columns
                .get(column)
                .ok_or(DataError::CorruptAuxBank)?;
            let column_len = count.checked_mul(size).ok_or(DataError::CorruptAuxBank)?;
            let end = start
                .checked_add(column_len)
                .ok_or(DataError::CorruptAuxBank)?;
            let next_start = if column + 1 < COLUMN_COUNT {
                *layout
                    .columns
                    .get(column + 1)
                    .ok_or(DataError::CorruptAuxBank)?
            } else {
                pool_off_expected
            };
            ensure_zero(data, end, next_start)?;
        }

        let mut previous_source_id: Option<u64> = None;
        let mut running_name_off = 0_usize;
        let mut any_name = false;
        let mut computed_min: Option<StarEpoch> = None;
        let mut computed_max: Option<StarEpoch> = None;

        for index in 0..count {
            let row = u32::try_from(index).map_err(|_| DataError::CorruptAuxBank)?;

            let source_id = read_column_u64(data, &layout.columns, COLUMN_SOURCE_ID, index)
                .ok_or(DataError::CorruptAuxBank)?;
            if source_id == 0 {
                return Err(DataError::CorruptAuxBank);
            }
            if let Some(previous) = previous_source_id {
                if source_id <= previous {
                    return Err(DataError::CorruptAuxBank);
                }
            }
            previous_source_id = Some(source_id);

            let ra_rad = read_column_f64(data, &layout.columns, COLUMN_RA, index)
                .ok_or(DataError::CorruptAuxBank)?;
            if !ra_rad.is_finite() {
                return Err(non_finite_aux(row, AUX_FIELD_STAR_RA));
            }
            let dec_rad = read_column_f64(data, &layout.columns, COLUMN_DEC, index)
                .ok_or(DataError::CorruptAuxBank)?;
            if !dec_rad.is_finite() {
                return Err(non_finite_aux(row, AUX_FIELD_STAR_DEC));
            }
            let pm_ra = read_column_f64(data, &layout.columns, COLUMN_PM_RA, index)
                .ok_or(DataError::CorruptAuxBank)?;
            if !pm_ra.is_finite() {
                return Err(non_finite_aux(row, AUX_FIELD_STAR_PM_RA));
            }
            let pm_dec = read_column_f64(data, &layout.columns, COLUMN_PM_DEC, index)
                .ok_or(DataError::CorruptAuxBank)?;
            if !pm_dec.is_finite() {
                return Err(non_finite_aux(row, AUX_FIELD_STAR_PM_DEC));
            }
            let parallax = read_column_f64(data, &layout.columns, COLUMN_PARALLAX, index)
                .ok_or(DataError::CorruptAuxBank)?;
            if !parallax.is_finite() {
                return Err(non_finite_aux(row, AUX_FIELD_STAR_PARALLAX));
            }
            let rv = read_column_f64(data, &layout.columns, COLUMN_RV, index)
                .ok_or(DataError::CorruptAuxBank)?;
            if !rv.is_finite() {
                return Err(non_finite_aux(row, AUX_FIELD_STAR_RV));
            }
            let epoch_sec = read_column_f64(data, &layout.columns, COLUMN_EPOCH_SEC, index)
                .ok_or(DataError::CorruptAuxBank)?;
            if !epoch_sec.is_finite() {
                return Err(non_finite_aux(row, AUX_FIELD_STAR_EPOCH_SEC));
            }

            if !(0.0..core::f64::consts::TAU).contains(&ra_rad)
                || dec_rad.abs() > core::f64::consts::FRAC_PI_2
                || pm_ra.abs() > MAX_ABS_PM_RAD_PER_YEAR
                || pm_dec.abs() > MAX_ABS_PM_RAD_PER_YEAR
                || parallax.abs() > MAX_ABS_PARALLAX_ARCSEC
                || rv.abs() > MAX_ABS_RV_KM_PER_S
            {
                return Err(DataError::CorruptAuxBank);
            }

            let epoch_day = read_column_i32(data, &layout.columns, COLUMN_EPOCH_DAY, index)
                .ok_or(DataError::CorruptAuxBank)?;
            if !(MIN_STAR_EPOCH_DAY..=MAX_STAR_EPOCH_DAY).contains(&epoch_day)
                || !valid_epoch_sec(epoch_sec)
            {
                return Err(DataError::CorruptAuxBank);
            }

            let flags = read_column_u8(data, &layout.columns, COLUMN_FLAGS, index)
                .ok_or(DataError::CorruptAuxBank)?;
            if flags & !STAR_FLAGS_KNOWN != 0
                || ((flags & STAR_CATALOG_MASK) >> STAR_CATALOG_SHIFT) == 3
            {
                return Err(DataError::CorruptAuxBank);
            }
            if flags & STAR_FLAG_HAS_RV == 0 && rv != 0.0 {
                return Err(DataError::CorruptAuxBank);
            }

            let name_off = read_column_u32(data, &layout.columns, COLUMN_NAME_OFF, index)
                .ok_or(DataError::CorruptAuxBank)?;
            let name_len = read_column_u16(data, &layout.columns, COLUMN_NAME_LEN, index)
                .ok_or(DataError::CorruptAuxBank)?;
            let reserved = read_column_u16(data, &layout.columns, COLUMN_RESERVED, index)
                .ok_or(DataError::CorruptAuxBank)?;
            if reserved != 0 {
                return Err(DataError::CorruptAuxBank);
            }

            if flags & STAR_FLAG_HAS_NAME != 0 {
                any_name = true;
                let name_len_usize = usize::from(name_len);
                if name_len_usize == 0 || name_len_usize > MAX_STAR_NAME_LEN {
                    return Err(DataError::CorruptAuxBank);
                }
                if name_pool_len_usize == 0 {
                    return Err(DataError::CorruptAuxBank);
                }
                if usize::try_from(name_off).map_err(|_| DataError::CorruptAuxBank)?
                    != running_name_off
                {
                    return Err(DataError::CorruptAuxBank);
                }
                let end = running_name_off
                    .checked_add(name_len_usize)
                    .ok_or(DataError::CorruptAuxBank)?;
                if end > name_pool_len_usize {
                    return Err(DataError::CorruptAuxBank);
                }
                let name_bytes = name_pool
                    .get(running_name_off..end)
                    .ok_or(DataError::CorruptAuxBank)?;
                let name =
                    core::str::from_utf8(name_bytes).map_err(|_| DataError::CorruptAuxBank)?;
                if name.chars().any(char::is_control) {
                    return Err(DataError::CorruptAuxBank);
                }
                running_name_off = end;
            } else if name_off != 0 || name_len != 0 {
                return Err(DataError::CorruptAuxBank);
            }

            let epoch = StarEpoch {
                day: epoch_day,
                sec: epoch_sec,
            };
            computed_min = Some(match computed_min {
                Some(current) if !epoch_less(epoch, current) => current,
                _ => epoch,
            });
            computed_max = Some(match computed_max {
                Some(current) if !epoch_less(current, epoch) => current,
                _ => epoch,
            });
        }

        if any_name {
            if running_name_off != name_pool_len_usize {
                return Err(DataError::CorruptAuxBank);
            }
        } else if name_pool_len_usize != 0 {
            return Err(DataError::CorruptAuxBank);
        }

        let (computed_min, computed_max) = match (computed_min, computed_max) {
            (Some(min), Some(max)) => (min, max),
            _ => return Err(DataError::CorruptAuxBank),
        };
        if computed_min.day != epoch_min_day
            || computed_max.day != epoch_max_day
            || computed_min.sec != epoch_min_sec
            || computed_max.sec != epoch_max_sec
        {
            return Err(DataError::CorruptAuxBank);
        }

        Ok(Self {
            data,
            count,
            columns: layout.columns,
            name_pool,
            epoch_min: StarEpoch {
                day: epoch_min_day,
                sec: epoch_min_sec,
            },
            epoch_max: StarEpoch {
                day: epoch_max_day,
                sec: epoch_max_sec,
            },
        })
    }

    /// Returns the number of star records in the catalog.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Returns whether the catalog is empty (always `false` for a validated
    /// bank because `entry_count` must be non-zero).
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the number of star records in the catalog.
    #[must_use]
    pub const fn entry_count(&self) -> usize {
        self.count
    }

    /// Returns the validated record at `index`, or `None` when out of bounds.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<StarRecord<'a>> {
        if index >= self.count {
            return None;
        }
        let record_index = u32::try_from(index).ok()?;
        let source_id = self.read_source_id(index)?;
        let ra_rad = read_column_f64(self.data, &self.columns, COLUMN_RA, index)?;
        let dec_rad = read_column_f64(self.data, &self.columns, COLUMN_DEC, index)?;
        let pm_ra_cosdec_rad_per_year =
            read_column_f64(self.data, &self.columns, COLUMN_PM_RA, index)?;
        let pm_dec_rad_per_year = read_column_f64(self.data, &self.columns, COLUMN_PM_DEC, index)?;
        let parallax_arcsec = read_column_f64(self.data, &self.columns, COLUMN_PARALLAX, index)?;
        let radial_velocity_km_per_s = read_column_f64(self.data, &self.columns, COLUMN_RV, index)?;
        let ref_epoch_day = read_column_i32(self.data, &self.columns, COLUMN_EPOCH_DAY, index)?;
        let ref_epoch_sec = read_column_f64(self.data, &self.columns, COLUMN_EPOCH_SEC, index)?;
        let flags = read_column_u8(self.data, &self.columns, COLUMN_FLAGS, index)?;
        let name = if flags & STAR_FLAG_HAS_NAME != 0 {
            let name_off = usize::try_from(read_column_u32(
                self.data,
                &self.columns,
                COLUMN_NAME_OFF,
                index,
            )?)
            .ok()?;
            let name_len = usize::from(read_column_u16(
                self.data,
                &self.columns,
                COLUMN_NAME_LEN,
                index,
            )?);
            let end = name_off.checked_add(name_len)?;
            let name_bytes = self.name_pool.get(name_off..end)?;
            core::str::from_utf8(name_bytes).ok()?
        } else {
            ""
        };
        Some(StarRecord {
            index: record_index,
            source_id,
            ra_rad,
            dec_rad,
            pm_ra_cosdec_rad_per_year,
            pm_dec_rad_per_year,
            parallax_arcsec,
            radial_velocity_km_per_s,
            ref_epoch: StarEpoch {
                day: ref_epoch_day,
                sec: ref_epoch_sec,
            },
            flags,
            name,
        })
    }

    /// Returns an iterator over all records in ascending `source_id` order.
    #[must_use]
    pub const fn iter(&self) -> Stars<'a> {
        Stars {
            bank: *self,
            index: 0,
        }
    }

    /// Returns the `source_id` at `index`, or `None` when out of bounds.
    #[must_use]
    pub fn source_id(&self, index: usize) -> Option<u64> {
        if index >= self.count {
            return None;
        }
        self.read_source_id(index)
    }

    /// Returns the index of `source_id` using binary search over the
    /// contiguous sorted `source_id` column, or `None` when absent.
    #[must_use]
    pub fn find_index(&self, source_id: u64) -> Option<usize> {
        let mut low = 0_usize;
        let mut high = self.count;
        while low < high {
            let middle = low + (high - low) / 2;
            let value = self.read_source_id(middle)?;
            match value.cmp(&source_id) {
                core::cmp::Ordering::Less => low = middle + 1,
                core::cmp::Ordering::Greater => high = middle,
                core::cmp::Ordering::Equal => return Some(middle),
            }
        }
        None
    }

    /// Finds a record by `source_id` using binary search, or `None` when
    /// absent.
    #[must_use]
    pub fn find_by_source_id(&self, source_id: u64) -> Option<StarRecord<'a>> {
        let index = self.find_index(source_id)?;
        self.get(index)
    }

    /// Returns the minimum and maximum reference epochs recorded in the
    /// catalog header (which equal the record extrema).
    #[must_use]
    pub const fn epoch_bounds(&self) -> (StarEpoch, StarEpoch) {
        (self.epoch_min, self.epoch_max)
    }

    /// Returns the complete raw payload bytes (`OCTSTR1` header, astrometry
    /// block and optional name pool).
    #[must_use]
    pub const fn raw_bytes(&self) -> &'a [u8] {
        self.data
    }

    /// Returns the canonical name pool bytes, or an empty slice when the
    /// catalog has no names.
    #[must_use]
    pub const fn name_pool(&self) -> &'a [u8] {
        self.name_pool
    }

    fn read_source_id(&self, index: usize) -> Option<u64> {
        read_column_u64(self.data, &self.columns, COLUMN_SOURCE_ID, index)
    }
}

/// Iterator over the validated star records in catalog order.
#[derive(Clone, Copy, Debug)]
pub struct Stars<'a> {
    bank: StarCatalogBank<'a>,
    index: usize,
}

impl<'a> Iterator for Stars<'a> {
    type Item = StarRecord<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.index >= self.bank.len() {
            return None;
        }
        let record = self.bank.get(self.index)?;
        self.index += 1;
        Some(record)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.bank.len().saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for Stars<'_> {}

impl core::iter::FusedIterator for Stars<'_> {}

struct StarLayout {
    columns: [usize; COLUMN_COUNT],
    astrometry_len: usize,
}

fn compute_layout(count: usize) -> Option<StarLayout> {
    let mut columns = [0_usize; COLUMN_COUNT];
    let mut cursor = STAR_PAYLOAD_HEADER_LEN;
    for (column, size) in COLUMN_SIZES.iter().copied().enumerate() {
        if let Some(slot) = columns.get_mut(column) {
            *slot = cursor;
        }
        let column_len = count.checked_mul(size)?;
        let end = cursor.checked_add(column_len)?;
        if column + 1 == COLUMN_COUNT {
            let aligned = align64(end)?;
            let astrometry_len = aligned.checked_sub(STAR_PAYLOAD_HEADER_LEN)?;
            return Some(StarLayout {
                columns,
                astrometry_len,
            });
        }
        cursor = align8(end)?;
    }
    None
}

fn align8(value: usize) -> Option<usize> {
    value.checked_add(7).map(|value| value & !7)
}

fn align64(value: usize) -> Option<usize> {
    value.checked_add(63).map(|value| value & !63)
}

fn non_finite_aux(row: u32, field: u8) -> DataError {
    DataError::NonFiniteAuxValue {
        aux_kind: AUX_KIND_STAR_CATALOG,
        row,
        field,
    }
}

fn valid_epoch_sec(sec: f64) -> bool {
    (0.0..86_400.0).contains(&sec)
}

fn epoch_less(left: StarEpoch, right: StarEpoch) -> bool {
    left.day < right.day || (left.day == right.day && left.sec < right.sec)
}

fn ensure_zero(bytes: &[u8], start: usize, end: usize) -> Result<(), DataError> {
    if start > end {
        return Err(DataError::CorruptAuxBank);
    }
    if start == end {
        return Ok(());
    }
    let slice = bytes.get(start..end).ok_or(DataError::CorruptAuxBank)?;
    if slice.iter().any(|byte| *byte != 0) {
        return Err(DataError::CorruptAuxBank);
    }
    Ok(())
}

fn column_offset(
    columns: &[usize; COLUMN_COUNT],
    column: usize,
    index: usize,
    size: usize,
) -> Option<usize> {
    let base = *columns.get(column)?;
    base.checked_add(index.checked_mul(size)?)
}

fn read_column_u64(
    data: &[u8],
    columns: &[usize; COLUMN_COUNT],
    column: usize,
    index: usize,
) -> Option<u64> {
    read_u64(data, column_offset(columns, column, index, 8)?)
}

fn read_column_u32(
    data: &[u8],
    columns: &[usize; COLUMN_COUNT],
    column: usize,
    index: usize,
) -> Option<u32> {
    read_u32(data, column_offset(columns, column, index, 4)?)
}

fn read_column_u16(
    data: &[u8],
    columns: &[usize; COLUMN_COUNT],
    column: usize,
    index: usize,
) -> Option<u16> {
    read_u16(data, column_offset(columns, column, index, 2)?)
}

fn read_column_i32(
    data: &[u8],
    columns: &[usize; COLUMN_COUNT],
    column: usize,
    index: usize,
) -> Option<i32> {
    read_i32(data, column_offset(columns, column, index, 4)?)
}

fn read_column_f64(
    data: &[u8],
    columns: &[usize; COLUMN_COUNT],
    column: usize,
    index: usize,
) -> Option<f64> {
    read_f64(data, column_offset(columns, column, index, 8)?)
}

fn read_column_u8(
    data: &[u8],
    columns: &[usize; COLUMN_COUNT],
    column: usize,
    index: usize,
) -> Option<u8> {
    data.get(column_offset(columns, column, index, 1)?).copied()
}
