//! Parser and validator for the `.octant` container format v6.
//!
//! Format v6 keeps the v5 header (128 B) and section table (128 B records)
//! layouts, updates the format version, term schema, bank magics/revisions and
//! integrity domain, and adds reserved feature/extension fields: payload
//! content `bytes[128..chunk_table_offset)` is split into 4 MiB chunks, their
//! SHA-256 digests form the chunk table at `chunk_table_offset`, and the header
//! stores a domain-separated root digest over the chunk digests. The layout is
//! documented in `docs/container.md` and the v5 contract.
//!
//! The parser works on an arbitrary byte slice and is allocation-free on the
//! sequential path (all builds, including `no_std`, and with the `parallel`
//! feature for single-chunk containers). With the `std` and `parallel`
//! features, containers of at least 2 MiB with at least two sections validate
//! their independent per-section checks on a rayon pool, and payload
//! verification hashes independent chunks concurrently; those paths allocate
//! small result vectors (and the rayon pool's worker threads on first use),
//! while cross-section ordering/ownership checks and error priority stay
//! sequential and deterministic. All multi-byte fields are little-endian and
//! decoded with `from_le_bytes` on unaligned slices, so ordinary scalar parsing
//! requires no pointer casts. The only pointer reinterpretation is in the three
//! checked zero-copy helpers [`F64Array::as_slice`], [`I16Array::as_slice`] and
//! [`U16Array::as_slice`], each of which requires native little-endian, a whole
//! number of elements and the target alignment and otherwise returns `None`.
//!
//! Only `format_version = 6` with a 128-byte header, 128-byte sections,
//! `term_schema = 9` and header flags bit 2 (`CHUNKED_SHA256`) is supported:
//!  * `bank_kind = 1`: the 192-byte [`Schema6Bank`] header (`OCTBANK5`,
//!    `bank_version = 5`) for analytical trigonometric series;
//!  * `bank_kind = 2`: the 256-byte [`NumericBank`] header (`OCTNUM5`,
//!    `bank_version = 5`) for numerical ephemeris encodings 1..=7;
//!  * `bank_kind = 3`: the 256-byte [`CatalogBank`] header (`OCTCAT1`,
//!    `bank_version = 1`, schema 1) for small-body catalogs;
//!  * `bank_kind = 4`: the 128-byte [`AuxBank`] header (`OCTAUX1`,
//!    `bank_version = 1`) for auxiliary tables (implemented schemas: PCK
//!    orientation [`PckBank`], `aux_kind = 3`, `aux_schema = 1`; star catalog
//!    [`crate::StarCatalogBank`], `aux_kind = 4`, `aux_schema = 1`; unknown
//!    kinds/schemas return typed [`DataError::UnsupportedAuxKind`]/
//!    [`DataError::UnsupportedAuxSchema`]).
//!
//! Legacy container versions v1..v5, old term schemas and older bank revisions
//! are rejected. The full byte layout is documented in
//! [docs/container.md](../../../docs/container.md).
//!
//! # Data model
//!
//! A validated [`Container`] owns a header, a sorted table of [`Section`]
//! records, an optional metadata blob and an optional [`ContainerIndex`]. Each
//! section identifies one series/bank by `(body_id, target, center,
//! frame_scheme, frame_id, coordinate, series_id, alpha)`. Its
//! [`Section::terms`] slice points at either an analytical `OCTBANK5` bank
//! ([`LinearView`] or [`MultiArgView`]) or a numerical `OCTNUM5` bank
//! ([`NumericBank`]). All views are zero-copy borrows of the input byte slice;
//! no allocation or data copy happens after parsing.
//!
//! Units and scales belong to the container metadata, not to the Rust types:
//! [`Section`] stores raw identifiers for frame scheme/id, coordinate system,
//! units, time scale, series kind, time unit and bank mode/encoding (see
//! [`crate::ids`]); validity endpoints are Julian dates in the section's
//! `time_scale`; analytical phases are in radians, periods in years, and
//! amplitudes/coefficients are raw stored values in the section's `units`.
//! Numerical banks store km/km/s (or encoding-specific scaled units) over TDB
//! seconds past J2000.

use crate::aux::{AuxBank, PckBank};
use crate::catalog::CatalogBank;
use crate::checksum::{CHUNK_DIGEST_LEN, CHUNK_SIZE, RootHasher, sha256};
use crate::error::DataError;
use crate::extension::{SUPPORTED_BANK_FEATURES_V6, SUPPORTED_FEATURES_V6, validate_extension};
use crate::ids::{
    BankKind, BankMode, CoordinateSystem, NumericEncoding, SeriesKind, TermSchema, TimeScale,
    TimeUnit, Units,
};
use crate::index::ContainerIndex;
use crate::numeric::{NumericBank, parse_numeric_bank};
use crate::star::StarCatalogBank;

/// Container magic bytes.
pub const MAGIC: [u8; 8] = *b"OCTANT\0\0";

/// Container format version 3 (legacy, rejected with `UnsupportedVersion`).
pub const FORMAT_VERSION_V3: u16 = 3;

/// Container format version 4 (legacy, rejected with `UnsupportedVersion`).
pub const FORMAT_VERSION_V4: u16 = 4;

/// Container format version 5 (legacy, rejected with `UnsupportedVersion`).
pub const FORMAT_VERSION_V5: u16 = 5;

/// Container format version 6 (128-byte header, 128-byte section records,
/// `term_schema = 9`, chunked SHA-256 integrity and extension fields).
pub const FORMAT_VERSION_V6: u16 = 6;

/// Format version accepted by this crate.
pub const SUPPORTED_VERSION: u16 = FORMAT_VERSION_V6;

/// Newest format version understood by this crate.
pub const LATEST_FORMAT_VERSION: u16 = FORMAT_VERSION_V6;

/// Term schema identifier required by format v6 (`UniversalV6`).
pub const TERM_SCHEMA_V6: u16 = 9;

/// Maximum number of sections in one container (65 536).
pub const MAX_SECTIONS: usize = 65_536;

/// Maximum number of records/terms in one bank (10 000 000).
pub const MAX_RECORDS_PER_BANK: u64 = 10_000_000;

/// Section `bank_kind` value for analytical banks (`OCTBANK5`).
pub const BANK_KIND_ANALYTICAL: u16 = 1;

/// Section `bank_kind` value for numerical banks (`OCTNUM5`).
pub const BANK_KIND_NUMERICAL: u16 = 2;

/// Section `bank_kind` value for small-body catalog banks (`OCTCAT1`).
pub const BANK_KIND_CATALOG: u16 = 3;

/// Section `bank_kind` value for auxiliary table banks (`OCTAUX1`).
pub const BANK_KIND_AUX_TABLE: u16 = 4;

/// Size of the fixed header in bytes.
pub const HEADER_LEN: usize = 128;

/// Size of one section table record in bytes.
pub const SECTION_LEN: usize = 128;

/// Legacy alias for [`SECTION_LEN`] kept for source compatibility.
pub const SECTION_LEN_V2: usize = SECTION_LEN;

/// Header flag bit 0: an optional metadata blob is present.
pub const HEADER_FLAG_METADATA: u32 = 1 << 0;

/// Header flag bit 1: an optional container index (`OCTIDX1`) is present.
pub const HEADER_FLAG_INDEX: u32 = 1 << 1;

/// Header flag bit 2: chunked SHA-256 integrity (required in format v6).
pub const HEADER_FLAG_CHUNKED_SHA256: u32 = 1 << 2;

/// All header flag bits defined by format v6.
pub const HEADER_FLAGS_KNOWN: u32 =
    HEADER_FLAG_METADATA | HEADER_FLAG_INDEX | HEADER_FLAG_CHUNKED_SHA256;

/// Section flag bit 0: `body_id` is a canonical alias for `target`.
pub const SECTION_FLAG_BODY_ID_ALIAS: u32 = 1 << 0;

/// Section flag bit 1: preferred bank when several cover the same pair/time.
pub const SECTION_FLAG_PREFERRED: u32 = 1 << 1;

/// All section flag bits defined by format v6.
pub const SECTION_FLAGS_KNOWN: u32 = SECTION_FLAG_BODY_ID_ALIAS | SECTION_FLAG_PREFERRED;

/// Size of the unified analytical bank header in bytes.
pub const SCHEMA6_BANK_HEADER_LEN: usize = 192;

/// Bank revision stored at offset 144 of an analytical bank (`OCTBANK5`).
pub const SCHEMA6_BANK_VERSION: u16 = 5;

/// Revision of a v6 analytical bank (`OCTBANK5`).
pub const ANALYTICAL_BANK_VERSION: u16 = SCHEMA6_BANK_VERSION;

/// Magic bytes at the start of a v6 analytical bank.
pub const ANALYTICAL_BANK_MAGIC: [u8; 8] = *b"OCTBANK5";

/// Alias for [`ANALYTICAL_BANK_MAGIC`] kept for source compatibility.
pub const SHARED_BANK_MAGIC: [u8; 8] = ANALYTICAL_BANK_MAGIC;

/// Magic bytes at the start of a catalog bank (`OCTCAT1`).
pub const CATALOG_BANK_MAGIC: [u8; 8] = *b"OCTCAT1\0";

/// Revision of a catalog bank (`OCTCAT1`).
pub const CATALOG_BANK_VERSION: u16 = 1;

/// Size of a catalog bank header in bytes.
pub const CATALOG_BANK_HEADER_LEN: usize = 256;

/// Magic bytes at the start of an auxiliary table bank (`OCTAUX1`).
pub const AUX_BANK_MAGIC: [u8; 8] = *b"OCTAUX1\0";

/// Revision of an auxiliary table bank (`OCTAUX1`).
pub const AUX_BANK_VERSION: u16 = 1;

/// Size of an auxiliary table bank header in bytes.
pub const AUX_BANK_HEADER_LEN: usize = 128;

/// Parsed bank envelope shared by v6 bank headers.
///
/// Concrete bank headers store these fields at different offsets; the
/// structure is the common logical view used by future bank validators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BankEnvelope {
    /// Bank magic bytes.
    pub magic: [u8; 8],
    /// Bank revision.
    pub bank_version: u16,
    /// Bank header length in bytes.
    pub header_len: u16,
    /// Bank kind (`1` analytical, `2` numerical, `3` catalog, `4` aux).
    pub bank_kind: u16,
    /// Total bank length in bytes; equals `section.term_len` and is a
    /// multiple of 64.
    pub bank_len: u64,
    /// Bank-relative offset of the optional extension block, or zero.
    pub ext_off: u64,
    /// Length of the optional extension block, or zero.
    pub ext_len: u64,
    /// Required feature bits; must be zero in the v6 core.
    pub required_features: u64,
}

/// Bank flag: linear `S`/`C` planes with `F = phi0 + phi1*T`.
pub const BANK_FLAG_LINEAR: u64 = 1 << 0;

/// Bank flag: multi-argument `A`/`B`/`m` planes.
pub const BANK_FLAG_MULTI_ARG: u64 = 1 << 1;

/// Bank flag: `(phi0, phi1)` live in one body-level table.
pub const BANK_FLAG_SHARED_TABLE: u64 = 1 << 2;

/// Bank flag: `phi0`/`phi1` are stored per term.
pub const BANK_FLAG_PER_TERM_PHI: u64 = 1 << 3;

/// Bank flag: the `coef_off` plane is present.
pub const BANK_FLAG_HAS_COEFS: u64 = 1 << 4;

/// Bank flag: the `cal_b_off`/`cal_partials_off` planes are present.
pub const BANK_FLAG_HAS_CAL: u64 = 1 << 5;

/// Bank flag: the `period_off` plane is present.
pub const BANK_FLAG_HAS_PERIOD: u64 = 1 << 6;

/// Bank flag: the sine amplitude plane `S` is logically zero and has no bytes.
pub const BANK_FLAG_ZERO_S: u64 = 1 << 7;

/// Bank flag: the cosine amplitude plane `C` is logically zero and has no bytes.
pub const BANK_FLAG_ZERO_C: u64 = 1 << 8;

/// Bank flag: the multi-argument amplitude plane `A` is logically zero and has
/// no bytes.
pub const BANK_FLAG_ZERO_A: u64 = 1 << 9;

/// Bank flag: the multi-argument phase plane `B` is logically zero and has no
/// bytes.
pub const BANK_FLAG_ZERO_B: u64 = 1 << 10;

/// Bank flag: the constant calibration bias plane is logically zero and has no
/// bytes; requires [`BANK_FLAG_HAS_CAL`].
pub const BANK_FLAG_ZERO_CAL_B: u64 = 1 << 11;

/// Bank flag: `S` and `C` share one contiguous `[S_i, C_i]` pair plane; only
/// valid for linear-shared banks with both planes present.
pub const BANK_FLAG_INTERLEAVED_SC: u64 = 1 << 12;

/// All analytical bank flag bits defined by `OCTBANK5`.
pub const BANK_FLAGS_KNOWN: u64 = BANK_FLAG_LINEAR
    | BANK_FLAG_MULTI_ARG
    | BANK_FLAG_SHARED_TABLE
    | BANK_FLAG_PER_TERM_PHI
    | BANK_FLAG_HAS_COEFS
    | BANK_FLAG_HAS_CAL
    | BANK_FLAG_HAS_PERIOD
    | BANK_FLAG_ZERO_S
    | BANK_FLAG_ZERO_C
    | BANK_FLAG_ZERO_A
    | BANK_FLAG_ZERO_B
    | BANK_FLAG_ZERO_CAL_B
    | BANK_FLAG_INTERLEAVED_SC;

/// Size in bytes of one `(phi0, phi1)` pair of an analytical argument table.
pub const SHARED_ARGUMENT_LEN: usize = 16;

/// Maximum number of fundamental arguments in an analytical section (`arg_count`).
pub const MAX_ARGUMENTS: usize = 17;

/// Maximum number of entries in a shared `(phi0, phi1)` argument table
/// (`args_count`, valid range `1..=65_536`).
pub const MAX_SHARED_ARGUMENTS: usize = 65_536;

/// Maximum number of stored source coefficients (`coef_count`).
pub const MAX_COEFFICIENTS: usize = 6;

/// Maximum number of calibration parameters (`cal_count`).
pub const MAX_CALIBRATION_PARAMS: usize = 8;

/// Little-endian marker stored in the header.
pub const ENDIANNESS_MARKER: u32 = 0x0102_0304;

/// Minimum container size for parallel per-section validation (2 MiB).
///
/// Containers below this size stay on the allocation-free sequential path even
/// when the `parallel` feature is enabled, so small files and synthetic parser
/// inputs never touch the rayon pool.
#[cfg(all(feature = "std", feature = "parallel"))]
const PARALLEL_VALIDATION_MIN_BYTES: usize = 2 * 1024 * 1024;

/// Minimum section count for parallel per-section validation.
#[cfg(all(feature = "std", feature = "parallel"))]
const PARALLEL_VALIDATION_MIN_SECTIONS: usize = 2;

/// Sizes the global rayon pool to physical cores on the first parallel parse.
///
/// Mirrors the theory crates: when the user configured rayon through
/// `RAYON_NUM_THREADS`/`RAYON_RS_NUM_CPUS` (or already initialized a pool),
/// rayon's own configuration wins and this is a no-op.
#[cfg(all(feature = "std", feature = "parallel"))]
pub(crate) fn ensure_parallel_pool() {
    use std::sync::Once;

    static INIT: Once = Once::new();
    INIT.call_once(|| {
        if let Some(threads) = crate::parallel::rayon_thread_limit() {
            let _ = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build_global();
        }
    });
}

/// Offset of the coordinate index inside a section record.
///
/// Writers store the axis index (1 = X/L, 2 = Y/B, 3 = Z/R) in this byte.
pub const COORDINATE_OFFSET: usize = 11;

/// How thoroughly [`Container::parse`] validates the input.
///
/// Both modes validate the header, chunk-table layout, section table,
/// extension fields and every bank structurally. They differ only in whether
/// every chunk digest and the root digest stored in the header are recomputed.
///
/// The enum is `#[non_exhaustive]` to allow stricter verification modes in the
/// future.
///
/// # Example
///
/// ```
/// use octant_data::{Container, DataError, Verify};
///
/// let error = Container::parse(&[], Verify::HeaderOnly).unwrap_err();
/// assert_eq!(error, DataError::Truncated { needed: 128, available: 0 });
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verify {
    /// Validate all structural invariants but skip chunk/root hashing.
    ///
    /// Use when the caller verified the whole file by another means (for
    /// example an external `SHA256SUMS` check) or during controlled fixture
    /// construction.
    HeaderOnly,
    /// Validate structure, hash every payload chunk and compare each chunk
    /// digest with the chunk table and the derived root with the header.
    ///
    /// A mismatch is reported as
    /// [`DataError::ChecksumMismatch`](crate::DataError::ChecksumMismatch).
    Payload,
}

/// Decoded fixed header of a container.
///
/// All offsets and lengths are absolute byte counts from the start of the file;
/// the fields are validated by [`Container::parse`] before a `Header` is handed
/// to the caller. `payload_sha256` is the root digest of the chunked SHA-256
/// tree over content `bytes[128..chunk_table_offset)`.
///
/// # Example
///
/// ```
/// use octant_data::{Container, DataError, Verify};
///
/// let error = Container::parse(&[], Verify::HeaderOnly).unwrap_err();
/// assert!(matches!(error, DataError::Truncated { .. }));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// Container format version (always `6`).
    pub format_version: u16,
    /// Size of one section record in bytes (128).
    pub section_len: usize,
    /// Feature flags (bit 0: metadata, bit 1: index, bit 2: chunked SHA-256).
    pub flags: u32,
    /// Informational theory identifier.
    pub theory_id: u16,
    /// Total file length in bytes (multiple of 64).
    pub total_len: u64,
    /// Offset of the section table (always 128).
    pub section_table_offset: u64,
    /// Length of the section table in bytes.
    pub section_table_len: u64,
    /// Number of sections.
    pub section_count: u32,
    /// Required feature bits checked against
    /// [`SUPPORTED_FEATURES_V6`](crate::SUPPORTED_FEATURES_V6).
    pub required_features: u32,
    /// Root SHA-256 digest over the chunk digests (chunked integrity tree).
    pub payload_sha256: [u8; 32],
    /// Offset of optional metadata, or zero.
    pub metadata_offset: u64,
    /// Length of optional metadata, or zero.
    pub metadata_len: u64,
    /// Offset of the optional `OCTIDX1` index blob, or zero.
    pub index_offset: u64,
    /// Length of the optional index blob in bytes, or zero.
    pub index_len: u64,
    /// Absolute offset of the chunk digest table (>= 128, 64-byte aligned).
    pub chunk_table_offset: u64,
}

impl Header {
    /// Returns whether the container carries a metadata blob.
    #[must_use]
    pub const fn has_metadata(&self) -> bool {
        self.metadata_len != 0
    }

    /// Returns whether the container carries an `OCTIDX1` index blob.
    #[must_use]
    pub const fn has_index(&self) -> bool {
        self.index_len != 0
    }

    /// Returns the length of hashed content `bytes[128..chunk_table_offset)`.
    #[must_use]
    pub const fn hashed_len(&self) -> u64 {
        // Validated headers always have chunk_table_offset > 128.
        self.chunk_table_offset.saturating_sub(HEADER_LEN as u64)
    }

    /// Returns the number of 4 MiB chunks covering the content.
    #[must_use]
    pub const fn chunk_count(&self) -> u64 {
        self.hashed_len().div_ceil(CHUNK_SIZE as u64)
    }
}

/// Calibration description of a section.
///
/// A section may store a constant bias and a set of partial derivatives so
/// that the evaluator can compute `A_eff = A + cal.b + Σ cal.partials[k] * Δ`.
/// Uncalibrated series carry [`Calibration::NONE`]. `kind` is the stable
/// `cal_kind` identifier (`0` none, `1` ELP82B main problem); `param_ids`
/// names the calibration parameters (see [`crate::ids::calibration_param_id`])
/// for the first `count` entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Calibration {
    /// Calibration kind: `0` = none, `1` = ELP82B main problem.
    pub kind: u8,
    /// Number of stored partial derivatives (`0..=MAX_CALIBRATION_PARAMS`).
    pub count: u8,
    /// Parameter identifiers for the first `count` partial derivatives.
    pub param_ids: [u8; MAX_CALIBRATION_PARAMS],
}

impl Calibration {
    /// No calibration: no bias and no partial derivatives.
    pub const NONE: Self = Self {
        kind: 0,
        count: 0,
        param_ids: [0; MAX_CALIBRATION_PARAMS],
    };

    /// Returns whether the section carries calibration data.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the parameter identifiers that are in use.
    ///
    /// Yields the first `count` entries of `param_ids`. If a hand-built value
    /// has `count > MAX_CALIBRATION_PARAMS`, an empty slice is returned rather
    /// than panicking; the parser never produces such a value.
    #[must_use]
    pub fn parameter_ids(&self) -> &[u8] {
        let count = self.count as usize;
        if count <= MAX_CALIBRATION_PARAMS {
            &self.param_ids[..count]
        } else {
            &[]
        }
    }
}

