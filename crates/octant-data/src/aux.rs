//! Auxiliary table bank (`OCTAUX1`, `bank_kind = 4`), PCK orientation
//! payload schema 1 (`aux_kind = 3`, `aux_schema = 1`, `OCTPCK1`) and star
//! catalog payload schema 1 (`aux_kind = 4`, `aux_schema = 1`, `OCTSTR1`).
//!
//! `OCTAUX1` is the common little-endian 128-byte envelope for service tables
//! that are not analytical/numerical series or the small-body catalog. The
//! implemented schemas are:
//!
//! * PCK orientation bank (`aux_kind = 3`, `aux_schema = 1`): `OCTPCK1`
//!   payload (128-byte header) which stores `segment_count` 64-byte segment
//!   descriptors followed by Chebyshev coefficients of the three Euler angles
//!   `(phi, theta, psi)` in radians;
//! * star catalog bank (`aux_kind = 4`, `aux_schema = 1`): `OCTSTR1` payload
//!   described in [`crate::star`], with a fixed 128-byte header, an aligned
//!   structure-of-arrays astrometry block sorted by `source_id` and an
//!   optional UTF-8 name pool.
//!
//! The envelope has a mandatory payload region (`data_off`/`data_len`), a
//! mandatory-zero `aux_index` region for both supported schemas (nonzero
//! `aux_index` fields are rejected), and an optional `OCTEXT1` TLV extension
//! region.
//!
//! The parser is allocation-free, uses only safe checked arithmetic and
//! little-endian `from_le_bytes` decoding, and returns typed [`DataError`]
//! variants for arbitrary input. No `unsafe` is used here.
//!
//! # Error mapping
//!
//! | Condition | Error |
//! |---|---|
//! | unknown `aux_kind` (not in `1..=4`) | [`DataError::UnsupportedAuxKind`] |
//! | known `aux_kind` with unsupported `aux_schema` | [`DataError::UnsupportedAuxSchema`] |
//! | malformed header, offsets, regions, padding, TLV placement, PCK/star layout | [`DataError::CorruptAuxBank`] |
//! | `NaN`/`±Inf` in a payload `f64` | [`DataError::NonFiniteAuxValue`] |
//! | unknown `flags` bit | [`DataError::BadBankFlags`] |
//! | unknown `required_features` bit | [`DataError::UnsupportedFeature`] |
//! | critical unknown TLV tag or malformed extension | [`DataError::UnsupportedExtensionTag`] / [`DataError::CorruptExtension`] |
//!
//! # `NonFiniteAuxValue` field codes
//!
//! `row` is `0` for the payload header, the descriptor index for descriptor
//! fields, and the record index within its segment for coefficients. `field`
//! is one of the following codes for PCK banks (`aux_kind = 3`):
//!
//! | Code | Field | Constant |
//! |---:|---|---|
//! | `0` | PCK payload `coverage_start_et` | [`AUX_FIELD_PCK_COVERAGE_START`] |
//! | `1` | PCK payload `coverage_end_et` | [`AUX_FIELD_PCK_COVERAGE_END`] |
//! | `2` | descriptor `start_et` | [`AUX_FIELD_PCK_SEGMENT_START`] |
//! | `3` | descriptor `end_et` | [`AUX_FIELD_PCK_SEGMENT_END`] |
//! | `4` | descriptor `interval_et` | [`AUX_FIELD_PCK_SEGMENT_INTERVAL`] |
//! | `5` | Chebyshev `phi` coefficient | [`AUX_FIELD_PCK_COEFF_PHI`] |
//! | `6` | Chebyshev `theta` coefficient | [`AUX_FIELD_PCK_COEFF_THETA`] |
//! | `7` | Chebyshev `psi` coefficient | [`AUX_FIELD_PCK_COEFF_PSI`] |
//!
//! Star catalog banks (`aux_kind = 4`) use codes `0..=8` documented in
//! [`crate::star`]; the code space is interpreted together with `aux_kind`.
//!
//! # Example
//!
//! ```
//! use octant_data::{AuxKind, DataError};
//!
//! assert_eq!(AuxKind::from_id(3), Some(AuxKind::PckOrientation));
//! assert_eq!(AuxKind::PckOrientation.id(), 3);
//! assert_eq!(AuxKind::PckOrientation.service_id(), 4);
//! assert_eq!(AuxKind::from_id(4), Some(AuxKind::StarCatalog));
//! assert_eq!(AuxKind::StarCatalog.id(), 4);
//! assert_eq!(AuxKind::StarCatalog.service_id(), 5);
//! assert_eq!(AuxKind::from_id(0), None);
//! assert_eq!(DataError::CorruptAuxBank.to_string(), "corrupt auxiliary bank");
//! ```

use crate::container::{
    AUX_BANK_HEADER_LEN, AUX_BANK_MAGIC, AUX_BANK_VERSION, MAX_RECORDS_PER_BANK, Section, read_f64,
    read_i32, read_u16, read_u32, read_u64,
};
use crate::error::DataError;
use crate::extension::{SUPPORTED_BANK_FEATURES_V6, validate_extension};
use crate::ids::{BankKind, TermSchema};
use crate::star::{AUX_SCHEMA_STAR_CATALOG_V1, StarCatalogBank};

/// `aux_kind` of the Earth orientation parameters table.
pub const AUX_KIND_EOP: u16 = 1;
/// `aux_kind` of the leap-second table.
pub const AUX_KIND_LEAP: u16 = 2;
/// `aux_kind` of a PCK orientation bank.
pub const AUX_KIND_PCK_ORIENTATION: u16 = 3;
/// `aux_kind` of a star catalog bank.
pub const AUX_KIND_STAR_CATALOG: u16 = 4;

/// Known `OCTAUX1` header flag bits (currently none).
pub const AUX_FLAGS_KNOWN: u16 = 0;

/// Supported schema of [`AUX_KIND_PCK_ORIENTATION`] (Chebyshev Euler angles).
pub const AUX_SCHEMA_PCK_ORIENTATION_V1: u16 = 1;

/// Maximum number of PCK segments in one payload.
pub const MAX_PCK_SEGMENTS: usize = 65_536;

/// Maximum Chebyshev degree of one PCK segment.
pub const MAX_PCK_DEGREE: u16 = 32;

