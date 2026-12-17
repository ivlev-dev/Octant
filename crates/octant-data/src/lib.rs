//! Unified `.octant` container format and read-only data loaders.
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
//!   the 128-byte [`Header`], the 112-byte section records, schema-6 term
//!   banks and schema-7 Chebyshev banks, and validates every structural
//!   invariant. It is `no_std` and
//!   allocation-free on the sequential path. With `std` and the `parallel`
//!   feature, containers of at least 2 MiB with at least two sections validate
//!   their independent per-section checks on a rayon pool (which allocates a
//!   small result vector and, on first use, the pool's worker threads);
//!   cross-section checks stay sequential and the error order is identical.
//!   Scalar decoding uses `from_le_bytes` on unaligned slices, so arbitrary
//!   byte slices are accepted. The only `unsafe` code in the parser is the
//!   three checked zero-copy helpers [`F64Array::as_slice`],
//!   [`I16Array::as_slice`] and [`U16Array::as_slice`] (see below).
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
//! The data model mirrors the container format: one container is one theory
//! variant; a container contains a sorted table of [`Section`] records
//! identified by `(body_id, coordinate, series_id, alpha)`; each section points
//! at a zero-copy [`Schema6Bank`], which is either a [`LinearView`] (terms
//! `S*sin(F) + C*cos(F)`) or a [`MultiArgView`] (terms
//! `A*sin_or_cos(B + Σ m_j*arg_j)`). Planes are little-endian `f64`, `i16` or
//! `u16` columns; optional zero planes carry no bytes and interleaved `S`/`C`
//! planes share one pair plane. [`Section::terms_view`] and
//! [`Section::schema6_bank`] expose them without allocating.
//!
//! # Container invariants
//!
//! [`Container::parse`] rejects, with a [`DataError`]:
//!
//! * wrong magic, format version, endianness marker or header length;
//! * truncated input, unaligned offsets or overlapping section/term ranges;
//! * unknown frame, coordinate system, units, time scale, series kind, term
//!   schema, term size, time unit, bank mode or bank revision identifiers;
//! * malformed section extensions (argument count, ids, powers, coefficients,
//!   calibration metadata, reserved bytes);
//! * unsorted or duplicated sections, sections of one body that disagree on
//!   frame, units, time scale or validity window;
//! * invalid validity windows, non-finite term values, malformed schema-6 bank
//!   flags/planes/padding, malformed schema-7 `OCTCHEB1` headers/descriptors/
//!   coefficient planes/record ordering, or a missing coordinate component
//!   (`0` or out-of-range is reported as [`DataError::BadCoordinate`], never
//!   guessed);
//! * a payload SHA-256 mismatch when [`Verify::Payload`] is requested.
//!
//! Only `format_version = 3` is accepted, with either `term_schema = 6` and
//! the 192-byte [`Schema6Bank`] header (`OCTBANK3`, `bank_version = 3`) or
//! `term_schema = 7` and the 192-byte [`ChebyshevBank`] header (`OCTCHEB1`,
//! `bank_version = 1`). See [`Container::parse`], [`Section::terms_view`],
//! [`Section::schema6_bank`] and [`Section::chebyshev_bank`] for the detailed
//! contracts.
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
//! | `parallel` | no | validate the independent per-section checks of containers ≥ 2 MiB with ≥ 2 sections on a rayon pool; requires `std` |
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
//! The crate performs no network access and no implicit data search. The only
//! environment variable read by this crate is `OCTANT_DATA_DIR`, in
//! `DataRoot::from_env`:
//!
//! * `OCTANT_DATA_DIR` names the canonical data root; if it is unset,
//!   `DataRoot::from_env` returns [`LoadError::DataDirNotSet`].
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

mod checksum;
mod container;
mod error;
pub mod ids;

#[cfg(all(feature = "std", feature = "mmap"))]
mod mmap;
#[cfg(feature = "std")]
pub mod parallel;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
mod path;
#[cfg(feature = "std")]
mod store;

pub use checksum::{sha256, verify_sha256};
pub use container::{
    BANK_FLAG_HAS_CAL, BANK_FLAG_HAS_COEFS, BANK_FLAG_HAS_PERIOD, BANK_FLAG_INTERLEAVED_SC,
    BANK_FLAG_LINEAR, BANK_FLAG_MULTI_ARG, BANK_FLAG_PER_TERM_PHI, BANK_FLAG_SHARED_TABLE,
    BANK_FLAG_ZERO_A, BANK_FLAG_ZERO_B, BANK_FLAG_ZERO_C, BANK_FLAG_ZERO_CAL_B, BANK_FLAG_ZERO_S,
    BANK_FLAGS_KNOWN, CHEBYSHEV_BANK_HEADER_LEN, CHEBYSHEV_BANK_MAGIC, CHEBYSHEV_BANK_VERSION,
    CHEBYSHEV_RECORD_LEN, COORDINATE_OFFSET, Calibration, ChebyshevBank, ChebyshevIter,
    ChebyshevRecord, Container, ENDIANNESS_MARKER, F64Array, F64Iter, FORMAT_VERSION_V3,
    HEADER_LEN, Header, I16Array, I16Iter, LATEST_FORMAT_VERSION, LinearIter, LinearTerm,
    LinearView, MAGIC, MAX_ARGUMENTS, MAX_CALIBRATION_PARAMS, MAX_CHEBYSHEV_COEFFICIENTS,
    MAX_COEFFICIENTS, MAX_SHARED_ARGUMENTS, MultiArgIter, MultiArgTerm, MultiArgView,
    SCHEMA6_BANK_HEADER_LEN, SCHEMA6_BANK_VERSION, SECTION_LEN_V2, SHARED_ARGUMENT_LEN,
    SHARED_BANK_MAGIC, Schema6Bank, Schema6View, Section, Sections, SharedTable, TermView,
    U16Array, U16Iter, Verify,
};
pub use error::DataError;

#[cfg(feature = "std")]
pub use error::LoadError;
#[cfg(all(feature = "std", feature = "copy-fallback"))]
pub use store::CopyStore;
#[cfg(all(feature = "std", feature = "mmap"))]
pub use store::MmapStore;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub use store::Store;
#[cfg(feature = "std")]
pub use store::{DEFAULT_MAX_FILE_SIZE, DataRoot};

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
