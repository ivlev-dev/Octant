//! VSOP87 A–E planetary theory: positions and analytical velocities.
//!
//! The crate is `no_std` compatible and performs no allocations while evaluating
//! a series. Each variant lives in its own feature-gated module:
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
//! # Batch evaluation
//!
//! [`states_into`] evaluates many epochs of one body, and
//! [`states_for_bodies_into`] evaluates many bodies at one epoch. Both write
//! into caller-provided slices, so they allocate nothing and work on `no_std`.
//! Length mismatches are reported as [`EvalError::LengthMismatch`]; the output is
//! only written after every input has been validated.
//!
//! # Kernels
//!
//! Series evaluation is the hot path, so the crate ships three implementations
//! and picks one per dataset at load time:
//!
//! * AVX2 + FMA, four terms at a time (x86-64 with `avx2` and `fma`);
//! * SSE4.1 + FMA, two terms at a time (x86-64 with `sse4.1` and `fma`);
//! * a portable scalar kernel with the crate's own `sin`/`cos`, which is also the
//!   `no_std` and non-x86 path.
//!
//! Containers whose arguments would exceed the safe reduction range fall back to
//! the platform `sin`/`cos`. Selection happens once, in `Dataset::from_bytes`;
//! see `docs/architecture.md` for the measured speedups.
//!
//! # Features
//!
//! | feature | default | effect |
//! |---|---|---|
//! | `std` | yes | `std` support; required by `mmap`, `simd` and `parallel` |
//! | `mmap` | yes | memory-mapped file loading |
//! | `copy-fallback` | no | read files into memory instead of mapping them |
//! | `simd` | yes | compile the AVX2/SSE4.1 kernels and dispatch at run time |
//! | `force-scalar` | no | never select a SIMD kernel, even when `simd` is on |
//! | `parallel` | no | evaluate batches of bodies with `rayon` |
//! | `libm` | no | `sin`/`cos` for `no_std` builds |
//! | `vsop87a` … `vsop87e` | yes | the variants listed above |
//!
//! `force-scalar` only changes run-time selection: it lets CI exercise the
//! portable path without giving up the compile-time checks on the SIMD code.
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
//! # `unsafe`
//!
//! `octant-core`, `octant-data` (apart from its memory map) and the whole public
//! API are `deny(unsafe_code)`. Exactly two sites are exempt:
//!
//! * `octant-data/src/mmap.rs` — creating the read-only map;
//! * `eval/simd/x86.rs` — the AVX2/SSE4.1 intrinsics.
//!
//! The intrinsic module is only reachable through `is_x86_feature_detected!`, so
//! no caller can execute an unsupported instruction through the safe API.
//!
//! # Numerical reproducibility
//!
//! The `.octant` data and its conversion are bit-for-bit reproducible:
//! `xtask check` compares bytes, and the container stores `f64` little-endian
//! values without lossy transforms.
//!
//! Evaluation is **not** required to be bit-identical across platforms or
//! kernels. Kernels use fused multiply-add where available, different
//! summation orders in the SIMD paths, and their own `sin`/`cos` polynomials
//! (accurate to 1 ULP; see `scripts/gen_sincos.py`). Tests therefore compare
//! positions and velocities with tolerances, never by bit equality. Measured
//! spread between any two kernels over the whole dataset is below `1e-13` AU.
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
//!
//! [`states_into`]: vsop87::a::Dataset::states_into
//! [`states_for_bodies_into`]: vsop87::a::Dataset::states_for_bodies_into

#![cfg_attr(not(feature = "std"), no_std)]
#![deny(unsafe_code)]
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

#[cfg(all(feature = "parallel", not(feature = "std")))]
compile_error!("the `parallel` feature requires `std`");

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

/// Measurement hooks for benchmarks and performance tests.
///
/// This module is **not part of the stable API**: it exists so the workspace
/// benchmarks can compare kernels inside one process, and it is only available
/// with the `bench-kernels` feature. It may change in any release.
#[cfg(feature = "bench-kernels")]
#[doc(hidden)]
pub mod bench {
    /// Kernel selector for the measurement hooks.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Kernel {
        /// Whatever the dispatcher picked for this dataset.
        Auto,
        /// Portable scalar kernel.
        Scalar,
        /// Platform `sin`/`cos` reference kernel.
        Reference,
        /// SSE4.1 + FMA, two lanes.
        Sse41,
        /// AVX2 + FMA, four lanes.
        Avx2,
    }

    impl Kernel {
        /// Every selector, whether or not this CPU supports it.
        pub const ALL: [Self; 5] = [
            Self::Auto,
            Self::Scalar,
            Self::Reference,
            Self::Sse41,
            Self::Avx2,
        ];

        /// Whether this CPU can run `kernel`.
        #[must_use]
        pub fn supports(kernel: Self) -> bool {
            match kernel {
                Self::Auto => true,
                Self::Scalar => {
                    crate::eval::Kernels::for_kind(crate::eval::KernelKind::Scalar).is_some()
                }
                Self::Reference => {
                    crate::eval::Kernels::for_kind(crate::eval::KernelKind::Reference).is_some()
                }
                Self::Sse41 => {
                    crate::eval::Kernels::for_kind(crate::eval::KernelKind::Sse41).is_some()
                }
                Self::Avx2 => {
                    crate::eval::Kernels::for_kind(crate::eval::KernelKind::Avx2).is_some()
                }
            }
        }

        /// Resolves the selector; `None` means "keep the dataset's choice".
        pub(crate) fn resolve(self) -> Option<crate::eval::Kernels> {
            let kind = match self {
                Self::Auto => return None,
                Self::Scalar => crate::eval::KernelKind::Scalar,
                Self::Reference => crate::eval::KernelKind::Reference,
                Self::Sse41 => crate::eval::KernelKind::Sse41,
                Self::Avx2 => crate::eval::KernelKind::Avx2,
            };
            crate::eval::Kernels::for_kind(kind)
        }
    }
}