/// Maximum absolute TDB epoch in seconds (about three million years).
pub const MAX_ABS_EPOCH_ET: f64 = 1.0e14;

/// Magic bytes of the PCK payload (`OCTPCK1`).
pub const PCK_PAYLOAD_MAGIC: [u8; 8] = *b"OCTPCK1\0";

/// Revision stored at payload offset 8.
pub const PCK_PAYLOAD_VERSION: u16 = 1;

/// Size of the PCK payload header in bytes.
pub const PCK_PAYLOAD_HEADER_LEN: usize = 128;

/// Size of one PCK segment descriptor in bytes.
pub const PCK_DESCRIPTOR_LEN: usize = 64;

/// PCK representation: Chebyshev polynomials of the three Euler angles.
pub const PCK_REPRESENTATION_CHEBYSHEV_EULER: u16 = 1;

/// PCK angle convention: SPICE `3-1-3`, `R = Rz(psi) Rx(theta) Rz(phi)`.
pub const PCK_ANGLE_CONVENTION_SPICE_313: u16 = 1;

/// PCK time scale: TDB seconds past J2000.
pub const PCK_TIME_SCALE_TDB: u16 = 1;

/// PCK angle unit: radians.
pub const PCK_ANGLE_UNIT_RAD: u16 = 1;

/// PCK base frame scheme: NAIF frame identifiers.
pub const PCK_BASE_FRAME_SCHEME_NAIF: u8 = 1;

/// `NonFiniteAuxValue::field`: PCK payload `coverage_start_et`.
pub const AUX_FIELD_PCK_COVERAGE_START: u8 = 0;
/// `NonFiniteAuxValue::field`: PCK payload `coverage_end_et`.
pub const AUX_FIELD_PCK_COVERAGE_END: u8 = 1;
/// `NonFiniteAuxValue::field`: segment descriptor `start_et`.
pub const AUX_FIELD_PCK_SEGMENT_START: u8 = 2;
/// `NonFiniteAuxValue::field`: segment descriptor `end_et`.
pub const AUX_FIELD_PCK_SEGMENT_END: u8 = 3;
/// `NonFiniteAuxValue::field`: segment descriptor `interval_et`.
pub const AUX_FIELD_PCK_SEGMENT_INTERVAL: u8 = 4;
/// `NonFiniteAuxValue::field`: Chebyshev coefficient of `phi`.
pub const AUX_FIELD_PCK_COEFF_PHI: u8 = 5;
/// `NonFiniteAuxValue::field`: Chebyshev coefficient of `theta`.
pub const AUX_FIELD_PCK_COEFF_THETA: u8 = 6;
/// `NonFiniteAuxValue::field`: Chebyshev coefficient of `psi`.
pub const AUX_FIELD_PCK_COEFF_PSI: u8 = 7;

/// Known auxiliary table kinds.
///
/// The numeric discriminants are part of the `OCTAUX1` wire format. Service
/// section identifiers are the canonical [`AuxKind::service_id`] values
/// (`2..=5`).
#[repr(u16)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AuxKind {
    /// Earth orientation parameters table (`aux_kind = 1`).
    Eop = 1,
    /// Leap-second table (`aux_kind = 2`).
    LeapSeconds = 2,
    /// PCK orientation bank (`aux_kind = 3`).
    PckOrientation = 3,
    /// Star catalog (`aux_kind = 4`).
    StarCatalog = 4,
}

impl AuxKind {
    /// Returns the numeric `aux_kind` identifier.
    #[must_use]
    pub const fn id(self) -> u16 {
        self as u16
    }

    /// Converts a numeric `aux_kind` identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u16) -> Option<Self> {
        match id {
            1 => Some(Self::Eop),
            2 => Some(Self::LeapSeconds),
            3 => Some(Self::PckOrientation),
            4 => Some(Self::StarCatalog),
            _ => None,
        }
    }

    /// Returns the canonical service identifier stored in `section.series_id`.
    #[must_use]
    pub const fn service_id(self) -> u32 {
        match self {
            Self::Eop => crate::ids::service_id::EOP,
            Self::LeapSeconds => crate::ids::service_id::LEAP_SECONDS,
            Self::PckOrientation => crate::ids::service_id::PCK_ORIENTATION,
            Self::StarCatalog => crate::ids::service_id::STAR_CATALOG,
        }
    }
}

/// Validated zero-copy view over an `OCTAUX1` bank.
///
/// The view borrows the section bank bytes and never allocates. Construct it
/// with [`AuxBank::from_section`], [`Section::aux_bank`] or
/// [`crate::Container::aux_bank`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuxBank<'a> {
    bytes: &'a [u8],
    kind: u16,
    schema: u16,
    flags: u16,
    row_count: u32,
    bank_len: u64,
    data: &'a [u8],
    aux_index: Option<&'a [u8]>,
    extension: Option<&'a [u8]>,
}

impl<'a> AuxBank<'a> {
    /// Parses and validates the `OCTAUX1` bank referenced by `section`.
    ///
    /// The section must have `term_schema = 9`, `bank_kind = 4`, zero service
    /// fields, a non-zero canonical `series_id`, and `bank_mode` equal to the
    /// header `aux_kind`. Implemented schemas are `(aux_kind = 3,
    /// aux_schema = 1)` for PCK orientation banks and `(aux_kind = 4,
    /// aux_schema = 1)` for star catalog banks; other known kinds/schemas
    /// return [`DataError::UnsupportedAuxSchema`].
    ///
    /// # Errors
    ///
    /// Returns [`DataError::UnsupportedTermSchema`],
    /// [`DataError::UnsupportedBankKind`], [`DataError::InvalidSection`],
    /// [`DataError::BadBankMode`], [`DataError::CorruptSection`],
    /// [`DataError::CorruptAuxBank`], [`DataError::UnsupportedAuxKind`],
    /// [`DataError::UnsupportedAuxSchema`], [`DataError::BadBankFlags`],
    /// [`DataError::UnsupportedFeature`], [`DataError::UnsupportedBankVersion`],
    /// [`DataError::CorruptExtension`], [`DataError::UnsupportedExtensionTag`]
    /// or [`DataError::NonFiniteAuxValue`].
    ///
    /// # Example
    ///
    /// ```no_run
    /// # use octant_data::{AuxBank, Section};
    /// # fn use_section(section: &Section<'_>) -> Result<(), octant_data::DataError> {
    /// let bank = AuxBank::from_section(section)?;
    /// assert_eq!(bank.row_count(), section.term_count as u32);
    /// # Ok(())
    /// # }
    /// ```
    pub fn from_section(section: &Section<'a>) -> Result<Self, DataError> {
        validate_aux_section(section)?;
        parse_aux_bank(section)
    }