/// A decoded v4 section record with its bank bytes.
///
/// A section describes one series or numerical bank of one body/target/center
/// and one coordinate component. All identifier fields are raw container values
/// (see [`crate::ids`]); the typed accessors [`Section::time_unit`],
/// [`Section::bank_kind`], [`Section::bank_mode`] and
/// [`Section::numeric_encoding`] decode the raw bytes. `validity_start` and
/// `validity_end` are Julian dates in `time_scale`; `term_offset`/`term_len`
/// are absolute file offsets/bytes of the bank; `coordinate` is 1-based and
/// validated against the coordinate system's dimension count.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section<'a> {
    /// Global body identifier (`1..=12` canonical; `0` allowed for a generic
    /// numeric NAIF target).
    pub body_id: u16,
    /// Legacy Octant frame identifier alias (`frame_id` when `frame_scheme = 0`).
    pub frame: u8,
    /// Reference frame scheme: `0` = Octant legacy frame id, `1` = NAIF frame.
    pub frame_scheme: u8,
    /// Coordinate system identifier.
    pub coordinate_system: u8,
    /// Units identifier.
    pub units: u16,
    /// Time scale identifier.
    pub time_scale: u8,
    /// Series kind identifier (`1..=3` analytical, `4..=8` numerical).
    pub kind: u8,
    /// Term schema identifier (always `9` in v6).
    pub term_schema: u16,
    /// Bank kind: `1` analytical (`OCTBANK5`), `2` numerical (`OCTNUM5`),
    /// `3` catalog (`OCTCAT1`), `4` aux table (`OCTAUX1`).
    pub bank_kind: u8,
    /// Power of `T` applied to the whole analytical series (`t_power`).
    pub alpha: u8,
    /// Coordinate index inside the coordinate system (1-based).
    pub coordinate: u8,
    /// Frame identifier: legacy Octant id for `frame_scheme = 0`, otherwise a
    /// NAIF frame id.
    pub frame_id: i32,
    /// Validity interval start as a Julian date in `time_scale`.
    pub validity_start: f64,
    /// Validity interval end as a Julian date in `time_scale`.
    pub validity_end: f64,
    /// Absolute offset of the bank (64-byte aligned).
    pub term_offset: u64,
    /// Length of the bank in bytes (64-byte multiple).
    pub term_len: u64,
    /// Number of terms/records in the bank.
    pub term_count: u64,
    /// NAIF target identifier (`0` for analytical sections).
    pub target: i32,
    /// NAIF center identifier (`0` for analytical sections).
    pub center: i32,
    /// Series index inside one body/pair.
    pub series_id: u32,
    /// Raw section flags (`bit0` body_id alias, `bit1` preferred).
    pub flags: u32,
    /// Catalog of fundamental arguments (`0` = custom, `1..=6` = ELP82B,
    /// ELP/MPP02, VSOP2013/2010 and TOP2013/2010).
    pub arg_set: u8,
    /// Parameter set selector (`0` = theory default, `1..=4` = ELP calibration
    /// sets, `5..=6` = INPOP10a/DE405 planetary masses).
    pub param_set: u8,
    /// Number of fundamental arguments used by the terms (`0..=17`).
    pub arg_count: u8,
    /// Maximum power of `t` in the argument polynomials (`0..=4`).
    pub arg_max_power: u8,
    /// Fundamental argument identifiers; the first `arg_count` entries are
    /// meaningful, the rest are zero.
    pub arg_ids: [u8; MAX_ARGUMENTS],
    /// Number of stored source coefficients B1..B6 (`0..=6`).
    pub coef_count: u8,
    /// Calibration metadata.
    pub cal: Calibration,
    /// Whether each term stores an optional period in years.
    pub has_period: bool,
    /// Raw bank bytes (analytical `OCTBANK5` or numerical `OCTNUM5`).
    pub terms: &'a [u8],
    /// Body-level `(phi0, phi1)` argument table shared by analytical banks.
    ///
    /// Empty for per-term/multi-argument and numerical banks.
    pub shared_args: &'a [u8],
    /// Raw section record bytes (128 bytes).
    raw: &'a [u8],
    /// Raw `time_unit` byte (offset 71).
    time_unit: u8,
    /// Raw `bank_mode` field (offset 68, `u16`).
    bank_mode: u16,
}

impl<'a> Section<'a> {
    pub(crate) fn decode(bytes: &'a [u8], index: usize) -> Option<Self> {
        let table_offset = index.checked_mul(SECTION_LEN)?.checked_add(HEADER_LEN)?;
        let raw = bytes.get(table_offset..table_offset.checked_add(SECTION_LEN)?)?;

        let body_id = read_u16(raw, 0)?;
        let frame_scheme = *raw.get(2)?;
        let coordinate_system = *raw.get(3)?;
        let units = read_u16(raw, 4)?;
        let time_scale = *raw.get(6)?;
        let kind = *raw.get(7)?;
        let term_schema = read_u16(raw, 8)?;
        let bank_kind = *raw.get(10)?;
        let coordinate = *raw.get(11)?;
        let frame_id = read_i32(raw, 12)?;
        let validity_start = read_f64(raw, 16)?;
        let validity_end = read_f64(raw, 24)?;
        let term_offset = read_u64(raw, 32)?;
        let term_len = read_u64(raw, 40)?;
        let term_count = read_u64(raw, 48)?;
        let target = read_i32(raw, 56)?;
        let center = read_i32(raw, 60)?;
        let series_id = read_u32(raw, 64)?;
        let bank_mode = read_u16(raw, 68)?;
        let alpha = *raw.get(70)?;
        let time_unit = *raw.get(71)?;
        let flags = read_u32(raw, 72)?;

        let arg_count = *raw.get(80)?;
        let coef_count = *raw.get(81)?;
        let arg_set = *raw.get(82)?;
        let param_set = *raw.get(83)?;
        let mut arg_ids = [0_u8; MAX_ARGUMENTS];
        arg_ids.copy_from_slice(raw.get(84..84 + MAX_ARGUMENTS)?);
        let arg_max_power = *raw.get(101)?;
        let cal_kind = *raw.get(102)?;
        let cal_count = *raw.get(103)?;
        let has_period = *raw.get(104)? != 0;
        let mut param_ids = [0_u8; MAX_CALIBRATION_PARAMS];
        param_ids.copy_from_slice(raw.get(105..105 + MAX_CALIBRATION_PARAMS)?);

        let start = usize::try_from(term_offset).ok()?;
        let len = usize::try_from(term_len).ok()?;
        let terms = bytes.get(start..start.checked_add(len)?)?;

        let shared_args = if term_schema == TermSchema::UniversalV6.id()
            && bank_kind == BankKind::Analytical.id()
        {
            schema6_shared_table(bytes, terms)
        } else {
            &[]
        };
        let frame =
            if frame_scheme == crate::ids::FRAME_SCHEME_OCTANT && (1..=255).contains(&frame_id) {
                frame_id as u8
            } else {
                0
            };

        Some(Self {
            body_id,
            frame,
            frame_scheme,
            coordinate_system,
            units,
            time_scale,
            kind,
            term_schema,
            bank_kind,
            alpha,
            coordinate,
            frame_id,
            validity_start,
            validity_end,
            term_offset,
            term_len,
            term_count,
            target,
            center,
            series_id,
            flags,
            arg_set,
            param_set,
            arg_count,
            arg_max_power,
            arg_ids,
            coef_count,
            cal: Calibration {
                kind: cal_kind,
                count: cal_count,
                param_ids,
            },
            has_period,
            terms,
            shared_args,
            raw,
            time_unit,
            bank_mode,
        })
    }

    pub(crate) fn decode_table(bytes: &'a [u8], index: usize) -> Option<Self> {
        Self::decode(bytes, index)
    }

    /// Returns the independent-variable unit of the bank.
    #[must_use]
    pub fn time_unit(&self) -> Option<TimeUnit> {
        TimeUnit::from_id(self.time_unit)
    }

    /// Returns the raw `time_unit` byte (offset 71 of the section record).
    #[must_use]
    pub const fn time_unit_id(&self) -> u8 {
        self.time_unit
    }

    /// Returns the bank kind of the section.
    #[must_use]
    pub fn bank_kind(&self) -> Option<BankKind> {
        BankKind::from_id(self.bank_kind)
    }

    /// Returns the analytical bank layout selector.
    ///
    /// Returns `None` for numerical sections and for hand-built values with an
    /// unknown selector.
    #[must_use]
    pub fn bank_mode(&self) -> Option<BankMode> {
        if self.bank_kind != BankKind::Analytical.id() || self.bank_mode > u16::from(u8::MAX) {
            return None;
        }
        BankMode::from_id(self.bank_mode as u8)
    }

    /// Returns the raw `bank_mode` field (offset 68, `u16`).
    #[must_use]
    pub const fn bank_mode_id(&self) -> u16 {
        self.bank_mode
    }

    /// Returns the numerical encoding of a numerical section.
    #[must_use]
    pub fn numeric_encoding(&self) -> Option<NumericEncoding> {
        if self.bank_kind != BankKind::Numerical.id() {
            return None;
        }
        NumericEncoding::from_id(self.bank_mode)
    }

    /// Returns the sorted key of the section:
    /// `(body_id, target, center, frame_scheme, frame_id, coordinate,
    /// series_id, alpha)`.
    ///
    /// Sections in a validated container are strictly increasing by this key.
    #[must_use]
    pub const fn key(&self) -> (u16, i32, i32, u8, i32, u8, u32, u8) {
        (
            self.body_id,
            self.target,
            self.center,
            self.frame_scheme,
            self.frame_id,
            self.coordinate,
            self.series_id,
            self.alpha,
        )
    }

    /// Returns the decoded bank view for this section.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::UnsupportedTermSchema`] for an unknown schema,
    /// [`DataError::UnsupportedBankKind`] for an unknown bank kind and the
    /// errors of [`Section::schema6_bank`] or [`Section::numeric_bank`].
    pub fn terms_view(&self) -> Result<TermView<'a>, DataError> {
        if self.term_schema != TermSchema::UniversalV6.id() {
            return Err(DataError::UnsupportedTermSchema {
                found: self.term_schema,
            });
        }
        match BankKind::from_id(self.bank_kind) {
            Some(BankKind::Analytical) => Ok(TermView::Schema6(self.schema6_bank()?)),
            Some(BankKind::Numerical) => {
                let bank = self.numeric_bank().ok_or(DataError::CorruptSection)?;
                Ok(TermView::Numeric(bank))
            }
            Some(BankKind::Catalog) => Ok(TermView::Catalog(self.catalog_bank()?)),
            Some(BankKind::AuxTable) => Ok(TermView::Aux(self.aux_bank()?)),
            None => Err(DataError::UnsupportedBankKind {
                found: self.bank_kind,
            }),
        }
    }

    /// Returns the unified analytical bank (`OCTBANK5`) of this section.
    ///
    /// The bank is exposed as either [`LinearView`] or [`MultiArgView`] via
    /// [`Schema6Bank::view`]. The returned value borrows the same bytes as
    /// `self` and performs no allocation.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::UnsupportedTermSchema`] for other schemas,
    /// [`DataError::UnsupportedBankKind`] when the section is numerical,
    /// [`DataError::UnsupportedBankVersion`] for a revision other than `4`,
    /// [`DataError::BadBankFlags`]/[`DataError::BadBankMode`] for inconsistent
    /// flags/mode, [`DataError::BadArgumentCount`] for a bad multi-argument
    /// count and [`DataError::CorruptSection`] (or another specific variant)
    /// when the bank header, magic, planes or padding are inconsistent.
    pub fn schema6_bank(&self) -> Result<Schema6Bank<'a>, DataError> {
        if self.term_schema != TermSchema::UniversalV6.id() {
            return Err(DataError::UnsupportedTermSchema {
                found: self.term_schema,
            });
        }
        if self.bank_kind != BankKind::Analytical.id() {
            return Err(DataError::UnsupportedBankKind {
                found: self.bank_kind,
            });
        }
        Schema6Bank::parse(self)
    }

    /// Returns the validated numerical bank (`OCTNUM5`) of this section, or
    /// `None` when the section is analytical or its header cannot be decoded.
    ///
    /// Containers produced by [`Container::parse`] have already validated the
    /// bank, so this is a fast O(1) header decode without rescans.
    #[must_use]
    pub fn numeric_bank(&self) -> Option<NumericBank<'a>> {
        if self.term_schema != TermSchema::UniversalV6.id()
            || self.bank_kind != BankKind::Numerical.id()
        {
            return None;
        }
        NumericBank::decode(self).ok()
    }

    /// Returns the validated numerical bank or a typed error.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::UnsupportedTermSchema`] or
    /// [`DataError::UnsupportedBankKind`] when the section is not numerical,
    /// or the header errors of the numeric bank decoder.
    pub fn try_numeric_bank(&self) -> Result<NumericBank<'a>, DataError> {
        if self.term_schema != TermSchema::UniversalV6.id() {
            return Err(DataError::UnsupportedTermSchema {
                found: self.term_schema,
            });
        }
        if self.bank_kind != BankKind::Numerical.id() {
            return Err(DataError::UnsupportedBankKind {
                found: self.bank_kind,
            });
        }
        NumericBank::decode(self)
    }

    /// Returns the validated small-body catalog bank (`OCTCAT1`) of this
    /// section.
    ///
    /// Containers produced by [`Container::parse`] have already validated the
    /// bank, so this re-decodes the header and returns a zero-copy view.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::UnsupportedTermSchema`] for an unknown schema,
    /// [`DataError::UnsupportedBankKind`] when the section is not a catalog,
    /// or the catalog validation errors documented on
    /// [`CatalogBank::from_section`].
    pub fn catalog_bank(&self) -> Result<CatalogBank<'a>, DataError> {
        CatalogBank::from_section(self)
    }

    /// Returns the validated auxiliary bank (`OCTAUX1`) of this section.
    ///
    /// Containers produced by [`Container::parse`] have already validated the
    /// bank, so this re-decodes the header and returns a zero-copy view.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::UnsupportedTermSchema`],
    /// [`DataError::UnsupportedBankKind`], [`DataError::InvalidSection`],
    /// [`DataError::BadBankMode`], or the validation errors documented on
    /// [`AuxBank::from_section`].
    pub fn aux_bank(&self) -> Result<AuxBank<'a>, DataError> {
        AuxBank::from_section(self)
    }

    /// Returns the validated PCK orientation payload (`OCTPCK1`) of this
    /// auxiliary section.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Section::aux_bank`] and
    /// [`DataError::UnsupportedAuxSchema`] when the section is not a PCK
    /// orientation bank (`aux_kind = 3`, `aux_schema = 1`).
    pub fn pck_bank(&self) -> Result<PckBank<'a>, DataError> {
        self.aux_bank()?.pck_orientation()
    }

    /// Returns the validated star catalog payload (`OCTSTR1`) of this
    /// auxiliary section.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Section::aux_bank`] and
    /// [`DataError::UnsupportedAuxSchema`] when the section is not a star
    /// catalog bank (`aux_kind = 4`, `aux_schema = 1`).
    pub fn star_catalog(&self) -> Result<StarCatalogBank<'a>, DataError> {
        self.aux_bank()?.star_catalog()
    }

    /// Returns whether the raw service-reserved section bytes are all zero.
    pub(crate) fn service_reserved_zero(&self) -> bool {
        self.raw
            .get(76..80)
            .is_some_and(|reserved| reserved.iter().all(|byte| *byte == 0))
            && self
                .raw
                .get(80..113)
                .is_some_and(|extension| extension.iter().all(|byte| *byte == 0))
            && self
                .raw
                .get(113..SECTION_LEN)
                .is_some_and(|reserved| reserved.iter().all(|byte| *byte == 0))
    }
}

/// Iterator over the sections of a container.
///
/// Yields [`Section`] values in table order. It implements
/// [`ExactSizeIterator`]; the range may also be a sub-range of the table (for
/// example from [`Container::sections_for_body`]).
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
///
/// Constructed only by [`Container::parse`], which validates the header and
/// every section. The container borrows the input bytes and provides O(1)
/// indexed access, binary-search lookup by body or full section key, and
/// zero-copy term views.
///
/// The sequential parser (every `no_std` build, the default `std` build without
/// `parallel`, and small containers) allocates nothing. With the `std` and
/// `parallel` features, containers of at least 2 MiB with at least two sections
/// validate their per-section checks on a rayon pool, which allocates a small
/// per-section result vector and, on first use, the global pool's worker
/// threads; the resulting [`Container`] itself owns no heap storage. On that
/// path [`Verify::Payload`] computes the payload SHA-256 concurrently with
/// structural validation, without changing error priority.
///
/// # Example
///
/// ```
/// use octant_data::{Container, DataError, Verify};
///
/// // An empty slice is rejected before any offsets are read.
/// let error = Container::parse(&[], Verify::HeaderOnly).unwrap_err();
/// assert_eq!(error, DataError::Truncated { needed: 128, available: 0 });
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Container<'a> {
    bytes: &'a [u8],
    header: Header,
}

impl<'a> Container<'a> {
    /// Parses and validates a container.
    ///
    /// The input may be any byte slice, aligned or not; decoding is
    /// little-endian and checked. Validation covers the header, section table,
    /// extension fields, bank headers/flags/planes, section ordering, disjoint
    /// term ranges, non-finite terms and metadata bounds. With
    /// [`Verify::Payload`] the payload SHA-256 is checked as well; the check
    /// can be skipped with [`Verify::HeaderOnly`] when the caller verifies the
    /// whole file by other means.
    ///
    /// Validation is allocation-free and sequential in every `no_std` build,
    /// in the default build without the `parallel` feature, and for containers
    /// below the parallel threshold. With `std` and `parallel`, containers of
    /// at least 2 MiB with at least two sections validate their independent
    /// per-section checks on a rayon pool; cross-section checks stay sequential
    /// and errors are reported in table order exactly as in the sequential
    /// path. On that same path [`Verify::Payload`] overlaps the sequential
    /// payload chunk/root verification with structural validation; structural errors still take
    /// priority over [`DataError::ChecksumMismatch`], exactly as in the
    /// sequential path.
    ///
    /// # Errors
    ///
    /// Returns a [`DataError`] for any structural problem: truncation, bad
    /// magic/version/endianness, unaligned or overlapping ranges, unknown
    /// identifiers, malformed section extensions, analytical/numerical banks, invalid
    /// validity windows, unsorted/duplicated sections, inconsistent body
    /// metadata, non-finite terms, or a payload checksum mismatch.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_data::{Container, DataError, Verify};
    ///
    /// let error = Container::parse(&[], Verify::Payload).unwrap_err();
    /// assert_eq!(error, DataError::Truncated { needed: 128, available: 0 });
    /// ```
    pub fn parse(bytes: &'a [u8], verify: Verify) -> Result<Self, DataError> {
        let header = Header::parse(bytes)?;
        let container = Self { bytes, header };

        // For large payloads payload verification is overlapped with the
        // parallel structural validation on the same rayon pool. Validation
        // errors still take priority over a checksum mismatch, matching the
        // sequential order exactly.
        #[cfg(all(feature = "std", feature = "parallel"))]
        if verify == Verify::Payload && container.parallel_validation_enabled() {
            ensure_parallel_pool();
            let (verification, validation) = rayon::join(
                || verify_payload_digest(bytes, &header),
                || {
                    container.validate_sections()?;
                    container.validate_index()
                },
            );
            validation?;
            verification?;
            return Ok(container);
        }

        container.validate_sections()?;
        container.validate_index()?;

        if verify == Verify::Payload {
            verify_payload_digest(bytes, &header)?;
        }

        Ok(container)
    }

    /// Verifies the chunk digest table and root digest of this container.
    ///
    /// Structural validation has already been performed by
    /// [`Container::parse`]; this checks every 4 MiB chunk against the stored
    /// chunk table and recomputes the root digest stored in the header. With
    /// the `std` and `parallel` features containers with more than one chunk
    /// are hashed concurrently on a rayon pool; single-chunk and sequential
    /// paths allocate nothing.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::ChecksumMismatch`] when a chunk digest or the root
    /// digest does not match.
    pub fn verify_payload(&self) -> Result<(), DataError> {
        verify_payload_digest(self.bytes, &self.header)
    }

    /// Returns the decoded and validated header.
    #[must_use]
    pub const fn header(&self) -> &Header {
        &self.header
    }

    /// Returns the original byte slice without copying.
    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the number of sections in the table.
    ///
    /// The parser enforces that this is non-zero.
    #[must_use]
    pub fn section_count(&self) -> usize {
        self.header.section_count as usize
    }

