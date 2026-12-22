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
//! Time is a [`JulianDate<Tdb>`](octant_core::JulianDate) (TDB); the internal
//! variable is `T = (JD - 2451545) / 365250` Julian millennia. Cartesian
//! variants (A, C, E) return [`Cartesian`](octant_core::Cartesian) coordinates
//! in astronomical units; spherical variants (B, D) return
//! [`Spherical`](octant_core::Spherical) with longitude and latitude in radians
//! and radius in AU (longitude is not auto-normalised; call
//! `Spherical::normalized_longitude` if a value in `[0, 2π)` is needed).
//! Velocities are in AU/day and radians/day.
//!
//! # Validity and extrapolation
//!
//! `Dataset::position` and `Dataset::state` return [`EvalError::OutOfRange`]
//! outside the per-body validity interval stored in the container sections.
//! There is no clamping. [`Dataset::validity`](vsop87::a::Dataset::validity)
//! returns `Option<(f64, f64)>` in JD (TDB): `Some((start_jd, end_jd))` when
//! every body in the variant shares the same stored window, and `None` when
//! the bodies have different windows (per-body windows remain available
//! through [`Dataset::container`](vsop87::a::Dataset::container) and
//! [`octant_data::Container::body_validity`]). Calling
//! `Dataset::extrapolate` returns a borrowed
//! [`Extrapolating`](vsop87::a::Extrapolating) view whose `position`/`state`
//! methods evaluate outside the interval on purpose and return values directly;
//! its batch methods mirror `Dataset::{states_into, states_for_bodies_into}`
//! without the range check. Accuracy is useful while `|B + C·T| <= 1e8` (about
//! ±200 millennia for VSOP87 frequencies); far beyond that the polynomial
//! reduction loses quadrant accuracy and results stay finite but meaningless in
//! the trailing digits.
//!
//! The borrowed `extrapolate() -> Extrapolating<'_>` view and the
//! `validity() -> Option<(f64, f64)>` accessor are the same contract as
//! `octant-elp2000::Elp82b` and `octant-planetary::Planetary` (the latter is
//! per body: `validity(body) -> Option<(f64, f64)>`).
//!
//! # Errors
//!
//! * [`Dataset::from_bytes`](vsop87::a::Dataset::from_bytes)/
//!   [`Dataset::from_store`](vsop87::a::Dataset::from_store) and
//!   `File::dataset()` return [`DataError`](octant_data::DataError): malformed
//!   container, checksum mismatch, wrong theory/frame/coordinate
//!   system/units/time unit/series kind, unsupported term schema or bank
//!   version, missing body or invalid section layout.
//! * The optional `std` file loader (`File::open*`) returns `LoadError`
//!   (`octant_data::LoadError`): missing `OCTANT_DATA_DIR`, explicit path
//!   without a data root, path outside the canonical root, symlink, size limit,
//!   concurrent modification or mapping failure. Explicit
//!   `OCTANT_VSOP87A_FILE` … `OCTANT_VSOP87E_FILE` must lie inside the canonical
//!   `OCTANT_DATA_DIR` root.
//! * `Dataset::position`, `state`, `states_into` and `states_for_bodies_into`
//!   return [`EvalError`]: [`EvalError::OutOfRange`] outside a body's stored
//!   validity window and [`EvalError::LengthMismatch`] when caller-provided
//!   slices differ in length.
//!
//! # Batch evaluation and threading
//!
//! [`states_into`] evaluates many epochs of one body, and
//! [`states_for_bodies_into`] evaluates many bodies at one epoch. Both write
//! into caller-provided slices, so they allocate nothing and work on `no_std`.
//! Length mismatches are reported as [`EvalError::LengthMismatch`]; every input
//! is validated before anything is written, so range/length errors leave the
//! output untouched. `states_for_bodies_into` spreads bodies over rayon's global
//! pool whenever the `parallel` feature is enabled (no minimum length); this
//! crate does not resize the pool, so configure it through `RAYON_NUM_THREADS`
//! or the application's rayon setup. A `Dataset` is immutable and can be shared
//! across threads; evaluation takes `&self` and uses no mutable scratch.
//!
//! # Container layout
//!
//! Every variant is a format-version-5 container (`format_version = 5`,
//! `term_schema = 8`, chunked SHA-256) whose sections use the universal
//! analytical `OCTBANK4`
//! bank (`bank_version = 4`, the schema-6 revision-3 payload layout).
//! Each section is a linear per-term bank with `S = 0` (normally a `ZERO_S`
//! plane with no bytes; a `ZERO_C` bank likewise omits a logically zero cosine
//! plane), `C = A`, `phi0 = B`, `phi1 = C`, `time_unit = millennium` and
//! `bank_mode = linear per-term`.
//! The evaluator decodes the little-endian planes into fixed-size stack
//! buffers (chunks of 16 terms) and calls
//! [`octant_series::KernelSet::linear_phase`], so it neither allocates nor
//! requires aligned container bytes. Legacy format versions v1..v3, old term
//! schemas (including `term_schema = 1`) and older bank revisions are rejected
//! with [`DataError::UnsupportedVersion`](octant_data::DataError),
//! [`DataError::UnsupportedTermSchema`](octant_data::DataError) or
//! [`DataError::UnsupportedBankVersion`](octant_data::DataError).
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
//! for _ in 0..1_000 {
//!     let state = dataset.state(Body::Earth, JulianDate::J2000)?;
//!     let _ = state;
//! }
//! # }
//! # Ok(())
//! # }
//! ```
//!
//! # Verification modes
//!
//! The default file constructors (`File::open*`, `File::open_from_env`) use
//! `octant_data::Verify::Payload`: `File::dataset()` verifies the payload
//! SHA-256 once per handle before returning a dataset. The `*_with_verify`
//! constructors accept `octant_data::Verify` explicitly:
//!
//! * `Verify::Payload` — the default; the whole payload is hashed.
//! * `Verify::HeaderOnly` — structural validation only. **The checksum is not
//!   checked**: `File::dataset()` accepts bytes that may have been altered at
//!   rest and `File::payload_verified()` stays `false`; call
//!   `File::verify_payload()` later to check and cache the digest. The
//!   structural parser, data-root allowlist and mmap/`stat` checks still run.
//!
//! This opt-in is intended for a trusted, immutable data directory or when the
//! caller verifies the file by other means (for example an external
//! `SHA256SUMS` check).
//!
//! # Kernels and performance
//!
//! The `sin`/`cos` kernels and the SIMD dispatch live in [`octant_series`]. This
//! crate keeps the VSOP87-specific parts: the per-term linear bank decode, the
//! `T^alpha` factors and the argument-range guard.
//!
//! A dataset picks one kernel at load time from the largest argument its terms
//! can produce — AVX2 + FMA (four terms at a time), SSE4.1 + FMA (two), or the
//! portable scalar kernel — and falls back to the platform `sin`/`cos` (or the
//! portable polynomial up to `LIMIT` in a `no_std` build without `libm`) when
//! the bound is `NaN` or exceeds `octant_series::LIMIT`. `Dataset::kernel_name`
//! reports the resolved kernel (`avx2`, `sse4.1`, `scalar` or `reference`)
//! and is intended for diagnostics. Bind the parsed `Dataset` once and reuse it:
//! `File::dataset()` re-runs structural validation on every call (the payload
//! digest itself is cached on the `File`). See `docs/architecture.md` and
//! `docs/benchmarks.md` for measurements.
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
//! | `libm` | no | platform-quality `sin`/`cos` beyond `LIMIT` in `no_std` builds |
//! | `vsop87a` … `vsop87e` | yes | the variants listed above |
//! | `bench-kernels` | no | cross-kernel measurement hooks (not stable) |
//!
//! `force-scalar` only changes run-time selection: it lets CI exercise the
//! portable path without giving up the compile-time checks on the SIMD code.
//!
//! # `no_std`
//!
//! Outside `std`, evaluate from a byte slice or [`DataStore`](octant_data::DataStore).
//! The `octant-series` portable kernel is used by default; enable `libm` for
//! platform-quality `sin`/`cos` when arguments can exceed
//! `octant_series::LIMIT`:
//!
//! ```toml
//! octant-vsop87 = { version = "0.1", default-features = false, features = ["vsop87a"] }
//! # or, for arguments beyond LIMIT:
//! # features = ["libm", "vsop87a"]
//! ```
//!
//! `File`, `LoadError` and the `std`-only loaders are absent without `std`; the
//! crate needs no allocator on `no_std` targets.
//!
//! # `unsafe`
//!
//! This crate is `#![forbid(unsafe_code)]` and contains no `unsafe` sites. The
//! workspace allowlist is three files with five `#[allow(unsafe_code)]`
//! attributes, all outside the theory crates:
//!
//! * `octant-data/src/mmap.rs` — creating the read-only map (one allow);
//! * `octant-data/src/container.rs` — the checked zero-copy
//!   `F64Array`/`I16Array`/`U16Array::as_slice` helpers (three allows);
//! * `octant-series/src/sincos/x86.rs` — the AVX2/SSE4.1 intrinsics (one
//!   allow).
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
#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(all(feature = "parallel", not(feature = "std")))]
compile_error!("the `parallel` feature requires `std`");

