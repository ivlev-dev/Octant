//! Unified `.octant` container format (v6) and read-only data loaders.
//!
//! `octant-data` owns the on-disk wire format described in
//! [docs/container.md](../../../docs/container.md) and the platform layer used
//! to open data files. It knows nothing about VSOP87 or any other ephemeris
//! theory; semantic checks (which bodies and frames a specific theory accepts)
//! live in the theory crates.
//!
//! # Architecture and data model
//!
//! The crate is split into three layers:
//!
//! * **Parsing and validation** — [`Container`] borrows a byte slice, parses
//!   the 128-byte [`Header`], the 128-byte [`Section`] records, analytical
//!   `OCTBANK5` banks, numerical `OCTNUM5` banks, small-body catalog
//!   `OCTCAT1` banks, an optional `OCTIDX1`
//!   [`ContainerIndex`] and validates every structural invariant. It is
//!   `no_std` and allocation-free on the sequential path. With `std` and the
//!   `parallel` feature, containers of at least 2 MiB with at least two
//!   sections validate their independent per-section checks on a rayon pool
//!   (which allocates a small result vector and, on first use, the pool's
//!   worker threads); cross-section checks stay sequential and the error order
//!   is identical. Scalar decoding uses `from_le_bytes` on unaligned slices, so
//!   arbitrary byte slices are accepted. The only `unsafe` code in the parser
//!   is the three checked zero-copy helpers [`F64Array::as_slice`],
//!   [`I16Array::as_slice`] and [`U16Array::as_slice`].
//! * **Stores** — [`DataStore`] is the common infallible byte-source trait,
//!   implemented for `&[u8]`, arrays, `&T` and the concrete stores.
//!   `MmapStore` (feature `mmap`, default) maps a file read-only with
//!   `memmap2`; `CopyStore` (feature `copy-fallback`, off by default) copies
//!   the file into a `Vec<u8>`; `Store` is a feature-dependent enum over the
//!   available variants.
//! * **Environment and path policy** — `DataRoot` (feature `std`)
//!   canonicalises a directory, enforces a path allowlist and rejects
//!   symlinks, non-regular files and oversized files before opening a file
//!   read-only.
//!
//! The data model mirrors the container format. Sections are sorted by the v6
//! key `(body_id, target, center, frame_scheme, frame_id, coordinate,
//! series_id, alpha)` and point at an analytical bank (`bank_kind = 1`,
//! [`Schema6Bank`] with [`LinearView`] or [`MultiArgView`]), a numerical bank
//! (`bank_kind = 2`, [`NumericBank`]) in km and TDB seconds past J2000, or a
//! small-body catalog bank (`bank_kind = 3`, [`CatalogBank`]).
//! Auxiliary table banks (`bank_kind = 4`, [`AuxBank`]) validate the `OCTAUX1`
//! envelope and the implemented schema 1 payloads: PCK orientation
//! (`aux_kind = 3`, [`PckBank`]) and the star catalog (`aux_kind = 4`,
//! [`StarCatalogBank`]); known but unimplemented kinds/schemas return typed
//! `UnsupportedAuxKind`/`UnsupportedAuxSchema`.
//! All views are zero-copy borrows of the input byte slice.
//!
//! # Container invariants
//!
//! [`Container::parse`] rejects, with a [`DataError`]:
//!
//! * wrong magic, any format version other than `6`, endianness marker or
//!   header length;
//! * truncated input, offsets/lengths not aligned to their required boundary
//!   (64 bytes for banks/planes, 8 bytes for metadata/index), overlapping
//!   section/metadata/index ranges or non-multiple-of-64 total length;
//! * unknown theory-independent identifiers (frame scheme, frame, coordinate
//!   system, units, time scale, series kind, term schema, bank kind, numerical
//!   encoding, time unit, bank mode or bank revision), unsupported required
//!   feature bits and unknown critical extension tags;
//! * malformed sections, analytical extensions, `OCTEXT1` TLV blocks and
//!   `OCTBANK5` bank headers, flags, planes or padding;
//! * malformed `OCTNUM5` headers, flags, descriptor tables, time tags, block
//!   indexes, auxiliary parameters, SoA planes, record strides/padding,
//!   finiteness and encoding-specific invariants;
//! * malformed `OCTCAT1` headers, flags, block layout/alignment/padding, SoA
//!   columns, element finiteness/ranges, string pool/UTF-8, key normalization
//!   and index sorting or references;
//! * unsorted or duplicated sections, analytical sections of one body that
//!   disagree on frame, units, time scale or validity window;
//! * invalid validity windows, non-finite analytical terms, non-finite
//!   numerical data, `target == center` or a missing coordinate component;
//! * a malformed optional `OCTIDX1` index (bounds, ordering, references,
//!   padding), malformed chunk table/offset/padding, or a chunk/root SHA-256
//!   mismatch when [`Verify::Payload`] is requested.
//!
//! Only `format_version = 6` with 128-byte header and sections, the required
//! chunked SHA-256 header flag and `term_schema = 9` is accepted. Legacy
//! v1..v5 containers are rejected with [`DataError::UnsupportedVersion`]
//! (`supported: 6`); old term schemas are rejected with
//! [`DataError::UnsupportedTermSchema`].
//!
//! # Errors
//!
//! * [`DataError`] covers container parsing/validation and the semantic checks
//!   performed by theory crates on top of it. It is `#[non_exhaustive]`.
//! * [`LoadError`] (feature `std`) covers resolving, opening and mapping a data
//!   file, plus wrapper variants for I/O and container errors. It is
//!   `#[non_exhaustive]` and exposes underlying I/O errors through
//!   [`std::error::Error::source`].
//!
//! # Features and `no_std`
//!
//! | feature | default | effect |
//! |---|---|---|
//! | `std` | yes | enables `DataRoot`, `LoadError`, `DataRoot::open`, `parallel` and the file loaders |
//! | `mmap` | yes | enables `MmapStore`, `DataRoot::open` and read-only `memmap2` mappings; requires `std` |
//! | `copy-fallback` | no | enables `CopyStore` and `DataRoot::open_copy`; requires `std` |
//! | `parallel` | no | validate independent per-section checks of containers ≥ 2 MiB with ≥ 2 sections and hash multi-chunk payloads on a rayon pool; requires `std` |
//!
//! With default features disabled the crate is `#![no_std]` and
//! allocation-free: [`Container`], [`Header`], [`Section`], the typed array
//! views (including the three audited zero-copy helpers), the [`ids`] module,
//! [`sha256`] and [`verify_sha256`] remain available. The `mmap`,
//! `copy-fallback` and `parallel` features all imply `std`; file loading,
//! `DataRoot` and the parallel helpers are not available without `std`. Small
//! containers (< 2 MiB or fewer than two sections) keep the allocation-free
//! sequential validation path even when `parallel` is enabled.
//!
//! # Environment contract
//!
//! The crate performs no network access and no implicit data search. The
//! environment variables read by this crate are `OCTANT_DATA_DIR` and the
//! optional size override `OCTANT_MAX_FILE_SIZE` (bytes), in
//! `DataRoot::from_env`:
//!
//! * `OCTANT_DATA_DIR` names the canonical data root; if it is unset,
//!   `DataRoot::from_env` returns [`LoadError::DataDirNotSet`].
//! * `OCTANT_MAX_FILE_SIZE` optionally overrides the file-size resource limit;
//!   [`DataRoot::new_numeric`] provides the larger 16 GiB default for
//!   multi-GB numerical DE files while keeping the same path/TOCTOU policy.
//! * Explicit file variables such as `OCTANT_VSOP87A_FILE` and
//!   `OCTANT_PLANETARY_FILE` are resolved by the theory crates, not by
//!   `octant-data`. They must point inside the canonical `OCTANT_DATA_DIR` root;
//!   if such a variable is set without `OCTANT_DATA_DIR`, callers report
//!   [`LoadError::DataDirRequiredForExplicitPath`].
//! * Bundled files are opened by name through the allowlist in `DataRoot::open`;
//!   unknown names and paths outside the root are rejected with
//!   [`LoadError::PathNotAllowed`], symlinks with
//!   [`LoadError::SymlinkNotAllowed`].
//! * [`parallel::rayon_thread_limit`] inspects `RAYON_NUM_THREADS` and the
//!   legacy `RAYON_RS_NUM_CPUS`; when either is set it returns `None` so the
//!   caller leaves rayon's own parsing untouched.
//!
//! # Security model
//!
//! The loader canonicalises the configured root, rejects symlinks and
//! non-regular files, checks the size limit before and after opening/mapping,
//! and compares device/inode/size/modification-time snapshots before and after
//! opening (and after mapping). A replacement or concurrent rewrite is reported
//! as [`LoadError::ConcurrentModification`]; a size change is reported as
//! [`LoadError::SizeChanged`]. On Unix the file is additionally opened with
//! `O_NOFOLLOW`. The parser verifies magic, version, endianness, alignment,
//! bounds, enum values, an explicit coordinate component, section ordering,
//! non-finite terms and the SHA-256 digest of the payload. See
//! [docs/architecture.md](../../../docs/architecture.md) and `THREAT_MODEL.md`
//! in the repository for the full threat model.
//!
//! ## Risk: memory maps
//!
//! A memory map reflects the file contents while it is alive. If another
//! process truncates or rewrites the file after mapping, reading the map can
//! produce inconsistent data or a `SIGBUS` on Unix. The library never writes
//! to the map, but the window cannot be closed completely. Keep the data
//! directory immutable or read-only, and rely on the checksum for detection.
//! `CopyStore` avoids the mapping window at the cost of reading the file into
//! memory.
//!
//! # `unsafe` inventory
//!
//! The workspace has **three files with five `#[allow(unsafe_code)]`
//! attributes**:
//!
//! * `octant-data/src/mmap.rs` — one allow for the read-only mapping;
//! * `octant-data/src/container.rs` — three allows for the checked zero-copy
//!   `as_slice` helpers of [`F64Array`], [`I16Array`] and [`U16Array`];
//! * `octant-series/src/sincos/x86.rs` — one allow for the x86-64 SIMD
//!   intrinsics.
//!
//! Within `octant-data` this is four `unsafe` expressions (and four
//! `#[allow(unsafe_code)]` attributes) in two files: one in `mmap.rs` and three
//! in `container.rs`. Each has a `SAFETY` comment, the parser itself uses no
//! other `unsafe` code, and `CopyStore` uses none at all.
//!
//! # Example
//!
//! Validating a byte slice without any file I/O:
//!
//! ```
//! use octant_data::{Container, DataError, Verify};
//!
//! let error = Container::parse(&[], Verify::Payload).unwrap_err();
//! assert_eq!(error, DataError::Truncated { needed: 128, available: 0 });
//! ```
//!
//! Opening a container through the environment (`no_run`: needs data files):
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(all(feature = "std", feature = "mmap"))]
//! # {
//! use octant_data::{Container, DataRoot, DataStore, Verify};
//!
//! let root = DataRoot::from_env()?;
//! let store = root.open("vsop87a.octant")?;
//! let container = Container::parse(store.as_bytes(), Verify::Payload)?;
//! for section in container.sections() {
//!     let _key = section.key();
//! }
//! # }
//! # Ok(())
//! # }
//! ```
//!
//! # Related documentation
//!
//! * [docs/container.md](../../../docs/container.md) — byte-level wire format;
//! * [docs/data.md](../../../docs/data.md) — data archive layout, manifests and
//!   reproducible conversion;
//! * [docs/architecture.md](../../../docs/architecture.md) — crate graph,
//!   security decisions and the unsafe allowlist.

