//! Analytical planetary theories: VSOP2013, VSOP2010, TOP2013 and TOP2010.
//!
//! The crate evaluates the elliptic elements `a, l, k, h, q, p` of the eight
//! planets and Pluto from the official IMCCE series and converts them to
//! heliocentric states with the reference `ELLXYZ` algorithm. It is `no_std`
//! compatible (`alloc` is required for the shared argument table) and performs
//! no allocation per state beyond the caller-owned [`Workspace`].
//!
//! # Units, frame and time
//!
//! * Time is a [`JulianDate<Tdb>`](octant_core::JulianDate); the internal
//!   variable is `t = (JD - 2451545)/365250` Julian millennia.
//! * [`Planetary::state`] returns a [`State<Cartesian>`](octant_core::State) in
//!   the **heliocentric ecliptic J2000** frame of the theory: au and au/day.
//! * [`Planetary::elements`] returns `a` in au, `l, k, h, q, p` with `l` in
//!   radians and the rest dimensionless (`k = e·cos ϖ`, `q = sin(i/2)·cos Ω`).
//! * [`Planetary::state_icrf`] rotates into the ICRF frame with the obliquity
//!   and pole offset the official `.ctl` files use.
//! * There is no light-time, aberration or nutation.
//!
//! # Bodies
//!
//! VSOP2013 and VSOP2010 contain Mercury, Venus, the Earth–Moon barycentre,
//! Mars, Jupiter, Saturn, Uranus, Neptune and Pluto. TOP2013 and TOP2010
//! contain only Jupiter..Pluto; asking for Mercury from a TOP container returns
//! [`EvalError::UnsupportedBody`].
//!
//! # Validity and extrapolation
//!
//! Every body carries the interval stored in its sections. The documented
//! calendar-year windows are -4000..+8000 (VSOP2013/TOP2013), -3000..+3000
//! (VSOP2010/TOP2010) and 1500..3000 for Pluto, which IMCCE publishes only for
//! that span. A date outside the interval returns [`EvalError::OutOfRange`];
//! [`Planetary::with_extrapolation`] returns a view that evaluates anyway.
//!
//! # Strategies and kernels
//!
//! A schema-5 or schema-6 bank stores each term as
//! `S·sin(φ0 + φ1·t) + C·cos(φ0 + φ1·t)`. The same `(φ0, φ1)` appears in up to
//! six coordinates and several time powers: measured reuse is 7.96x for
//! VSOP2013 and 12.36x for TOP2010. Schema 6 stores that deduplicated table and
//! the per-term `u32` index in the file; schema 5 repeats the pair per term and
//! the loader deduplicates it. [`Strategy::Shared`] (default) evaluates
//! `sin`/`cos` once per distinct argument and gathers it for every term;
//! [`Strategy::Dense`] evaluates four consecutive terms per call and is the
//! reference path in tests. Both return bit-identical results because
//! [`KernelKind::sin_cos`] is lane 0 of [`KernelKind::sin_cos4`] for every
//! kernel, and both schemas carry the same pairs, so they also agree exactly.
//!
//! # Batch evaluation
//!
//! [`Planetary::state_batch`] writes into a caller-provided slice and validates
//! every date before writing; [`Planetary::states_for_bodies_at`] evaluates a
//! chosen set of bodies at one date, and
//! [`Planetary::states_for_bodies_at_with`] is the same call with a
//! caller-owned [`Workspace`], so a date loop reuses one buffer instead of
//! allocating per date. [`Planetary::states_for_bodies_batch`] fills the
//! date-major matrix of that set (the order of the `bodies` slice is the order
//! inside a date block). [`Planetary::states_batch`] is that matrix over every
//! body in the container. With the `parallel` feature and at least
//! [`PARALLEL_MIN_DATES`] dates the matrix is spread over a rayon pool, one
//! worker per date block.
//!
//! # Data
//!
//! The containers are **not** bundled: the IMCCE data are licence-restricted
//! (fetch-only, see `NOTICE`). Generate them with
//! `cargo xtask planetary convert` from a directory populated by
//! `scripts/fetch-planetary-data.sh`, then point `OCTANT_DATA_DIR` or
//! `OCTANT_PLANETARY_FILE` at them.
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(all(feature = "std", feature = "mmap"))]
//! # {
//! use octant_core::{JulianDate, Tdb};
//! use octant_planetary::{Body, File, Theory};
//!
//! let file = File::open_from_env(Theory::Vsop2013)?;
//! let dataset = file.dataset()?;
//! let state = dataset.state(Body::Mars, JulianDate::<Tdb>::J2000)?;
//! # let _ = state;
//! # }
//! # Ok(())
//! # }
//! ```
//!
//! # Features
//!
//! | feature | default | effect |
//! |---|---|---|
//! | `std` | yes | `std` support; required by `mmap`, `simd` and `parallel` |
//! | `mmap` | yes | memory-mapped file loading |
//! | `copy-fallback` | no | read the file into memory instead of mapping it |
//! | `simd` | yes | compile the AVX2 kernel and dispatch at run time |
//! | `force-scalar` | no | never select the intrinsic kernel |
//! | `parallel` | no | evaluate `state_batch` dates on a rayon pool |
//! | `libm` | no | `sin`/`cos`/`atan2`/`pow` for `no_std` builds |
//! | `bench-kernels` | no | cross-kernel measurement hooks (not stable) |
//!
//! `no_std` builds need `libm`; the shared argument table uses `alloc` in both
//! modes.

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

extern crate alloc;

#[cfg(all(not(feature = "std"), not(feature = "libm")))]
compile_error!("planetary evaluation without `std` requires the `libm` feature");

#[cfg(all(feature = "parallel", not(feature = "std")))]
compile_error!("the `parallel` feature requires `std`");

#[cfg(all(feature = "simd", not(feature = "std")))]
compile_error!("the `simd` feature requires `std` for run-time feature detection");

// Keep the optional dependency referenced in feature combinations where the
// `libm` branch is compiled out.
#[cfg(feature = "libm")]
const _: fn(f64) -> f64 = libm::sin;

mod dataset;
mod error;
mod eval;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
mod file;
mod kernel;
mod math;
mod series;
mod slots;
mod theory;
pub use dataset::{FILE_ENV, FILE_NAMES, PARALLEL_MIN_DATES, Planetary, Strategy, Workspace};
pub use error::EvalError;
pub use eval::{Elements, TAU, normalise};
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub use file::File;
pub use kernel::KernelKind;
pub use theory::{Body, Theory, calendar_year_to_jd};

/// Heliocentric ecliptic-J2000 state in au and au/day.
pub type PlanetaryState = octant_core::State<octant_core::Cartesian>;