    /// Returns the section at `index`, or `None` when `index` is out of bounds.
    ///
    /// The record was already validated by [`Container::parse`]; this only
    /// decodes it again into a owned [`Section`] value.
    #[must_use]
    pub fn section(&self, index: usize) -> Option<Section<'a>> {
        if index >= self.section_count() {
            return None;
        }
        Section::decode(self.bytes, index)
    }

    /// Iterates over all sections in table order.
    ///
    /// Table order is the sorted `(body_id, coordinate, series_id, alpha)`
    /// order enforced by the parser.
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

    /// Finds the first section with body, coordinate index and power of `T`.
    ///
    /// The lookup is a linear scan and ignores `series_id`; use
    /// [`Container::find_series`] to select a series or perform a binary search.
    /// `coordinate` is the 1-based coordinate component index.
    #[must_use]
    pub fn find(&self, body_id: u16, coordinate: u8, alpha: u8) -> Option<Section<'a>> {
        self.sections()
            .find(|s| s.body_id == body_id && s.coordinate == coordinate && s.alpha == alpha)
    }

    /// Finds a section by body, coordinate index, series and power of `T`.
    ///
    /// The lookup scans the contiguous run of sections of `body_id`. Passing
    /// `series_id = 0` addresses single-series data. Returns `None` when the
    /// key is absent. For the full v6 key use [`Container::find_key`].
    #[must_use]
    pub fn find_series(
        &self,
        body_id: u16,
        coordinate: u8,
        series_id: u32,
        alpha: u8,
    ) -> Option<Section<'a>> {
        self.sections_for_body(body_id).find(|section| {
            section.coordinate == coordinate
                && section.series_id == series_id
                && section.alpha == alpha
        })
    }

    /// Finds a section by its full sorted v6 key.
    ///
    /// The key is `(body_id, target, center, frame_scheme, frame_id,
    /// coordinate, series_id, alpha)`. The lookup is a binary search.
    #[must_use]
    pub fn find_key(&self, key: (u16, i32, i32, u8, i32, u8, u32, u8)) -> Option<Section<'a>> {
        let mut low = 0;
        let mut high = self.section_count();
        while low < high {
            let middle = low + (high - low) / 2;
            let found = self.section(middle)?.key();
            if found < key {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        self.section(low).filter(|section| section.key() == key)
    }

    /// Iterates over all sections whose `(target, center)` matches.
    ///
    /// The iterator is lazy and allocation-free; it scans the section table
    /// and yields matching sections in table order.
    pub fn sections_for_pair(
        &self,
        target: i32,
        center: i32,
    ) -> impl Iterator<Item = Section<'a>> + 'a {
        let bytes = self.bytes;
        let count = self.section_count();
        (0..count).filter_map(move |index| {
            let section = Section::decode(bytes, index)?;
            (section.target == target && section.center == center).then_some(section)
        })
    }

    /// Returns whether any section belongs to `body_id`.
    #[must_use]
    pub fn has_body(&self, body_id: u16) -> bool {
        self.sections_for_body(body_id).next().is_some()
    }

    /// Returns the validity interval of `body_id`, if present.
    ///
    /// The endpoints are `(start, end)` Julian dates in the section's
    /// `time_scale`, inclusive and finite. For numerical sections of one body
    /// different targets/pairs may have different windows; the first section is
    /// returned.
    #[must_use]
    pub fn body_validity(&self, body_id: u16) -> Option<(f64, f64)> {
        self.sections_for_body(body_id)
            .next()
            .map(|s| (s.validity_start, s.validity_end))
    }

    /// Returns the optional metadata blob.
    ///
    /// Returns `None` when the header has no metadata (`metadata_len == 0`).
    /// The blob is otherwise a borrowed sub-slice of the input bytes with the
    /// bounds validated during parsing.
    #[must_use]
    pub fn metadata(&self) -> Option<&'a [u8]> {
        if self.header.metadata_len == 0 {
            return None;
        }
        let start = usize::try_from(self.header.metadata_offset).ok()?;
        let len = usize::try_from(self.header.metadata_len).ok()?;
        self.bytes.get(start..start.checked_add(len)?)
    }

    /// Returns the raw optional container index bytes (`OCTIDX1`).
    #[must_use]
    pub fn index_bytes(&self) -> Option<&'a [u8]> {
        if self.header.index_len == 0 {
            return None;
        }
        let start = usize::try_from(self.header.index_offset).ok()?;
        let len = usize::try_from(self.header.index_len).ok()?;
        self.bytes.get(start..start.checked_add(len)?)
    }

    /// Returns the decoded optional container index (`OCTIDX1`).
    #[must_use]
    pub fn index(&self) -> Option<ContainerIndex<'a>> {
        let bytes = self.index_bytes()?;
        ContainerIndex::parse(bytes, self).ok()
    }

    /// Returns the validated catalog bank (`OCTCAT1`) of section
    /// `section_index`.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::InvalidSection`] when `section_index` is out of
    /// bounds, [`DataError::UnsupportedBankKind`] when the section is not a
    /// catalog, or any error of [`Section::catalog_bank`].
    pub fn catalog_bank(&self, section_index: usize) -> Result<CatalogBank<'a>, DataError> {
        let section = self
            .section(section_index)
            .ok_or(DataError::InvalidSection)?;
        section.catalog_bank()
    }

    /// Returns the validated auxiliary bank (`OCTAUX1`) of section
    /// `section_index`.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::InvalidSection`] when `section_index` is out of
    /// bounds, [`DataError::UnsupportedBankKind`] when the section is not an
    /// auxiliary bank, or any error of [`Section::aux_bank`].
    pub fn aux_bank(&self, section_index: usize) -> Result<AuxBank<'a>, DataError> {
        let section = self
            .section(section_index)
            .ok_or(DataError::InvalidSection)?;
        section.aux_bank()
    }

    /// Returns the validated PCK orientation payload (`OCTPCK1`) of section
    /// `section_index`.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::InvalidSection`] when `section_index` is out of
    /// bounds, or any error of [`Section::pck_bank`].
    pub fn pck_bank(&self, section_index: usize) -> Result<PckBank<'a>, DataError> {
        let section = self
            .section(section_index)
            .ok_or(DataError::InvalidSection)?;
        section.pck_bank()
    }

    /// Returns the validated star catalog payload (`OCTSTR1`) of the service
    /// section with `series_id = 5` (`service_id::STAR_CATALOG`).
    ///
    /// # Errors
    ///
    /// Returns [`DataError::InvalidSection`] when no star catalog service
    /// section exists, [`DataError::UnsupportedBankKind`] when the service
    /// section is not an auxiliary table bank, or any error of
    /// [`Section::star_catalog`].
    pub fn star_catalog(&self) -> Result<StarCatalogBank<'a>, DataError> {
        let section = self
            .service(crate::ids::service_id::STAR_CATALOG)
            .ok_or(DataError::InvalidSection)?;
        if section.bank_kind != BankKind::AuxTable.id() {
            return Err(DataError::UnsupportedBankKind {
                found: section.bank_kind,
            });
        }
        section.star_catalog()
    }

    /// Finds a service section by its `service_id` (`section.series_id`) in
    /// `O(log n)`.
    ///
    /// Service sections use the key `(0, 0, 0, 0, 0, 0, service_id, 0)`.
    /// Returns `None` when no catalog or auxiliary section has that service id.
    #[must_use]
    pub fn service(&self, service_id: u32) -> Option<Section<'a>> {
        let section = self.find_key((0, 0, 0, 0, 0, 0, service_id, 0))?;
        matches!(
            BankKind::from_id(section.bank_kind),
            Some(BankKind::Catalog | BankKind::AuxTable)
        )
        .then_some(section)
    }

    /// Iterates over all service sections (`bank_kind = 3` catalog or
    /// `bank_kind = 4` auxiliary tables) in table order.
    pub fn services(&self) -> impl Iterator<Item = Section<'a>> + 'a {
        self.sections().filter(|section| {
            matches!(
                BankKind::from_id(section.bank_kind),
                Some(BankKind::Catalog | BankKind::AuxTable)
            )
        })
    }

    fn validate_index(&self) -> Result<(), DataError> {
        if let Some(bytes) = self.index_bytes() {
            ContainerIndex::parse(bytes, self)?;
        }
        Ok(())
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

        let terms_end = self.header.chunk_table_offset;

        if terms_start > terms_end {
            return Err(DataError::SectionOverlap);
        }

        // Per-section validation is independent, so a large container may run
        // it on a rayon pool. The results are collected in table order and the
        // cross-section pass below still runs sequentially, so the reported
        // error is exactly the first one the sequential loop would hit.
        #[cfg(all(feature = "std", feature = "parallel"))]
        if self.parallel_validation_enabled() {
            ensure_parallel_pool();
            use rayon::prelude::*;
            let threads = rayon::current_num_threads();
            let chunk_parallel = self.section_count() < threads.saturating_mul(2);
            let results: Vec<Result<u64, DataError>> = (0..self.section_count())
                .into_par_iter()
                .map(|index| {
                    let section = self.section(index).ok_or(DataError::InvalidSection)?;
                    self.validate_section(&section, terms_start, terms_end, chunk_parallel)
                })
                .collect();
            let mut previous: Option<Section<'a>> = None;
            let mut previous_term_end = terms_start;
            let mut shared_table: Option<(u64, usize)> = None;
            for (index, result) in results.into_iter().enumerate() {
                let section_term_end = result?;
                let section = self.section(index).ok_or(DataError::InvalidSection)?;
                self.validate_section_order(
                    &section,
                    section_term_end,
                    &mut previous,
                    &mut previous_term_end,
                    &mut shared_table,
                )?;
            }
            return self.check_payload_tail(previous_term_end);
        }

        let mut previous: Option<Section<'a>> = None;
        let mut previous_term_end = terms_start;
        // Argument table of the current body: `(args_off, argument_count)`.
        // Every analytical shared-table section of one body must reference the
        // same table, and the first such section must own it.
        let mut shared_table: Option<(u64, usize)> = None;

        for index in 0..self.section_count() {
            let section = self.section(index).ok_or(DataError::InvalidSection)?;
            let section_term_end =
                self.validate_section(&section, terms_start, terms_end, false)?;
            self.validate_section_order(
                &section,
                section_term_end,
                &mut previous,
                &mut previous_term_end,
                &mut shared_table,
            )?;
        }
        self.check_payload_tail(previous_term_end)
    }

    fn check_payload_tail(&self, last_term_end: u64) -> Result<(), DataError> {
        let metadata_end = if self.header.metadata_len == 0 {
            0
        } else {
            self.header
                .metadata_offset
                .checked_add(self.header.metadata_len)
                .ok_or(DataError::InvalidHeader)?
        };
        let index_end = if self.header.index_len == 0 {
            0
        } else {
            self.header
                .index_offset
                .checked_add(self.header.index_len)
                .ok_or(DataError::InvalidHeader)?
        };
        let end = last_term_end.max(metadata_end).max(index_end);
        let tail = self
            .header
            .chunk_table_offset
            .checked_sub(end)
            .ok_or(DataError::InvalidHeader)?;
        if tail >= 64 {
            return Err(DataError::InvalidHeader);
        }
        let start = usize::try_from(end).map_err(|_| DataError::InvalidHeader)?;
        let content_end = usize::try_from(self.header.chunk_table_offset)
            .map_err(|_| DataError::InvalidHeader)?;
        if self
            .bytes
            .get(start..content_end)
            .is_none_or(|bytes| bytes.iter().any(|byte| *byte != 0))
        {
            return Err(DataError::InvalidHeader);
        }
        Ok(())
    }

    /// Applies the cross-section checks for one already validated section.
    ///
    /// Kept sequential in both validation paths so ordering, shared-table
    /// ownership and overlap errors keep their exact table-order priority.
    fn validate_section_order(
        &self,
        section: &Section<'a>,
        section_term_end: u64,
        previous: &mut Option<Section<'a>>,
        previous_term_end: &mut u64,
        shared_table: &mut Option<(u64, usize)>,
    ) -> Result<(), DataError> {
        if section.term_offset < *previous_term_end {
            return Err(DataError::SectionOverlap);
        }

        if previous
            .as_ref()
            .is_some_and(|previous| previous.body_id != section.body_id)
        {
            *shared_table = None;
        }

        if section.bank_kind == BankKind::Analytical.id() {
            if let Some((offset, count)) = schema6_table_ref(section)? {
                let table_end = schema6_table_end(offset, count)?;
                let header_end = section
                    .term_offset
                    .checked_add(SCHEMA6_BANK_HEADER_LEN as u64)
                    .ok_or(DataError::CorruptSection)?;
                match *shared_table {
                    None => {
                        if offset % 8 != 0 || offset < header_end || table_end > section_term_end {
                            return Err(DataError::CorruptSection);
                        }
                        *shared_table = Some((offset, count));
                    }
                    Some(owner) if owner != (offset, count) => {
                        return Err(DataError::CorruptSection);
                    }
                    Some(_) => {}
                }
            }
        }

        if let Some(previous) = previous.as_ref() {
            if section.key() <= previous.key() {
                return Err(DataError::InvalidIndex);
            }
            if section.body_id == previous.body_id
                && section.bank_kind == BankKind::Analytical.id()
                && previous.bank_kind == BankKind::Analytical.id()
                && !self.compatible_body_metadata(section, previous)
            {
                return Err(DataError::InconsistentValidity {
                    body_id: section.body_id,
                });
            }
        }

        *previous_term_end = section_term_end;
        *previous = Some(*section);
        Ok(())
    }

    #[cfg(all(feature = "std", feature = "parallel"))]
    fn parallel_validation_enabled(&self) -> bool {
        self.bytes.len() >= PARALLEL_VALIDATION_MIN_BYTES
            && self.section_count() >= PARALLEL_VALIDATION_MIN_SECTIONS
    }

    /// Cross-section consistency required of analytical sections of one body.
    ///
    /// Sections of one body deliberately mix analytical layouts (ELP82B stores
    /// the main problem, planetary and tidal series separately), so only the
    /// observation metadata must agree.
    fn compatible_body_metadata(&self, section: &Section<'a>, previous: &Section<'a>) -> bool {
        section.frame_scheme == previous.frame_scheme
            && section.frame_id == previous.frame_id
            && section.coordinate_system == previous.coordinate_system
            && section.units == previous.units
            && section.time_scale == previous.time_scale
            && section.validity_start.to_bits() == previous.validity_start.to_bits()
            && section.validity_end.to_bits() == previous.validity_end.to_bits()
    }

    fn range_overlaps_special(&self, start: u64, end: u64) -> bool {
        let overlaps = |special_offset: u64, special_len: u64| -> bool {
            if special_len == 0 {
                return false;
            }
            let Some(special_end) = special_offset.checked_add(special_len) else {
                return true;
            };
            start < special_end && special_offset < end
        };
        overlaps(self.header.metadata_offset, self.header.metadata_len)
            || overlaps(self.header.index_offset, self.header.index_len)
    }

    fn validate_section(
        &self,
        section: &Section<'a>,
        terms_start: u64,
        terms_end: u64,
        chunk_parallel: bool,
    ) -> Result<u64, DataError> {
        if section.body_id > 12 {
            return Err(DataError::InvalidSection);
        }
        let bank_kind =
            BankKind::from_id(section.bank_kind).ok_or(DataError::UnsupportedBankKind {
                found: section.bank_kind,
            })?;
        if matches!(bank_kind, BankKind::Catalog | BankKind::AuxTable) {
            let section_term_end =
                self.validate_service_section(section, terms_start, terms_end)?;
            match bank_kind {
                BankKind::Catalog => {
                    if section.series_id != crate::ids::service_id::CATALOG {
                        return Err(DataError::InvalidSection);
                    }
                    let _bank = CatalogBank::from_section(section)?;
                    return Ok(section_term_end);
                }
                BankKind::AuxTable => {
                    let _bank = AuxBank::from_section(section)?;
                    return Ok(section_term_end);
                }
                _ => return Err(DataError::InvalidSection),
            }
        }
        let coordinate_system = CoordinateSystem::from_id(section.coordinate_system).ok_or(
            DataError::UnsupportedCoordinateSystem {
                found: section.coordinate_system,
            },
        )?;
        match section.frame_scheme {
            crate::ids::FRAME_SCHEME_OCTANT => {
                if !crate::ids::frame_id_known(section.frame)
                    || section.frame_id < 1
                    || section.frame_id > 5
                {
                    return Err(DataError::UnsupportedFrame {
                        found: section.frame,
                    });
                }
            }
            crate::ids::FRAME_SCHEME_NAIF => {
                if section.frame_id == 0 {
                    return Err(DataError::InvalidSection);
                }
            }
            found => {
                return Err(DataError::UnsupportedFrameScheme { found });
            }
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
        if section.term_schema != TermSchema::UniversalV6.id() {
            return Err(DataError::UnsupportedTermSchema {
                found: section.term_schema,
            });
        }
        TimeUnit::from_id(section.time_unit).ok_or(DataError::BadTimeUnit {
            found: section.time_unit,
        })?;
        if section.flags & !SECTION_FLAGS_KNOWN != 0 {
            return Err(DataError::InvalidSection);
        }
        if section.flags & SECTION_FLAG_BODY_ID_ALIAS != 0 && section.body_id == 0 {
            return Err(DataError::InvalidSection);
        }
        if section
            .raw
            .get(76..80)
            .is_none_or(|reserved| reserved.iter().any(|byte| *byte != 0))
            || section
                .raw
                .get(113..SECTION_LEN)
                .is_none_or(|reserved| reserved.iter().any(|byte| *byte != 0))
        {
            return Err(DataError::CorruptSection);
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
        if section.term_count == 0
            || section.term_len == 0
            || section.term_count > MAX_RECORDS_PER_BANK
        {
            return Err(DataError::InvalidSection);
        }
        if section.term_offset % 64 != 0 {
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
        if self.range_overlaps_special(section.term_offset, section_term_end) {
            return Err(DataError::SectionOverlap);
        }
        if section.term_len % 64 != 0 {
            return Err(DataError::CorruptSection);
        }

        match bank_kind {
            BankKind::Analytical => {
                if section.body_id == 0
                    || section.target != 0
                    || section.center != 0
                    || section.frame_scheme != crate::ids::FRAME_SCHEME_OCTANT
                {
                    return Err(DataError::InvalidSection);
                }
                if !matches!(
                    section.time_unit(),
                    Some(TimeUnit::Millennium | TimeUnit::Century)
                ) {
                    return Err(DataError::BadTimeUnit {
                        found: section.time_unit,
                    });
                }
                if section.bank_mode > u16::from(u8::MAX)
                    || BankMode::from_id(section.bank_mode as u8).is_none()
                {
                    return Err(DataError::BadBankMode {
                        found: section.bank_mode as u8,
                    });
                }
                if !matches!(
                    SeriesKind::from_id(section.kind),
                    Some(SeriesKind::Sine | SeriesKind::MultiArgCosine)
                ) {
                    return Err(DataError::UnsupportedSeriesKind {
                        found: section.kind,
                    });
                }
                validate_v2_extension(section)?;
                let bank = Schema6Bank::parse(section)?;
                match bank.view() {
                    Schema6View::Linear(_) => {
                        if section.kind != SeriesKind::Sine.id() {
                            return Err(DataError::UnsupportedSeriesKind {
                                found: section.kind,
                            });
                        }
                    }
                    Schema6View::MultiArg(_) => {
                        if !matches!(
                            SeriesKind::from_id(section.kind),
                            Some(SeriesKind::Sine | SeriesKind::MultiArgCosine)
                        ) {
                            return Err(DataError::UnsupportedSeriesKind {
                                found: section.kind,
                            });
                        }
                    }
                }
                if !bank.all_finite() {
                    return Err(non_finite(section));
                }
            }
            BankKind::Numerical => {
                if coordinate_system != CoordinateSystem::Xyz || section.coordinate != 1 {
                    return Err(DataError::InvalidSection);
                }
                if section.alpha != 0 {
                    return Err(DataError::InvalidSection);
                }
                if section.time_unit != TimeUnit::TdbSecond.id() {
                    return Err(DataError::BadTimeUnit {
                        found: section.time_unit,
                    });
                }
                if !matches!(SeriesKind::from_id(section.kind), Some(kind) if kind.id() >= 4) {
                    return Err(DataError::UnsupportedSeriesKind {
                        found: section.kind,
                    });
                }
                NumericEncoding::from_id(section.bank_mode).ok_or(
                    DataError::UnsupportedNumericEncoding {
                        found: section.bank_mode,
                    },
                )?;
                if section.arg_count != 0
                    || section.coef_count != 0
                    || section.arg_set != 0
                    || section.param_set != 0
                    || section.arg_max_power != 0
                    || section.cal.kind != 0
                    || section.cal.count != 0
                    || section.has_period
                    || section.arg_ids.iter().any(|id| *id != 0)
                    || section.cal.param_ids.iter().any(|id| *id != 0)
                {
                    return Err(DataError::CorruptSection);
                }
                let _bank = parse_numeric_bank(section, chunk_parallel)?;
            }
            BankKind::Catalog | BankKind::AuxTable => {
                // Service kinds are handled before the analytical/numerical
                // common checks; reaching this arm would require a new
                // BankKind variant without an update here.
                return Err(DataError::UnsupportedBankKind {
                    found: section.bank_kind,
                });
            }
        }

        Ok(section_term_end)
    }

    fn validate_service_section(
        &self,
        section: &Section<'a>,
        terms_start: u64,
        terms_end: u64,
    ) -> Result<u64, DataError> {
        if section.term_schema != TermSchema::UniversalV6.id() {
            return Err(DataError::UnsupportedTermSchema {
                found: section.term_schema,
            });
        }
        if section.flags != 0
            || section.body_id != 0
            || section.target != 0
            || section.center != 0
            || section.frame_scheme != 0
            || section.frame_id != 0
            || section.coordinate_system != 0
            || section.coordinate != 0
            || section.units != 0
            || section.time_scale != 0
            || section.time_unit != 0
            || section.kind != 0
            || section.alpha != 0
        {
            return Err(DataError::InvalidSection);
        }
        if !section.service_reserved_zero() {
            return Err(DataError::CorruptSection);
        }
        if section.series_id == 0 {
            return Err(DataError::InvalidSection);
        }
        let expected_mode = match BankKind::from_id(section.bank_kind) {
            Some(BankKind::Catalog) => Some(1_u16..=1_u16),
            Some(BankKind::AuxTable) => Some(1_u16..=u16::MAX),
            _ => None,
        };
        match expected_mode {
            Some(range)
                if section.bank_mode >= *range.start() && section.bank_mode <= *range.end() => {}
            _ => {
                let found = if section.bank_mode > u16::from(u8::MAX) {
                    u8::MAX
                } else {
                    section.bank_mode as u8
                };
                return Err(DataError::BadBankMode { found });
            }
        }
        if !section.validity_start.is_finite()
            || !section.validity_end.is_finite()
            || section.validity_start > section.validity_end
        {
            return Err(DataError::InvalidSection);
        }
        if section.term_count == 0
            || section.term_len == 0
            || section.term_count > MAX_RECORDS_PER_BANK
        {
            return Err(DataError::InvalidSection);
        }
        if section.term_offset % 64 != 0 {
            return Err(DataError::Unaligned);
        }
        if section.term_offset < terms_start {
            return Err(DataError::InvalidSection);
        }
        let end = section
            .term_offset
            .checked_add(section.term_len)
            .ok_or(DataError::InvalidSection)?;
        if end > terms_end {
            return Err(DataError::InvalidSection);
        }
        if self.range_overlaps_special(section.term_offset, end) {
            return Err(DataError::SectionOverlap);
        }
        if section.term_len % 64 != 0 {
            return Err(DataError::CorruptSection);
        }
        Ok(end)
    }
}

/// Verifies every payload chunk and the chunk-tree root against the header.
///
/// Callers must have validated the header first, so all offsets below are in
/// bounds and aligned; bounds checks are still performed defensively.
fn verify_payload_digest(bytes: &[u8], header: &Header) -> Result<(), DataError> {
    let hashed_len = header.hashed_len();
    let count = usize::try_from(header.chunk_count()).map_err(|_| DataError::InvalidHeader)?;
    let table_start =
        usize::try_from(header.chunk_table_offset).map_err(|_| DataError::InvalidHeader)?;
    let content_end = table_start;
    let table_end = table_start
        .checked_add(
            count
                .checked_mul(CHUNK_DIGEST_LEN)
                .ok_or(DataError::InvalidHeader)?,
        )
        .ok_or(DataError::InvalidHeader)?;
    let table = bytes
        .get(table_start..table_end)
        .ok_or(DataError::InvalidHeader)?;
    let content = bytes
        .get(HEADER_LEN..content_end)
        .ok_or(DataError::InvalidHeader)?;

    #[cfg(all(feature = "std", feature = "parallel"))]
    if count > 1 {
        use rayon::prelude::*;
        ensure_parallel_pool();
        // Hash chunks concurrently, then check digests and fold the root in
        // chunk order so errors and results are deterministic.
        let digests: Vec<[u8; CHUNK_DIGEST_LEN]> = (0..count)
            .into_par_iter()
            .map(|index| {
                let start = index * CHUNK_SIZE;
                let end = (start + CHUNK_SIZE).min(content.len());
                sha256(&content[start..end])
            })
            .collect();
        let mut root = RootHasher::new(hashed_len, count as u64);
        for (index, actual) in digests.iter().enumerate() {
            let expected = table[index * CHUNK_DIGEST_LEN..(index + 1) * CHUNK_DIGEST_LEN]
                .try_into()
                .map_err(|_| DataError::InvalidHeader)?;
            if *actual != expected {
                return Err(DataError::ChecksumMismatch {
                    expected,
                    actual: *actual,
                });
            }
            root.update_digest(actual);
        }
        let actual_root = root.finish();
        if actual_root != header.payload_sha256 {
            return Err(DataError::ChecksumMismatch {
                expected: header.payload_sha256,
                actual: actual_root,
            });
        }
        return Ok(());
    }

    // Sequential path: stream the root digest and never allocate. A single
    // chunk container (all small analytical files) is covered here too.
    let mut root = RootHasher::new(hashed_len, count as u64);
    for index in 0..count {
        let start = index
            .checked_mul(CHUNK_SIZE)
            .ok_or(DataError::InvalidHeader)?;
        let end = start.saturating_add(CHUNK_SIZE).min(content.len());
        let slice = content.get(start..end).ok_or(DataError::InvalidHeader)?;
        let actual = sha256(slice);
        let expected = table[index * CHUNK_DIGEST_LEN..(index + 1) * CHUNK_DIGEST_LEN]
            .try_into()
            .map_err(|_| DataError::InvalidHeader)?;
        if actual != expected {
            return Err(DataError::ChecksumMismatch { expected, actual });
        }
        root.update_digest(&actual);
    }
    let actual_root = root.finish();
    if actual_root != header.payload_sha256 {
        return Err(DataError::ChecksumMismatch {
            expected: header.payload_sha256,
            actual: actual_root,
        });
    }
    Ok(())
}

fn non_finite(section: &Section<'_>) -> DataError {
    DataError::NonFiniteTerm {
        body_id: section.body_id,
        coordinate: section.coordinate,
        alpha: section.alpha,
    }
}

/// Reads the shared-table reference `(args_off, args_count)`.
///
/// Returns `None` when the bank is not linear-shared (per-term `phi` or
/// multi-argument banks have no argument table).
fn schema6_table_ref(section: &Section<'_>) -> Result<Option<(u64, usize)>, DataError> {
    let header = section
        .terms
        .get(..SCHEMA6_BANK_HEADER_LEN)
        .ok_or(DataError::CorruptSection)?;
    let flags = read_u64(header, 8).ok_or(DataError::CorruptSection)?;
    if flags & BANK_FLAG_SHARED_TABLE == 0 {
        return Ok(None);
    }
    let offset = read_u64(header, 24).ok_or(DataError::CorruptSection)?;
    let count_raw = read_u64(header, 32).ok_or(DataError::CorruptSection)?;
    if count_raw == 0 {
        return Err(DataError::CorruptSection);
    }
    if count_raw > MAX_SHARED_ARGUMENTS as u64 {
        return Err(DataError::BadSharedArgumentCount { found: count_raw });
    }
    let count = usize::try_from(count_raw).map_err(|_| DataError::CorruptSection)?;
    if offset == 0 {
        return Err(DataError::CorruptSection);
    }
    Ok(Some((offset, count)))
}

/// Returns the exclusive end of a shared argument table, checking both the
/// `count * 16` length and the absolute end offset for overflow.
fn schema6_table_end(offset: u64, count: usize) -> Result<u64, DataError> {
    let table_len = u64::try_from(count)
        .map_err(|_| DataError::CorruptSection)?
        .checked_mul(SHARED_ARGUMENT_LEN as u64)
        .ok_or(DataError::CorruptSection)?;
    offset
        .checked_add(table_len)
        .ok_or(DataError::CorruptSection)
}

/// Validates the section extension at offsets 64..112.
fn validate_v2_extension(section: &Section<'_>) -> Result<(), DataError> {
    if section.arg_count as usize > MAX_ARGUMENTS {
        return Err(DataError::BadArgumentCount {
            found: section.arg_count,
        });
    }
    if section.coef_count as usize > MAX_COEFFICIENTS {
        return Err(DataError::BadCoefficientCount {
            found: section.coef_count,
        });
    }
    if section.cal.count as usize > MAX_CALIBRATION_PARAMS {
        return Err(DataError::BadCalibrationCount {
            found: section.cal.count,
        });
    }
    if section.arg_max_power > 4 {
        return Err(DataError::BadArgumentPower {
            found: section.arg_max_power,
        });
    }
    if section.arg_set > 6 {
        return Err(DataError::UnsupportedArgSet {
            found: section.arg_set,
        });
    }
    if section.param_set > 6 {
        return Err(DataError::UnsupportedParamSet {
            found: section.param_set,
        });
    }
    if section.cal.kind > 1 {
        return Err(DataError::UnsupportedCalibrationKind {
            found: section.cal.kind,
        });
    }
    if (section.cal.count != 0) != (section.cal.kind != 0) {
        return Err(DataError::CorruptSection);
    }

    let used = section.arg_count as usize;
    for (index, id) in section.arg_ids.iter().enumerate() {
        if index < used {
            if *id as usize >= crate::ids::argument_id::COUNT {
                return Err(DataError::BadArgumentId { found: *id });
            }
            if section.arg_ids[..index].contains(id) {
                return Err(DataError::DuplicateArgument { id: *id });
            }
        } else if *id != 0 {
            return Err(DataError::CorruptSection);
        }
    }

    for id in section.cal.parameter_ids() {
        if *id as usize >= crate::ids::calibration_param_id::COUNT {
            return Err(DataError::BadCalibrationParameter { found: *id });
        }
    }

    if section.raw.get(104).is_some_and(|byte| *byte > 1) {
        return Err(DataError::CorruptSection);
    }
    TimeUnit::from_id(section.time_unit).ok_or(DataError::BadTimeUnit {
        found: section.time_unit,
    })?;
    if section.bank_mode > u16::from(u8::MAX) {
        return Err(DataError::BadBankMode {
            found: section.bank_mode as u8,
        });
    }
    BankMode::from_id(section.bank_mode as u8).ok_or(DataError::BadBankMode {
        found: section.bank_mode as u8,
    })?;
    Ok(())
}

/// Read-only view of a little-endian `f64` column.
///
/// The wrapper does not copy or validate the bytes. `len`, `is_empty` and
/// `iter` operate on logical elements; a trailing partial element is ignored by
/// `len`/`iter` and rejected by `as_slice` and `get`. Values are decoded with
/// `from_le_bytes` by `get`/`iter`; `as_slice` is the audited zero-copy fast
/// path that succeeds only for a contiguous column when the native target is
/// little-endian, the length is a whole number of `f64`s and the buffer is
/// `f64`-aligned.
///
/// Besides ordinary contiguous columns the type supports two derived layouts
/// created by the parser:
///
/// * a **zero** column ([`F64Array::is_zero`]) has a logical length but no
///   backing bytes: `as_bytes()` is empty, `as_slice()` is `None`, `get`
///   returns `Some(0.0)` for in-range indices and `iter` yields that many
///   zeros;
/// * a **strided** column addresses every other `f64` of an interleaved pair
///   plane (stride 16 bytes, used for `[S_i, C_i]`). `as_slice()` is `None`
///   and `as_bytes()` returns the complete backing pair-plane slice (both
///   components), not a single contiguous column.
///
/// # Example
///
/// ```
/// use octant_data::F64Array;
///
/// let bytes = [1.5_f64.to_le_bytes(), (-2.0_f64).to_le_bytes()].concat();
/// let array = F64Array::new(&bytes);
/// assert_eq!(array.len(), 2);
/// assert_eq!(array.get(1), Some(-2.0));
/// assert_eq!(array.iter().collect::<Vec<_>>(), vec![1.5, -2.0]);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct F64Array<'a> {
    bytes: &'a [u8],
    len: usize,
    layout: F64Layout,
}

/// Backing layout of an [`F64Array`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum F64Layout {
    /// Consecutive little-endian `f64` values.
    Contiguous,
    /// Logically zero with no backing bytes.
    Zero,
    /// Every other `f64` of an interleaved pair plane, starting at `offset`.
    Strided {
        /// Byte offset of the first element inside `bytes` (0 or 8).
        offset: usize,
    },
}

