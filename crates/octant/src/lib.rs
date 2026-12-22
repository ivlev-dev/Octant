//! `octant`: convenient re-exports for the Octant ephemeris theories.
//!
//! This facade ties together the workspace crates and re-exports the stable
//! API for VSOP87 A–E, ELP2000-82B, VSOP2013/2010, TOP2013/2010 and the
//! mixed-theory [`system`] module:
//!
//! * [`octant_core`] — [`JulianDate`], [`Tdb`], [`Cartesian`], [`Spherical`],
//!   [`State`], [`Frame`], [`AU_KM`], [`JD_J2000`] and [`TimeError`].
//! * [`octant_data`] — the `.octant` [`Container`], [`DataStore`], `DataRoot`,
//!   `MmapStore`, `CopyStore`, [`Verify`], [`DataError`], `LoadError`,
//!   [`sha256`] and [`verify_sha256`].
//! * `octant_vsop87` — the VSOP87 evaluator, re-exported as [`vsop87`]; its
//!   [`EvalError`] is re-exported at the crate root.
//! * `octant_elp2000` — the Moon (ELP2000-82B), re-exported as [`elp2000`]
//!   (feature `elp2000`; its error type is `elp2000::EvalError`).
//! * `octant_elpmpp02` — the Moon (ELP/MPP02, fetch-only data, LLR/DE405
//!   variants), re-exported as [`elpmpp02`] (feature `elpmpp02`, off by
//!   default; its error type is `elpmpp02::EvalError`).
//! * `octant_planetary` — VSOP2013/2010 and TOP2013/2010, re-exported as
//!   [`planetary`] (feature `planetary`; its error type is
//!   `planetary::EvalError`).
//! * [`system`] — planets and the Moon in one call (feature `system`, default;
//!   enables `std`, `planetary` and `elp2000`).
//! * `octant_spk` — the generic numerical v6 `OCTNUM5` reader, re-exported as
//!   [`spk`] (feature `spk`, off by default).
//! * `octant_jpl` — the JPL DE facade over `octant-spk`, re-exported as
//!   [`jpl`] (feature `jpl`, off by default). States are ICRF/J2000
//!   equatorial in AU/day or km/s, TDB, geometric (no light-time).
//! * `octant_time` — two-part epochs, time scales, calendar, ISO 8601,
//!   leap seconds, EOP and the TDB−TT series, re-exported as [`time`]
//!   (feature `time`, off by default).
//! * `octant_frames` — reference frames, IAU 2006/2000B precession-nutation,
//!   sidereal time, GCRS↔ITRS and WGS84, re-exported as [`frames`] (feature
//!   `frames`, off by default). The optional `frames-iau2000a` feature enables
//!   the implemented IAU 2006/2000A tables (and propagates `iau2000a` to
//!   `octant-apparent`/`octant-observer`).
//! * `octant_stars` — star catalog astrometry (`Star`/`CatalogEpoch`),
//!   zero-copy catalog loader (`StarCatalog`/`StarEntry`) and the `std` file
//!   loader (`File`, `stars.octant`, `OCTANT_STARS_FILE`), re-exported as
//!   [`stars`] with the `apparent` feature; `std`/`mmap`/`copy-fallback`
//!   propagate from the facade.
//! * `octant_apparent` — astrometry, light-time, aberration, solar light
//!   deflection and apparent places for stars and bodies, re-exported as
//!   [`apparent`] (feature `apparent`, off by default; implies `frames`/`time`,
//!   does not enable `std` or `libm`).
//! * `octant_observer` — allocation-free EOP/leap-second parsers, weather,
//!   refraction, horizontal coordinates and rise/set/transit searches,
//!   re-exported as [`observer`] (feature `observer`, off by default; implies
//!   `apparent`; optional `std` adds owned `EopFile`/`LeapFile` and bounded file
//!   reading; no network access or bundled IERS data).
//! * `octant_events` — allocation-free event searches (lunar phases,
//!   conjunctions/oppositions, minimum angular separations, greatest
//!   elongations and geometric illumination), re-exported as [`events`]
//!   (feature `events`, off by default; implies `apparent`; no `std`/`libm`
//!   dependency). Its errors are `events::EventsError<E>`.
//! * `octant_catalog` — the allocation-free small-body catalog reader and
//!   resolver over `OCTCAT1` banks, re-exported as [`catalog`] (feature
//!   `small-bodies`, off by default).
//! * `octant_pck` — the allocation-free lunar PCK orientation reader and
//!   evaluator over `OCTAUX1`/`OCTPCK1` banks, re-exported as [`pck`] (feature
//!   `pck`, off by default; implies `frames` and `time`).
//!
//! See `docs/astronomy.md` for time scales, frames, the IAU 2006/2000A
//! tables and the EOP/leap-second model, and `docs/observer.md` for the
//! EOP/leap parsers, `EopFile`/`LeapFile`, apparent places and rise/set
//! searches.
//!
//! The data are not bundled into the crate. Download/unpack the data archive
//! (or use the vendored checkout tree), set `OCTANT_DATA_DIR` to the directory
//! containing `vsop87a.octant` … `vsop87e.octant`, `elp82b.octant` and, if
//! converted, the fetch-only planetary containers, and open files through the
//! loaders or `open_from_env`.
//!
//! # Quick start: VSOP87
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(all(feature = "vsop87a", feature = "mmap"))]
//! # {
//! use octant::{JulianDate, Vsop87};
//! use octant::vsop87::a::{Body, File};
//!
//! let root = Vsop87::open("path/to/octant-data")?;
//! let file = File::open(&root)?;
//! let dataset = file.dataset()?;
//! let state = dataset.state(Body::Earth, JulianDate::J2000)?;
//! println!("x = {:.9} AU", state.position.x);
//! # let _ = state;
//! # }
//! # Ok(())
//! # }
//! ```
//!
//! # Quick start: Moon (ELP2000-82B)
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(all(feature = "elp2000", feature = "mmap"))]
//! # {
//! use octant::JulianDate;
//! use octant::elp2000::File;
//!
//! let file = File::open_from_env()?;
//! let moon = file.dataset()?;
//! let state = moon.state_cartesian(JulianDate::J2000)?;
//! println!("X = {:.1} km", state.x_km);
//! # let _ = state;
//! # }
//! # Ok(())
//! # }
//! ```
//!
//! # Quick start: planetary theories (fetch-only data)
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(all(feature = "planetary", feature = "mmap"))]
//! # {
//! use octant::JulianDate;
//! use octant::planetary::{Body, File, Theory, Workspace};
//!
//! let file = File::open_from_env(Theory::Vsop2013)?;
//! let dataset = file.dataset()?;
//! let state = dataset.state(Body::Mars, JulianDate::J2000)?;
//! let mut workspace = Workspace::new();
//! let _ = dataset.state_with(Body::Mars, JulianDate::J2000, &mut workspace)?;
//! println!("Mars x = {:.9} AU", state.position.x);
//! # }
//! # Ok(())
//! # }
//! ```
//!
//! # Quick start: mixed systems
//!
//! With the `system` feature one [`System`](system::System) registers the
//! planetary containers and the Moon, and evaluates a mixed target list into a
//! date-major matrix:
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(all(feature = "system", feature = "mmap"))]
//! # {
//! use octant::JulianDate;
//! use octant::elp2000::File as MoonFile;
//! use octant::planetary::{Body, File as PlanetFile, Theory};
//! use octant::system::{Parallelism, System, Target};
//!
//! let vsop_file = PlanetFile::open_from_env(Theory::Vsop2013)?;
//! let top_file = PlanetFile::open_from_env(Theory::Top2013)?;
//! let moon_file = MoonFile::open_from_env()?;
//! let vsop = vsop_file.dataset()?;
//! let top = top_file.dataset()?;
//! let moon = moon_file.dataset()?;
//!
//! let system = System::new()
//!     .with_planetary(&vsop)
//!     .with_planetary(&top)
//!     .with_moon(&moon);
//! let targets = [
//!     Target::planet(Theory::Vsop2013, Body::Mars),
//!     Target::planet(Theory::Top2013, Body::Neptune),
//!     Target::moon(),
//! ];
//! let dates = [JulianDate::J2000];
//! let batch = system.states_batch_vec(&targets, &dates, Parallelism::Auto)?;
//! let mars = batch.get(0, 0).expect("in range");
//! let mars_au = mars.to_cartesian_au().expect("au conversion");
//! # let _ = mars_au;
//! # }
//! # Ok(())
//! # }
//! ```
//!
//! See [`system`] for the full API, the date-major layout, units and the
//! parallelism modes.
//!
//! # Frames, units and time
//!
//! All theories take [`JulianDate<Tdb>`] as input; there is no UTC/TT
//! conversion and no light-time, aberration or nutation.
//!
//! | theory/module | frame | coordinates and units |
//! |---|---|---|
//! | [`vsop87::a`] / [`vsop87::c`] | heliocentric ecliptic J2000 / of date | Cartesian AU, AU/day |
//! | [`vsop87::b`] / [`vsop87::d`] | heliocentric ecliptic J2000 / of date | spherical rad, AU; rad/day, AU/day |
//! | [`vsop87::e`] | barycentric ecliptic J2000 | Cartesian AU, AU/day (includes Sun) |
//! | [`elp2000`] | geocentric mean dynamical ecliptic J2000 | spherical arcsec, km; rates/day; Cartesian km, km/day |
//! | [`elpmpp02`] | geocentric mean dynamical ecliptic J2000 | spherical arcsec, km; rates/day; Cartesian km, km/day (LLR/DE405 variants) |
//! | [`planetary`] | heliocentric ecliptic J2000 | Cartesian AU, AU/day (`state_icrf` rotates to ICRF) |
//! | [`system`] | per-slot source frame | planet: AU, AU/day; Moon: arcsec, km (see `SystemState::units`) |
//!
//! [`AU_KM`] is the exact IAU 2012 astronomical unit (`149 597 870.7 km`).
//! `SystemState::to_cartesian_au()` normalises both slot kinds to au/au/day; a
//! planetary slot is returned unchanged and a lunar slot is converted
//! analytically, keeping its geocentric origin (the Moon is not shifted to the
//! Sun). For the current `Planet` and `Moon` variants it always returns
//! `Some`; the `Option` is kept because `SystemState` is `#[non_exhaustive]`
//! and a future slot kind may have no au representation.
//!
//! All three theory families share the same validity/extrapolation contract:
//! `validity()` returns `Option<(f64, f64)>` in JD (TDB) and `extrapolate()`
//! returns a borrowed `Extrapolating<'_>` view whose evaluation methods skip
//! the range check (`OutOfRange` is never returned by the view). VSOP87 variant
//! `Dataset::validity()` returns `Some` only when every body shares the stored
//! window (shipped variants have per-body windows, reachable through
//! `container().body_validity(body_id)`); `Elp82b::validity()` returns `Some`
//! with the lunar window; planetary is per body
//! (`Planetary::validity(body) -> Option<(f64, f64)>`, `None` for a body absent
//! from the theory). The view types are re-exported as `Extrapolating` from
//! each crate (the VSOP87 one lives in each variant module, e.g.
//! `vsop87::a::Extrapolating`).
//!
//! # Errors
//!
//! * [`EvalError`] at the crate root is the **VSOP87** error type
//!   (`OutOfRange`, `LengthMismatch`); the Moon and planetary crates have their
//!   own non-exhaustive `EvalError` types reachable as `elp2000::EvalError` and
//!   `planetary::EvalError` (the latter adds `UnsupportedBody` and
//!   `Degenerate`).
//! * [`DataError`] covers malformed containers, checksum failures, schema/
//!   theory/frame/units errors, validity errors (the container parser rejects
//!   non-finite/inverted windows as `DataError::InvalidSection`; planetary also
//!   rejects a stored window > 400 days from the documented theory window with
//!   `DataError::TheoryWindowMismatch`).
//! * `LoadError` (re-exported with `std`) covers environment/path/IO/mmap
//!   errors, including `DataDirNotSet`, `DataDirRequiredForExplicitPath`,
//!   `PathNotAllowed`, `SymlinkNotAllowed`, `TooLarge`,
//!   `ConcurrentModification`, `MmapFailed`.
//! * `system::SystemError` wraps planetary/lunar `EvalError`s and adds
//!   request-validation errors; validation errors are raised before the first
//!   output write, while wrapped evaluation errors (`Degenerate`, etc.) can
//!   leave a partially written matrix.
//!
//! See `docs/developers.md` for error-handling patterns and the batch
//! atomicity table.
//!
//! # Features
//!
//! | feature | default | effect |
//! |---|---|---|
//! | `std` | yes | `std` support; required by `mmap`, `simd`, `parallel`, `system`; forwards `octant-stars?/std` (catalog loader types) and `octant-observer?/std` (owned `EopFile`/`LeapFile` and file reading) |
//! | `mmap` | yes | memory-mapped file loading (propagates to theory crates and `octant-stars?/mmap`) |
//! | `copy-fallback` | no | read files into memory instead of mapping (propagates to `octant-stars?/copy-fallback`) |
//! | `libm` | no | `no_std` math for ELP/planetary/SPK/Elements and platform-quality `sin`/`cos` beyond `LIMIT` |
//! | `simd` | yes | runtime SIMD dispatch in `octant-series` |
//! | `force-scalar` | no | never select a SIMD kernel |
//! | `parallel` | yes | rayon batch evaluation in the theory crates and `system` |
//! | `bench-kernels` | no | cross-kernel measurement hooks (not stable) |
//! | `vsop87a` … `vsop87e` | yes | VSOP87 variants |
//! | `elp2000` | yes | re-export `octant-elp2000` |
//! | `elpmpp02` | no | re-export `octant-elpmpp02` (fetch-only ELP/MPP02 data) |
//! | `planetary` | yes | re-export `octant-planetary` |
//! | `system` | yes | mixed-theory [`system`] module (`std` + `planetary` + `elp2000`) |
//! | `spk` | no | re-export `octant-spk` as [`spk`] (generic numerical v6 reader) |
//! | `jpl` | no | re-export `octant-jpl` as [`jpl`] (JPL DE facade over `octant-spk`) |
//! | `time` | no | re-export `octant-time` as [`time`] (epochs, scales, calendar, EOP) |
//! | `frames` | no | re-export `octant-frames` as [`frames`] (implies `time`) |
//! | `frames-iau2000a` | no | enable the implemented IAU 2006/2000A tables (`octant-frames/iau2000a`, plus `octant-apparent?/iau2000a`, `octant-observer?/iau2000a` and `octant-events?/iau2000a`; implies `frames`) |
//! | `small-bodies` | no | re-export `octant-catalog` as [`catalog`] (small-body resolver) |
//! | `pck` | no | re-export `octant-pck` as [`pck`] (lunar PCK orientations; implies `frames`/`time`) |
//! | `apparent` | no | re-export `octant-apparent` as [`apparent`] and `octant-stars` as [`stars`] (implies `frames`/`time`; no `std`/`libm`) |
//! | `observer` | no | re-export `octant-observer` as [`observer`] (EOP/leap parsers, refraction, rise/set; implies `apparent`; `std` adds `EopFile`/`LeapFile`) |
//! | `events` | no | re-export `octant-events` as [`events`] (lunar phases, conjunctions, separations, elongations, illumination; implies `apparent`; no `std`/`libm`) |
//!
//! Default features are `std`, `mmap`, `simd`, all five VSOP87 variants,
//! `elp2000`, `planetary`, `system` and `parallel`. The `std` feature
//! forwards `octant-stars?/std` and `octant-observer?/std`; it does not add
//! `std` to the core of `octant-stars`/`octant-apparent`/`octant-observer`/
//! `octant-events`, and `mmap`/`copy-fallback` forward to `octant-stars`.
//! [`stars::File`] is therefore available with `apparent` plus
//! `std` and `mmap` or `copy-fallback` (the default facade features include
//! `std` and `mmap`). See `docs/astronomy.md`, `docs/observer.md` and
//! `docs/design/events.md` for the time, frame, EOP/leap, observer and event
//! layers; the star catalog format and loader are described in
//! `docs/design/star-catalog.md`.
//!
//! # Threading and performance
//!
//! Datasets are immutable after construction and safe to share on `&Dataset`.
//! `octant-planetary` keeps one thread-local `Workspace` per worker under
//! `std`; the `system` module keeps one thread-local `WorkerScratch`
//! (`Workspace` + state staging buffer) per worker for `Parallelism::Dates`;
//! VSOP87 and ELP evaluation need no mutable scratch. When `octant-planetary`
//! or `system` initialises the global rayon pool first, it sizes it to physical
//! CPU cores unless `RAYON_NUM_THREADS` (or legacy `RAYON_RS_NUM_CPUS`) is set;
//! an already-initialised application pool is kept. `system` uses rayon only
//! with the `parallel` feature and at least `PARALLEL_MIN_TASKS` (2) items on
//! the chosen axis; `Parallelism::Sequential` never enters a pool. Measurements
//! are documented in `docs/benchmarks.md`.
//!
//! # `unsafe`
//!
//! This crate and `system` are `#![forbid(unsafe_code)]`. The workspace
//! allowlist is three files with five `#[allow(unsafe_code)]` attributes:
//! `octant-data/src/mmap.rs` (1, read-only mmap),
//! `octant-data/src/container.rs` (3, checked zero-copy
//! `F64Array`/`I16Array`/`U16Array::as_slice` helpers) and
//! `octant-series/src/sincos/x86.rs` (1, AVX2/SSE4.1 intrinsics reachable only
//! through `is_x86_feature_detected!`). Every other crate is
//! `#![forbid(unsafe_code)]`.
//!
//! # `no_std`
//!
//! Disable default features and enable the variants you need; then parse a
//! container from a byte slice with `Dataset::from_bytes` or `from_store`. The
//! portable `octant-series` kernel and `octant-vsop87` build without `libm`;
//! enable it for platform-quality `sin`/`cos` when arguments exceed
//! `octant_series::LIMIT`. The `elp2000` and `planetary` features require
//! `libm` and an allocator in `no_std` builds, and `system` requires `std`:
//!
//! ```toml
//! octant = { version = "0.1", default-features = false, features = ["vsop87a"] }
//! # Lunar or planetary theories additionally need "libm":
//! # features = ["libm", "vsop87a", "planetary"]
//! ```
//!
//! `File`, `DataRoot` and `LoadError` are available only with `std`; without
//! `std` use the container bytes directly with `from_bytes`/`from_store`.
//! The optional `time`, `frames`, `apparent`, `observer`, `events` and
//! `stars` crates are `no_std` by default and allocation-free (the `observer`
//! crate's optional `std` feature only adds owned file wrappers and bounded
//! file reading; `octant-stars` gains only its `std` file loader), have no
//! `libm` dependency, and are not tied to the facade's `std` or `libm`
//! features. See `docs/observer.md` for the `observer` crate's feature
//! matrix and `docs/design/star-catalog.md` for `octant-stars`.

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub use octant_core::{
    AU_KM, Cartesian, DAYS_PER_JULIAN_MILLENNIUM, Frame, JD_J2000, JulianDate, Scale, Spherical,
    State, Tdb, TimeError,
};
#[cfg(all(feature = "std", feature = "copy-fallback"))]
pub use octant_data::CopyStore;
#[cfg(all(feature = "std", feature = "mmap"))]
pub use octant_data::MmapStore;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub use octant_data::Store;
pub use octant_data::{
    Container, DataError, DataStore, Header, Section, Verify, sha256, verify_sha256,
};
#[cfg(feature = "std")]
pub use octant_data::{DEFAULT_MAX_FILE_SIZE, DataRoot, LoadError};
pub use octant_vsop87::EvalError;
pub use octant_vsop87::vsop87;

