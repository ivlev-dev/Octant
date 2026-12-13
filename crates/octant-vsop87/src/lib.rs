//! VSOP87 A–E planetary theory: positions and analytical velocities.
//!
//! The crate is `no_std` compatible, contains no `unsafe` code and performs no
//! allocations while evaluating a series. Each variant lives in its own
//! feature-gated module:
//!
//! | module | theory | frame | coordinates | bodies |
//! |---|---|---|---|---|
//! | `vsop87::a` | VSOP87A | heliocentric ecliptic J2000 | XYZ | Mercury–Neptune + EMB |
//! | `vsop87::b` | VSOP87B | heliocentric ecliptic J2000 | LBR | Mercury–Neptune |
//! | `vsop87::c` | VSOP87C | heliocentric ecliptic of date | XYZ | Mercury–Neptune |
//! | `vsop87::d` | VSOP87D | heliocentric ecliptic of date | LBR | Mercury–Neptune |
//! | `vsop87::e` | VSOP87E | barycentric ecliptic J2000 | XYZ | Sun + Mercury–Neptune |
//!
//! # Time and units
//!
//! Time is a [`JulianDate<Tdb>`](octant_core::JulianDate). Coordinates are in
//! astronomical units and radians; velocities are in AU/day and radians/day.
//!
//! # Validity and extrapolation
//!
//! `Dataset::position` and
//! `Dataset::state` return
//! [`EvalError::OutOfRange`] outside the validity interval stored in the
//! container. There is no clamping. Calling
//! `Dataset::extrapolate` returns a view whose
//! methods evaluate the series outside the interval on purpose.
//!
//! # `no_std`
//!
//! Outside `std`, enable the `libm` feature for `sin`/`cos` and evaluate from a
//! byte slice:
//!
//! ```toml
//! octant-vsop87 = { version = "0.1", default-features = false, features = ["libm", "vsop87a"] }
//! ```
//!
//! # Numerical reproducibility
//!
//! The `.octant` data and its conversion are bit-for-bit reproducible:
//! `xtask check` compares bytes, and the container stores `f64` little-endian
//! values without lossy transforms.
//!
//! Evaluation is **not** required to be bit-identical across platforms.
//! Series evaluation uses fused multiply-add where available (`f64::mul_add`
//! in `std`, `libm::fma` in `no_std`), and `std` and `libm` implement
//! `sin`/`cos` independently. Fused versus unfused rounding and different math
//! libraries can differ by a few ULP. Tests therefore compare positions and
//! velocities with tolerances, never by bit equality.
//!
//! # Example
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(all(feature = "vsop87a", feature = "mmap"))]
//! # {
//! use octant_core::JulianDate;
//! use octant_vsop87::vsop87::a::{Body, File};
//!
//! let file = File::open_from_env()?;
//! let dataset = file.dataset()?;
//! let state = dataset.state(Body::Earth, JulianDate::J2000)?;
//! println!("{:?}", state.position);
//! # }
//! # Ok(())
//! # }
//! ```

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(all(
    not(feature = "std"),
    not(feature = "libm"),
    any(
        feature = "vsop87a",
        feature = "vsop87b",
        feature = "vsop87c",
        feature = "vsop87d",
        feature = "vsop87e"
    )
))]
compile_error!("VSOP87 evaluation without `std` requires the `libm` feature for sin/cos");

mod error;
pub use error::EvalError;

// Mark the optional dependency as used even in feature combinations where the
// evaluator is compiled out.
#[cfg(feature = "libm")]
const _: fn(f64) -> f64 = libm::sin;

#[macro_use]
mod variant;

#[cfg(any(
    feature = "vsop87a",
    feature = "vsop87b",
    feature = "vsop87c",
    feature = "vsop87d",
    feature = "vsop87e"
))]
mod dataset;

#[cfg(any(
    feature = "vsop87a",
    feature = "vsop87b",
    feature = "vsop87c",
    feature = "vsop87d",
    feature = "vsop87e"
))]
mod eval;

#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
mod file;

pub mod vsop87;