    /// Returns the raw `aux_kind` identifier from the header.
    #[must_use]
    pub const fn kind(&self) -> u16 {
        self.kind
    }

    /// Returns the decoded auxiliary kind, or `None` if the identifier is
    /// unknown to this crate.
    #[must_use]
    pub const fn aux_kind(&self) -> Option<AuxKind> {
        AuxKind::from_id(self.kind)
    }

    /// Returns the raw `aux_schema` identifier.
    #[must_use]
    pub const fn schema(&self) -> u16 {
        self.schema
    }

    /// Returns the raw header flags (always zero for validated banks).
    #[must_use]
    pub const fn flags(&self) -> u16 {
        self.flags
    }

    /// Returns the number of rows/records in the bank.
    #[must_use]
    pub const fn row_count(&self) -> u32 {
        self.row_count
    }

    /// Returns the validated bank length in bytes.
    #[must_use]
    pub const fn bank_len(&self) -> u64 {
        self.bank_len
    }

    /// Returns the payload bytes `bank[data_off..data_off+data_len]`.
    #[must_use]
    pub const fn data(&self) -> &'a [u8] {
        self.data
    }

    /// Returns the optional auxiliary index bytes, if present.
    #[must_use]
    pub const fn aux_index(&self) -> Option<&'a [u8]> {
        self.aux_index
    }

    /// Returns the optional raw `OCTEXT1` extension block, if present.
    #[must_use]
    pub const fn extension(&self) -> Option<&'a [u8]> {
        self.extension
    }

    /// Returns the complete raw bank bytes.
    #[must_use]
    pub const fn raw_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the validated PCK orientation view.
    ///
    /// This is available only for `(aux_kind = 3, aux_schema = 1)`.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::UnsupportedAuxSchema`] for any other kind or
    /// schema, or the PCK validation errors of [`PckBank::parse`].
    pub fn pck_orientation(&self) -> Result<PckBank<'a>, DataError> {
        if self.kind != AUX_KIND_PCK_ORIENTATION || self.schema != AUX_SCHEMA_PCK_ORIENTATION_V1 {
            return Err(DataError::UnsupportedAuxSchema {
                aux_kind: self.kind,
                found: self.schema,
            });
        }
        PckBank::parse(self.data)
    }

    /// Returns the validated star catalog view.
    ///
    /// This is available only for `(aux_kind = 4, aux_schema = 1)`.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::UnsupportedAuxSchema`] for any other kind or
    /// schema, or the star catalog validation errors of
    /// [`StarCatalogBank::parse`].
    pub fn star_catalog(&self) -> Result<StarCatalogBank<'a>, DataError> {
        if self.kind != AUX_KIND_STAR_CATALOG || self.schema != AUX_SCHEMA_STAR_CATALOG_V1 {
            return Err(DataError::UnsupportedAuxSchema {
                aux_kind: self.kind,
                found: self.schema,
            });
        }
        StarCatalogBank::parse(self.data)
    }
}

fn corrupt_aux() -> DataError {
    DataError::CorruptAuxBank
}

fn corrupt_section() -> DataError {
    DataError::CorruptSection
}

fn non_finite_aux(row: u32, field: u8) -> DataError {
    DataError::NonFiniteAuxValue {
        aux_kind: AUX_KIND_PCK_ORIENTATION,
        row,
        field,
    }
}

fn ensure_zero(bytes: &[u8], start: usize, end: usize) -> Result<(), DataError> {
    if start > end {
        return Err(corrupt_aux());
    }
    if start == end {
        return Ok(());
    }
    let slice = bytes.get(start..end).ok_or_else(corrupt_aux)?;
    if slice.iter().any(|byte| *byte != 0) {
        return Err(corrupt_aux());
    }
    Ok(())
}