mod error;
pub use error::EvalError;

// Mark the optional dependency as used even in feature combinations where the
// evaluator is compiled out.
#[cfg(feature = "libm")]
const _: fn(f64) -> f64 = libm::sin;

#[cfg(any(
    feature = "vsop87a",
    feature = "vsop87b",
    feature = "vsop87c",
    feature = "vsop87d",
    feature = "vsop87e"
))]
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
    use octant_series::{KernelSet, Strategy};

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
            kernel.resolve().is_some_or_auto()
        }

        /// Resolves the selector; `None` means "keep the dataset's choice".
        pub(crate) fn resolve(self) -> Option<KernelSet> {
            let strategy = match self {
                Self::Auto => return None,
                Self::Scalar => Strategy::Scalar,
                Self::Reference => Strategy::Reference,
                Self::Sse41 => Strategy::Sse41,
                Self::Avx2 => Strategy::Avx2,
            };
            KernelSet::of(strategy)
        }
    }

    /// Helper so `supports(Auto)` is `true` without special-casing at call sites.
    trait Supports {
        fn is_some_or_auto(&self) -> bool;
    }

    impl Supports for Option<KernelSet> {
        fn is_some_or_auto(&self) -> bool {
            // `Auto` resolves to `None` and is always usable.
            true
        }
    }
}
