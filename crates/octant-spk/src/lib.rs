//! Generic numeric SPK-style reader for numerical Octant v4 containers.
//!
//! `octant-spk` reads the numeric `OCTNUM4` banks of universal `.octant` v4
//! containers: uniform and descriptor-selectable Chebyshev banks (SPK types
//! 2/3/14), velocity-only Chebyshev (type 20), tabular Lagrange/Hermite
//! histories (types 8/9/12/13/18, and type 19 expanded by the converter),
//! modified difference arrays (types 1/21), two-body Kepler (type 5) and
//! precessing conic/equinoctial elements (types 15/17). It is the generic
//! engine behind the [`octant-jpl`](https://docs.rs/octant-jpl) DE facade.
//!
//! # Model
//!
//! A container holds one or more numeric banks, each describing the state of
//! a NAIF `target` relative to a NAIF `center` over a validity interval. Bank
//! coefficient data are zero-copy borrowed from the container bytes (slice,
//! [`octant_data::DataStore`] or memory map). [`Ephemeris`] resolves arbitrary chains of
//! banks in both directions: traversing a bank backwards subtracts its state.
//! When several banks cover the same `(target, center)` pair and epoch the
//! resolver prefers the section `preferred` flag, then higher `priority`, then
//! higher `series_id`.
//!
//! All states are **geometric**, in **ICRF/J2000 equatorial** coordinates
//! (section `frame_scheme = 0`, `frame_id = 5`) and in km / km/s or AU /
//! AU/day. Time is TDB: [`JulianDate<Tdb>`](octant_core::JulianDate) or TDB
//! seconds past J2000.0 (`et`). No light-time, aberration, precession or
//! nutation is applied. Other frames, coordinate systems, units or time scales
//! are rejected when the container is opened.
//!
//! # Evaluation and SIMD
//!
//! Uniform fixed-order Chebyshev banks use O(1) record indexing. Batch
//! evaluation of four dates shares one `(target, center)` path and runs the
//! four-lane AVX2+FMA Clenshaw kernels from `octant-series` (with SSE4.1 and
//! scalar fallbacks, and the `force-scalar` feature to pin the portable path).
//! Nonuniform tabular interpolation caches its last bracket in a caller-owned
//! [`Workspace`] and follows the SPICE `SPKE08/09/12/13/18` window-selection
//! semantics. Evaluation allocates nothing and takes no global locks.
//!
//! # Features and `no_std`
//!
//! | feature | default | effect |
//! |---|---|---|
//! | `std` | yes | `DataRoot`, I/O and the file loader |
//! | `mmap` | yes | read-only memory mapping through `octant-data` |
//! | `copy-fallback` | no | copy the file into memory instead of mapping it |
//! | `simd` | yes | AVX2/SSE4.1 runtime dispatch from `octant-series` |
//! | `force-scalar` | no | never select a SIMD kernel |
//! | `libm` | no | `no_std` math and encoding 7 (elements) support |
//! | `parallel` | no | parallel structural validation in `octant-data` |
//!
//! With default features disabled the crate is `#![no_std]` and allocation-free.
//! Encodings 1 through 6 evaluate without `libm` (Kepler uses the portable
//! `octant-series` sine/cosine kernel and a small internal math fallback);
//! encoding 7 (elements) requires `std` or the `libm` feature and otherwise
//! returns [`EvalError::UnsupportedEncoding`].
//!
//! # `unsafe`
//!
//! This crate is `#![forbid(unsafe_code)]`. The only `unsafe` code in the
//! evaluation path lives behind the safe functions of `octant-series` in the
//! audited `sincos/x86.rs` file.

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
// Numerical loops in the evaluators mirror the SPICE/Fortran indexing and are
// deliberately written with explicit indices.
#![allow(
    clippy::assign_op_pattern,
    clippy::field_reassign_with_default,
    clippy::if_same_then_else,
    clippy::manual_div_ceil,
    clippy::manual_memcpy,
    clippy::needless_range_loop,
    clippy::neg_cmp_op_on_partial_ord,
    clippy::question_mark
)]

#[cfg(all(not(feature = "std"), feature = "libm"))]
const _: fn(f64) -> (f64, f64) = octant_series::sin_cos;

mod ephemeris;
mod error;
mod evaluate;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
mod file;
mod math;
mod workspace;

pub use ephemeris::{
    Center, Ephemeris, PathEdge, PathStep, Query, QueryEt, SSB, SegmentInfo, Segments, Target,
};
pub use error::EvalError;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub use file::{FILE_ENV, FILE_NAME, File, JPL_FILE_ENV};
pub use workspace::Workspace;

/// State in km and km/s returned by the `*_km` methods.
pub type KmState = octant_core::State<octant_core::Cartesian>;
/// State in AU and AU/day returned by the `*_au` methods.
pub type AuState = octant_core::State<octant_core::Cartesian>;