#![cfg_attr(not(feature = "std"), no_std)]
#![deny(unsafe_code)]
#![deny(missing_docs)]

#[cfg(all(feature = "parallel", not(feature = "std")))]
compile_error!("the `parallel` feature requires `std`");

mod catalog;
mod checksum;
mod container;
mod error;
mod extension;
pub mod ids;
mod index;
mod numeric;

mod aux;
mod star;

#[cfg(all(feature = "std", feature = "mmap"))]
mod mmap;
#[cfg(feature = "std")]
pub mod parallel;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
mod path;
#[cfg(feature = "std")]
mod store;

pub use aux::{
    AUX_FIELD_PCK_COEFF_PHI, AUX_FIELD_PCK_COEFF_PSI, AUX_FIELD_PCK_COEFF_THETA,
    AUX_FIELD_PCK_COVERAGE_END, AUX_FIELD_PCK_COVERAGE_START, AUX_FIELD_PCK_SEGMENT_END,
    AUX_FIELD_PCK_SEGMENT_INTERVAL, AUX_FIELD_PCK_SEGMENT_START, AUX_FLAGS_KNOWN, AUX_KIND_EOP,
    AUX_KIND_LEAP, AUX_KIND_PCK_ORIENTATION, AUX_KIND_STAR_CATALOG, AUX_SCHEMA_PCK_ORIENTATION_V1,
    AuxBank, AuxKind, MAX_ABS_EPOCH_ET, MAX_PCK_DEGREE, MAX_PCK_SEGMENTS,
    PCK_ANGLE_CONVENTION_SPICE_313, PCK_ANGLE_UNIT_RAD, PCK_BASE_FRAME_SCHEME_NAIF,
    PCK_DESCRIPTOR_LEN, PCK_PAYLOAD_HEADER_LEN, PCK_PAYLOAD_MAGIC, PCK_PAYLOAD_VERSION,
    PCK_REPRESENTATION_CHEBYSHEV_EULER, PCK_TIME_SCALE_TDB, PckBank, PckSegment, PckSegments,
};
pub use catalog::{
    CATALOG_CONDITION_UNKNOWN, CATALOG_ELEMENTS_FRAME_ID_ECLIPJ2000,
    CATALOG_ELEMENTS_FRAME_SCHEME_NAIF, CATALOG_ELEMENTS_TIME_SCALE_TT,
    CATALOG_ENTRY_FLAG_ELEMENTS_VALID, CATALOG_ENTRY_FLAG_HAS_NAME, CATALOG_ENTRY_FLAGS_KNOWN,
    CATALOG_FLAG_HAS_ELEMENTS, CATALOG_FLAGS_KNOWN, CATALOG_ID_ENTRY_LEN, CATALOG_KEY_ENTRY_LEN,
    CATALOG_MAX_CONDITION_CODE, CATALOG_MAX_ORBIT_CLASS, CATALOG_SCHEMA, CATALOG_SERVICE_ID,
    CatalogBank, CatalogElements, CatalogEntry, CatalogId, CatalogIdEntry, CatalogKey,
    CatalogKeyEntry, MAX_CATALOG_ENTRIES, MAX_CATALOG_INDEX_ENTRIES, MAX_CATALOG_STRING_LEN,
};
pub use checksum::{CHUNK_DIGEST_LEN, CHUNK_SIZE, ROOT_DOMAIN, sha256, verify_sha256};
pub use container::{
    ANALYTICAL_BANK_MAGIC, ANALYTICAL_BANK_VERSION, AUX_BANK_HEADER_LEN, AUX_BANK_MAGIC,
    AUX_BANK_VERSION, BANK_FLAG_HAS_CAL, BANK_FLAG_HAS_COEFS, BANK_FLAG_HAS_PERIOD,
    BANK_FLAG_INTERLEAVED_SC, BANK_FLAG_LINEAR, BANK_FLAG_MULTI_ARG, BANK_FLAG_PER_TERM_PHI,
    BANK_FLAG_SHARED_TABLE, BANK_FLAG_ZERO_A, BANK_FLAG_ZERO_B, BANK_FLAG_ZERO_C,
    BANK_FLAG_ZERO_CAL_B, BANK_FLAG_ZERO_S, BANK_FLAGS_KNOWN, BANK_KIND_ANALYTICAL,
    BANK_KIND_AUX_TABLE, BANK_KIND_CATALOG, BANK_KIND_NUMERICAL, BankEnvelope,
    CATALOG_BANK_HEADER_LEN, CATALOG_BANK_MAGIC, CATALOG_BANK_VERSION, COORDINATE_OFFSET,
    Calibration, Container, ENDIANNESS_MARKER, F64Array, F64Iter, FORMAT_VERSION_V3,
    FORMAT_VERSION_V4, FORMAT_VERSION_V5, FORMAT_VERSION_V6, HEADER_FLAG_CHUNKED_SHA256,
    HEADER_FLAG_INDEX, HEADER_FLAG_METADATA, HEADER_FLAGS_KNOWN, HEADER_LEN, Header, I16Array,
    I16Iter, LATEST_FORMAT_VERSION, LinearIter, LinearTerm, LinearView, MAGIC, MAX_ARGUMENTS,
    MAX_CALIBRATION_PARAMS, MAX_COEFFICIENTS, MAX_RECORDS_PER_BANK, MAX_SECTIONS,
    MAX_SHARED_ARGUMENTS, MultiArgIter, MultiArgTerm, MultiArgView, SCHEMA6_BANK_HEADER_LEN,
    SCHEMA6_BANK_VERSION, SECTION_FLAG_BODY_ID_ALIAS, SECTION_FLAG_PREFERRED, SECTION_FLAGS_KNOWN,
    SECTION_LEN, SECTION_LEN_V2, SHARED_ARGUMENT_LEN, SHARED_BANK_MAGIC, SUPPORTED_VERSION,
    Schema6Bank, Schema6View, Section, Sections, SharedTable, TERM_SCHEMA_V6, TermView, U16Array,
    U16Iter, Verify,
};
pub use error::DataError;
pub use extension::{
    EXTENSION_ENTRY_HEADER_LEN, EXTENSION_FLAG_CRITICAL, EXTENSION_FLAGS_KNOWN,
    EXTENSION_HEADER_LEN, EXTENSION_MAGIC, EXTENSION_VERSION, SUPPORTED_BANK_FEATURES_V6,
    SUPPORTED_FEATURES_V6, TlvEntryHeader, TlvHeader,
};
pub use index::{
    ContainerIndex, INDEX_EDGE_LEN, INDEX_HEADER_LEN, INDEX_MAGIC, INDEX_PAIR_LEN, INDEX_VERSION,
    IndexEdge, IndexPair, IndexSections,
};
pub use numeric::{
    ChebTableRecord, MAX_NUMERIC_COEFFICIENTS, MDA_MAX_DLSIZE, MDA_MAX_MAXDIM, MDA_MIN_DLSIZE,
    MDA_MIN_MAXDIM, MdaLayout, NUMERIC_BANK_HEADER_LEN, NUMERIC_BANK_MAGIC, NUMERIC_BANK_VERSION,
    NUMERIC_DESCRIPTOR_LEN, NUMERIC_FLAG_DERIVED_VELOCITY, NUMERIC_FLAG_HAS_BLOCK_INDEX,
    NUMERIC_FLAG_LAGRANGE, NUMERIC_FLAG_LAGRANGE18, NUMERIC_FLAG_NORMALIZED_KM,
    NUMERIC_FLAG_SPLIT_HERMITE, NUMERIC_FLAG_STORED_VELOCITY, NUMERIC_FLAG_UNIFORM_GRID,
    NUMERIC_FLAG_VELOCITY_ONLY, NUMERIC_FLAG_WINDOW18, NUMERIC_FLAGS_KNOWN, NumericBank,
    StatePlanes, UniformRecord,
};
pub use star::{
    AUX_FIELD_STAR_DEC, AUX_FIELD_STAR_EPOCH_MAX_SEC, AUX_FIELD_STAR_EPOCH_MIN_SEC,
    AUX_FIELD_STAR_EPOCH_SEC, AUX_FIELD_STAR_PARALLAX, AUX_FIELD_STAR_PM_DEC, AUX_FIELD_STAR_PM_RA,
    AUX_FIELD_STAR_RA, AUX_FIELD_STAR_RV, AUX_SCHEMA_STAR_CATALOG_V1, MAX_ABS_PARALLAX_ARCSEC,
    MAX_ABS_PM_RAD_PER_YEAR, MAX_ABS_RV_KM_PER_S, MAX_STAR_ENTRIES, MAX_STAR_EPOCH_DAY,
    MAX_STAR_NAME_LEN, MAX_STAR_NAME_POOL_BYTES, MIN_STAR_EPOCH_DAY, STAR_CATALOG_GAIA,
    STAR_CATALOG_HIPPARCOS, STAR_CATALOG_MASK, STAR_CATALOG_OTHER, STAR_CATALOG_SHIFT,
    STAR_FLAG_HAS_NAME, STAR_FLAG_HAS_RV, STAR_FLAGS_KNOWN, STAR_PAYLOAD_HEADER_LEN,
    STAR_PAYLOAD_MAGIC, STAR_PAYLOAD_VERSION, StarCatalogBank, StarEpoch, StarRecord, Stars,
};