fn validate_aux_section(section: &Section<'_>) -> Result<(), DataError> {
    if section.term_schema != TermSchema::UniversalV6.id() {
        return Err(DataError::UnsupportedTermSchema {
            found: section.term_schema,
        });
    }
    if section.bank_kind != BankKind::AuxTable.id() {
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
    if section.time_unit_id() != 0 || !section.service_reserved_zero() {
        return Err(corrupt_section());
    }
    if section.series_id == 0 {
        return Err(DataError::InvalidSection);
    }
    if section.bank_mode_id() == 0 {
        return Err(DataError::BadBankMode { found: 0 });
    }
    if section.term_count == 0 || section.term_count > MAX_RECORDS_PER_BANK {
        return Err(DataError::InvalidSection);
    }
    if section.term_len == 0
        || section.term_len % 64 != 0
        || section.term_len != section.terms.len() as u64
    {
        return Err(corrupt_section());
    }
    if !section.validity_start.is_finite()
        || !section.validity_end.is_finite()
        || section.validity_start > section.validity_end
    {
        return Err(DataError::InvalidSection);
    }
    Ok(())
}

fn parse_aux_bank<'a>(section: &Section<'a>) -> Result<AuxBank<'a>, DataError> {
    let bytes = section.terms;
    if bytes.len() < AUX_BANK_HEADER_LEN {
        return Err(corrupt_aux());
    }
    if bytes.get(..8) != Some(AUX_BANK_MAGIC.as_slice()) {
        return Err(corrupt_aux());
    }
    let version = read_u16(bytes, 8).ok_or_else(corrupt_aux)?;
    if version != AUX_BANK_VERSION {
        return Err(DataError::UnsupportedBankVersion { found: version });
    }
    if read_u16(bytes, 10) != Some(AUX_BANK_HEADER_LEN as u16)
        || read_u16(bytes, 12) != Some(BankKind::AuxTable.id() as u16)
    {
        return Err(corrupt_aux());
    }
    if bytes
        .get(88..AUX_BANK_HEADER_LEN)
        .is_none_or(|reserved| reserved.iter().any(|byte| *byte != 0))
    {
        return Err(corrupt_aux());
    }

    let kind = read_u16(bytes, 14).ok_or_else(corrupt_aux)?;
    let schema = read_u16(bytes, 16).ok_or_else(corrupt_aux)?;
    let flags = read_u16(bytes, 18).ok_or_else(corrupt_aux)?;
    let row_count = read_u32(bytes, 20).ok_or_else(corrupt_aux)?;
    let bank_len = read_u64(bytes, 24).ok_or_else(corrupt_aux)?;
    let data_off = read_u64(bytes, 32).ok_or_else(corrupt_aux)?;
    let data_len = read_u64(bytes, 40).ok_or_else(corrupt_aux)?;
    let aux_index_off = read_u64(bytes, 48).ok_or_else(corrupt_aux)?;
    let aux_index_len = read_u64(bytes, 56).ok_or_else(corrupt_aux)?;
    let ext_off = read_u64(bytes, 64).ok_or_else(corrupt_aux)?;
    let ext_len = read_u64(bytes, 72).ok_or_else(corrupt_aux)?;
    let required_features = read_u64(bytes, 80).ok_or_else(corrupt_aux)?;

    let aux_kind = AuxKind::from_id(kind).ok_or(DataError::UnsupportedAuxKind { found: kind })?;
    if kind != section.bank_mode_id() {
        return Err(corrupt_aux());
    }
    let schema_supported = match aux_kind {
        AuxKind::PckOrientation => schema == AUX_SCHEMA_PCK_ORIENTATION_V1,
        AuxKind::StarCatalog => schema == AUX_SCHEMA_STAR_CATALOG_V1,
        AuxKind::Eop | AuxKind::LeapSeconds => false,
    };
    if !schema_supported {
        return Err(DataError::UnsupportedAuxSchema {
            aux_kind: kind,
            found: schema,
        });
    }
    if flags & !AUX_FLAGS_KNOWN != 0 {
        return Err(DataError::BadBankFlags {
            found: u64::from(flags),
        });
    }
    let unsupported = required_features & !SUPPORTED_BANK_FEATURES_V6;
    if unsupported != 0 {
        return Err(DataError::UnsupportedFeature {
            feature: unsupported,
        });
    }
    if section.series_id != aux_kind.service_id() {
        return Err(DataError::InvalidSection);
    }

    let bank_len_usize = usize::try_from(bank_len).map_err(|_| corrupt_aux())?;
    if bank_len_usize != bytes.len() || bytes.len() % 64 != 0 || bank_len != section.term_len {
        return Err(corrupt_aux());
    }
    if row_count == 0
        || u64::from(row_count) > MAX_RECORDS_PER_BANK
        || u64::from(row_count) != section.term_count
    {
        return Err(corrupt_aux());
    }

    let data = decode_region(data_off, data_len, 8, bytes, 0)?;
    let aux_index = decode_optional_region(aux_index_off, aux_index_len, 8, bytes, 0)?;
    let ext = decode_optional_region(ext_off, ext_len, 8, bytes, 16)?;

    let mut regions = [Region { start: 0, end: 0 }; 3];
    let mut region_count = 0;
    regions[region_count] = data;
    region_count += 1;
    if let Some(index) = aux_index {
        regions[region_count] = index;
        region_count += 1;
    }
    if let Some(extension) = ext {
        regions[region_count] = extension;
        region_count += 1;
    }
    validate_regions(bytes, &mut regions[..region_count])?;

    let extension = match validate_extension(bytes, ext_off, ext_len, AUX_BANK_HEADER_LEN)? {
        Some((start, end)) => Some(bytes.get(start..end).ok_or_else(corrupt_aux)?),
        None => None,
    };

    if aux_index.is_some() {
        // Neither PCK nor star schema 1 uses an auxiliary index (fields must
        // be zero).
        return Err(corrupt_aux());
    }
    let data_bytes = data_slice(bytes, data)?;
    match aux_kind {
        AuxKind::PckOrientation => {
            let pck = PckBank::parse(data_bytes)?;
            if pck.total_records() != row_count {
                return Err(corrupt_aux());
            }
            let (coverage_start_et, coverage_end_et) = pck.coverage_et();
            let expected_start = 2_451_545.0 + coverage_start_et / 86_400.0;
            let expected_end = 2_451_545.0 + coverage_end_et / 86_400.0;
            if (section.validity_start - expected_start).abs() > 1.0e-8
                || (section.validity_end - expected_end).abs() > 1.0e-8
            {
                return Err(corrupt_aux());
            }
        }
        AuxKind::StarCatalog => {
            let stars = StarCatalogBank::parse(data_bytes)?;
            let expected_rows = usize::try_from(row_count).map_err(|_| corrupt_aux())?;
            if stars.len() != expected_rows {
                return Err(corrupt_aux());
            }
            let (epoch_min, epoch_max) = stars.epoch_bounds();
            let expected_start = epoch_min.jd_tdb();
            let expected_end = epoch_max.jd_tdb();
            if (section.validity_start - expected_start).abs() > 1.0e-8
                || (section.validity_end - expected_end).abs() > 1.0e-8
            {
                return Err(corrupt_aux());
            }
        }
        AuxKind::Eop | AuxKind::LeapSeconds => {
            return Err(DataError::UnsupportedAuxSchema {
                aux_kind: kind,
                found: schema,
            });
        }
    }

    Ok(AuxBank {
        bytes,
        kind,
        schema,
        flags,
        row_count,
        bank_len,
        data: data_bytes,
        aux_index: None,
        extension,
    })
}

#[derive(Clone, Copy, Debug)]
struct Region {
    start: usize,
    end: usize,
}

fn decode_region(
    offset: u64,
    len: u64,
    alignment: usize,
    bytes: &[u8],
    min_len: usize,
) -> Result<Region, DataError> {
    if len == 0 || len < min_len as u64 {
        return Err(corrupt_aux());
    }
    if offset == 0 || offset % alignment as u64 != 0 {
        return Err(corrupt_aux());
    }
    decode_optional_region(offset, len, alignment, bytes, min_len)?.ok_or_else(corrupt_aux)
}

