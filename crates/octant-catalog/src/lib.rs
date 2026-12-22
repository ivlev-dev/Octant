//! Small-body catalog reader and resolver for Octant v6 containers.
//!
//! A small-body catalog is stored in its own fetch-only `.octant` v6 container
//! as one `OCTCAT1` service bank (`bank_kind = 3`, `series_id = 1`,
//! `bank_mode = 1`). [`octant_data::CatalogBank`] owns the wire-format parser
//! and structural validation; this crate provides:
//!
//! * [`Catalog`] — a zero-copy view over validated container bytes, with
//!   [`Catalog::from_bytes`], [`Catalog::from_store`] and (with `std`) the
//!   [`File`] loader;
//! * [`SmallBody`] — a decoded entry borrowing its display name, packed
//!   designation and orbital [`Elements`] from the container;
//! * [`Lookup`], [`TargetId`] and [`BodyName`] — typed lookup requests;
//! * [`ResolveError`] — typed not-found/ambiguous outcomes.
//!
//! # Resolution
//!
//! Identifier lookups binary-search the validated sorted ID index by
//! `(id, body_index, id_kind)`. Name, alias and designation lookups normalize
//! the query exactly like stored keys (ASCII lowercase, leading/trailing ASCII
//! spaces trimmed, internal runs of ASCII spaces collapsed, non-ASCII bytes
//! preserved) and binary-search the validated sorted key index. When several
//! distinct bodies match, the unique maximum `priority` wins; a tie at the
//! maximum priority returns [`ResolveError::Ambiguous`] or
//! [`ResolveError::AmbiguousName`] with the number of tied bodies. Multiple
//! entries of the same body are collapsed by that body's maximum priority.
//!
//! Every lookup is allocation-free and uses only `core`; there is no network
//! access, no hidden I/O, no global state and no `unsafe` code.
//!
//! # Features and `no_std`
//!
//! | feature | default | effect |
//! |---|---|---|
//! | `std` | yes | `DataRoot`, I/O and the [`File`] loader |
//! | `mmap` | yes | read-only memory mapping through `octant-data` |
//! | `copy-fallback` | no | copy the file into memory instead of mapping it |
//!
//! With default features disabled the crate is `#![no_std]` and allocation-free;
//! use [`Catalog::from_bytes`] or [`Catalog::from_store`].
//!
//! # Example
//!
//! ```
//! use octant_catalog::{BodyName, Catalog, Lookup, TargetId};
//!
//! // Arbitrary bytes are rejected by the container parser with a typed error.
//! assert!(Catalog::from_bytes(&[]).is_err());
//! let _ = Lookup::Name(BodyName("Chiron"));
//! let _ = Lookup::Id(TargetId::Naif(20_002_060));
//! ```

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod catalog;
mod normalize;
mod types;

#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
mod file;

pub use catalog::Catalog;
pub use types::{BodyName, Elements, Lookup, ResolveError, SmallBody, TargetId};

#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub use file::{FILE_ENV, FILE_NAME, File, SMALL_BODIES_FILE_ENV};

#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
impl<'a> Catalog<'a> {
    /// Parses a catalog from an opened [`File`] handle.
    ///
    /// Honours the verification mode requested when the file was opened and
    /// caches a successful payload verification on the handle.
    ///
    /// # Errors
    ///
    /// See [`File::catalog`].
    pub fn from_file(file: &'a File) -> Result<Self, octant_data::DataError> {
        file.catalog()
    }
}
