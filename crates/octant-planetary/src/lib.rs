//! Analytical planetary theories: VSOP2013, VSOP2010, TOP2013 and TOP2010.
//!
//! The crate evaluates the elliptic elements `a, l, k, h, q, p` of the eight
//! planets and Pluto from the official IMCCE series and converts them to
//! heliocentric states with the reference `ELLXYZ` algorithm. It is `no_std`
//! compatible (`alloc` is required for the shared argument table) and can
//! evaluate states without allocating per call.
//!
//! # Theories and bodies
//!
//! | theory | fitted to | bodies | container |
//! |---|---|---|---|
//! | [`Theory::Vsop2013`] | INPOP10a | Mercury, Venus, EMB, Mars, Jupiter…Pluto | `vsop2013.octant` |
//! | [`Theory::Vsop2010`] | DE405 | same | `vsop2010.octant` |
//! | [`Theory::Top2013`] | INPOP10a | Jupiter…Pluto | `top2013.octant` |
//! | [`Theory::Top2010`] | DE405 | Jupiter…Pluto | `top2010.octant` |
//!
//! VSOP2013 and VSOP2010 contain Mercury, Venus, the Earth–Moon barycentre
//! ([`Body::Emb`]), Mars, Jupiter, Saturn, Uranus, Neptune and Pluto. TOP2013
//! and TOP2010 contain only Jupiter..Pluto; asking for Mercury from a TOP
//! container returns [`EvalError::UnsupportedBody`].
//!
//! # Units, frame and time
//!
//! * Time is a [`JulianDate<Tdb>`](octant_core::JulianDate) (TDB); the internal
//!   variable is `t = (JD - 2451545)/365250` Julian millennia. Every section
//!   must declare `time_unit = 1` (millennium); any other unit is rejected at
//!   load time.
//! * [`Planetary::state`] returns a [`State<Cartesian>`](octant_core::State) in
//!   the **heliocentric ecliptic J2000** frame of the theory: au and au/day.
//! * [`Planetary::elements`] returns `a` in au, `l, k, h, q, p` with `l` in
//!   radians and the rest dimensionless (`k = e·cos ϖ`, `q = sin(i/2)·cos Ω`).
//! * [`Planetary::state_icrf`] rotates into the ICRF frame with the obliquity
//!   and pole offset the official `.ctl` files use (`ε = 23°26′21.41136″`,
//!   `φ = −0.05188″`; TOP2010 uses `21.40960″`/`−0.05028″`).
//! * There is no light-time, aberration or nutation: the theories end at the
//!   J2000 ecliptic.
//!
//! # Validity and extrapolation
//!
//! Every body carries the interval stored in its container sections. The
//! documented calendar-year windows are -4000..+8000 (VSOP2013/TOP2013),
//! -3000..+3000 (VSOP2010/TOP2010) and 1500..3000 for Pluto, which IMCCE
//! publishes only for that span ([`Theory::validity_year`] /
//! [`Theory::validity_jd`]).
//!
//! The stored window is validated **at load time**, not merely in debug builds:
//!
//! * the container parser rejects non-finite or inverted section windows as
//!   [`DataError::InvalidSection`](octant_data::DataError::InvalidSection);
//! * sections of one body that disagree are rejected as
//!   [`DataError::InconsistentValidity`](octant_data::DataError::InconsistentValidity)
//!   (the builder repeats the check defensively and would report
//!   [`DataError::InvalidValidity`](octant_data::DataError::InvalidValidity));
//! * a stored boundary more than 400 days away from the documented
//!   [`Theory::validity_jd`] window is rejected as
//!   [`DataError::TheoryWindowMismatch`](octant_data::DataError::TheoryWindowMismatch)
//!   with the body id.
//!
//! A date outside the stored interval returns [`EvalError::OutOfRange`]; there
//! is no clamping. [`Planetary::extrapolate`] returns a borrowed
//! [`Extrapolating`] view whose evaluation methods skip the range check on
//! purpose (the dataset itself remains checked). [`Planetary::validity`]
//! returns `Option<(f64, f64)>` per body (`None` when the theory does not carry
//! the body). This is the same borrowed-view and `validity() ->
//! Option<(f64, f64)>` contract as `octant-vsop87::Dataset` and
//! `octant-elp2000::Elp82b`, with the body argument added here because a
//! planetary container holds several bodies.
//!
//! # Errors
//!
//! * [`Planetary::from_bytes`], [`Planetary::from_store`] and
//!   `File::dataset()` return [`DataError`](octant_data::DataError)
//!   (`octant_data::DataError`): checksum failure, unsupported format/schema,
//!   mismatched frame/units/argument set/parameter set, missing body or series
//!   layout, validity errors above.
//! * The optional `std` file loader (`File::open*`) returns `LoadError`
//!   (`octant_data::LoadError`): missing `OCTANT_DATA_DIR`, explicit path
//!   without a data root, path outside the canonical root, symlink, size limit,
//!   concurrent modification or mapping failure.
//! * [`Planetary::state`], [`Planetary::elements`] and the batch methods return
//!   [`EvalError`]: [`EvalError::UnsupportedBody`], [`EvalError::OutOfRange`],
//!   [`EvalError::LengthMismatch`] and [`EvalError::Degenerate`]. `Degenerate`
//!   is raised by the `ELLXYZ` conversion when `1 - q² - p² <= 0`, when the
//!   bounded (40 iteration) Kepler loop does not converge, or when the result
//!   would not be finite; the caller never receives a silent `NaN` position.
//!
//! # Strategies and kernels
//!
//! A universal v6 analytical (`OCTBANK5`, `bank_version = 5`) bank stores each
//! term as
//! `S·sin(φ0 + φ1·t) + C·cos(φ0 + φ1·t)`. The same `(φ0, φ1)` appears in up to
//! six coordinates and several time powers: measured reuse is 7.96x for
//! VSOP2013 and 12.36x for TOP2010. The bank keeps that deduplicated table and
//! the per-term `u16` index in the file, so the loader reads both zero-copy;
//! At load time `Planetary::build` validates every section's index plane once
//! against the body's shared argument count and, for native little-endian
//! aligned planes, stores a [`octant_series::ValidatedTermIndices`] token next
//! to the section. Single-date shared evaluation passes that token to the
//! prevalidated `KernelSet::sum_terms_1date_*` kernels, so the hot path does
//! not rescan all indices on every call; the kernels still check in O(1) that
//! the trig table has the validated number of rows (the [`Workspace`] is sized
//! from `ArgumentTable::len`). Unaligned or big-endian byte fallbacks keep the
//! checked decoding path.
//! amplitudes may live in one interleaved `[S, C]` pair plane or in separate
//! `S`/`C` planes, and an all-zero `S` or `C` plane is a logical zero with no
//! stored bytes. `time_unit = 1` fixes `t` as Julian millennia.
//! [`Strategy::Shared`] (default) evaluates `sin`/`cos` once per distinct
//! argument and gathers it for every term; [`Strategy::Dense`] evaluates four
//! consecutive terms per call and is the reference path in tests. Both return
//! bit-identical results because [`KernelKind::sin_cos`] is lane 0 of
//! [`KernelKind::sin_cos4`] for every kernel.
//!
//! Each dataset selects its [`KernelKind`] once at load time from the largest
//! argument bound the stored terms can reach over the documented validity
//! window: AVX2+FMA, SSE4.1+FMA, portable scalar polynomial, or the
//! platform/`libm` reference path when the bound is `NaN` or exceeds
//! `octant_series::LIMIT` (1e8 rad). [`KernelKind::strategy`] reports the exact
//! resolved kernel, [`KernelKind::name`] its stable name, and
//! [`Planetary::kernel_name`]/[`Planetary::kernel_width`] expose it as
//! diagnostics. `force-scalar` only changes run-time selection.
//!
//! # Batch evaluation, workspaces and threading
//!
//! [`Planetary::state_batch`] writes into a caller-provided slice and validates
//! length, body support and every date before writing;
//! [`Planetary::states_for_bodies_at`] evaluates a chosen set of bodies at one
//! date, and [`Planetary::states_for_bodies_at_with`] is the same call with a
//! caller-owned [`Workspace`], so a date loop reuses one buffer instead of
//! allocating per date. [`Planetary::states_for_bodies_batch`] fills the
//! date-major matrix of that set (the order of the `bodies` slice is the order
//! inside a date block). [`Planetary::states_batch`] is that matrix over every
//! body in the container. [`Planetary::state_batch_parallel`] is the same
//! single-body batch with the [`PARALLEL_MIN_DATES`] cutoff bypassed, so a
//! caller that wants the shared section pool on a shorter series can request
//! it explicitly; [`Planetary::state_batch_parallel_with`] is the same call
//! with a caller-owned [`Workspace`] instead of the thread-local one. With the
//! `parallel` feature and at least
//! [`PARALLEL_MIN_DATES`] (128) dates, `state_batch`, `states_batch` and
//! `states_for_bodies_batch` use a rayon pool; `states_for_bodies_at`/`_with`
//! are always sequential. For [`Strategy::Shared`] the pool works on the
//! sections of one four-date block around a single shared argument table (so
//! the table is not duplicated per worker), while [`Strategy::Dense`] spreads
//! date blocks over the pool directly. The batch paths evaluate four dates as
//! four lanes: one sweep over the shared term planes serves the whole group
//! instead of one sweep per date, and a trailing group of fewer than four dates
//! uses the single-date path. The blocked path keeps the same term
//! accumulation order per date, so batch results remain bit-identical to
//! per-date calls.
//!
//! `Planetary` is immutable after construction, so a shared reference can be
//! used from several threads and each output slot depends on exactly one
//! `(body, date)` pair. With `std`, [`Planetary::state`] and
//! [`Planetary::elements`] reuse one thread-local [`Workspace`] per thread and
//! allocate nothing after the first call on that thread (including inside
//! rayon workers); without `std` there is no thread-local storage, so `state`/
//! `elements` allocate a temporary workspace per call — use
//! [`Planetary::state_with`] / [`Planetary::elements_with`] /
//! [`Planetary::states_for_bodies_at_with`] with a caller-owned [`Workspace`]
//! for allocation-free loops on `no_std` targets.
//!
//! When a planetary batch initializes the global rayon pool first, it sizes the
//! pool to physical CPU cores using `octant_data::parallel::rayon_thread_limit()`;
//! `RAYON_NUM_THREADS` (and the legacy `RAYON_RS_NUM_CPUS`) are respected by
//! leaving rayon's own configuration untouched, and an already-initialized
//! application pool is kept.
//!
//! # Data and verification
//!
//! The containers are **not** bundled: the IMCCE data are licence-restricted
//! (fetch-only, see `NOTICE`). Generate them with
//! `cargo xtask planetary convert` from a directory populated by
//! `scripts/fetch-planetary-data.sh`, then point `OCTANT_DATA_DIR` or
//! `OCTANT_PLANETARY_FILE` at them. An explicit `OCTANT_PLANETARY_FILE` must
//! lie inside the canonical `OCTANT_DATA_DIR` root and requires that variable
//! to be set (`LoadError::DataDirRequiredForExplicitPath` otherwise); escapes
//! are rejected with `LoadError::PathNotAllowed` and symlinks with
//! `LoadError::SymlinkNotAllowed`. If `OCTANT_PLANETARY_FILE` is set it takes
//! precedence over the theory file name, so check [`Planetary::theory`] if you
//! use several containers.
//!
//! `File::open*` constructs a handle with [`Verify::Payload`](octant_data::Verify::Payload)
//! (the payload SHA-256 is checked when `File::dataset()` is called). The
//! `*_with_verify` constructors accept [`Verify::HeaderOnly`](octant_data::Verify::HeaderOnly)
//! as an explicit opt-in fast start-up path: structural validation and path
//! checks still run, but the checksum is skipped until `File::verify_payload()`
//! is called. `File::payload_verified()` reports the observed state and
//! `File::verify_mode()` the requested mode. See `docs/data.md` for the
//! pipeline and `THREAT_MODEL.md` for the trust model.
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(all(feature = "std", feature = "mmap"))]
//! # {
//! use octant_core::{JulianDate, Tdb};
//! use octant_planetary::{Body, File, Theory, Workspace};
//!
//! let file = File::open_from_env(Theory::Vsop2013)?;
//! let dataset = file.dataset()?;
//! let state = dataset.state(Body::Mars, JulianDate::<Tdb>::J2000)?;
//! println!("Mars x = {:.9} au", state.position.x);
//!
//! // Reuse one workspace in a hot loop.
//! let mut workspace = Workspace::new();
//! let _ = dataset.state_with(Body::Mars, JulianDate::<Tdb>::J2000, &mut workspace)?;
//! # }
//! # Ok(())
//! # }
//! ```
//!
//! # Features
//!
//! | feature | default | effect |
//! |---|---|---|
//! | `std` | yes | `std` support, thread-local workspace; required by `mmap`, `simd` and `parallel` |
//! | `mmap` | yes | memory-mapped file loading |
//! | `copy-fallback` | no | read the file into memory instead of mapping it |
//! | `simd` | yes | compile the AVX2/SSE4.1 kernels and dispatch at run time |
//! | `force-scalar` | no | never select an intrinsic kernel |
//! | `parallel` | no | evaluate long date batches/matrices on a rayon pool |
//! | `libm` | no | `sin`/`cos`/`sqrt`/`atan2`/`hypot`/`pow` for `no_std` builds |
//! | `bench-kernels` | no | cross-kernel measurement hooks (not stable) |
//!
//! # `no_std`
//!
//! `no_std` builds require the `libm` feature (`compile_error!` otherwise) and
//! an allocator: the shared argument table, per-body section lists and the
//! `Vec`-backed [`Workspace`] use `alloc` in both modes. `simd` requires `std`
//! for run-time CPU feature detection. Parse a container from a byte slice or
//! store with [`Planetary::from_bytes`]/[`Planetary::from_store`], supply a
//! [`Workspace`] explicitly for allocation-free evaluation, and keep in mind
//! that `File` and `LoadError` are `std`-only.
//!
//! # `unsafe`
//!
//! This crate is `#![forbid(unsafe_code)]` and contains no `unsafe` sites. The
//! `sin`/`cos` kernels and their SIMD dispatch live in `octant-series`. The
//! workspace allowlist is three files with five `#[allow(unsafe_code)]`
//! attributes: `octant-data/src/mmap.rs` (1, read-only memory map),
//! `octant-data/src/container.rs` (3, checked zero-copy `F64Array`/`I16Array`/
//! `U16Array::as_slice` helpers with endianness, length and alignment checks)
//! and `octant-series/src/sincos/x86.rs` (1, AVX2/SSE4.1 intrinsics reachable
//! only after `is_x86_feature_detected!`). Every other crate (including this
//! one) is `#![forbid(unsafe_code)]`.
//!
//! # Performance
//!
//! The default [`Strategy::Shared`] evaluates one `sin`/`cos` per distinct
//! argument instead of per term (measured 7.96x reuse on VSOP2013, 12.36x on
//! TOP2010), and the AVX2 kernel is the primary path on x86-64. Measurements,
//! including how to reproduce them, are in `docs/benchmarks.md`. A dataset is
//! selected once: bind the [`Planetary`] dataset and reuse it rather than
//! calling `File::dataset()` in a hot loop (each call re-runs structural
//! validation; the payload digest itself is cached on the `File` handle).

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
mod theory;
pub use dataset::{
    Extrapolating, FILE_ENV, FILE_NAMES, PARALLEL_MIN_DATES, Planetary, Strategy, Workspace,
};
pub use error::EvalError;
pub use eval::{Elements, TAU, normalise};
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub use file::File;
pub use kernel::KernelKind;
pub use theory::{Body, Theory, calendar_year_to_jd};

/// Heliocentric ecliptic-J2000 state in au and au/day.
pub type PlanetaryState = octant_core::State<octant_core::Cartesian>;