#[cfg(feature = "std")]
pub use error::LoadError;
#[cfg(all(feature = "std", feature = "copy-fallback"))]
pub use store::CopyStore;
#[cfg(all(feature = "std", feature = "mmap"))]
pub use store::MmapStore;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub use store::Store;
#[cfg(feature = "std")]
pub use store::{
    DEFAULT_MAX_FILE_SIZE, DEFAULT_MAX_FILE_SIZE_NUMERIC, DataRoot, MAX_FILE_SIZE_ENV,
};

/// A read-only source of container bytes.
///
/// Implementations are infallible: every store has already been opened and
/// validated by the time it is handed to a theory crate. The trait is
/// implemented for `&[u8]`, `[u8; N]`, references to other stores and the
/// platform stores; it is `no_std` compatible.
///
/// # Example
///
/// ```
/// use octant_data::DataStore;
///
/// let bytes = [1_u8, 2, 3];
/// assert_eq!(DataStore::as_bytes(&bytes[..]), &[1, 2, 3]);
/// assert_eq!(bytes.as_slice().as_bytes(), &[1, 2, 3]);
/// ```
pub trait DataStore {
    /// Returns the complete byte slice of the container.
    ///
    /// The slice remains valid for as long as the store is borrowed. Implementors
    /// must not return different contents for repeated calls on the same store.
    fn as_bytes(&self) -> &[u8];
}

impl DataStore for [u8] {
    fn as_bytes(&self) -> &[u8] {
        self
    }
}

impl<const N: usize> DataStore for [u8; N] {
    fn as_bytes(&self) -> &[u8] {
        self
    }
}

impl<T: DataStore + ?Sized> DataStore for &T {
    fn as_bytes(&self) -> &[u8] {
        (*self).as_bytes()
    }
}
