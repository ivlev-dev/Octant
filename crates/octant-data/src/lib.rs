//! Unified `.octant` container format and read-only data loaders.
//!
//! `octant-data` owns the wire format described in the Octant architecture
//! document and the platform layer used to open data files. It knows nothing
//! about VSOP87 or any other ephemeris theory; semantic checks live in the
//! theory crates.
//!
//! # Layers
//!
//! * [`Container`] parses and validates a byte slice. It is `no_std` and
//!   allocation-free. Decoding uses `from_le_bytes` on unaligned slices and
//!   contains no `unsafe` code.
//! * [`DataStore`] abstracts over a byte source (`&[u8]`, an array, an mmap or
//!   an in-memory copy).
//! * `DataRoot` (feature `std`) canonicalises a data directory, enforces a
//!   path allowlist and opens files read-only.
//! * `MmapStore` (feature `mmap`, default) maps a file read-only with
//!   `memmap2`.
//!
//! The crate has two `unsafe` sites: the read-only map and
//! [`F64Array::as_slice`], which reinterprets an aligned little-endian byte
//! column as native `f64` values for the shared kernels. See the workspace
//! architecture document for the full list.
//! * `CopyStore` (feature `copy-fallback`, off by default) reads a file into a
//!   `Vec<u8>` for platforms without usable memory maps.
//!
//! # Security model
//!
//! The loader verifies that a path stays inside the canonicalised `DataRoot`,
//! rejects symlinks and non-regular files, checks the size limit before and
//! after mapping, and compares device/inode/size/modification-time snapshots
//! before and after opening and mapping. A replacement or concurrent rewrite
//! is reported as `LoadError::ConcurrentModification`; a size change is
//! reported as `LoadError::SizeChanged`. The container parser verifies magic,
//! version, endianness, alignment, bounds, enum values, an explicit coordinate
//! component (1..3), section ordering and a SHA-256 digest of the payload.
//! Missing or out-of-range coordinate bytes are rejected with
//! [`DataError::BadCoordinate`] rather than guessed.
//!
//! # Risk: memory maps
//!
//! A memory map reflects the file contents while it is alive. If another
//! process truncates or rewrites the file after mapping, reading the map can
//! produce inconsistent data or a `SIGBUS` on Unix. The library never writes
//! to the map, but the window cannot be closed completely. Keep the data
//! directory immutable or read-only, and rely on the checksum for detection.
//!
//! # Container layout (summary)
//!
//! ```text
//! v1: header (128 B) | section table (64 B × N) | terms (24 B × count) | metadata
//! v2: header (128 B) | section table (112 B × N) | terms (schema 1/3/6) | metadata
//! ```
//!
//! All multi-byte values are little-endian. v2 adds `series_id`, `time_unit`,
//! `bank_mode` and the multi-argument extension; term schema `3` is an SoA bank
//! with an 80-byte header, schema `6` a 128-byte (revision 1) or 192-byte
//! (revision 2) bank. See [`Container::parse`], [`Section::terms_view`] and
//! [`Section::schema6_bank`] for the full invariant list.

#![cfg_attr(not(feature = "std"), no_std)]
#![deny(unsafe_code)]
#![deny(missing_docs)]

mod checksum;
mod container;
mod error;
pub mod ids;

#[cfg(all(feature = "std", feature = "mmap"))]
mod mmap;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
mod path;
#[cfg(feature = "std")]
mod store;

pub use checksum::{sha256, verify_sha256};
pub use container::{
    ALTERNATE_COORDINATE_OFFSET, BANK_FLAG_HAS_CAL, BANK_FLAG_HAS_COEFS, BANK_FLAG_HAS_PERIOD,
    BANK_FLAG_LINEAR, BANK_FLAG_MULTI_ARG, BANK_FLAG_PER_TERM_PHI, BANK_FLAG_SHARED_TABLE,
    BANK_FLAGS_KNOWN, BANK_HEADER_LEN, BANK_MAGIC, COORDINATE_OFFSET, Calibration, Container,
    ENDIANNESS_MARKER, F64Array, F64Iter, FORMAT_VERSION, FORMAT_VERSION_V2, HEADER_LEN, Header,
    I16Array, I16Iter, LATEST_FORMAT_VERSION, LinearIter, LinearTerm, LinearView, MAGIC,
    MAX_ARGUMENTS, MAX_CALIBRATION_PARAMS, MAX_COEFFICIENTS, MultiArgIter, MultiArgTerm,
    MultiArgView, SCHEMA6_BANK_HEADER_LEN, SCHEMA6_BANK_VERSION, SECTION_LEN, SECTION_LEN_V2,
    SHARED_ARGUMENT_LEN, SHARED_BANK_HEADER_LEN, SHARED_BANK_MAGIC, Schema6Bank, Schema6View,
    Section, Sections, SharedLinearPhaseBank, SharedLinearPhaseIter, SharedLinearPhaseTerm,
    SharedTable, TERM_SIZE, TermBank, TermView, U32Array, U32Iter, Verify,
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
/// validated by the time it is handed to a theory crate.
pub trait DataStore {
    /// Returns the complete byte slice of the container.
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