#[cfg(feature = "elp2000")]
pub use octant_elp2000 as elp2000;

#[cfg(feature = "elpmpp02")]
pub use octant_elpmpp02 as elpmpp02;

#[cfg(feature = "planetary")]
pub use octant_planetary as planetary;

#[cfg(feature = "spk")]
pub use octant_spk as spk;

#[cfg(feature = "jpl")]
pub use octant_jpl as jpl;

#[cfg(feature = "time")]
pub use octant_time as time;

#[cfg(feature = "frames")]
pub use octant_frames as frames;

#[cfg(feature = "apparent")]
pub use octant_apparent as apparent;

#[cfg(feature = "observer")]
pub use octant_observer as observer;

#[cfg(feature = "events")]
pub use octant_events as events;

#[cfg(feature = "apparent")]
pub use octant_stars as stars;

#[cfg(feature = "small-bodies")]
pub use octant_catalog as catalog;

#[cfg(feature = "pck")]
pub use octant_pck as pck;

#[cfg(feature = "system")]
pub mod system;

#[cfg(feature = "std")]
use std::path::Path;

/// Convenience entry point for the VSOP87 data directory.
///
/// The root must contain the bundled `vsop87a.octant` … `vsop87e.octant`
/// files. Opening a file is done through the variant modules, for example
/// `vsop87::a::File::open`.
///
/// Only available with the `std` feature.
///
/// # Examples
///
/// ```no_run
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # #[cfg(all(feature = "vsop87a", feature = "mmap"))]
/// # {
/// use octant::{JulianDate, Vsop87};
/// use octant::vsop87::a::{Body, File};
///
/// let root = Vsop87::open("data/vsop87/octant")?;
/// let file = File::open(&root)?;
/// let dataset = file.dataset()?;
/// let _state = dataset.state(Body::Earth, JulianDate::J2000)?;
/// # }
/// # Ok(())
/// # }
/// ```
#[cfg(feature = "std")]
#[derive(Clone, Copy, Debug)]
pub struct Vsop87;