fn decode_optional_region(
    offset: u64,
    len: u64,
    alignment: usize,
    bytes: &[u8],
    min_len: usize,
) -> Result<Option<Region>, DataError> {
    if offset == 0 || len == 0 {
        if offset == 0 && len == 0 {
            return Ok(None);
        }
        return Err(corrupt_aux());
    }
    if offset < AUX_BANK_HEADER_LEN as u64 || offset % alignment as u64 != 0 || len < min_len as u64
    {
        return Err(corrupt_aux());
    }
    if min_len > 0 && len % 8 != 0 {
        return Err(corrupt_aux());
    }
    let start = usize::try_from(offset).map_err(|_| corrupt_aux())?;
    let len = usize::try_from(len).map_err(|_| corrupt_aux())?;
    let end = start.checked_add(len).ok_or_else(corrupt_aux)?;
    if end > bytes.len() {
        return Err(corrupt_aux());
    }
    Ok(Some(Region { start, end }))
}

fn data_slice(bytes: &[u8], region: Region) -> Result<&[u8], DataError> {
    bytes.get(region.start..region.end).ok_or_else(corrupt_aux)
}

fn validate_regions(bytes: &[u8], regions: &mut [Region]) -> Result<(), DataError> {
    for (index, region) in regions.iter().enumerate() {
        if region.start < AUX_BANK_HEADER_LEN || region.start >= region.end {
            return Err(corrupt_aux());
        }
        for other in regions.iter().skip(index + 1) {
            if region.start < other.end && other.start < region.end {
                return Err(corrupt_aux());
            }
        }
    }
    for index in 1..regions.len() {
        let mut position = index;
        while position > 0 && regions[position - 1].start > regions[position].start {
            regions.swap(position - 1, position);
            position -= 1;
        }
    }
    let mut cursor = AUX_BANK_HEADER_LEN;
    for region in regions.iter() {
        if region.start < cursor {
            return Err(corrupt_aux());
        }
        ensure_zero(bytes, cursor, region.start)?;
        cursor = region.end;
    }
    ensure_zero(bytes, cursor, bytes.len())
}

/// Validated zero-copy view over a PCK orientation payload (`OCTPCK1`).
///
/// The payload stores Chebyshev polynomials of the three Euler angles
/// `(phi, theta, psi)` in radians on uniform record grids in TDB seconds past
/// J2000. The view performs no allocation and does not depend on `std`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PckBank<'a> {
    data: &'a [u8],
    segment_count: usize,
    total_records: u32,
    coverage_start_et: f64,
    coverage_end_et: f64,
    descriptors_off: usize,
    records_off: usize,
}

impl Eq for PckBank<'_> {}