impl<'a> F64Array<'a> {
    /// Wraps a byte slice holding consecutive little-endian `f64` values.
    ///
    /// The slice length is not validated here; see the type documentation for
    /// how trailing bytes are treated.
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            len: bytes.len() / 8,
            layout: F64Layout::Contiguous,
        }
    }

    /// Returns a logical column of `len` zeros without backing bytes.
    #[must_use]
    pub(crate) const fn zero(len: usize) -> Self {
        Self {
            bytes: &[],
            len,
            layout: F64Layout::Zero,
        }
    }

    /// Returns one component of an interleaved `[S_i, C_i]` pair plane.
    ///
    /// `bytes` is the complete `2 * len` contiguous pair plane; `offset` is
    /// the byte offset of the first element of this component (`0` for `S`,
    /// `8` for `C`) and the stride is 16 bytes.
    #[must_use]
    pub(crate) const fn strided(bytes: &'a [u8], offset: usize, len: usize) -> Self {
        debug_assert!(offset == 0 || offset == 8);
        debug_assert!(bytes.len() >= len.saturating_mul(16));
        Self {
            bytes,
            len,
            layout: F64Layout::Strided { offset },
        }
    }

    /// Returns whether the column is a logical all-zero plane with no bytes.
    #[must_use]
    pub const fn is_zero(&self) -> bool {
        matches!(self.layout, F64Layout::Zero)
    }

    /// Returns the number of logical `f64` elements in the array.
    ///
    /// For a contiguous column a trailing partial element is ignored
    /// (`bytes.len() / 8`). Zero and strided columns report their logical
    /// length.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns whether the array contains no logical `f64` element.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the raw underlying bytes.
    ///
    /// For a contiguous column the slice has the full original length,
    /// including any trailing partial element. A zero column returns an empty
    /// slice. A strided column returns the complete backing interleaved
    /// pair-plane slice (both components), not a single contiguous column.
    #[must_use]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the column as native `f64` values when that is zero-copy safe.
    ///
    /// A `Some` slice requires a contiguous column, little-endian native
    /// encoding, a length that is a whole number of `f64`s and `f64`
    /// alignment. Zero and strided columns always return `None`; the caller
    /// must decode with [`F64Array::get`] or [`F64Array::iter`].
    ///
    /// This is one of the three audited zero-copy `unsafe` helpers in the
    /// workspace (the others are [`I16Array::as_slice`] and
    /// [`U16Array::as_slice`]); it has a `SAFETY` comment and never exposes an
    /// unsafe contract to the caller.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_data::F64Array;
    ///
    /// // A length that is not a multiple of 8 cannot be reinterpreted.
    /// assert!(F64Array::new(&[0_u8; 7]).as_slice().is_none());
    /// ```
    #[allow(unsafe_code)]
    #[must_use]
    pub fn as_slice(&self) -> Option<&'a [f64]> {
        if !matches!(self.layout, F64Layout::Contiguous)
            || cfg!(not(target_endian = "little"))
            || self.bytes.len() % core::mem::size_of::<f64>() != 0
            || self.bytes.as_ptr() as usize % core::mem::align_of::<f64>() != 0
        {
            return None;
        }
        // SAFETY: the layout is contiguous, the length is a multiple of
        // `size_of::<f64>()`, the pointer is aligned for `f64`, the container
        // is little-endian like the target, and every bit pattern is a valid
        // `f64`. The slice borrows the same buffer with the same lifetime.
        Some(unsafe {
            core::slice::from_raw_parts(
                self.bytes.as_ptr().cast::<f64>(),
                self.bytes.len() / core::mem::size_of::<f64>(),
            )
        })
    }

    /// Returns the logical element at `index`, or `None` when out of bounds.
    ///
    /// Decodes little-endian bytes and works regardless of slice alignment.
    /// Zero columns return `Some(0.0)` for every in-range index without
    /// reading any bytes; strided columns decode every other `f64` of the
    /// backing pair plane.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<f64> {
        if index >= self.len {
            return None;
        }
        match self.layout {
            F64Layout::Contiguous => read_f64(self.bytes, index.checked_mul(8)?),
            F64Layout::Zero => Some(0.0),
            F64Layout::Strided { offset } => {
                let base = offset.checked_add(index.checked_mul(16)?)?;
                read_f64(self.bytes, base)
            }
        }
    }

    /// Iterates over the logical elements in storage order.
    ///
    /// Yields exactly [`F64Array::len`] values, decoding each with
    /// `from_le_bytes`. Trailing partial bytes are not yielded. Zero columns
    /// yield zeros without touching any bytes; strided columns yield their
    /// component of each interleaved pair.
    #[must_use]
    pub const fn iter(&self) -> F64Iter<'a> {
        F64Iter {
            bytes: self.bytes,
            len: self.len,
            layout: self.layout,
            index: 0,
        }
    }
}

impl<'a> IntoIterator for F64Array<'a> {
    type Item = f64;
    type IntoIter = F64Iter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterator over an [`F64Array`].
///
/// Yields little-endian decoded `f64` values (or logical zeros for a zero
/// column), implements [`ExactSizeIterator`] and is `Clone`/`Copy`.
#[derive(Clone, Copy, Debug)]
pub struct F64Iter<'a> {
    bytes: &'a [u8],
    len: usize,
    layout: F64Layout,
    index: usize,
}

impl Iterator for F64Iter<'_> {
    type Item = f64;

    fn next(&mut self) -> Option<f64> {
        if self.index >= self.len {
            return None;
        }
        let value = match self.layout {
            F64Layout::Contiguous => read_f64(self.bytes, self.index.checked_mul(8)?)?,
            F64Layout::Zero => 0.0,
            F64Layout::Strided { offset } => {
                let base = offset.checked_add(self.index.checked_mul(16)?)?;
                read_f64(self.bytes, base)?
            }
        };
        self.index += 1;
        Some(value)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.len.saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for F64Iter<'_> {}

/// Read-only view of a little-endian `i16` column.
///
/// Like [`F64Array`], the wrapper does not validate or copy the bytes: `len`,
/// `is_empty` and `iter` address complete 2-byte elements, trailing partial
/// bytes are ignored, and [`I16Array::as_slice`] requires native little-endian,
/// a whole number of elements and `i16` alignment.
///
/// # Example
///
/// ```
/// use octant_data::I16Array;
///
/// let bytes = [(-1_i16).to_le_bytes(), 42_i16.to_le_bytes()].concat();
/// let array = I16Array::new(&bytes);
/// assert_eq!(array.len(), 2);
/// assert_eq!(array.get(0), Some(-1));
/// assert_eq!(array.get(1), Some(42));
/// assert_eq!(array.iter().collect::<Vec<_>>(), vec![-1, 42]);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct I16Array<'a> {
    bytes: &'a [u8],
}

impl<'a> I16Array<'a> {
    /// Wraps a byte slice holding consecutive little-endian `i16` values.
    ///
    /// The slice length is not validated here; see the type documentation for
    /// how trailing bytes are treated.
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// Returns the number of complete `i16` elements in the array.
    ///
    /// A trailing partial element is ignored (`bytes.len() / 2`).
    #[must_use]
    pub const fn len(&self) -> usize {
        self.bytes.len() / 2
    }

    /// Returns whether the array contains no complete `i16` element.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bytes.len() < 2
    }

    /// Returns the raw underlying bytes.
    ///
    /// The slice has the full original length, including any trailing partial
    /// element.
    #[must_use]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the column as native `i16` values when that is zero-copy safe.
    ///
    /// A `Some` slice requires little-endian native encoding, a length that is
    /// a whole number of `i16`s and `i16` alignment. Otherwise the caller must
    /// decode with [`I16Array::get`] or [`I16Array::iter`].
    ///
    /// This is one of the three audited zero-copy `unsafe` helpers in the
    /// workspace (the others are [`F64Array::as_slice`] and
    /// [`U16Array::as_slice`]); it has a `SAFETY` comment and never exposes an
    /// unsafe contract to the caller.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_data::I16Array;
    ///
    /// assert!(I16Array::new(&[0_u8; 3]).as_slice().is_none());
    /// ```
    #[allow(unsafe_code)]
    #[must_use]
    pub fn as_slice(&self) -> Option<&'a [i16]> {
        if cfg!(not(target_endian = "little"))
            || self.bytes.len() % core::mem::size_of::<i16>() != 0
            || self.bytes.as_ptr() as usize % core::mem::align_of::<i16>() != 0
        {
            return None;
        }
        // SAFETY: the length is a multiple of `size_of::<i16>()`, the pointer
        // is aligned for `i16`, the container is little-endian like the target,
        // and every bit pattern is a valid `i16`. The slice borrows the same
        // buffer with the same lifetime.
        Some(unsafe {
            core::slice::from_raw_parts(
                self.bytes.as_ptr().cast::<i16>(),
                self.bytes.len() / core::mem::size_of::<i16>(),
            )
        })
    }

    /// Returns the element at `index`, or `None` when out of bounds.
    ///
    /// Decodes little-endian bytes and works regardless of slice alignment.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<i16> {
        let offset = index.checked_mul(2)?;
        let raw: [u8; 2] = self
            .bytes
            .get(offset..offset.checked_add(2)?)?
            .try_into()
            .ok()?;
        Some(i16::from_le_bytes(raw))
    }

    /// Iterates over the elements in storage order.
    ///
    /// Yields exactly [`I16Array::len`] values, decoding each with
    /// `from_le_bytes`. Trailing partial bytes are not yielded.
    #[must_use]
    pub const fn iter(&self) -> I16Iter<'a> {
        I16Iter {
            bytes: self.bytes,
            index: 0,
        }
    }
}

impl<'a> IntoIterator for I16Array<'a> {
    type Item = i16;
    type IntoIter = I16Iter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterator over an [`I16Array`].
///
/// Yields little-endian decoded `i16` values, implements
/// [`ExactSizeIterator`] and is `Clone`/`Copy`.
#[derive(Clone, Copy, Debug)]
pub struct I16Iter<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl Iterator for I16Iter<'_> {
    type Item = i16;

    fn next(&mut self) -> Option<i16> {
        let offset = self.index.checked_mul(2)?;
        let raw: [u8; 2] = self
            .bytes
            .get(offset..offset.checked_add(2)?)?
            .try_into()
            .ok()?;
        self.index += 1;
        Some(i16::from_le_bytes(raw))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = (self.bytes.len() / 2).saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for I16Iter<'_> {}

/// Read-only view of a little-endian `u16` column.
///
/// Like [`F64Array`], the wrapper does not validate or copy the bytes: `len`,
/// `is_empty` and `iter` address complete 2-byte elements, trailing partial
/// bytes are ignored, and [`U16Array::as_slice`] requires native little-endian,
/// a whole number of elements and `u16` alignment.
///
/// # Example
///
/// ```
/// use octant_data::U16Array;
///
/// let bytes = [7_u16.to_le_bytes(), 0x1234_u16.to_le_bytes()].concat();
/// let array = U16Array::new(&bytes);
/// assert_eq!(array.len(), 2);
/// assert_eq!(array.get(1), Some(0x1234));
/// assert_eq!(array.iter().collect::<Vec<_>>(), vec![7, 0x1234]);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct U16Array<'a> {
    bytes: &'a [u8],
}

impl<'a> U16Array<'a> {
    /// Wraps a byte slice holding consecutive little-endian `u16` values.
    ///
    /// The slice length is not validated here; see the type documentation for
    /// how trailing bytes are treated.
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// Returns the number of complete `u16` elements in the array.
    ///
    /// A trailing partial element is ignored (`bytes.len() / 2`).
    #[must_use]
    pub const fn len(&self) -> usize {
        self.bytes.len() / 2
    }

    /// Returns whether the array contains no complete `u16` element.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bytes.len() < 2
    }

    /// Returns the raw underlying bytes.
    ///
    /// The slice has the full original length, including any trailing partial
    /// element.
    #[must_use]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the column as native `u16` values when that is zero-copy safe.
    ///
    /// A `Some` slice requires little-endian native encoding, a length that is
    /// a whole number of `u16`s and `u16` alignment. Otherwise the caller must
    /// decode with [`U16Array::get`] or [`U16Array::iter`].
    ///
    /// This is one of the three audited zero-copy `unsafe` helpers in the
    /// workspace (the others are [`F64Array::as_slice`] and
    /// [`I16Array::as_slice`]); it has a `SAFETY` comment and never exposes an
    /// unsafe contract to the caller.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_data::U16Array;
    ///
    /// assert!(U16Array::new(&[0_u8; 3]).as_slice().is_none());
    /// ```
    #[allow(unsafe_code)]
    #[must_use]
    pub fn as_slice(&self) -> Option<&'a [u16]> {
        if cfg!(not(target_endian = "little"))
            || self.bytes.len() % core::mem::size_of::<u16>() != 0
            || self.bytes.as_ptr() as usize % core::mem::align_of::<u16>() != 0
        {
            return None;
        }
        // SAFETY: the length is a multiple of `size_of::<u16>()`, the pointer
        // is aligned for `u16`, the container is little-endian like the target,
        // and every bit pattern is a valid `u16`. The slice borrows the same
        // buffer with the same lifetime.
        Some(unsafe {
            core::slice::from_raw_parts(
                self.bytes.as_ptr().cast::<u16>(),
                self.bytes.len() / core::mem::size_of::<u16>(),
            )
        })
    }

    /// Returns the element at `index`, or `None` when out of bounds.
    ///
    /// Decodes little-endian bytes and works regardless of slice alignment.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<u16> {
        read_u16(self.bytes, index.checked_mul(2)?)
    }

    /// Iterates over the elements in storage order.
    ///
    /// Yields exactly [`U16Array::len`] values, decoding each with
    /// `from_le_bytes`. Trailing partial bytes are not yielded.
    #[must_use]
    pub const fn iter(&self) -> U16Iter<'a> {
        U16Iter {
            bytes: self.bytes,
            index: 0,
        }
    }
}

impl<'a> IntoIterator for U16Array<'a> {
    type Item = u16;
    type IntoIter = U16Iter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterator over a [`U16Array`].
///
/// Yields little-endian decoded `u16` values, implements
/// [`ExactSizeIterator`] and is `Clone`/`Copy`.
#[derive(Clone, Copy, Debug)]
pub struct U16Iter<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl Iterator for U16Iter<'_> {
    type Item = u16;