#[cfg(feature = "std")]
impl Vsop87 {
    /// Canonicalises a data directory and returns a [`DataRoot`].
    ///
    /// # Errors
    ///
    /// Returns [`LoadError`] when the directory does not exist
    /// (`LoadError::FileNotFound`), is not a directory (`LoadError::NotAFile`),
    /// or cannot be canonicalised/read (`LoadError::Io`).
    pub fn open(path: impl AsRef<Path>) -> Result<DataRoot, LoadError> {
        DataRoot::new(path)
    }

    /// Opens the data directory named by `OCTANT_DATA_DIR`.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::DataDirNotSet`] when the variable is missing, and
    /// the same path/IO errors as [`Vsop87::open`] otherwise.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # #[cfg(all(feature = "vsop87a", feature = "mmap"))]
    /// # {
    /// use octant::Vsop87;
    ///
    /// let root = Vsop87::open_from_env()?;
    /// # let _ = root;
    /// # }
    /// # Ok(())
    /// # }
    /// ```
    pub fn open_from_env() -> Result<DataRoot, LoadError> {
        DataRoot::from_env()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_reexports_are_usable() {
        let date = JulianDate::<Tdb>::from_jd(JD_J2000).expect("finite");
        assert_eq!(date.julian_millennia(), 0.0);
        let state = State::new(Cartesian::new(1.0, 2.0, 3.0), Cartesian::new(0.0, 0.0, 0.0));
        assert_eq!(state.position_array(), [1.0, 2.0, 3.0]);
        let spherical = Spherical::new(-0.5, 0.0, 1.0);
        assert!(spherical.normalized_longitude() > 0.0);
        let _ = Frame::HeliocentricEclipticJ2000;
        let _ = Tdb;
    }

    #[cfg(feature = "vsop87a")]
    #[test]
    fn vsop87_a_is_reexported() {
        assert_eq!(vsop87::a::Body::Earth.body_id(), 3);
        assert_eq!(vsop87::a::THEORY_ID, 1);
    }

    #[cfg(feature = "elp2000")]
    #[test]
    fn elp2000_is_reexported() {
        assert_eq!(elp2000::THEORY_ID, 10);
        assert_eq!(elp2000::BODY_ID, 12);
        assert_eq!(elp2000::FRAME, Frame::GeocentricEclipticJ2000);
    }

    #[cfg(feature = "elpmpp02")]
    #[test]
    fn elpmpp02_is_reexported() {
        assert_eq!(elpmpp02::THEORY_ID, 11);
        assert_eq!(elpmpp02::BODY_ID, 12);
        assert_eq!(elpmpp02::FRAME, Frame::GeocentricEclipticJ2000);
        assert_eq!(elpmpp02::Variant::Llr.param_set(), 2);
    }

    #[cfg(feature = "jpl")]
    #[test]
    fn jpl_is_reexported() {
        assert_eq!(jpl::THEORY_ID, 12);
        assert_eq!(jpl::TERM_SCHEMA, octant_data::TERM_SCHEMA_V6);
        assert_eq!(jpl::FORMAT_VERSION, octant_data::FORMAT_VERSION_V6);
        assert_eq!(jpl::Body::Moon.id(), 12);
        assert_eq!(jpl::FRAME, Frame::IcrfEquatorialJ2000);
    }

    #[cfg(feature = "spk")]
    #[test]
    fn spk_is_reexported() {
        assert_eq!(spk::Target(399).id(), 399);
        assert_eq!(spk::Center(0), spk::SSB);
    }

    #[cfg(feature = "time")]
    #[test]
    fn time_is_reexported() {
        let epoch = time::Epoch::<time::Tt>::from_jd_parts(2_451_545.0, 0.0).expect("J2000 TT");
        assert_eq!(epoch.seconds_of_day(), 43_200.0);
        assert_eq!(time::LeapTable::iers().id(), "IERS-Bulletin-C-2017");
    }

    #[cfg(feature = "frames")]
    #[test]
    fn frames_is_reexported() {
        assert!(
            frames::icrs_to_equator_j2000()
                .matrix()
                .is_orthonormal(1e-15)
        );
        let _ = frames::PnModel::default();
    }

    #[cfg(feature = "apparent")]
    #[test]
    fn apparent_is_reexported() {
        let star = apparent::Star::from_julian_year_tdb(1.0, 0.5, 0.0, 0.0, 1.0, 0.0, 2000.0)
            .expect("valid star");
        assert!((star.ra_rad() - 1.0).abs() == 0.0);
        assert_eq!(stars::J2000_JULIAN_YEAR, 2000.0);
        assert_eq!(apparent::C_AU_PER_DAY, 173.144_632_674_240_35);
    }

    #[cfg(feature = "apparent")]
    #[test]
    fn stars_is_reexported() {
        assert_eq!(stars::J2000_JULIAN_YEAR, 2000.0);
        assert!(stars::StarCatalog::from_bytes(&[]).is_err());
        let _ = stars::Star::from_julian_year_tdb(1.0, 0.5, 0.0, 0.0, 1.0, 0.0, 2000.0)
            .expect("valid star");
    }

    #[cfg(all(
        feature = "apparent",
        feature = "std",
        any(feature = "mmap", feature = "copy-fallback")
    ))]
    #[test]
    fn stars_file_loader_is_reexported() {
        let _ = core::any::type_name::<stars::File>();
        assert_eq!(stars::File::NAME, "stars.octant");
        assert_eq!(stars::File::ALIAS_ENV, "OCTANT_STAR_CATALOG_FILE");
        assert_eq!(stars::FILE_NAME, "stars.octant");
        assert_eq!(stars::FILE_ENV, "OCTANT_STARS_FILE");
    }

    #[cfg(feature = "events")]
    #[test]
    fn events_is_reexported() {
        assert_eq!(events::MAX_SAMPLES_HARD, 1_000_000);
        assert_eq!(events::Phase::NewMoon.longitude_target_rad(), 0.0);
        let direction = events::Direction::new([1.0, 0.0, 0.0]).expect("unit");
        let illumination = events::Illumination::from_apparent_directions(
            direction,
            events::Direction::new([-1.0, 0.0, 0.0]).expect("opposite"),
        )
        .expect("illumination");
        assert!((illumination.fraction - 1.0).abs() < 1e-12);
        let _ = events::SearchOptions::default();
        let start = time::Epoch::<time::Tdb>::from_jd_parts(2_451_545.0, 0.0).expect("J2000 TDB");
        let _ = events::EventWindow::lunar(start, start);
    }

    #[cfg(feature = "observer")]
    #[test]
    fn observer_is_reexported() {
        let weather = observer::Weather::standard_optical();
        assert!(observer::refco(weather).is_ok());
        assert_eq!(observer::RiseSetOptions::default().max_samples, 20_000);
        assert!(
            observer::eop::parse_leap_seconds_into(
                b"2272060800 10\n",
                &mut [time::LeapEntry {
                    mjd: 0,
                    ref_mjd: 0,
                    offset_at_ref: 0.0,
                    rate_per_day: 0.0,
                }],
                observer::EopParseOptions::default(),
                "facade",
            )
            .is_ok()
        );
    }

    #[cfg(feature = "small-bodies")]
    #[test]
    fn catalog_is_reexported() {
        let _ = catalog::TargetId::Naif(20_002_060);
        let _ = catalog::BodyName("Chiron");
        assert_eq!(
            catalog::Lookup::Name(catalog::BodyName("Chiron")),
            catalog::Lookup::Name(catalog::BodyName("Chiron"))
        );
        assert!(catalog::Catalog::from_bytes(&[]).is_err());
    }

    #[cfg(feature = "pck")]
    #[test]
    fn pck_is_reexported() {
        assert_eq!(pck::MOON_BODY_ID, 301);
        assert_eq!(pck::J2000_BASE_FRAME_ID, 1);
        assert!(matches!(
            pck::Pck::from_bytes(&[]),
            Err(pck::PckError::Container(_))
        ));
        let _ = pck::Workspace::default();
    }

    #[cfg(feature = "planetary")]
    #[test]
    fn planetary_is_reexported() {
        assert_eq!(planetary::Theory::Vsop2013.id(), 7);
        assert_eq!(planetary::Body::Pluto.id(), 11);
        assert_eq!(
            planetary::Theory::Top2013.bodies().len(),
            5,
            "TOP holds Jupiter..Pluto only"
        );
    }

    #[cfg(feature = "std")]
    #[test]
    fn vsop87_open_rejects_missing_directory() {
        let missing = std::env::temp_dir().join("octant-facade-definitely-missing");
        assert!(matches!(
            Vsop87::open(missing),
            Err(LoadError::FileNotFound { .. })
        ));
    }
}