impl<'a> PckBank<'a> {
    /// Parses and validates a complete PCK payload slice (`OCTPCK1`).
    ///
    /// The slice must start at the PCK payload header and contain exactly
    /// `records_off + records_len` bytes as declared by that header. All
    /// segments, descriptors, gaps, coverage bounds and coefficients are
    /// validated; non-finite `f64` fields produce
    /// [`DataError::NonFiniteAuxValue`], all other structural failures produce
    /// [`DataError::CorruptAuxBank`].
    ///
    /// # Errors
    ///
    /// Returns [`DataError::CorruptAuxBank`] for malformed headers, layouts,
    /// ordering, overlaps, padding or finite-but-out-of-range epochs, and
    /// [`DataError::NonFiniteAuxValue`] for `NaN` or `±Inf`.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_data::{DataError, PckBank};
    ///
    /// assert_eq!(PckBank::parse(&[]).unwrap_err(), DataError::CorruptAuxBank);
    /// ```
    pub fn parse(data: &'a [u8]) -> Result<Self, DataError> {
        if data.len() < PCK_PAYLOAD_HEADER_LEN {
            return Err(corrupt_aux());
        }
        if data.get(..8) != Some(PCK_PAYLOAD_MAGIC.as_slice())
            || read_u16(data, 8) != Some(PCK_PAYLOAD_VERSION)
            || read_u16(data, 10) != Some(PCK_PAYLOAD_HEADER_LEN as u16)
            || read_u32(data, 12) != Some(0)
            || read_u16(data, 16) != Some(PCK_REPRESENTATION_CHEBYSHEV_EULER)
            || read_u16(data, 18) != Some(PCK_ANGLE_CONVENTION_SPICE_313)
            || read_u16(data, 20) != Some(PCK_TIME_SCALE_TDB)
            || read_u16(data, 22) != Some(PCK_ANGLE_UNIT_RAD)
        {
            return Err(corrupt_aux());
        }
        if data
            .get(80..PCK_PAYLOAD_HEADER_LEN)
            .is_none_or(|reserved| reserved.iter().any(|byte| *byte != 0))
        {
            return Err(corrupt_aux());
        }

        let segment_count_raw = read_u32(data, 24).ok_or_else(corrupt_aux)?;
        if segment_count_raw == 0 || segment_count_raw as usize > MAX_PCK_SEGMENTS {
            return Err(corrupt_aux());
        }
        let segment_count = usize::try_from(segment_count_raw).map_err(|_| corrupt_aux())?;
        let total_records = read_u32(data, 28).ok_or_else(corrupt_aux)?;
        if total_records == 0 || u64::from(total_records) > MAX_RECORDS_PER_BANK {
            return Err(corrupt_aux());
        }
        let coverage_start_et = read_f64(data, 32).ok_or_else(corrupt_aux)?;
        if !coverage_start_et.is_finite() {
            return Err(non_finite_aux(0, AUX_FIELD_PCK_COVERAGE_START));
        }
        if coverage_start_et.abs() > MAX_ABS_EPOCH_ET {
            return Err(corrupt_aux());
        }
        let coverage_end_et = read_f64(data, 40).ok_or_else(corrupt_aux)?;
        if !coverage_end_et.is_finite() {
            return Err(non_finite_aux(0, AUX_FIELD_PCK_COVERAGE_END));
        }
        if coverage_end_et.abs() > MAX_ABS_EPOCH_ET || coverage_start_et >= coverage_end_et {
            return Err(corrupt_aux());
        }

        let descriptors_off_raw = read_u64(data, 48).ok_or_else(corrupt_aux)?;
        let descriptors_len_raw = read_u64(data, 56).ok_or_else(corrupt_aux)?;
        let records_off_raw = read_u64(data, 64).ok_or_else(corrupt_aux)?;
        let records_len_raw = read_u64(data, 72).ok_or_else(corrupt_aux)?;

        if descriptors_off_raw < PCK_PAYLOAD_HEADER_LEN as u64 || descriptors_off_raw % 64 != 0 {
            return Err(corrupt_aux());
        }
        let descriptors_off = usize::try_from(descriptors_off_raw).map_err(|_| corrupt_aux())?;
        let expected_descriptors_len = u64::from(segment_count_raw)
            .checked_mul(PCK_DESCRIPTOR_LEN as u64)
            .ok_or_else(corrupt_aux)?;
        if descriptors_len_raw != expected_descriptors_len || records_len_raw == 0 {
            return Err(corrupt_aux());
        }
        let descriptors_len = usize::try_from(descriptors_len_raw).map_err(|_| corrupt_aux())?;
        let descriptors_end = descriptors_off
            .checked_add(descriptors_len)
            .ok_or_else(corrupt_aux)?;
        if descriptors_end > data.len() {
            return Err(corrupt_aux());
        }
        if records_off_raw % 64 != 0 {
            return Err(corrupt_aux());
        }
        let records_off = usize::try_from(records_off_raw).map_err(|_| corrupt_aux())?;
        let records_len = usize::try_from(records_len_raw).map_err(|_| corrupt_aux())?;
        let records_end = records_off
            .checked_add(records_len)
            .ok_or_else(corrupt_aux)?;
        if records_end != data.len() || descriptors_end > records_off {
            return Err(corrupt_aux());
        }
        ensure_zero(data, PCK_PAYLOAD_HEADER_LEN, descriptors_off)?;
        ensure_zero(data, descriptors_end, records_off)?;

        let mut previous: Option<PreviousSegment> = None;
        let mut min_start = f64::INFINITY;
        let mut max_end = f64::NEG_INFINITY;
        let mut sum_records = 0_u64;
        let mut cursor_end = records_off;
        for index in 0..segment_count {
            let descriptor_off = descriptors_off
                .checked_add(
                    index
                        .checked_mul(PCK_DESCRIPTOR_LEN)
                        .ok_or_else(corrupt_aux)?,
                )
                .ok_or_else(corrupt_aux)?;
            let descriptor = data
                .get(
                    descriptor_off
                        ..descriptor_off
                            .checked_add(PCK_DESCRIPTOR_LEN)
                            .ok_or_else(corrupt_aux)?,
                )
                .ok_or_else(corrupt_aux)?;
            let parsed = parse_descriptor(descriptor, index)?;

            if index == 0 {
                if parsed.records_off != records_off {
                    return Err(corrupt_aux());
                }
            } else {
                let aligned = align64(cursor_end).ok_or_else(corrupt_aux)?;
                if parsed.records_off < aligned || parsed.records_off < records_off {
                    return Err(corrupt_aux());
                }
                ensure_zero(data, cursor_end, parsed.records_off)?;
            }

            let expected_span = parsed.interval_et * f64::from(parsed.record_count);
            if !expected_span.is_finite() {
                return Err(corrupt_aux());
            }
            let expected_end = parsed.start_et + expected_span;
            if !expected_end.is_finite() {
                return Err(corrupt_aux());
            }
            let scale = parsed
                .start_et
                .abs()
                .max(parsed.end_et.abs())
                .max(expected_span.abs())
                .max(1.0);
            let tolerance = 16.0 * f64::EPSILON * scale;
            if (parsed.end_et - expected_end).abs() > tolerance {
                return Err(corrupt_aux());
            }

            if let Some(previous) = previous {
                if parsed.frame_class_id < previous.frame_class_id {
                    return Err(corrupt_aux());
                }
                if parsed.frame_class_id == previous.frame_class_id
                    && (parsed.body_id != previous.body_id
                        || parsed.base_frame_id != previous.base_frame_id
                        || parsed.base_frame_scheme != previous.base_frame_scheme
                        || previous.end_et > parsed.start_et)
                {
                    return Err(corrupt_aux());
                }
            }

            let coefficients = usize::from(parsed.degree)
                .checked_add(1)
                .ok_or_else(corrupt_aux)?;
            let stride = coefficients.checked_mul(24).ok_or_else(corrupt_aux)?;
            let record_count = usize::try_from(parsed.record_count).map_err(|_| corrupt_aux())?;
            let segment_len = record_count.checked_mul(stride).ok_or_else(corrupt_aux)?;
            let segment_end = parsed
                .records_off
                .checked_add(segment_len)
                .ok_or_else(corrupt_aux)?;
            if segment_end > data.len() {
                return Err(corrupt_aux());
            }

            sum_records = sum_records
                .checked_add(u64::from(parsed.record_count))
                .ok_or_else(corrupt_aux)?;
            if sum_records > MAX_RECORDS_PER_BANK {
                return Err(corrupt_aux());
            }
            if parsed.start_et < min_start {
                min_start = parsed.start_et;
            }
            if parsed.end_et > max_end {
                max_end = parsed.end_et;
            }
            cursor_end = segment_end;
            previous = Some(PreviousSegment {
                body_id: parsed.body_id,
                frame_class_id: parsed.frame_class_id,
                base_frame_id: parsed.base_frame_id,
                base_frame_scheme: parsed.base_frame_scheme,
                end_et: parsed.end_et,
            });
        }

        if sum_records != u64::from(total_records)
            || cursor_end != data.len()
            || coverage_start_et.to_bits() != min_start.to_bits()
            || coverage_end_et.to_bits() != max_end.to_bits()
        {
            return Err(corrupt_aux());
        }

        // All coefficients must be finite (checked while scanning each record).
        for index in 0..segment_count {
            let descriptor_off = descriptors_off
                .checked_add(
                    index
                        .checked_mul(PCK_DESCRIPTOR_LEN)
                        .ok_or_else(corrupt_aux)?,
                )
                .ok_or_else(corrupt_aux)?;
            let descriptor = data
                .get(
                    descriptor_off
                        ..descriptor_off
                            .checked_add(PCK_DESCRIPTOR_LEN)
                            .ok_or_else(corrupt_aux)?,
                )
                .ok_or_else(corrupt_aux)?;
            validate_coefficients(data, descriptor)?;
        }

        Ok(Self {
            data,
            segment_count,
            total_records,
            coverage_start_et,
            coverage_end_et,
            descriptors_off,
            records_off,
        })
    }