    fn next(&mut self) -> Option<u16> {
        let offset = self.index.checked_mul(2)?;
        let value = read_u16(self.bytes, offset)?;
        self.index += 1;
        Some(value)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = (self.bytes.len() / 2).saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for U16Iter<'_> {}

/// Returns whether every complete little-endian `f64` in `plane` is finite.
///
/// Native little-endian aligned planes take the zero-copy `as_slice` fast path
/// and are checked in fixed-size chunks without early exit inside a chunk so
/// LLVM can vectorise the comparison. Foreign-endian or unaligned planes fall
/// back to the scalar iterator. Both paths accept exactly
/// `plane.iter().all(f64::is_finite)`: `NaN` and both infinities are rejected
/// and trailing partial bytes are ignored.
pub(crate) fn f64_plane_all_finite(plane: F64Array<'_>) -> bool {
    if plane.is_zero() {
        return true;
    }
    if let Some(values) = plane.as_slice() {
        all_finite_slice(values)
    } else {
        plane.iter().all(f64::is_finite)
    }
}

/// Finite check for a native `f64` slice, equivalent to
/// `values.iter().all(f64::is_finite)`.
///
/// The 8-element groups with a branchless AND let LLVM auto-vectorise the
/// exponent check with the baseline target features (this build's codegen is
/// already vectorised; bit-twiddling alternatives and wider groups produced
/// more instructions per element in measurements and were rejected). No
/// `unsafe` or target-specific code is involved.
fn all_finite_slice(values: &[f64]) -> bool {
    let mut chunks = values.chunks_exact(8);
    for chunk in chunks.by_ref() {
        let first = chunk[0].is_finite()
            & chunk[1].is_finite()
            & chunk[2].is_finite()
            & chunk[3].is_finite();
        let second = chunk[4].is_finite()
            & chunk[5].is_finite()
            & chunk[6].is_finite()
            & chunk[7].is_finite();
        if !(first & second) {
            return false;
        }
    }
    chunks.remainder().iter().all(|value| value.is_finite())
}

/// Returns whether every `u16` index in `indices` is below `argument_count`.
///
/// This is exactly the condition `usize::from(value) < argument_count` for
/// every element. Native little-endian aligned planes use the zero-copy
/// `as_slice` fast path; other inputs decode through the scalar iterator.
fn all_indices_below(indices: U16Array<'_>, argument_count: usize) -> bool {
    if argument_count > usize::from(u16::MAX) {
        // Every `u16` (up to and including `u16::MAX`) is below any larger
        // limit; `MAX_SHARED_ARGUMENTS` is `u16::MAX + 1`.
        return true;
    }
    let below = |value: u16| usize::from(value) < argument_count;
    if let Some(values) = indices.as_slice() {
        let mut chunks = values.chunks_exact(8);
        for chunk in chunks.by_ref() {
            let in_range = below(chunk[0])
                & below(chunk[1])
                & below(chunk[2])
                & below(chunk[3])
                & below(chunk[4])
                & below(chunk[5])
                & below(chunk[6])
                & below(chunk[7]);
            if !in_range {
                return false;
            }
        }
        return chunks.remainder().iter().all(|value| below(*value));
    }
    indices.iter().all(below)
}

/// Zero-copy view of the terms of a section.
///
/// The enum is `#[non_exhaustive]` so future term schemas can add variants
/// without a breaking change.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum TermView<'a> {
    /// `bank_kind = 1`: analytical linear or multi-argument bank
    /// (`OCTBANK5`). The variant name is kept for compatibility with the
    /// previous schema-6 API.
    Schema6(Schema6Bank<'a>),
    /// `bank_kind = 2`: numerical ephemeris bank (`OCTNUM5`).
    Numeric(NumericBank<'a>),
    /// `bank_kind = 3`: small-body catalog bank (`OCTCAT1`).
    Catalog(CatalogBank<'a>),
    /// `bank_kind = 4`: auxiliary table bank (`OCTAUX1`).
    Aux(AuxBank<'a>),
}

/// Resolves one `count`-element plane that must start at or after `min_offset`.
fn plane_at<'a>(
    bytes: &'a [u8],
    ranges: &mut BankRanges,
    offset: u64,
    count: usize,
    item_size: usize,
    min_offset: usize,
) -> Result<&'a [u8], DataError> {
    let start = usize::try_from(offset).map_err(|_| DataError::CorruptSection)?;
    if start % 8 != 0 || start < min_offset {
        return Err(DataError::CorruptSection);
    }
    if count == 0 {
        return Err(DataError::CorruptSection);
    }
    let size = count
        .checked_mul(item_size)
        .ok_or(DataError::CorruptSection)?;
    let end = start.checked_add(size).ok_or(DataError::CorruptSection)?;
    let slice = bytes.get(start..end).ok_or(DataError::CorruptSection)?;
    ranges.push((start, end))?;
    Ok(slice)
}

/// Resolves an optional zeroable `f64` plane.
///
/// A set `zero_flag` requires a zero offset and yields a logical zero array of
/// `count` elements without recording any byte range. A clear flag requires a
/// non-zero offset, aligned and inside the bank, and validates the plane
/// through [`plane_at`].
fn optional_f64_plane<'a>(
    bytes: &'a [u8],
    ranges: &mut BankRanges,
    header: &[u8],
    offset_field: usize,
    zero_flag: bool,
    count: usize,
) -> Result<F64Array<'a>, DataError> {
    let offset = read_u64(header, offset_field).ok_or(DataError::CorruptSection)?;
    if zero_flag {
        if offset != 0 {
            return Err(DataError::CorruptSection);
        }
        Ok(F64Array::zero(count))
    } else {
        if offset == 0 {
            return Err(DataError::CorruptSection);
        }
        Ok(F64Array::new(plane_at(
            bytes,
            ranges,
            offset,
            count,
            8,
            SCHEMA6_BANK_HEADER_LEN,
        )?))
    }
}

/// Zero-copy analytical bank (`OCTBANK5`, `bank_version = 5`).
///
/// The 192-byte `OCTBANK5` header stores either a linear layout with a shared
/// body-level argument table or per-term phases, or a multi-argument bank with
/// `A`, `B`, `m` and optional coefficients, calibration and period planes.
/// All planes are borrowed directly from the section's [`Section::terms`]
/// bytes; `bank_len` includes the required zero padding to a 64-byte boundary.
///
/// The contribution of a linear term `i` is
/// `(S_i*sin(F_i) + C_i*cos(F_i)) * T^alpha` with
/// `F_i = phi0_k + phi1_k*T` for the shared layout (`k = index_i`, radians) and
/// `F_i = phi0_i + phi1_i*T` for the per-term layout. `T` is expressed in the
/// section's [`TimeUnit`](crate::ids::TimeUnit) (millennia or centuries).
///
/// A multi-argument term `i` contributes
/// `(A_i + cal_b_i + Σ partials_ik*Δ_k) * sin_or_cos(B_i + Σ m_ij*arg_j) * T^alpha`.
/// `B_i` is in radians, `m_ij` are integer multipliers and the calibration
/// deltas `Δ_k` and fundamental arguments are supplied by the theory crate.
///
/// The bank never allocates: every plane is addressed in place and `T^alpha`,
/// the argument values and calibration deltas are owned by the theory crate.
/// The constructor is private; obtain a bank from [`Section::schema6_bank`] or
/// [`Section::terms_view`], which validate it first.
///
/// # Example
///
/// ```no_run
/// # fn use_bank(section: &octant_data::Section<'_>) -> Result<(), octant_data::DataError> {
/// use octant_data::Schema6View;
///
/// let bank = section.schema6_bank()?;
/// assert_eq!(bank.revision(), octant_data::SCHEMA6_BANK_VERSION);
/// match bank.view() {
///     Schema6View::Linear(view) => {
///         let _terms = view.len();
///     }
///     Schema6View::MultiArg(view) => {
///         let _terms = view.len();
///     }
///     _ => {}
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schema6Bank<'a> {
    bank_len: usize,
    kind: Schema6Kind<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Schema6Kind<'a> {
    Linear(LinearView<'a>),
    MultiArg(MultiArgView<'a>),
}

/// Borrowed view of one schema-6 bank.
///
/// The enum is `#[non_exhaustive]` so future schema-6 layouts can add variants
/// without a breaking change. Match with a wildcard arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Schema6View<'a> {
    /// Linear `S*sin(F) + C*cos(F)` terms (shared or per-term phases).
    Linear(LinearView<'a>),
    /// Multi-argument terms `A*sin_or_cos(B + Σ m_j*arg_j)`.
    MultiArg(MultiArgView<'a>),
}

impl<'a> Schema6Bank<'a> {
    fn parse(section: &Section<'a>) -> Result<Self, DataError> {
        let bytes = section.terms;
        let count = usize::try_from(section.term_count).map_err(|_| DataError::InvalidSection)?;
        let header = bytes
            .get(..SCHEMA6_BANK_HEADER_LEN)
            .ok_or(DataError::CorruptSection)?;
        if header.get(..SHARED_BANK_MAGIC.len()) != Some(SHARED_BANK_MAGIC.as_slice()) {
            return Err(DataError::CorruptSection);
        }
        let version = read_u16(header, 144).ok_or(DataError::CorruptSection)?;
        if version != SCHEMA6_BANK_VERSION {
            return Err(DataError::UnsupportedBankVersion { found: version });
        }
        if header
            .get(146..152)
            .is_none_or(|reserved| reserved.iter().any(|byte| *byte != 0))
            || header
                .get(176..SCHEMA6_BANK_HEADER_LEN)
                .is_none_or(|reserved| reserved.iter().any(|byte| *byte != 0))
        {
            return Err(DataError::CorruptSection);
        }
        let required_features =
            read_u64(header, 168).ok_or(DataError::CorruptSection)? & !SUPPORTED_BANK_FEATURES_V6;
        if required_features != 0 {
            return Err(DataError::UnsupportedFeature {
                feature: required_features,
            });
        }
        if read_u64(header, 16) != Some(section.term_count) {
            return Err(DataError::CorruptSection);
        }
        let flags = read_u64(header, 8).ok_or(DataError::CorruptSection)?;
        if flags & !BANK_FLAGS_KNOWN != 0 {
            return Err(DataError::BadBankFlags { found: flags });
        }
        let linear = flags & BANK_FLAG_LINEAR != 0;
        let multi_arg = flags & BANK_FLAG_MULTI_ARG != 0;
        if linear == multi_arg {
            return Err(DataError::BadBankFlags { found: flags });
        }
        let bank_len = usize::try_from(read_u64(header, 136).ok_or(DataError::CorruptSection)?)
            .map_err(|_| DataError::CorruptSection)?;
        if bank_len != bytes.len() || bank_len < SCHEMA6_BANK_HEADER_LEN || bank_len % 64 != 0 {
            return Err(DataError::CorruptSection);
        }
        let ext_off = read_u64(header, 152).ok_or(DataError::CorruptSection)?;
        let ext_len = read_u64(header, 160).ok_or(DataError::CorruptSection)?;
        let extension = validate_extension(bytes, ext_off, ext_len, SCHEMA6_BANK_HEADER_LEN)?;

        let expected_mode = if multi_arg {
            BankMode::MultiArg
        } else if flags & BANK_FLAG_SHARED_TABLE != 0 {
            BankMode::LinearShared
        } else {
            BankMode::LinearPerTerm
        };
        if section.bank_mode != u16::from(expected_mode.id()) {
            return Err(DataError::BadBankMode {
                found: section.bank_mode as u8,
            });
        }

        let mut ranges = BankRanges::new();
        if let Some((start, end)) = extension {
            ranges
                .push((start, end))
                .map_err(|_| DataError::CorruptExtension)?;
        }
        let kind = if linear {
            Schema6Kind::Linear(LinearView::parse(
                section,
                count,
                flags,
                header,
                &mut ranges,
            )?)
        } else {
            Schema6Kind::MultiArg(MultiArgView::parse(
                section,
                count,
                flags,
                header,
                &mut ranges,
            )?)
        };

        let end = ranges.end();
        if bytes.len() < end || bytes.len() - end >= 64 {
            return Err(DataError::CorruptSection);
        }
        // The bank is padded to 64 bytes; the specification requires that
        // every gap between header/planes/extension and the trailing padding
        // to be zero, not merely short.
        ranges.check_gaps_zero(bytes)?;

        Ok(Self { bank_len, kind })
    }

    /// Returns the bank revision (`5`).
    ///
    /// The value is [`SCHEMA6_BANK_VERSION`]; parsing rejects any other
    /// revision with [`DataError::UnsupportedBankVersion`].
    #[must_use]
    pub const fn revision(&self) -> u16 {
        SCHEMA6_BANK_VERSION
    }

    /// Returns the number of terms in the bank.
    ///
    /// This is the section's `term_count`, validated against the planes.
    #[must_use]
    pub const fn len(&self) -> usize {
        match &self.kind {
            Schema6Kind::Linear(view) => view.len(),
            Schema6Kind::MultiArg(view) => view.len(),
        }
    }

    /// Returns whether the bank holds no terms.
    ///
    /// Validated containers have at least one term per section; this is mostly
    /// useful for hand-constructed views.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the total bank size in bytes, including trailing zero padding.
    ///
    /// This matches [`Section::term_len`].
    #[must_use]
    pub const fn bank_len(&self) -> usize {
        self.bank_len
    }

    /// Returns whether this is a multi-argument bank.
    ///
    /// Equivalent to `matches!(self.view(), Schema6View::MultiArg(_))`.
    #[must_use]
    pub const fn is_multi_arg(&self) -> bool {
        matches!(self.kind, Schema6Kind::MultiArg(_))
    }

    /// Returns the typed view of the bank.
    ///
    /// The variant is fixed at parse time by the bank flags and never changes.
    #[must_use]
    pub const fn view(&self) -> Schema6View<'a> {
        match self.kind {
            Schema6Kind::Linear(view) => Schema6View::Linear(view),
            Schema6Kind::MultiArg(view) => Schema6View::MultiArg(view),
        }
    }

    fn all_finite(&self) -> bool {
        match &self.kind {
            Schema6Kind::Linear(view) => view.all_finite(),
            Schema6Kind::MultiArg(view) => view.all_finite(),
        }
    }
}

impl<'a> Schema6View<'a> {
    /// Returns the number of terms in the bank.
    #[must_use]
    pub const fn len(&self) -> usize {
        match self {
            Self::Linear(view) => view.len(),
            Self::MultiArg(view) => view.len(),
        }
    }

    /// Returns whether the view holds no terms.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Shared body-level `(phi0, phi1)` table of a linear analytical bank.
///
/// The table is owned by the first linear-shared bank of a body; later
/// sections of that body reference the same absolute file offset. It stores two
/// planes of `argument_count` little-endian `f64` values: `phi0` (phase at
/// `T = 0`, radians) and `phi1` (phase rate, radians per `TimeUnit`).
/// [`LinearView`] exposes it through [`LinearView::argument_count`],
/// [`LinearView::table_offset`], [`LinearView::phase0_plane`],
/// [`LinearView::phase1_plane`], [`LinearView::shared_argument`] and
/// [`LinearView::argument`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharedTable<'a> {
    offset: u64,
    phase0: F64Array<'a>,
    phase1: F64Array<'a>,
}

/// Zero-copy linear analytical view (shared or per-term phases).
///
/// Planes are addressed in place. With a shared table the term stores a `u16`
/// index into the body-level table; with per-term phases the `phi0` and `phi1`
/// planes have one entry per term. The two layouts are mutually exclusive,
/// which the bank flags enforce. Either amplitude plane may be a logical zero
/// plane (`ZERO_S`/`ZERO_C`) without stored bytes. In a shared bank with
/// `INTERLEAVED_SC` the `S` and `C` arrays are strided views into one
/// contiguous `[S_i, C_i]` pair plane, also exposed by
/// [`LinearView::pair_plane`].
///
/// Term `i` contributes `(S_i*sin(F_i) + C_i*cos(F_i)) * T^alpha` with
/// `F_i = phi0 + phi1*T` in radians; `S` and `C` are in the section's `units`
/// and `T` uses the section's time unit (millennia or centuries). The view
/// allocates nothing and is cheap to copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinearView<'a> {
    count: usize,
    bank_len: usize,
    sine: F64Array<'a>,
    cosine: F64Array<'a>,
    pair: Option<F64Array<'a>>,
    indices: Option<U16Array<'a>>,
    table: Option<SharedTable<'a>>,
    phase0: Option<F64Array<'a>>,
    phase1: Option<F64Array<'a>>,
}

impl<'a> LinearView<'a> {
    fn parse(
        section: &Section<'a>,
        count: usize,
        flags: u64,
        header: &[u8],
        ranges: &mut BankRanges,
    ) -> Result<Self, DataError> {
        let shared = flags & BANK_FLAG_SHARED_TABLE != 0;
        let per_term = flags & BANK_FLAG_PER_TERM_PHI != 0;
        let zero_s = flags & BANK_FLAG_ZERO_S != 0;
        let zero_c = flags & BANK_FLAG_ZERO_C != 0;
        let interleaved = flags & BANK_FLAG_INTERLEAVED_SC != 0;
        if shared == per_term
            || flags
                & (BANK_FLAG_HAS_COEFS
                    | BANK_FLAG_HAS_CAL
                    | BANK_FLAG_HAS_PERIOD
                    | BANK_FLAG_ZERO_A
                    | BANK_FLAG_ZERO_B
                    | BANK_FLAG_ZERO_CAL_B)
                != 0
        {
            return Err(DataError::BadBankFlags { found: flags });
        }
        if interleaved && (!shared || zero_s || zero_c) {
            return Err(DataError::BadBankFlags { found: flags });
        }
        if section.coef_count != 0 || section.cal.count != 0 || section.has_period {
            return Err(DataError::CorruptSection);
        }
        for offset in [80_usize, 88, 96, 104, 112, 120, 128] {
            if read_u64(header, offset) != Some(0) {
                return Err(DataError::CorruptSection);
            }
        }
        let bytes = section.terms;
        let (sine, cosine, pair) = if interleaved {
            let s_offset = read_u64(header, 40).ok_or(DataError::CorruptSection)?;
            let c_offset = read_u64(header, 48).ok_or(DataError::CorruptSection)?;
            if s_offset == 0 || c_offset != 0 {
                return Err(DataError::CorruptSection);
            }
            // The pair plane is `2 * count` contiguous `f64` values:
            // `16 * count` bytes holding `[S_0, C_0, S_1, C_1, ...]`.
            let slice = plane_at(bytes, ranges, s_offset, count, 16, SCHEMA6_BANK_HEADER_LEN)?;
            (
                F64Array::strided(slice, 0, count),
                F64Array::strided(slice, 8, count),
                Some(F64Array::new(slice)),
            )
        } else {
            let sine = optional_f64_plane(bytes, ranges, header, 40, zero_s, count)?;
            let cosine = optional_f64_plane(bytes, ranges, header, 48, zero_c, count)?;
            (sine, cosine, None)
        };

        let (indices, table, phase0, phase1) = if shared {
            let args_offset = read_u64(header, 24).ok_or(DataError::CorruptSection)?;
            if args_offset == 0 {
                return Err(DataError::CorruptSection);
            }
            let argument_count_raw = read_u64(header, 32).ok_or(DataError::CorruptSection)?;
            if argument_count_raw == 0 {
                return Err(DataError::CorruptSection);
            }
            if argument_count_raw > MAX_SHARED_ARGUMENTS as u64 {
                return Err(DataError::BadSharedArgumentCount {
                    found: argument_count_raw,
                });
            }
            let argument_count =
                usize::try_from(argument_count_raw).map_err(|_| DataError::CorruptSection)?;
            let table_len = argument_count
                .checked_mul(SHARED_ARGUMENT_LEN)
                .ok_or(DataError::CorruptSection)?;
            if args_offset % 8 != 0 || section.shared_args.len() != table_len {
                return Err(DataError::CorruptSection);
            }
            // The owning bank carries the body-level table. Later sections of
            // the same body repeat its absolute offset, so only the bank that
            // actually contains it records the range; the table must not
            // overlap the header or any `S`/`C`/pair/`idx` plane.
            if args_offset >= section.term_offset {
                let start = usize::try_from(
                    args_offset
                        .checked_sub(section.term_offset)
                        .ok_or(DataError::CorruptSection)?,
                )
                .map_err(|_| DataError::CorruptSection)?;
                let end = start
                    .checked_add(table_len)
                    .ok_or(DataError::CorruptSection)?;
                if start < SCHEMA6_BANK_HEADER_LEN || end > bytes.len() {
                    return Err(DataError::CorruptSection);
                }
                ranges.push((start, end))?;
            }
            let indices = U16Array::new(plane_at(
                bytes,
                ranges,
                read_u64(header, 56).ok_or(DataError::CorruptSection)?,
                count,
                2,
                SCHEMA6_BANK_HEADER_LEN,
            )?);
            if !all_indices_below(indices, argument_count) {
                return Err(DataError::CorruptSection);
            }
            let (phase0, phase1) = section.shared_args.split_at(argument_count * 8);
            (
                Some(indices),
                Some(SharedTable {
                    offset: args_offset,
                    phase0: F64Array::new(phase0),
                    phase1: F64Array::new(phase1),
                }),
                None,
                None,
            )
        } else {
            if read_u64(header, 24) != Some(0)
                || read_u64(header, 32) != Some(0)
                || read_u64(header, 56) != Some(0)
            {
                return Err(DataError::CorruptSection);
            }
            let phase0 = F64Array::new(plane_at(
                bytes,
                ranges,
                read_u64(header, 64).ok_or(DataError::CorruptSection)?,
                count,
                8,
                SCHEMA6_BANK_HEADER_LEN,
            )?);
            let phase1 = F64Array::new(plane_at(
                bytes,
                ranges,
                read_u64(header, 72).ok_or(DataError::CorruptSection)?,
                count,
                8,
                SCHEMA6_BANK_HEADER_LEN,
            )?);
            (None, None, Some(phase0), Some(phase1))
        };

        Ok(Self {
            count,
            bank_len: section.terms.len(),
            sine,
            cosine,
            pair,
            indices,
            table,
            phase0,
            phase1,
        })
    }

    /// Returns the number of terms in the view.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Returns whether the view holds no terms.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the total bank size in bytes, including trailing padding.
    #[must_use]
    pub const fn bank_len(&self) -> usize {
        self.bank_len
    }

    /// Returns whether the bank references one shared argument table.
    ///
    /// Exactly one of `has_shared_table` and
    /// [`LinearView::has_per_term_phases`] is true for a validated bank.
    #[must_use]
    pub const fn has_shared_table(&self) -> bool {
        self.table.is_some()
    }

    /// Returns whether every term stores its own `phi0`/`phi1` pair.
    #[must_use]
    pub const fn has_per_term_phases(&self) -> bool {
        self.phase0.is_some() && self.phase1.is_some()
    }

    /// Returns whether the sine amplitude plane is present (not a logical zero
    /// plane).
    #[must_use]
    pub const fn has_sine_plane(&self) -> bool {
        !self.sine.is_zero()
    }

