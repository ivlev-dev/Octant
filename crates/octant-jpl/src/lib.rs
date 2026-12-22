//! JPL DE numerical ephemerides read from universal v4 containers.
//!
//! This crate is a DE-specific facade over [`octant_spk`]: it maps the
//! [`Body`] enum to NAIF targets and centers, resolves planet/barycentre
//! chains, and returns AU/AU-day or km/km-s states in the ICRF/J2000
//! equatorial frame. Containers are produced by `cargo xtask spk convert`
//! from NAIF DAF/SPK DE kernels (`de440s.bsp`, `de440.bsp`, DE441, …) and hold
//! one or more numerical `OCTNUM4` banks per `(target, center)` pair.
//!
//! # Bodies, barycentres and chains
//!
//! Planet variants use the planet target (`199`, `299`, `399`, `499`, …) when
//! the container has such a segment and otherwise fall back to the barycentre
//! target (`1`, `2`, `4`, `5`, …). Earth is `399` relative to the EMB `3` plus
//! the EMB relative to SSB; Moon is `301` relative to the EMB. Explicit
//! `*Barycenter` variants always select the barycentre. Missing chains return
//! [`EvalError::MissingSegment`].
//!
//! # Time, units and frame
//!
//! Input time is [`JulianDate<Tdb>`](octant_core::JulianDate); the default
//! `state*` methods take a [`JulianDate<Tdb>`](octant_core::JulianDate), and
//! `state*_et` take TDB seconds past J2000 directly (avoiding the ~30 µs JD
//! rounding). [`Ephemeris::state`] returns AU and AU/day; [`Ephemeris::state_km`]
//! returns km and km/s. All states are geometric in **ICRF/J2000 equatorial**
//! coordinates (not ecliptic) with no light-time, aberration, nutation or
//! precession. The time argument is TDB; no UTC/TT conversion is performed.
//!
//! # Bank selection
//!
//! When several banks cover the same `(target, center)` pair and epoch, the
//! generic reader prefers the section `preferred` flag, then higher `priority`,
//! then higher `series_id`.
//!
//! # Features and `no_std`
//!
//! | feature | default | effect |
//! |---|---|---|
//! | `std` | yes | `DataRoot`, [`File`], I/O |
//! | `mmap` | yes | read-only memory mapping |
//! | `copy-fallback` | no | copy the file into memory |
//! | `simd` | yes | AVX2/SSE4.1 Chebyshev kernels |
//! | `force-scalar` | no | pin the portable kernel |
//! | `libm` | no | `no_std` math and element banks |
//! | `parallel` | no | parallel structural validation |
//!
//! Without default features the crate is `no_std` and allocation-free.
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
    Ephemeris, FILE_ENV, FILE_NAME, FORMAT_VERSION, FRAME, TERM_SCHEMA, THEORY_ID,
};
pub use error::EvalError;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub use file::File;
pub use octant_spk::{Center, Query, QueryEt, SSB, SegmentInfo, Segments, Target, Workspace};

/// Re-export of the generic numerical v4 reader crate.
pub use octant_spk as spk;

/// State in km and km/s returned by the `*_km` methods.
pub type KmState = octant_core::State<octant_core::Cartesian>;