    /// Returns the number of segments in the payload.
    #[must_use]
    pub const fn segment_count(&self) -> usize {
        self.segment_count
    }

    /// Returns the total number of records across all segments.
    #[must_use]
    pub const fn total_records(&self) -> u32 {
        self.total_records
    }

    /// Returns the `(start_et, end_et)` coverage bounds in TDB seconds past
    /// J2000.
    #[must_use]
    pub const fn coverage_et(&self) -> (f64, f64) {
        (self.coverage_start_et, self.coverage_end_et)
    }

    /// Returns the segment descriptor at `index`, or `None` when out of bounds.
    #[must_use]
    pub fn segment(&self, index: usize) -> Option<PckSegment<'a>> {
        if index >= self.segment_count {
            return None;
        }
        let descriptor_off = self
            .descriptors_off
            .checked_add(index.checked_mul(PCK_DESCRIPTOR_LEN)?)?;
        let descriptor = self
            .data
            .get(descriptor_off..descriptor_off.checked_add(PCK_DESCRIPTOR_LEN)?)?;
        let parsed = parse_descriptor(descriptor, index).ok()?;
        let coefficients = usize::from(parsed.degree).checked_add(1)?;
        let stride = coefficients.checked_mul(24)?;
        let segment_len = usize::try_from(parsed.record_count)
            .ok()?
            .checked_mul(stride)?;
        let records = self
            .data
            .get(parsed.records_off..parsed.records_off.checked_add(segment_len)?)?;
        Some(PckSegment {
            records,
            body_id: parsed.body_id,
            frame_class_id: parsed.frame_class_id,
            base_frame_id: parsed.base_frame_id,
            base_frame_scheme: parsed.base_frame_scheme,
            start_et: parsed.start_et,
            end_et: parsed.end_et,
            interval_et: parsed.interval_et,
            record_count: parsed.record_count,
            degree: parsed.degree,
        })
    }

    /// Returns an iterator over all segments in descriptor order.
    #[must_use]
    pub const fn segments(&self) -> PckSegments<'a> {
        PckSegments {
            bank: *self,
            index: 0,
        }
    }

    /// Returns the raw PCK payload bytes.
    #[must_use]
    pub const fn raw_bytes(&self) -> &'a [u8] {
        self.data
    }
}

#[derive(Clone, Copy, Debug)]
struct PreviousSegment {
    body_id: i32,
    frame_class_id: i32,
    base_frame_id: i32,
    base_frame_scheme: u8,
    end_et: f64,
}

#[derive(Clone, Copy, Debug)]
struct ParsedDescriptor {
    body_id: i32,
    frame_class_id: i32,
    base_frame_id: i32,
    base_frame_scheme: u8,
    start_et: f64,
    end_et: f64,
    interval_et: f64,
    records_off: usize,
    record_count: u32,
    degree: u16,
}

fn parse_descriptor(descriptor: &[u8], index: usize) -> Result<ParsedDescriptor, DataError> {
    if descriptor.len() < PCK_DESCRIPTOR_LEN {
        return Err(corrupt_aux());
    }
    let body_id = read_i32(descriptor, 0).ok_or_else(corrupt_aux)?;
    let frame_class_id = read_i32(descriptor, 4).ok_or_else(corrupt_aux)?;
    let base_frame_id = read_i32(descriptor, 8).ok_or_else(corrupt_aux)?;
    let base_frame_scheme = *descriptor.get(12).ok_or_else(corrupt_aux)?;
    let flags = *descriptor.get(13).ok_or_else(corrupt_aux)?;
    if body_id == 0
        || frame_class_id == 0
        || base_frame_id == 0
        || base_frame_scheme != PCK_BASE_FRAME_SCHEME_NAIF
        || flags != 0
        || read_u16(descriptor, 14) != Some(0)
        || read_u16(descriptor, 54) != Some(0)
        || read_u64(descriptor, 56) != Some(0)
    {
        return Err(corrupt_aux());
    }
    let row = u32::try_from(index).map_err(|_| corrupt_aux())?;
    let start_et = read_f64(descriptor, 16).ok_or_else(corrupt_aux)?;
    if !start_et.is_finite() {
        return Err(non_finite_aux(row, AUX_FIELD_PCK_SEGMENT_START));
    }
    if start_et.abs() > MAX_ABS_EPOCH_ET {
        return Err(corrupt_aux());
    }
    let end_et = read_f64(descriptor, 24).ok_or_else(corrupt_aux)?;
    if !end_et.is_finite() {
        return Err(non_finite_aux(row, AUX_FIELD_PCK_SEGMENT_END));
    }
    if end_et.abs() > MAX_ABS_EPOCH_ET {
        return Err(corrupt_aux());
    }
    let interval_et = read_f64(descriptor, 32).ok_or_else(corrupt_aux)?;
    if !interval_et.is_finite() {
        return Err(non_finite_aux(row, AUX_FIELD_PCK_SEGMENT_INTERVAL));
    }
    if interval_et <= 0.0 || interval_et.abs() > MAX_ABS_EPOCH_ET || start_et >= end_et {
        return Err(corrupt_aux());
    }
    let records_off_raw = read_u64(descriptor, 40).ok_or_else(corrupt_aux)?;
    if records_off_raw % 64 != 0 {
        return Err(corrupt_aux());
    }
    let records_off = usize::try_from(records_off_raw).map_err(|_| corrupt_aux())?;
    let record_count = read_u32(descriptor, 48).ok_or_else(corrupt_aux)?;
    if record_count == 0 {
        return Err(corrupt_aux());
    }
    let degree = read_u16(descriptor, 52).ok_or_else(corrupt_aux)?;
    if degree > MAX_PCK_DEGREE {
        return Err(corrupt_aux());
    }
    Ok(ParsedDescriptor {
        body_id,
        frame_class_id,
        base_frame_id,
        base_frame_scheme,
        start_et,
        end_et,
        interval_et,
        records_off,
        record_count,
        degree,
    })
}