    /// Returns whether the cosine amplitude plane is present (not a logical
    /// zero plane).
    #[must_use]
    pub const fn has_cosine_plane(&self) -> bool {
        !self.cosine.is_zero()
    }

    /// Returns whether `S` and `C` are strided views of an interleaved
    /// `[S_i, C_i]` pair plane.
    #[must_use]
    pub const fn is_interleaved_sc(&self) -> bool {
        self.pair.is_some()
    }

    /// Returns the contiguous interleaved `[S_i, C_i]` pair plane of a
    /// shared bank with `INTERLEAVED_SC`.
    ///
    /// The logical length is `2 * len()` and `as_slice()` works for aligned
    /// little-endian banks. Returns `None` for every other layout.
    #[must_use]
    pub const fn pair_plane(&self) -> Option<F64Array<'a>> {
        self.pair
    }

    /// Returns the number of entries in the shared argument table.
    ///
    /// Zero for a per-term bank.
    #[must_use]
    pub fn argument_count(&self) -> usize {
        self.table.map_or(0, |table| table.phase0.len())
    }

    /// Returns the absolute byte offset of the shared argument table.
    ///
    /// Returns zero for a per-term bank.
    #[must_use]
    pub fn table_offset(&self) -> u64 {
        self.table.map_or(0, |table| table.offset)
    }

    /// Returns the `phi0` plane: the shared table for a shared bank, per-term
    /// values otherwise. Values are phases at `T = 0` in radians.
    #[must_use]
    pub fn phase0_plane(&self) -> F64Array<'a> {
        match (&self.table, self.phase0) {
            (Some(table), _) => table.phase0,
            (None, Some(plane)) => plane,
            (None, None) => F64Array::new(&[]),
        }
    }

    /// Returns the `phi1` plane: the shared table for a shared bank, per-term
    /// values otherwise. Values are phase rates in radians per time unit.
    #[must_use]
    pub fn phase1_plane(&self) -> F64Array<'a> {
        match (&self.table, self.phase1) {
            (Some(table), _) => table.phase1,
            (None, Some(plane)) => plane,
            (None, None) => F64Array::new(&[]),
        }
    }

    /// Returns the sine amplitude plane `S`.
    ///
    /// Amplitudes are in the section's `units`; the parser guarantees every
    /// present value is finite. A `ZERO_S` bank returns a logical zero array
    /// of `len()` elements with no backing bytes; an interleaved bank returns
    /// a strided view into the pair plane.
    #[must_use]
    pub const fn sine_plane(&self) -> F64Array<'a> {
        self.sine
    }

    /// Returns the cosine amplitude plane `C`.
    ///
    /// Amplitudes are in the section's `units`; the parser guarantees every
    /// present value is finite. A `ZERO_C` bank returns a logical zero array
    /// of `len()` elements with no backing bytes; an interleaved bank returns
    /// a strided view into the pair plane.
    #[must_use]
    pub const fn cosine_plane(&self) -> F64Array<'a> {
        self.cosine
    }

    /// Returns the `u16` argument-index plane of a shared bank.
    ///
    /// Returns `None` for a per-term bank. Each index is validated to be less
    /// than [`LinearView::argument_count`].
    #[must_use]
    pub const fn index_plane(&self) -> Option<U16Array<'a>> {
        self.indices
    }

    /// Returns the shared table entry `index` as `(phi0, phi1)`.
    ///
    /// `phi0` is in radians and `phi1` in radians per time unit. Returns
    /// `None` for a per-term bank or an out-of-range index.
    #[must_use]
    pub fn shared_argument(&self, index: usize) -> Option<(f64, f64)> {
        let table = self.table?;
        Some((table.phase0.get(index)?, table.phase1.get(index)?))
    }

    /// Returns the shared-table argument index of term `index`.
    ///
    /// Returns `None` for a per-term bank or an out-of-range term; validated
    /// shared banks guarantee the index resolves in the shared table.
    #[must_use]
    pub fn argument_index(&self, index: usize) -> Option<u32> {
        self.indices?.get(index).map(u32::from)
    }

    /// Returns the phase at `T = 0` of term `index` in radians.
    ///
    /// For a shared bank this follows the term's argument index into the
    /// body-level table; for a per-term bank it reads the per-term plane.
    /// Returns `None` when `index` is out of bounds.
    #[must_use]
    pub fn phase0(&self, index: usize) -> Option<f64> {
        match &self.table {
            Some(table) => table.phase0.get(usize::from(self.indices?.get(index)?)),
            None => self.phase0?.get(index),
        }
    }

    /// Returns the phase rate of term `index` in radians per time unit.
    ///
    /// Returns `None` when `index` is out of bounds.
    #[must_use]
    pub fn phase1(&self, index: usize) -> Option<f64> {
        match &self.table {
            Some(table) => table.phase1.get(usize::from(self.indices?.get(index)?)),
            None => self.phase1?.get(index),
        }
    }

    /// Returns the `(phi0, phi1)` pair of term `index` in radians and radians
    /// per time unit. Returns `None` when `index` is out of bounds.
    #[must_use]
    pub fn argument(&self, index: usize) -> Option<(f64, f64)> {
        Some((self.phase0(index)?, self.phase1(index)?))
    }

    /// Returns the sine amplitude `S` of term `index`, or `None` when out of
    /// bounds.
    #[must_use]
    pub fn sine(&self, index: usize) -> Option<f64> {
        self.sine.get(index)
    }

    /// Returns the cosine amplitude `C` of term `index`, or `None` when out of
    /// bounds.
    #[must_use]
    pub fn cosine(&self, index: usize) -> Option<f64> {
        self.cosine.get(index)
    }

    /// Returns term `index` as a decoded [`LinearTerm`], or `None` when out of
    /// bounds.
    #[must_use]
    pub fn term(&self, index: usize) -> Option<LinearTerm> {
        Some(LinearTerm {
            s: self.sine.get(index)?,
            c: self.cosine.get(index)?,
            phase0: self.phase0(index)?,
            phase1: self.phase1(index)?,
        })
    }

    /// Iterates over the decoded terms.
    ///
    /// Yields exactly [`LinearView::len`] records in storage order.
    #[must_use]
    pub const fn iter(&self) -> LinearIter<'a> {
        LinearIter {
            view: *self,
            index: 0,
        }
    }

    fn all_finite(&self) -> bool {
        let table_finite = self
            .table
            .into_iter()
            .all(|table| f64_plane_all_finite(table.phase0) && f64_plane_all_finite(table.phase1));
        if !table_finite {
            return false;
        }
        // For interleaved `[S_i, C_i]` planes the two strided views cover
        // exactly the contiguous pair plane; check it once on the vectorised
        // slice path instead of walking both strided views element by element.
        if let Some(pair) = self.pair {
            return f64_plane_all_finite(pair);
        }
        let planes = [Some(self.sine), Some(self.cosine), self.phase0, self.phase1];
        planes.into_iter().flatten().all(f64_plane_all_finite)
    }
}

/// One decoded linear analytical term.
///
/// The contribution at time `T` is
/// `(s*sin(phase0 + phase1*T) + c*cos(phase0 + phase1*T)) * T^alpha`.
/// Amplitudes use the section's `units`; phases are in radians and phase rates
/// in radians per the section's time unit (millennia or centuries).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinearTerm {
    /// Sine amplitude `S` in the section's units.
    pub s: f64,
    /// Cosine amplitude `C` in the section's units.
    pub c: f64,
    /// Phase at `T = 0`, radians.
    pub phase0: f64,
    /// Phase rate per time unit, radians per time unit.
    pub phase1: f64,
}

/// Iterator over [`LinearView`].
///
/// Yields decoded [`LinearTerm`] records, implements [`ExactSizeIterator`] and
/// is `Clone`/`Copy`.
#[derive(Clone, Copy, Debug)]
pub struct LinearIter<'a> {
    view: LinearView<'a>,
    index: usize,
}

impl Iterator for LinearIter<'_> {
    type Item = LinearTerm;

    fn next(&mut self) -> Option<Self::Item> {
        let term = self.view.term(self.index)?;
        self.index += 1;
        Some(term)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.view.count.saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for LinearIter<'_> {}

/// Zero-copy multi-argument analytical view.
///
/// One `A` (amplitude) and one `B` (phase, radians) value per term, row-major
/// `m[j*count + i]` `i16` multipliers for argument `j` and term `i`, and
/// optional `coefs[j*count + i]`, `cal_b[i]`, `partials[k*count + i]` and
/// `period[i]` (years) planes. The layout matches the legacy schema-3 bank, but
/// `T^alpha`, the fundamental arguments
/// and the calibration deltas are owned by the theory crate; amplitudes and
/// coefficients use the section's `units`.
///
/// `A`, `B` and (when `HAS_CAL` is set) the calibration bias may be logical
/// zero planes (`ZERO_A`/`ZERO_B`/`ZERO_CAL_B`) with no backing bytes; their
/// accessors still report the full logical term count and yield zero values.
///
/// The view allocates nothing and is cheap to copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MultiArgView<'a> {
    count: usize,
    bank_len: usize,
    arg_count: u8,
    coef_count: u8,
    cal_count: u8,
    amplitude: F64Array<'a>,
    phase: F64Array<'a>,
    multipliers: I16Array<'a>,
    coefficients: Option<F64Array<'a>>,
    calibration_bias: Option<F64Array<'a>>,
    calibration_partials: Option<F64Array<'a>>,
    periods: Option<F64Array<'a>>,
}

impl<'a> MultiArgView<'a> {
    fn parse(
        section: &Section<'a>,
        count: usize,
        flags: u64,
        header: &[u8],
        ranges: &mut BankRanges,
    ) -> Result<Self, DataError> {
        if flags
            & (BANK_FLAG_SHARED_TABLE
                | BANK_FLAG_PER_TERM_PHI
                | BANK_FLAG_INTERLEAVED_SC
                | BANK_FLAG_ZERO_S
                | BANK_FLAG_ZERO_C)
            != 0
        {
            return Err(DataError::BadBankFlags { found: flags });
        }
        let zero_a = flags & BANK_FLAG_ZERO_A != 0;
        let zero_b = flags & BANK_FLAG_ZERO_B != 0;
        let has_cal_flag = flags & BANK_FLAG_HAS_CAL != 0;
        let zero_cal_b = flags & BANK_FLAG_ZERO_CAL_B != 0;
        if zero_cal_b && !has_cal_flag {
            return Err(DataError::BadBankFlags { found: flags });
        }
        for offset in [24_usize, 32, 56, 64, 72] {
            if read_u64(header, offset) != Some(0) {
                return Err(DataError::CorruptSection);
            }
        }
        let arg_count = usize::from(section.arg_count);
        if arg_count == 0 || arg_count > MAX_ARGUMENTS {
            return Err(DataError::BadArgumentCount {
                found: section.arg_count,
            });
        }
        let bytes = section.terms;
        let amplitude = optional_f64_plane(bytes, ranges, header, 80, zero_a, count)?;
        let phase = optional_f64_plane(bytes, ranges, header, 88, zero_b, count)?;
        let multipliers = I16Array::new(plane_at(
            bytes,
            ranges,
            read_u64(header, 96).ok_or(DataError::CorruptSection)?,
            arg_count
                .checked_mul(count)
                .ok_or(DataError::CorruptSection)?,
            2,
            SCHEMA6_BANK_HEADER_LEN,
        )?);

        let has_coefs = flags & BANK_FLAG_HAS_COEFS != 0;
        if has_coefs != (section.coef_count != 0) {
            return Err(DataError::CorruptSection);
        }
        let coefficients = if has_coefs {
            let coefficient_len = usize::from(section.coef_count)
                .checked_mul(count)
                .ok_or(DataError::CorruptSection)?;
            Some(F64Array::new(plane_at(
                bytes,
                ranges,
                read_u64(header, 104).ok_or(DataError::CorruptSection)?,
                coefficient_len,
                8,
                SCHEMA6_BANK_HEADER_LEN,
            )?))
        } else {
            if read_u64(header, 104) != Some(0) {
                return Err(DataError::CorruptSection);
            }
            None
        };

        let has_cal = has_cal_flag;
        if has_cal != (section.cal.count != 0) || has_cal != (section.cal.kind != 0) {
            return Err(DataError::CorruptSection);
        }
        let (calibration_bias, calibration_partials) = if has_cal {
            let bias = optional_f64_plane(bytes, ranges, header, 112, zero_cal_b, count)?;
            let partial_len = usize::from(section.cal.count)
                .checked_mul(count)
                .ok_or(DataError::CorruptSection)?;
            let partials = F64Array::new(plane_at(
                bytes,
                ranges,
                read_u64(header, 120).ok_or(DataError::CorruptSection)?,
                partial_len,
                8,
                SCHEMA6_BANK_HEADER_LEN,
            )?);
            (Some(bias), Some(partials))
        } else {
            if read_u64(header, 112) != Some(0) || read_u64(header, 120) != Some(0) {
                return Err(DataError::CorruptSection);
            }
            (None, None)
        };

        let has_period = flags & BANK_FLAG_HAS_PERIOD != 0;
        if has_period != section.has_period {
            return Err(DataError::CorruptSection);
        }
        let periods = if has_period {
            Some(F64Array::new(plane_at(
                bytes,
                ranges,
                read_u64(header, 128).ok_or(DataError::CorruptSection)?,
                count,
                8,
                SCHEMA6_BANK_HEADER_LEN,
            )?))
        } else {
            if read_u64(header, 128) != Some(0) {
                return Err(DataError::CorruptSection);
            }
            None
        };

        Ok(Self {
            count,
            bank_len: bytes.len(),
            arg_count: section.arg_count,
            coef_count: section.coef_count,
            cal_count: section.cal.count,
            amplitude,
            phase,
            multipliers,
            coefficients,
            calibration_bias,
            calibration_partials,
            periods,
        })
    }

    /// Returns the number of terms in the view.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Returns whether the view holds no terms.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the total bank size in bytes, including trailing padding.
    #[must_use]
    pub const fn bank_len(&self) -> usize {
        self.bank_len
    }

    /// Returns the number of fundamental arguments per term (`1..=17`).
    #[must_use]
    pub const fn arg_count(&self) -> u8 {
        self.arg_count
    }

    /// Returns the number of stored source coefficients per term (`0..=6`).
    #[must_use]
    pub const fn coefficient_count(&self) -> u8 {
        self.coef_count
    }

    /// Returns the number of calibration partial derivatives per term
    /// (`0..=8`).
    #[must_use]
    pub const fn calibration_count(&self) -> u8 {
        self.cal_count
    }

    /// Returns whether every term stores a period in years.
    #[must_use]
    pub const fn has_period(&self) -> bool {
        self.periods.is_some()
    }

    /// Returns the raw amplitude plane `A` in the section's `units`.
    ///
    /// A `ZERO_A` bank returns a logical zero array of `len()` elements with
    /// no backing bytes.
    #[must_use]
    pub const fn amplitude_plane(&self) -> F64Array<'a> {
        self.amplitude
    }

    /// Returns the raw phase plane `B` in radians.
    ///
    /// A `ZERO_B` bank returns a logical zero array of `len()` elements with
    /// no backing bytes.
    #[must_use]
    pub const fn phase_plane(&self) -> F64Array<'a> {
        self.phase
    }

    /// Returns the multiplier plane, `arg_count * count` elements laid out as
    /// `m[j*count + i]` for argument `j` and term `i`.
    #[must_use]
    pub const fn multiplier_plane(&self) -> I16Array<'a> {
        self.multipliers
    }

    /// Returns the source coefficient plane, `coef_count * count` elements
    /// laid out as `coefs[j*count + i]`, or `None` when absent.
    #[must_use]
    pub const fn coefficient_plane(&self) -> Option<F64Array<'a>> {
        self.coefficients
    }

    /// Returns the constant calibration bias plane `cal.b`, or `None` when the
    /// bank is uncalibrated.
    ///
    /// A calibrated bank with `ZERO_CAL_B` returns `Some` logical zero array of
    /// `len()` elements with no backing bytes.
    #[must_use]
    pub const fn calibration_bias_plane(&self) -> Option<F64Array<'a>> {
        self.calibration_bias
    }

    /// Returns the calibration partial plane, `cal_count * count` elements
    /// laid out as `partials[k*count + i]`, or `None` when uncalibrated.
    #[must_use]
    pub const fn calibration_partial_plane(&self) -> Option<F64Array<'a>> {
        self.calibration_partials
    }

    /// Returns the optional period plane in years.
    #[must_use]
    pub const fn period_plane(&self) -> Option<F64Array<'a>> {
        self.periods
    }

    /// Returns multiplier `arg` of term `index`.
    ///
    /// Returns `None` when `arg >= arg_count()` or `index` is out of bounds.
    /// The multiplier is a dimensionless integer stored as little-endian `i16`.
    #[must_use]
    pub fn multiplier(&self, index: usize, arg: usize) -> Option<i16> {
        if arg >= usize::from(self.arg_count) {
            return None;
        }
        self.multipliers
            .get(arg.checked_mul(self.count)?.checked_add(index)?)
    }

    /// Returns the raw amplitude `A` of term `index` in the section's `units`,
    /// or `None` when out of bounds.
    #[must_use]
    pub fn amplitude(&self, index: usize) -> Option<f64> {
        self.amplitude.get(index)
    }

    /// Returns the phase `B` of term `index` in radians, or `None` when out of
    /// bounds.
    #[must_use]
    pub fn phase(&self, index: usize) -> Option<f64> {
        self.phase.get(index)
    }

    /// Returns source coefficient `coef` of term `index`.
    ///
    /// Returns `None` when the bank has no coefficient plane,
    /// `coef >= coefficient_count()` or `index` is out of bounds.
    #[must_use]
    pub fn coefficient(&self, index: usize, coef: usize) -> Option<f64> {
        if coef >= usize::from(self.coef_count) {
            return None;
        }
        self.coefficients?
            .get(coef.checked_mul(self.count)?.checked_add(index)?)
    }

    /// Returns the constant calibration bias of term `index`, or `None` when
    /// the bank is uncalibrated or `index` is out of bounds.
    #[must_use]
    pub fn calibration_bias(&self, index: usize) -> Option<f64> {
        self.calibration_bias?.get(index)
    }

    /// Returns calibration partial `partial` of term `index`.
    ///
    /// Returns `None` when the bank is uncalibrated,
    /// `partial >= calibration_count()` or `index` is out of bounds.
    #[must_use]
    pub fn calibration_partial(&self, index: usize, partial: usize) -> Option<f64> {
        if partial >= usize::from(self.cal_count) {
            return None;
        }
        self.calibration_partials?
            .get(partial.checked_mul(self.count)?.checked_add(index)?)
    }

    /// Returns the optional period in years of term `index`, or `None` when no
    /// period plane exists or `index` is out of bounds.
    #[must_use]
    pub fn period(&self, index: usize) -> Option<f64> {
        self.periods?.get(index)
    }

    /// Returns term `index` as a decoded [`MultiArgTerm`], or `None` when out
    /// of bounds.
    ///
    /// The returned record copies the multipliers into a fixed array padded
    /// with zeros beyond `arg_count`.
    #[must_use]
    pub fn term(&self, index: usize) -> Option<MultiArgTerm> {
        let mut multipliers = [0_i16; MAX_ARGUMENTS];
        for (arg, slot) in multipliers
            .iter_mut()
            .take(usize::from(self.arg_count))
            .enumerate()
        {
            *slot = self.multiplier(index, arg)?;
        }
        Some(MultiArgTerm {
            multipliers,
            arg_count: self.arg_count,
            amplitude: self.amplitude.get(index)?,
            phase: self.phase.get(index)?,
        })
    }

    /// Iterates over the decoded terms.
    ///
    /// Yields exactly [`MultiArgView::len`] records in storage order.
    #[must_use]
    pub const fn iter(&self) -> MultiArgIter<'a> {
        MultiArgIter {
            view: *self,
            index: 0,
        }
    }

    fn all_finite(&self) -> bool {
        let planes = [
            Some(self.amplitude),
            Some(self.phase),
            self.coefficients,
            self.calibration_bias,
            self.calibration_partials,
            self.periods,
        ];
        planes.into_iter().flatten().all(f64_plane_all_finite)
    }
}

/// One decoded multi-argument analytical term.
///
/// The term contributes
/// `A*sin_or_cos(phase + Σ_j multipliers[j]*arg_j) * T^alpha`; the sign/cosine
/// mode comes from the section's `SeriesKind`. `amplitude` uses the section's
/// `units` and `phase` is in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MultiArgTerm {
    /// Multipliers `m_j` for the first `arg_count` arguments (zero padded).
    pub multipliers: [i16; MAX_ARGUMENTS],
    /// Number of meaningful multiplier entries.
    pub arg_count: u8,
    /// Raw amplitude `A` in the section's units.
    pub amplitude: f64,
    /// Phase `B`, radians.
    pub phase: f64,
}

impl MultiArgTerm {
    /// Returns the multipliers that are in use.
    ///
    /// Slices the first `arg_count` entries, clamped to [`MAX_ARGUMENTS`] so a
    /// hand-built record cannot panic.
    #[must_use]
    pub fn multipliers(&self) -> &[i16] {
        &self.multipliers[..usize::from(self.arg_count).min(MAX_ARGUMENTS)]
    }
}

/// Iterator over [`MultiArgView`].
///
/// Yields decoded [`MultiArgTerm`] records, implements [`ExactSizeIterator`]
/// and is `Clone`/`Copy`.
#[derive(Clone, Copy, Debug)]
pub struct MultiArgIter<'a> {
    view: MultiArgView<'a>,
    index: usize,
}

impl Iterator for MultiArgIter<'_> {
    type Item = MultiArgTerm;

    fn next(&mut self) -> Option<Self::Item> {
        let term = self.view.term(self.index)?;
        self.index += 1;
        Some(term)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.view.count.saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for MultiArgIter<'_> {}

/// Resolves the argument table of an analytical section.
///
/// Returns `&[]` for a per-term or multi-argument bank and when the declared
/// table lies outside the mapped bytes; bank validation reports the corrupt
/// declaration with a typed error.
fn schema6_shared_table<'a>(bytes: &'a [u8], terms: &[u8]) -> &'a [u8] {
    let Some(header) = terms.get(..SCHEMA6_BANK_HEADER_LEN) else {
        return &[];
    };
    let Some(flags) = read_u64(header, 8) else {
        return &[];
    };
    if flags & BANK_FLAG_SHARED_TABLE == 0 {
        return &[];
    }
    let Some(offset) = read_u64(header, 24).and_then(|offset| usize::try_from(offset).ok()) else {
        return &[];
    };
    let Some(count) = read_u64(header, 32).and_then(|count| usize::try_from(count).ok()) else {
        return &[];
    };
    let Some(len) = count.checked_mul(SHARED_ARGUMENT_LEN) else {
        return &[];
    };
    let Some(end) = offset.checked_add(len) else {
        return &[];
    };
    bytes.get(offset..end).unwrap_or(&[])
}

