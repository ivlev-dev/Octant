//! JPL DE numerical ephemerides in `.octant` schema-7 Chebyshev containers.
//!
//! This crate reads containers produced by `cargo xtask jpl convert` from
//! NAIF DAF/SPK JPL DE kernels (`de440.bsp`, `de440s.bsp`, `de441_part-*.bsp`,
//! `de442.bsp`, `de442s.bsp`, older `de4xx` kernels and other type-2/type-3
//! SPK files). It evaluates Chebyshev polynomials zero-copy on a byte slice,
//! store or memory map, without allocating and without `unsafe` code.
//!
//! # Format and theory
//!
//! A container has `format_version = 3`, `theory_id = 12` (`JPL_DE`),
//! `term_schema = 7`, sections with `kind = 4` (Chebyshev), `bank_mode = 4`,
//! `time_unit = 3` (TDB seconds past J2000), `frame = 5` (ICRF/J2000 mean
//! equator and equinox), XYZ, `units = 3` (km) and `time_scale = 1` (TDB).
//! Each section points at one `OCTCHEB1` bank for one `(target, center)` pair;
//! the bank holds 64-byte record descriptors and 64-byte aligned `f64`
//! coefficient planes. Multiple SPK inputs (for example both DE441 parts) are
//! merged into one container by the converter, so a single [`Ephemeris`] is
//! enough at run time.
//!
//! # States, units, frame and time
//!
//! * Input time is [`JulianDate<Tdb>`](octant_core::JulianDate); internally
//!   `et = (JD - 2451545.0) * 86400.0` TDB seconds past J2000.0. For full
//!   double precision use [`Ephemeris::state_et`] (or the `*_et` variants) and
//!   pass the TDB seconds directly, avoiding the ~30 µs JD rounding.
//! * [`Ephemeris::state`] returns the barycentric (SSB-relative) geometric
//!   state in AU and AU/day; [`Ephemeris::state_km`] returns km and km/s.
//! * [`Ephemeris::state_helio`] returns `body - Sun`; [`Ephemeris::state_geo`]
//!   returns `body - Earth` (geocentric Moon, Sun, planets).
//! * All states are in **ICRF/J2000 equatorial** coordinates, not ecliptic.
//!   This differs from the analytical VSOP87/ELP2000/planetary theories of
//!   Octant, which work in ecliptic J2000 (or ecliptic of date). Rotate by the
//!   J2000 obliquity before comparing them.
//! * States are geometric: no light-time, aberration, nutation or precession
//!   is applied. The DE kernels themselves are fitted to TDB; no TT/UTC
//!   conversion is performed.
//!
//! # Bodies and derivation
//!
//! [`Body`] covers Mercury…Neptune, Pluto, Earth, Moon, Sun, `Emb` and the
//! explicit planet barycentres. Planet variants use the planet target (`199`,
//! `299`, `399`, `499`, …) when present and otherwise the barycentre target
//! (`1`, `4`, `5` …), so giant planets and Pluto resolve to their DE
//! barycentre segments. Earth is `EMB + (Earth - EMB)`, Moon is
//! `EMB + (Moon - EMB)`, and heliocentric/geocentric states subtract the Sun
//! or Earth barycentric state.
//!
//! # Validity and errors
//!
//! There is no extrapolation: an epoch outside a required segment's coverage
//! returns [`EvalError::OutOfRange`] with the requested body and that
//! segment's bounds. Missing segments return [`EvalError::MissingSegment`].
//! Container/checksum errors use [`DataError`](octant_data::DataError); the
//! optional `std` file loader returns [`LoadError`](octant_data::LoadError).
//!
//! # Features and `no_std`
//!
//! | feature | default | effect |
//! |---|---|---|
//! | `std` | yes | [`DataRoot`](octant_data::DataRoot), [`LoadError`](octant_data::LoadError), [`File`] |
//! | `mmap` | yes | read-only memory mapping through `octant-data` |
//! | `copy-fallback` | no | copy the file into memory instead of mapping it |
//!
//! With default features disabled the crate is `#![no_std]` and allocation-free;
//! parse bytes with [`Ephemeris::from_bytes`] or [`Ephemeris::from_store`] and
//! evaluate states with no allocator and no `libm` (only arithmetic is used).
//!
//! # Example
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(all(feature = "std", feature = "mmap"))]
//! # {
//! use octant_core::{JulianDate, Tdb};
//! use octant_jpl::{Body, File};
//!
//! let file = File::open_from_env()?;
//! let ephemeris = file.ephemeris()?;
//! let earth = ephemeris.state_geo(Body::Moon, JulianDate::<Tdb>::J2000)?;
//! println!("Moon x = {:.9} AU", earth.position.x);
//! # }
//! # Ok(())
//! # }
//! ```
//!
//! # `unsafe`
//!
//! This crate is `#![forbid(unsafe_code)]`; zero-copy slices come from the
//! audited `F64Array::as_slice` helper in `octant-data`.

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod body;
mod ephemeris;
mod error;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
mod file;

pub use body::Body;
pub use ephemeris::{
    Ephemeris, FILE_ENV, FILE_NAME, FORMAT_VERSION, FRAME, SegmentInfo, Segments, TERM_SCHEMA,
    THEORY_ID,
};
pub use error::EvalError;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub use file::File;

/// State in km and km/s returned by the `*_km` methods.
pub type KmState = octant_core::State<octant_core::Cartesian>;
