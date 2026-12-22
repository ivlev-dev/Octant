//! Star catalog astrometry types and loader for Octant.
//!
//! `octant-stars` defines the validated catalog entry [`Star`] (ICRS/BCRS
//! position, proper motion, parallax, radial velocity and TDB reference
//! epoch), the epoch helper [`CatalogEpoch`], and [`StarError`]. The crate also
//! provides a zero-copy, allocation-free view over the validated `OCTAUX1`
//! star catalog payload (`aux_kind = 4`, `aux_schema = 1`, `OCTSTR1`):
//!
//! * [`StarCatalog`] — a borrowed validated view over a v6 container, with
//!   [`StarCatalog::from_bytes`], [`StarCatalog::from_store`] and, with the
//!   file-loader features, [`StarCatalog::from_file`];
//! * [`StarEntry`] — a catalog entry with its validated [`Star`], source
//!   identifier, flags and optional borrowed display name;
//! * [`File`] — the `std` file loader (`stars.octant`, `OCTANT_STARS_FILE`, or
//!   the alias `OCTANT_STAR_CATALOG_FILE`).
//!
//! Structs, container validation and checksum handling live in
//! [`octant_data`]; this crate converts validated records to [`Star`] and
//! exposes a no-allocation, no-panic iterator and binary-search lookup.
//!
//! # Units
//!
//! * Right ascension and declination: radians (`RA` is normalized to
//!   `[0, 2π)`).
//! * Proper motions: radians per Julian year; the RA component is
//!   `μ_α* = cos(dec) · dα/dt`.
//! * Parallax: arcseconds.
//! * Radial velocity: kilometres per second, positive receding.
//! * Reference epoch: [`octant_time::Epoch<octant_time::Tdb>`].
//!
//! # Features and `no_std`
//!
//! | feature | default | effect |
//! |---|---|---|
//! | `std` | no | `octant-data/std`; `DataRoot`/`LoadError` types without a file loader |
//! | `mmap` | no | `std` plus read-only memory mapping through `octant-data` |
//! | `copy-fallback` | no | `std` plus the copy-based loader through `octant-data` |
//!
//! With default features disabled the crate is `#![no_std]` and
//! allocation-free; `octant-apparent` continues to depend on it with
//! `default-features = false`. [`File`] is compiled only with `std` and at
//! least one of `mmap`/`copy-fallback`.
//!
//! # Example
//!
//! ```
//! use octant_stars::Star;
//!
//! let star = Star::from_julian_year_tdb(
//!     1.234, 0.789, 1.0e-5, -2.0e-5, 0.01, 10.0, 2000.0,
//! )
//! .expect("valid star");
//! assert!((star.dec_rad() - 0.789).abs() == 0.0);
//! ```

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

mod catalog;
mod error;
mod star;

#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
mod file;

pub use catalog::{StarCatalog, StarEntries, StarEntry};
pub use error::StarError;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub use file::{FILE_ENV, FILE_NAME, File, STAR_CATALOG_FILE_ENV};
pub use star::{
    CatalogEpoch, DAYS_PER_JULIAN_YEAR, J2000_JULIAN_YEAR, Star, epoch_from_julian_year,
};

#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
impl<'a> StarCatalog<'a> {
    /// Parses a star catalog from an opened [`File`] handle.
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