/// Collects the byte ranges of a bank so that overlaps can be rejected.
struct BankRanges {
    ranges: [Option<(usize, usize)>; 16],
    used: usize,
}

impl BankRanges {
    fn new() -> Self {
        let mut ranges = [None; 16];
        ranges[0] = Some((0, SCHEMA6_BANK_HEADER_LEN));
        Self { ranges, used: 1 }
    }

    fn push(&mut self, range: (usize, usize)) -> Result<(), DataError> {
        for existing in self.ranges.iter().flatten() {
            if range.0 < existing.1 && existing.0 < range.1 {
                return Err(DataError::CorruptSection);
            }
        }
        let slot = self
            .ranges
            .get_mut(self.used)
            .ok_or(DataError::CorruptSection)?;
        *slot = Some(range);
        self.used += 1;
        Ok(())
    }

    fn end(&self) -> usize {
        self.ranges
            .iter()
            .flatten()
            .map(|(_, end)| *end)
            .max()
            .unwrap_or(SCHEMA6_BANK_HEADER_LEN)
    }

    fn check_gaps_zero(&self, bytes: &[u8]) -> Result<(), DataError> {
        let mut sorted = [(0_usize, 0_usize); 16];
        let mut count = 0_usize;
        for range in self.ranges.iter().flatten() {
            let slot = sorted.get_mut(count).ok_or(DataError::CorruptSection)?;
            *slot = *range;
            count += 1;
        }
        let slice = &mut sorted[..count];
        for i in 1..slice.len() {
            let mut j = i;
            while j > 0 && slice[j - 1].0 > slice[j].0 {
                slice.swap(j - 1, j);
                j -= 1;
            }
        }
        let mut cursor = 0_usize;
        for &(start, end) in slice.iter() {
            if start < cursor || end > bytes.len() || start > end {
                return Err(DataError::CorruptSection);
            }
            if bytes
                .get(cursor..start)
                .is_none_or(|gap| gap.iter().any(|byte| *byte != 0))
            {
                return Err(DataError::CorruptSection);
            }
            cursor = end;
        }
        if bytes
            .get(cursor..)
            .is_none_or(|tail| tail.iter().any(|byte| *byte != 0))
        {
            return Err(DataError::CorruptSection);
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
        if format_version != FORMAT_VERSION_V6 {
            return Err(DataError::UnsupportedVersion {
                found: format_version,
                supported: SUPPORTED_VERSION,
            });
        }
        let section_len = SECTION_LEN;
        if read_u16(bytes, 10) != Some(HEADER_LEN as u16) {
            return Err(DataError::InvalidHeader);
        }
        if read_u32(bytes, 12) != Some(ENDIANNESS_MARKER) {
            return Err(DataError::UnsupportedEndianness);
        }

        let flags = read_u32(bytes, 16).ok_or(DataError::InvalidHeader)?;
        if flags & !HEADER_FLAGS_KNOWN != 0 || flags & HEADER_FLAG_CHUNKED_SHA256 == 0 {
            return Err(DataError::InvalidHeader);
        }
        // theory_id is informational (v6; v5 legacy field); the reserved u16 must be zero.
        let theory_id = read_u16(bytes, 20).ok_or(DataError::InvalidHeader)?;
        if read_u16(bytes, 22) != Some(0) {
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
        if total_len % 64 != 0 {
            return Err(DataError::Unaligned);
        }

        let section_table_offset = read_u64(bytes, 32).ok_or(DataError::InvalidHeader)?;
        if section_table_offset != HEADER_LEN as u64 {
            return Err(DataError::InvalidHeader);
        }
        let section_table_len = read_u64(bytes, 40).ok_or(DataError::InvalidHeader)?;
        let section_count = read_u32(bytes, 48).ok_or(DataError::InvalidHeader)?;
        if section_count == 0
            || usize::try_from(section_count).map_or(true, |count| count > MAX_SECTIONS)
        {
            return Err(DataError::InvalidHeader);
        }
        let required_features = read_u32(bytes, 52).ok_or(DataError::InvalidHeader)?;
        let unsupported = required_features & !SUPPORTED_FEATURES_V6;
        if unsupported != 0 {
            return Err(DataError::UnsupportedFeature {
                feature: u64::from(unsupported),
            });
        }
        let expected_table_len = u64::from(section_count)
            .checked_mul(section_len as u64)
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
        let index_offset = read_u64(bytes, 104).ok_or(DataError::InvalidHeader)?;
        let index_len = read_u64(bytes, 112).ok_or(DataError::InvalidHeader)?;
        let chunk_table_offset = read_u64(bytes, 120).ok_or(DataError::InvalidHeader)?;
        if chunk_table_offset % 64 != 0 {
            return Err(DataError::Unaligned);
        }
        if chunk_table_offset < HEADER_LEN as u64 + 1 || chunk_table_offset > total_len {
            return Err(DataError::InvalidHeader);
        }
        let hashed_len = chunk_table_offset - HEADER_LEN as u64;
        let chunk_count = hashed_len.div_ceil(CHUNK_SIZE as u64);
        if chunk_count == 0 {
            return Err(DataError::InvalidHeader);
        }
        let chunk_table_len = chunk_count
            .checked_mul(CHUNK_DIGEST_LEN as u64)
            .ok_or(DataError::InvalidHeader)?;
        let chunk_table_end = chunk_table_offset
            .checked_add(chunk_table_len)
            .ok_or(DataError::InvalidHeader)?;
        let expected_total = align64(chunk_table_end).ok_or(DataError::InvalidHeader)?;
        if expected_total != total_len {
            return Err(DataError::InvalidHeader);
        }
        if table_end > chunk_table_offset {
            return Err(DataError::InvalidHeader);
        }
        // The trailing alignment padding after the chunk table must be zero.
        let pad_start = usize::try_from(chunk_table_end).map_err(|_| DataError::InvalidHeader)?;
        let pad_end = usize::try_from(total_len).map_err(|_| DataError::InvalidHeader)?;
        if bytes
            .get(pad_start..pad_end)
            .ok_or(DataError::InvalidHeader)?
            .iter()
            .any(|byte| *byte != 0)
        {
            return Err(DataError::InvalidHeader);
        }
        if (metadata_offset == 0) != (metadata_len == 0)
            || (flags & HEADER_FLAG_METADATA != 0) != (metadata_len != 0)
            || (index_offset == 0) != (index_len == 0)
            || (flags & HEADER_FLAG_INDEX != 0) != (index_len != 0)
        {
            return Err(DataError::InvalidHeader);
        }
        let metadata_end = validate_special_region(
            bytes,
            table_end,
            chunk_table_offset,
            metadata_offset,
            metadata_len,
            "metadata",
        )?;
        let index_end = validate_special_region(
            bytes,
            table_end,
            chunk_table_offset,
            index_offset,
            index_len,
            "index",
        )?;
        if metadata_len != 0
            && index_len != 0
            && metadata_offset < index_end
            && index_offset < metadata_end
        {
            return Err(DataError::SectionOverlap);
        }

        Ok(Self {
            format_version,
            section_len,
            flags,
            theory_id,
            total_len,
            section_table_offset,
            section_table_len,
            section_count,
            required_features,
            payload_sha256,
            metadata_offset,
            metadata_len,
            index_offset,
            index_len,
            chunk_table_offset,
        })
    }
}

fn align64(value: u64) -> Option<u64> {
    value.checked_add(63).map(|rounded| rounded & !63)
}

fn validate_special_region(
    bytes: &[u8],
    table_end: u64,
    total_len: u64,
    offset: u64,
    len: u64,
    _name: &str,
) -> Result<u64, DataError> {
    if len == 0 {
        return Ok(0);
    }
    if offset % 8 != 0 {
        return Err(DataError::Unaligned);
    }
    if offset < table_end {
        return Err(DataError::SectionOverlap);
    }
    let end = offset.checked_add(len).ok_or(DataError::InvalidHeader)?;
    if end > total_len {
        return Err(DataError::InvalidHeader);
    }
    if bytes.get(..HEADER_LEN).is_none() {
        return Err(DataError::InvalidHeader);
    }
    Ok(end)
}

pub(crate) fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let raw: [u8; 2] = bytes.get(offset..offset.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_le_bytes(raw))
}

pub(crate) fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let raw: [u8; 4] = bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(raw))
}

pub(crate) fn read_i32(bytes: &[u8], offset: usize) -> Option<i32> {
    let raw: [u8; 4] = bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    Some(i32::from_le_bytes(raw))
}

pub(crate) fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    let raw: [u8; 8] = bytes.get(offset..offset.checked_add(8)?)?.try_into().ok()?;
    Some(u64::from_le_bytes(raw))
}