fn validate_coefficients(data: &[u8], descriptor: &[u8]) -> Result<(), DataError> {
    let records_off_raw = read_u64(descriptor, 40).ok_or_else(corrupt_aux)?;
    let records_off = usize::try_from(records_off_raw).map_err(|_| corrupt_aux())?;
    let record_count = read_u32(descriptor, 48).ok_or_else(corrupt_aux)?;
    let degree = read_u16(descriptor, 52).ok_or_else(corrupt_aux)?;
    let coefficients = usize::from(degree).checked_add(1).ok_or_else(corrupt_aux)?;
    let values_per_record = coefficients.checked_mul(3).ok_or_else(corrupt_aux)?;
    let records = usize::try_from(record_count).map_err(|_| corrupt_aux())?;
    let fields = [
        AUX_FIELD_PCK_COEFF_PHI,
        AUX_FIELD_PCK_COEFF_THETA,
        AUX_FIELD_PCK_COEFF_PSI,
    ];
    for record in 0..records {
        let record_row = u32::try_from(record).map_err(|_| corrupt_aux())?;
        let record_base = records_off
            .checked_add(
                record
                    .checked_mul(values_per_record)
                    .and_then(|count| count.checked_mul(8))
                    .ok_or_else(corrupt_aux)?,
            )
            .ok_or_else(corrupt_aux)?;
        for (angle, field) in fields.iter().copied().enumerate() {
            for k in 0..coefficients {
                let offset = record_base
                    .checked_add(
                        angle
                            .checked_mul(coefficients)
                            .and_then(|count| count.checked_add(k))
                            .and_then(|index| index.checked_mul(8))
                            .ok_or_else(corrupt_aux)?,
                    )
                    .ok_or_else(corrupt_aux)?;
                let value = read_f64(data, offset).ok_or_else(corrupt_aux)?;
                if !value.is_finite() {
                    return Err(non_finite_aux(record_row, field));
                }
            }
        }
    }
    Ok(())
}

fn align64(value: usize) -> Option<usize> {
    value.checked_add(63).map(|value| value & !63)
}

/// One validated PCK segment view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PckSegment<'a> {
    records: &'a [u8],
    body_id: i32,
    frame_class_id: i32,
    base_frame_id: i32,
    base_frame_scheme: u8,
    start_et: f64,
    end_et: f64,
    interval_et: f64,
    record_count: u32,
    degree: u16,
}

impl<'a> PckSegment<'a> {
    /// Returns the NAIF body identifier (`body_id`).
    #[must_use]
    pub const fn body_id(&self) -> i32 {
        self.body_id
    }

    /// Returns the NAIF frame class identifier (`frame_class_id`).
    #[must_use]
    pub const fn frame_class_id(&self) -> i32 {
        self.frame_class_id
    }

    /// Returns the NAIF inertial base frame identifier (`base_frame_id`).
    #[must_use]
    pub const fn base_frame_id(&self) -> i32 {
        self.base_frame_id
    }

    /// Returns the base frame scheme (always `1`, NAIF).
    #[must_use]
    pub const fn base_frame_scheme(&self) -> u8 {
        self.base_frame_scheme
    }

    /// Returns the segment start epoch in TDB seconds past J2000.
    #[must_use]
    pub const fn start_et(&self) -> f64 {
        self.start_et
    }

    /// Returns the segment end epoch in TDB seconds past J2000.
    #[must_use]
    pub const fn end_et(&self) -> f64 {
        self.end_et
    }

    /// Returns the record interval in TDB seconds.
    #[must_use]
    pub const fn interval_et(&self) -> f64 {
        self.interval_et
    }

    /// Returns the number of records in the segment.
    #[must_use]
    pub const fn record_count(&self) -> u32 {
        self.record_count
    }

    /// Returns the Chebyshev degree of the segment.
    #[must_use]
    pub const fn degree(&self) -> u16 {
        self.degree
    }

    /// Returns the raw bytes of all records in the segment.
    #[must_use]
    pub const fn records_bytes(&self) -> &'a [u8] {
        self.records
    }

    /// Returns the little-endian `f64` coefficient bytes of one angle component
    /// of `record`.
    ///
    /// `angle` is `0` (`phi`), `1` (`theta`) or `2` (`psi`); the returned
    /// slice contains exactly `degree + 1` `f64` values (little-endian, no
    /// alignment guarantee). Returns `None` for out-of-range record/angle.
    #[must_use]
    pub fn coefficients(&self, record: u32, angle: usize) -> Option<&'a [u8]> {
        let record = usize::try_from(record).ok()?;
        let record_count = usize::try_from(self.record_count).ok()?;
        if record >= record_count || angle >= 3 {
            return None;
        }
        let coefficients = usize::from(self.degree).checked_add(1)?;
        let stride = coefficients.checked_mul(24)?;
        let angle_len = coefficients.checked_mul(8)?;
        let start = record
            .checked_mul(stride)?
            .checked_add(angle.checked_mul(angle_len)?)?;
        let end = start.checked_add(angle_len)?;
        self.records.get(start..end)
    }

    /// Returns one Chebyshev coefficient (`k` in `0..=degree`) of `angle` of
    /// `record`, or `None` when out of bounds.
    #[must_use]
    pub fn coefficient(&self, record: u32, angle: usize, k: usize) -> Option<f64> {
        let coefficients = usize::from(self.degree).checked_add(1)?;
        if angle >= 3 || k >= coefficients {
            return None;
        }
        let record = usize::try_from(record).ok()?;
        let record_count = usize::try_from(self.record_count).ok()?;
        if record >= record_count {
            return None;
        }
        let stride = coefficients.checked_mul(24)?;
        let index = angle.checked_mul(coefficients)?.checked_add(k)?;
        let offset = record
            .checked_mul(stride)?
            .checked_add(index.checked_mul(8)?)?;
        read_f64(self.records, offset)
    }
}

/// Iterator over the validated PCK segments in descriptor order.
#[derive(Clone, Copy, Debug)]
pub struct PckSegments<'a> {
    bank: PckBank<'a>,
    index: usize,
}

impl<'a> Iterator for PckSegments<'a> {
    type Item = PckSegment<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.index >= self.bank.segment_count() {
            return None;
        }
        let segment = self.bank.segment(self.index)?;
        self.index += 1;
        Some(segment)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.bank.segment_count().saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for PckSegments<'_> {}

impl core::iter::FusedIterator for PckSegments<'_> {}