pub(crate) fn read_f64(bytes: &[u8], offset: usize) -> Option<f64> {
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
        terms: &'static [(f64, f64, f64, f64)],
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

    fn align(value: usize, alignment: usize) -> usize {
        value.div_ceil(alignment) * alignment
    }

    fn schema6_bank(terms: &[(f64, f64, f64, f64)]) -> Vec<u8> {
        let count = terms.len();
        let mut bytes = vec![0_u8; SCHEMA6_BANK_HEADER_LEN];
        let plane = |bytes: &mut Vec<u8>, values: &[f64]| -> usize {
            let start = align(bytes.len(), 64);
            bytes.resize(start, 0);
            for value in values {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
            start
        };
        let s = plane(&mut bytes, &terms.iter().map(|t| t.2).collect::<Vec<_>>());
        let c = plane(&mut bytes, &terms.iter().map(|t| t.3).collect::<Vec<_>>());
        let phi0 = plane(&mut bytes, &terms.iter().map(|t| t.0).collect::<Vec<_>>());
        let phi1 = plane(&mut bytes, &terms.iter().map(|t| t.1).collect::<Vec<_>>());
        let bank_len = align(bytes.len(), 64);
        bytes.resize(bank_len, 0);

        bytes[..8].copy_from_slice(&SHARED_BANK_MAGIC);
        write_u64(&mut bytes, 8, BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI);
        write_u64(&mut bytes, 16, count as u64);
        write_u64(&mut bytes, 40, s as u64);
        write_u64(&mut bytes, 48, c as u64);
        write_u64(&mut bytes, 64, phi0 as u64);
        write_u64(&mut bytes, 72, phi1 as u64);
        write_u64(&mut bytes, 136, bank_len as u64);
        write_u16(&mut bytes, 144, SCHEMA6_BANK_VERSION);
        bytes
    }

    #[allow(clippy::too_many_arguments)]
    fn write_analytical_section_header(
        bytes: &mut [u8],
        base: usize,
        body: u16,
        coordinate: u8,
        alpha: u8,
        validity: (f64, f64),
        term_offset: u64,
        term_len: u64,
        term_count: u64,
    ) {
        write_u16(bytes, base, body);
        bytes[base + 2] = crate::ids::FRAME_SCHEME_OCTANT;
        bytes[base + 3] = CoordinateSystem::Xyz.id();
        write_u16(bytes, base + 4, Units::AuRad.id());
        bytes[base + 6] = TimeScale::Tdb.id();
        bytes[base + 7] = SeriesKind::Sine.id();
        write_u16(bytes, base + 8, TermSchema::UniversalV6.id());
        bytes[base + 10] = BankKind::Analytical.id();
        bytes[base + 11] = coordinate;
        write_u32(bytes, base + 12, 1);
        write_f64(bytes, base + 16, validity.0);
        write_f64(bytes, base + 24, validity.1);
        write_u64(bytes, base + 32, term_offset);
        write_u64(bytes, base + 40, term_len);
        write_u64(bytes, base + 48, term_count);
        write_u64(bytes, base + 64, 0);
        write_u16(bytes, base + 68, u16::from(BankMode::LinearPerTerm.id()));
        bytes[base + 70] = alpha;
        bytes[base + 71] = TimeUnit::Millennium.id();
    }

    fn seal_v5(bytes: &mut Vec<u8>, chunk_table_offset: usize) {
        let hashed_len = chunk_table_offset as u64 - HEADER_LEN as u64;
        let mut digests = Vec::new();
        let mut start = HEADER_LEN;
        while start < chunk_table_offset {
            let end = (start + CHUNK_SIZE).min(chunk_table_offset);
            digests.push(sha256(&bytes[start..end]));
            start = end;
        }
        let total_len = (chunk_table_offset + digests.len() * CHUNK_DIGEST_LEN).div_ceil(64) * 64;
        bytes.resize(total_len, 0);
        for (index, digest) in digests.iter().enumerate() {
            let base = chunk_table_offset + index * CHUNK_DIGEST_LEN;
            bytes[base..base + CHUNK_DIGEST_LEN].copy_from_slice(digest);
        }
        let mut root = RootHasher::new(hashed_len, digests.len() as u64);
        for digest in &digests {
            root.update_digest(digest);
        }
        let root = root.finish();
        bytes[56..88].copy_from_slice(&root);
        write_u64(bytes, 24, total_len as u64);
        write_u64(bytes, 120, chunk_table_offset as u64);
        let flags = read_u32(bytes, 16).expect("flags") | HEADER_FLAG_CHUNKED_SHA256;
        write_u32(bytes, 16, flags);
    }

    fn build_with(theory: u16, sections: &[TestSection], metadata: &[u8]) -> Vec<u8> {
        let table_len = SECTION_LEN * sections.len();
        let mut cursor = HEADER_LEN + table_len;
        let mut offsets = Vec::with_capacity(sections.len());
        for section in sections {
            cursor = align(cursor, 64);
            offsets.push(cursor);
            cursor += schema6_bank(section.terms).len();
        }
        let terms_end = cursor;
        let (metadata_offset, metadata_len, total_len) = if metadata.is_empty() {
            (0, 0, align(terms_end, 64))
        } else {
            let offset = align(terms_end, 8);
            (offset, metadata.len(), align(offset + metadata.len(), 64))
        };

        let mut bytes = vec![0_u8; total_len];
        bytes[..8].copy_from_slice(&MAGIC);
        write_u16(&mut bytes, 8, FORMAT_VERSION_V6);
        write_u16(&mut bytes, 10, HEADER_LEN as u16);
        write_u32(&mut bytes, 12, ENDIANNESS_MARKER);
        write_u32(&mut bytes, 16, u32::from(!metadata.is_empty()));
        write_u16(&mut bytes, 20, theory);
        write_u64(&mut bytes, 24, total_len as u64);
        write_u64(&mut bytes, 32, HEADER_LEN as u64);
        write_u64(&mut bytes, 40, table_len as u64);
        write_u32(&mut bytes, 48, sections.len() as u32);

        for (index, section) in sections.iter().enumerate() {
            let bank = schema6_bank(section.terms);
            let base = HEADER_LEN + index * SECTION_LEN;
            write_analytical_section_header(
                &mut bytes,
                base,
                section.body,
                section.coordinate,
                section.alpha,
                section.validity,
                offsets[index] as u64,
                bank.len() as u64,
                section.terms.len() as u64,
            );
            bytes[offsets[index]..offsets[index] + bank.len()].copy_from_slice(&bank);
        }

        if !metadata.is_empty() {
            write_u64(&mut bytes, 88, metadata_offset as u64);
            write_u64(&mut bytes, 96, metadata_len as u64);
            bytes[metadata_offset..metadata_offset + metadata.len()].copy_from_slice(metadata);
        }

        seal_v5(&mut bytes, total_len);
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
            terms: &[(0.0, 1.0, 0.0, 1.0)],
        }
    }

    #[cfg(feature = "parallel")]
    fn build_from_banks(sections: &[(u16, u8, u8, &[u8])], metadata: &[u8]) -> Vec<u8> {
        let table_len = SECTION_LEN * sections.len();
        let mut cursor = HEADER_LEN + table_len;
        let mut offsets = Vec::with_capacity(sections.len());
        for (_, _, _, bank) in sections {
            cursor = align(cursor, 64);
            offsets.push(cursor);
            cursor += bank.len();
        }
        let terms_end = cursor;
        let (metadata_offset, metadata_len, total_len) = if metadata.is_empty() {
            (0, 0, align(terms_end, 64))
        } else {
            let offset = align(terms_end, 8);
            (offset, metadata.len(), align(offset + metadata.len(), 64))
        };

        let mut bytes = vec![0_u8; total_len];
        bytes[..8].copy_from_slice(&MAGIC);
        write_u16(&mut bytes, 8, FORMAT_VERSION_V6);
        write_u16(&mut bytes, 10, HEADER_LEN as u16);
        write_u32(&mut bytes, 12, ENDIANNESS_MARKER);
        write_u32(&mut bytes, 16, u32::from(!metadata.is_empty()));
        write_u16(&mut bytes, 20, 1);
        write_u64(&mut bytes, 24, total_len as u64);
        write_u64(&mut bytes, 32, HEADER_LEN as u64);
        write_u64(&mut bytes, 40, table_len as u64);
        write_u32(&mut bytes, 48, sections.len() as u32);

        for (index, (body, coordinate, alpha, bank)) in sections.iter().enumerate() {
            let base = HEADER_LEN + index * SECTION_LEN;
            write_analytical_section_header(
                &mut bytes,
                base,
                *body,
                *coordinate,
                *alpha,
                VALID,
                offsets[index] as u64,
                bank.len() as u64,
                read_u64(bank, 16).expect("term count"),
            );
            bytes[offsets[index]..offsets[index] + bank.len()].copy_from_slice(bank);
        }

        if !metadata.is_empty() {
            write_u64(&mut bytes, 88, metadata_offset as u64);
            write_u64(&mut bytes, 96, metadata_len as u64);
            bytes[metadata_offset..metadata_offset + metadata.len()].copy_from_slice(metadata);
        }

        seal_v5(&mut bytes, total_len);
        bytes
    }

    #[test]
    fn parses_minimal_container() {
        let bytes = build(1, &[one_section()]);
        let container = Container::parse(&bytes, Verify::Payload).expect("valid container");
        assert_eq!(container.header().format_version, FORMAT_VERSION_V6);
        assert_eq!(container.header().theory_id, 1);
        assert_eq!(container.section_count(), 1);

        let section = container.section(0).expect("section");
        assert_eq!(section.body_id, 1);
        assert_eq!(section.coordinate, 1);
        assert_eq!(section.alpha, 0);
        assert_eq!(section.term_count, 1);
        assert_eq!(section.terms.len(), schema6_bank(one_section().terms).len());
        assert_eq!(container.metadata(), None);
        assert!(container.has_body(1));
        assert!(!container.has_body(2));
        assert_eq!(container.body_validity(1), Some(VALID));
        assert!(container.find(1, 1, 0).is_some());
        assert!(container.find(1, 1, 1).is_none());
        assert_eq!(container.sections_for_body(1).count(), 1);
        assert_eq!(container.sections_for_body(9).count(), 0);
        assert!(container.find_series(1, 1, 0, 0).is_some());
    }

    #[test]
    fn exposes_section_defaults() {
        let bytes = build(1, &[one_section()]);
        let container = Container::parse(&bytes, Verify::HeaderOnly).expect("valid");
        let section = container.section(0).expect("section");
        assert_eq!(section.series_id, 0);
        assert_eq!(section.arg_set, 0);
        assert_eq!(section.param_set, 0);
        assert_eq!(section.arg_count, 0);
        assert_eq!(section.coef_count, 0);
        assert_eq!(section.arg_max_power, 0);
        assert!(section.cal.is_empty());
        assert!(!section.has_period);
        assert_eq!(section.target, 0);
        assert_eq!(section.center, 0);
        assert_eq!(section.key(), (1, 0, 0, 0, 1, 1, 0, 0));
        assert_eq!(section.time_unit(), Some(TimeUnit::Millennium));
        assert_eq!(section.bank_mode(), Some(BankMode::LinearPerTerm));
        assert_eq!(section.bank_kind(), Some(BankKind::Analytical));
        assert!(section.numeric_bank().is_none());
        assert!(matches!(
            section.terms_view().expect("view"),
            TermView::Schema6(_)
        ));
    }

    #[test]
    fn parses_metadata() {
        let bytes = build_with(1, &[one_section()], b"hello");
        let container = Container::parse(&bytes, Verify::Payload).expect("valid container");
        assert!(container.header().has_metadata());
        assert_eq!(container.metadata(), Some(b"hello".as_slice()));
    }

    #[cfg(feature = "parallel")]
    #[test]
    fn parallel_validation_parses_large_container_and_keeps_error_priority() {
        let terms: Vec<(f64, f64, f64, f64)> = (0..40_000)
            .map(|index| (index as f64 * 0.001, 1.0, 0.5, -0.25))
            .collect();
        let bank0 = schema6_bank(&terms);
        let bank1 = schema6_bank(&terms);
        let bytes = build_from_banks(
            &[(1, 1, 0, bank0.as_slice()), (1, 1, 1, bank1.as_slice())],
            &[],
        );
        assert!(bytes.len() >= PARALLEL_VALIDATION_MIN_BYTES);

        let header = Container::parse(&bytes, Verify::HeaderOnly).expect("large header");
        assert_eq!(header.section_count(), 2);
        let payload = Container::parse(&bytes, Verify::Payload).expect("large payload");
        assert_eq!(payload.section_count(), 2);
        assert!(payload.section(1).expect("section").schema6_bank().is_ok());

        let mut bad_digest = bytes.clone();
        bad_digest[56] ^= 0xff;
        assert!(Container::parse(&bad_digest, Verify::HeaderOnly).is_ok());
        assert!(matches!(
            Container::parse(&bad_digest, Verify::Payload),
            Err(DataError::ChecksumMismatch { .. })
        ));

        let mut bad_bank1 = bank1.clone();
        let s_offset = read_u64(&bad_bank1, 40).expect("s_off") as usize;
        bad_bank1[s_offset..s_offset + 8].copy_from_slice(&f64::NAN.to_le_bytes());
        let mut bad_later = build_from_banks(
            &[(1, 1, 0, bank0.as_slice()), (1, 1, 1, bad_bank1.as_slice())],
            &[],
        );
        bad_later[56] ^= 0xff;
        assert!(matches!(
            Container::parse(&bad_later, Verify::Payload),
            Err(DataError::NonFiniteTerm {
                body_id: 1,
                coordinate: 1,
                alpha: 1
            })
        ));

        let mut bad_bank0 = bank0.clone();
        let s0_offset = read_u64(&bad_bank0, 40).expect("s_off") as usize;
        bad_bank0[s0_offset..s0_offset + 8].copy_from_slice(&f64::INFINITY.to_le_bytes());
        let bad_earlier = build_from_banks(
            &[
                (1, 1, 0, bad_bank0.as_slice()),
                (1, 1, 1, bad_bank1.as_slice()),
            ],
            &[],
        );
        assert!(matches!(
            Container::parse(&bad_earlier, Verify::HeaderOnly),
            Err(DataError::NonFiniteTerm {
                body_id: 1,
                coordinate: 1,
                alpha: 0
            })
        ));

        let mut overlapping = bytes.clone();
        let first_offset = read_u64(&overlapping, HEADER_LEN + 32).expect("first off");
        write_u64(
            &mut overlapping,
            HEADER_LEN + SECTION_LEN + 32,
            first_offset,
        );
        assert!(matches!(
            Container::parse(&overlapping, Verify::HeaderOnly),
            Err(DataError::SectionOverlap)
        ));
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
        let term_offset = Container::parse(&bytes, Verify::HeaderOnly)
            .expect("valid fixture")
            .section(0)
            .expect("section")
            .term_offset as usize;
        let s_offset = read_u64(&bytes, term_offset + 40).expect("s_off") as usize;
        bytes[term_offset + s_offset] ^= 0x01;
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

        for version in [1_u16, 3, 99] {
            let mut bytes = build(1, &[one_section()]);
            write_u16(&mut bytes, 8, version);
            assert!(matches!(
                Container::parse(&bytes, Verify::HeaderOnly),
                Err(DataError::UnsupportedVersion { found, .. }) if found == version
            ));
        }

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
        write_u64(&mut bytes, 40, SECTION_LEN as u64 + 1);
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
        let extended = bytes.len() as u64 + 64;
        write_u64(&mut bytes, 24, extended);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::Truncated { .. })
        ));

        let mut bytes = build(1, &[one_section()]);
        let shortened = bytes.len() as u64 - 64;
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
        for schema in [1_u16, 2, 3, 5, 6, 7] {
            let mut bytes = build(1, &[one_section()]);
            write_u16(&mut bytes, HEADER_LEN + 8, schema);
            assert!(matches!(
                Container::parse(&bytes, Verify::HeaderOnly),
                Err(DataError::UnsupportedTermSchema { found }) if found == schema
            ));
        }
        let mut bytes = build(1, &[one_section()]);
        bytes[HEADER_LEN + 10] = 9;
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::UnsupportedBankKind { found: 9 })
        ));
    }

    #[test]
    fn rejects_bad_time_unit_and_bank_mode() {
        for (time_unit, bank_mode) in [(0_u8, 2_u16), (1, 0), (0, 0), (1, 9)] {
            let mut bytes = build(1, &[one_section()]);
            bytes[HEADER_LEN + 71] = time_unit;
            write_u16(&mut bytes, HEADER_LEN + 68, bank_mode);
            assert!(matches!(
                Container::parse(&bytes, Verify::HeaderOnly),
                Err(DataError::BadTimeUnit { .. }) | Err(DataError::BadBankMode { .. })
            ));
        }
    }

    #[test]
    fn detects_bad_alpha_and_coordinate() {
        let mut bytes = build(1, &[one_section()]);
        bytes[HEADER_LEN + 70] = 21;
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidSection)
        ));

        let mut bytes = build(1, &[one_section()]);
        bytes[HEADER_LEN + 11] = 0;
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
                terms: one_section().terms,
            });
        }
        let mut bytes = build(1, &sections);
        for index in 0..sections.len() {
            bytes[HEADER_LEN + index * SECTION_LEN + 11] = 0;
        }
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::BadCoordinate { found: 0 })
        ));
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
        let term_len = read_u64(&bytes, HEADER_LEN + 40).expect("term_len");
        write_u64(&mut bytes, HEADER_LEN + 40, term_len + 64);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::CorruptSection) | Err(DataError::InvalidSection)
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
            terms: one_section().terms,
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
            terms: one_section().terms,
        };
        let second = TestSection {
            body: 1,
            coordinate: 1,
            alpha: 1,
            validity: VALID,
            terms: one_section().terms,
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
        let first_term_offset = read_u64(&bytes, HEADER_LEN + 32).expect("offset");
        write_u64(&mut bytes, second_offset, first_term_offset);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::SectionOverlap)
        ));
    }

    #[test]
    fn detects_inconsistent_body_metadata() {
        let first = TestSection {
            body: 1,
            coordinate: 1,
            alpha: 0,
            validity: VALID,
            terms: one_section().terms,
        };
        let second = TestSection {
            body: 1,
            coordinate: 2,
            alpha: 0,
            validity: (2_300_000.0, 2_600_000.0),
            terms: one_section().terms,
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
            terms: &[(0.0, 1.0, f64::INFINITY, 1.0)],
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
    fn accepts_sections_in_coordinate_order() {
        let sections = [
            TestSection {
                body: 1,
                coordinate: 1,
                alpha: 0,
                validity: VALID,
                terms: &[(0.0, 1.0, 1.0, 0.0)],
            },
            TestSection {
                body: 1,
                coordinate: 2,
                alpha: 0,
                validity: VALID,
                terms: &[(0.0, 1.0, 2.0, 0.0)],
            },
            TestSection {
                body: 1,
                coordinate: 3,
                alpha: 0,
                validity: VALID,
                terms: &[(0.0, 1.0, 3.0, 0.0)],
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

    #[test]
    fn f64_array_as_slice_requires_alignment_and_whole_elements() {
        #[repr(align(8))]
        struct Aligned([u8; 24]);
        #[repr(align(8))]
        struct AlignedWide([u8; 32]);

        let values = [1.5_f64, -2.25, 42.0];
        let mut bytes = [0_u8; 24];
        for (slot, value) in bytes.chunks_exact_mut(8).zip(values) {
            slot.copy_from_slice(&value.to_le_bytes());
        }
        let buffer = Aligned(bytes);
        let array = F64Array::new(&buffer.0);

        if cfg!(target_endian = "little") {
            let slice = array.as_slice().expect("aligned little-endian buffer");
            assert_eq!(slice.len(), values.len());
            assert_eq!(slice, &values);
            assert_eq!(
                slice.to_vec(),
                (0..values.len())
                    .map(|index| array.get(index).expect("in bounds"))
                    .collect::<Vec<_>>()
            );
            assert_eq!(slice.to_vec(), array.iter().collect::<Vec<_>>());
        }

        assert!(F64Array::new(&buffer.0[..23]).as_slice().is_none());
        let wide = AlignedWide([0_u8; 32]);
        assert!(F64Array::new(&wide.0[1..25]).as_slice().is_none());
    }

    #[test]
    fn i16_array_as_slice_returns_typed_values() {
        #[repr(align(8))]
        struct Aligned([u8; 12]);

        let values = [i16::MIN, -1, 0, 1234, i16::MAX, -12345];
        let mut bytes = [0_u8; 12];
        for (slot, value) in bytes.chunks_exact_mut(2).zip(values) {
            slot.copy_from_slice(&value.to_le_bytes());
        }
        let buffer = Aligned(bytes);
        let array = I16Array::new(&buffer.0);

        if cfg!(target_endian = "little") {
            let slice: &[i16] = array.as_slice().expect("aligned little-endian buffer");
            assert_eq!(slice.len(), values.len());
            assert_eq!(slice, &values);
            assert_eq!(
                slice.to_vec(),
                (0..values.len())
                    .map(|index| array.get(index).expect("in bounds"))
                    .collect::<Vec<_>>()
            );
            assert_eq!(slice.to_vec(), array.iter().collect::<Vec<_>>());
        }

        assert!(I16Array::new(&buffer.0[..11]).as_slice().is_none());
        assert!(I16Array::new(&buffer.0[1..11]).as_slice().is_none());
    }

    #[test]
    fn u16_array_as_slice_returns_typed_values() {
        #[repr(align(8))]
        struct Aligned([u8; 8]);

        let values = [0_u16, 1, 0x1234, u16::MAX];
        let mut bytes = [0_u8; 8];
        for (slot, value) in bytes.chunks_exact_mut(2).zip(values) {
            slot.copy_from_slice(&value.to_le_bytes());
        }
        let buffer = Aligned(bytes);
        let array = U16Array::new(&buffer.0);

        if cfg!(target_endian = "little") {
            let slice: &[u16] = array.as_slice().expect("aligned little-endian buffer");
            assert_eq!(slice.len(), values.len());
            assert_eq!(slice, &values);
            assert_eq!(
                slice.to_vec(),
                (0..values.len())
                    .map(|index| array.get(index).expect("in bounds"))
                    .collect::<Vec<_>>()
            );
            assert_eq!(slice.to_vec(), array.iter().collect::<Vec<_>>());
        }

        assert!(U16Array::new(&buffer.0[..7]).as_slice().is_none());
        assert!(U16Array::new(&buffer.0[1..7]).as_slice().is_none());
    }

    #[test]
    fn f64_array_zero_and_strided_views() {
        let zero = F64Array::zero(3);
        assert!(zero.is_zero());
        assert_eq!(zero.len(), 3);
        assert!(!zero.is_empty());
        assert_eq!(zero.get(0), Some(0.0));
        assert_eq!(zero.get(2), Some(0.0));
        assert_eq!(zero.get(3), None);
        assert_eq!(zero.iter().collect::<Vec<_>>(), vec![0.0, 0.0, 0.0]);
        assert_eq!(zero.iter().len(), 3);
        assert!(zero.as_slice().is_none());
        assert!(zero.as_bytes().is_empty());
        assert_eq!(zero.into_iter().count(), 3);
        // A zero plane is accepted without ever walking its logical length.
        assert!(f64_plane_all_finite(F64Array::zero(usize::MAX)));

        let pairs = [1.5_f64, -2.5, 3.0, 4.5, -5.0, 6.25];
        let mut bytes = Vec::new();
        for value in pairs {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let pair_plane = F64Array::new(&bytes);
        let sine = F64Array::strided(&bytes, 0, 3);
        let cosine = F64Array::strided(&bytes, 8, 3);
        assert_eq!(pair_plane.len(), 6);
        assert_eq!(sine.len(), 3);
        assert_eq!(cosine.len(), 3);
        assert!(!sine.is_zero());
        assert!(sine.as_slice().is_none());
        assert!(cosine.as_slice().is_none());
        assert_eq!(sine.as_bytes().len(), bytes.len());
        assert_eq!(cosine.as_bytes().len(), bytes.len());
        assert_eq!(sine.get(0), Some(1.5));
        assert_eq!(sine.get(2), Some(-5.0));
        assert_eq!(sine.get(3), None);
        assert_eq!(cosine.get(0), Some(-2.5));
        assert_eq!(cosine.get(2), Some(6.25));
        assert_eq!(cosine.get(3), None);
        assert_eq!(sine.iter().collect::<Vec<_>>(), vec![1.5, 3.0, -5.0]);
        assert_eq!(cosine.iter().collect::<Vec<_>>(), vec![-2.5, 4.5, 6.25]);
        assert!(f64_plane_all_finite(sine));
        assert!(f64_plane_all_finite(cosine));
        assert_eq!(sine.into_iter().count(), 3);
    }

    #[test]
    fn schema6_table_end_rejects_overflowing_lengths_and_offsets() {
        // On 64-bit the `count * 16` multiplication overflows; on 32-bit the
        // following absolute-offset addition does. Both paths must be checked.
        assert_eq!(
            schema6_table_end(u64::MAX, usize::MAX).unwrap_err(),
            DataError::CorruptSection
        );
        assert_eq!(
            schema6_table_end(u64::MAX, 1).unwrap_err(),
            DataError::CorruptSection
        );
        assert_eq!(
            schema6_table_end(192, 2).expect("valid table end"),
            192 + 2 * SHARED_ARGUMENT_LEN as u64
        );
    }

    #[test]
    fn f64_plane_validation_matches_scalar_iterator() {
        const VALUES: [f64; 8] = [
            0.0,
            1.0,
            -2.5,
            f64::MIN_POSITIVE,
            f64::MAX,
            -0.0,
            1.0e300,
            -1.0e-300,
        ];
        #[repr(align(8))]
        struct Aligned([u8; 8 * 8]);

        let mut aligned_bytes = Aligned([0_u8; 8 * 8]);
        for (slot, value) in aligned_bytes.0.chunks_exact_mut(8).zip(VALUES) {
            slot.copy_from_slice(&value.to_le_bytes());
        }
        let aligned = F64Array::new(&aligned_bytes.0);
        assert_eq!(
            f64_plane_all_finite(aligned),
            aligned.iter().all(f64::is_finite)
        );
        assert!(f64_plane_all_finite(aligned));

        // Offset by one byte so `as_slice` returns `None` and the scalar
        // iterator handles the same values.
        #[repr(align(8))]
        struct Shifted([u8; 8 * 8 + 1]);
        let mut shifted_bytes = Shifted([0_u8; 8 * 8 + 1]);
        shifted_bytes.0[1..].copy_from_slice(&aligned_bytes.0);
        let shifted = F64Array::new(&shifted_bytes.0[1..]);
        assert!(shifted.as_slice().is_none());
        assert!(f64_plane_all_finite(shifted));
        assert_eq!(
            f64_plane_all_finite(shifted),
            aligned.iter().all(f64::is_finite)
        );

        // `NaN`, `+∞` and `-∞` are rejected at every position on both paths.
        for special in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for index in 0..VALUES.len() {
                let mut bytes = aligned_bytes.0;
                bytes[index * 8..index * 8 + 8].copy_from_slice(&special.to_le_bytes());
                let fast = F64Array::new(&bytes);
                if cfg!(target_endian = "little") {
                    assert!(fast.as_slice().is_some());
                } else {
                    assert!(fast.as_slice().is_none());
                }
                assert!(!f64_plane_all_finite(fast));
                assert_eq!(f64_plane_all_finite(fast), fast.iter().all(f64::is_finite));

                let mut shifted = Shifted([0_u8; 8 * 8 + 1]);
                shifted.0[1..].copy_from_slice(&bytes);
                shifted.0[1 + index * 8..1 + index * 8 + 8].copy_from_slice(&special.to_le_bytes());
                let fallback = F64Array::new(&shifted.0[1..]);
                assert!(fallback.as_slice().is_none());
                assert!(!f64_plane_all_finite(fallback));
                assert_eq!(
                    f64_plane_all_finite(fallback),
                    fallback.iter().all(f64::is_finite)
                );
            }
        }

        // Trailing partial bytes are ignored by both paths.
        let mut partial = [0_u8; 8 * 8 + 4];
        partial[..8 * 8].copy_from_slice(&aligned_bytes.0);
        partial[8 * 8..].copy_from_slice(&f64::INFINITY.to_le_bytes()[..4]);
        let partial = F64Array::new(&partial);
        assert!(partial.as_slice().is_none());
        assert!(f64_plane_all_finite(partial));
    }

    #[test]
    fn u16_index_validation_matches_scalar_iterator() {
        let reference = |array: U16Array<'_>, count: usize| {
            array.iter().all(|value| usize::from(value) < count)
        };

        #[repr(align(2))]
        struct Aligned([u8; 6]);
        let mut aligned_bytes = Aligned([0_u8; 6]);
        for (slot, value) in aligned_bytes.0.chunks_exact_mut(2).zip([0_u16, 5, 9]) {
            slot.copy_from_slice(&value.to_le_bytes());
        }
        let aligned = U16Array::new(&aligned_bytes.0);
        assert_eq!(all_indices_below(aligned, 10), reference(aligned, 10));
        assert!(all_indices_below(aligned, 10));
        assert!(!all_indices_below(aligned, 9));
        assert!(!all_indices_below(aligned, 6));
        assert!(all_indices_below(aligned, usize::MAX));
        assert!(all_indices_below(aligned, MAX_SHARED_ARGUMENTS));

        #[repr(align(8))]
        struct Shifted([u8; 7]);
        let mut shifted_bytes = Shifted([0_u8; 7]);
        shifted_bytes.0[1..].copy_from_slice(&aligned_bytes.0);
        let shifted = U16Array::new(&shifted_bytes.0[1..]);
        assert!(shifted.as_slice().is_none());
        for count in [0, 1, 5, 6, 9, 10, usize::MAX] {
            assert_eq!(all_indices_below(shifted, count), reference(shifted, count));
            assert_eq!(
                all_indices_below(aligned, count),
                all_indices_below(shifted, count)
            );
        }

        // `u16::MAX` is in range only for the maximum shared table size.
        let max_bytes = u16::MAX.to_le_bytes();
        let max = U16Array::new(&max_bytes);
        assert!(!all_indices_below(max, usize::from(u16::MAX)));
        assert!(all_indices_below(max, MAX_SHARED_ARGUMENTS));
    }

    #[test]
    fn rejects_old_format_versions() {
        for version in [1_u16, 2, 3, 4, 99] {
            let mut bytes = build(1, &[one_section()]);
            write_u16(&mut bytes, 8, version);
            assert!(matches!(
                Container::parse(&bytes, Verify::HeaderOnly),
                Err(DataError::UnsupportedVersion { found, supported })
                    if found == version && supported == LATEST_FORMAT_VERSION
            ));
        }
    }

    #[cfg(target_endian = "big")]
    #[test]
    fn big_endian_container_uses_scalar_fallback() {
        let bytes = build(1, &[one_section()]);
        let container = Container::parse(&bytes, Verify::Payload).expect("valid container");
        let bank = container
            .section(0)
            .expect("section")
            .schema6_bank()
            .expect("bank");
        let Schema6View::Linear(view) = bank.view() else {
            panic!("expected linear bank");
        };
        assert!(view.sine_plane().as_slice().is_none());
        assert!(view.cosine_plane().as_slice().is_none());
        assert!(view.phase0_plane().as_slice().is_none());
        assert!(view.phase1_plane().as_slice().is_none());

        let section = TestSection {
            body: 1,
            coordinate: 1,
            alpha: 0,
            validity: VALID,
            terms: &[(0.0, 1.0, f64::NAN, 1.0)],
        };
        assert!(matches!(
            Container::parse(&build(1, &[section]), Verify::HeaderOnly),
            Err(DataError::NonFiniteTerm { .. })
        ));
    }

    #[test]
    fn multi_chunk_payload_verifies_and_detects_corruption() {
        let metadata = vec![b'm'; CHUNK_SIZE + 123];
        let bytes = build_with(1, &[one_section()], &metadata);
        let header = *Container::parse(&bytes, Verify::HeaderOnly)
            .expect("header")
            .header();
        assert_eq!(header.chunk_count(), 2);
        assert_eq!(
            header.hashed_len(),
            header.chunk_table_offset - HEADER_LEN as u64
        );
        let container = Container::parse(&bytes, Verify::Payload).expect("payload");
        container.verify_payload().expect("explicit verify");
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly)
                .expect("header")
                .header()
                .chunk_count(),
            2
        );

        let table_offset = header.chunk_table_offset as usize;
        // Content corruption in the second chunk.
        let mut bad = bytes.clone();
        bad[HEADER_LEN + CHUNK_SIZE] ^= 0x01;
        assert!(Container::parse(&bad, Verify::HeaderOnly).is_ok());
        assert!(matches!(
            Container::parse(&bad, Verify::Payload),
            Err(DataError::ChecksumMismatch { .. })
        ));
        // Chunk table corruption.
        let mut bad = bytes.clone();
        bad[table_offset + 32] ^= 0x01;
        assert!(Container::parse(&bad, Verify::HeaderOnly).is_ok());
        assert!(matches!(
            Container::parse(&bad, Verify::Payload),
            Err(DataError::ChecksumMismatch { .. })
        ));
        // Root digest corruption.
        let mut bad = bytes.clone();
        bad[56] ^= 0x01;
        assert!(matches!(
            Container::parse(&bad, Verify::Payload),
            Err(DataError::ChecksumMismatch { .. })
        ));
        // Header flags must request chunked SHA-256.
        let mut bad = bytes.clone();
        let flags = read_u32(&bad, 16).expect("flags") & !HEADER_FLAG_CHUNKED_SHA256;
        write_u32(&mut bad, 16, flags);
        assert_eq!(
            Container::parse(&bad, Verify::HeaderOnly).unwrap_err(),
            DataError::InvalidHeader
        );
        // Chunk table offset must be 64-aligned, > 128 and satisfy the total
        // length relation.
        let mut bad = bytes.clone();
        write_u64(&mut bad, 120, header.chunk_table_offset + 1);
        assert_eq!(
            Container::parse(&bad, Verify::HeaderOnly).unwrap_err(),
            DataError::Unaligned
        );
        let mut bad = bytes.clone();
        write_u64(&mut bad, 120, header.chunk_table_offset + 64);
        assert_eq!(
            Container::parse(&bad, Verify::HeaderOnly).unwrap_err(),
            DataError::InvalidHeader
        );
        let mut bad = bytes.clone();
        write_u64(&mut bad, 120, HEADER_LEN as u64);
        assert_eq!(
            Container::parse(&bad, Verify::HeaderOnly).unwrap_err(),
            DataError::InvalidHeader
        );
        // Wrong chunk count implied by chunk_table_offset (with matching total
        // length) breaks the chunk table layout.
        let mut bad = bytes.clone();
        let wrong_offset = header.chunk_table_offset + 64;
        write_u64(&mut bad, 120, wrong_offset);
        assert_eq!(
            Container::parse(&bad, Verify::HeaderOnly).unwrap_err(),
            DataError::InvalidHeader
        );
    }

    #[test]
    fn single_chunk_trailing_padding_must_be_zero() {
        let bytes = build(1, &[one_section()]);
        let header = *Container::parse(&bytes, Verify::HeaderOnly)
            .expect("header")
            .header();
        assert_eq!(header.chunk_count(), 1);
        assert_eq!(header.total_len as usize, bytes.len());
        let mut bad = bytes.clone();
        let last = bad.len() - 1;
        bad[last] = 1;
        assert_eq!(
            Container::parse(&bad, Verify::HeaderOnly).unwrap_err(),
            DataError::InvalidHeader
        );
        assert_eq!(
            Container::parse(&bad, Verify::Payload).unwrap_err(),
            DataError::InvalidHeader
        );
    }
}
