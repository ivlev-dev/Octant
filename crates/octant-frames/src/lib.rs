//! Reference-frame rotations, precession-nutation models and WGS84 for Octant.
//!
//! `octant-frames` provides `no_std`, allocation-free transformations between
//! the celestial and terrestrial reference systems used in the MVP:
//!
//! * [`Mat3`], [`Rot3`] and [`Transform`] carry row-major rotation matrices and
//!   analytic derivatives with respect to TT days;
//! * frame markers ([`Icrs`]/[`Gcrs`], [`EquatorJ2000`], [`EclipticJ2000`],
//!   [`EquatorOfDate`], [`TrueEquatorOfDate`], [`Cirs`], [`Tirs`], [`Itrs`])
//!   make rotation directions explicit at the type level;
//! * [`obl06`], [`pfw06`], [`fw2m`], [`nut00b`] and [`pnm`] implement IAU
//!   2006 (P03) precession with IAU 2000B nutation; with the `iau2000a`
//!   feature [`nut00a`], [`nut06a`] and [`PnModel::Iau2006_2000A`] provide
//!   the IAU 2006/2000A nutation model;
//! * [`era00`], [`gmst06`], [`gast06`], [`s06`], [`c2ixys`], [`gcrs_to_cirs`],
//!   [`pom00`], [`gcrs_to_itrs`] and [`itrs_to_gcrs`] implement Earth rotation
//!   and the CIO-based celestial-to-terrestrial chain;
//! * [`geodetic_to_itrs`] and [`itrs_to_geodetic`] convert WGS84 geodetic
//!   coordinates, and [`observer_gcrs`] returns a topocentric observer in GCRS.
//!
//! # Units
//!
//! All angles are radians. `Rot3` rates are radians (or matrix units) per TT
//! day; [`Transform::apply_state_per_second`] accepts velocities in units per
//! second. Matrix rotations do not change origins: a `Transform<Icrs, Itrs>`
//! applies to a geocentric vector. WGS84 heights and Cartesian coordinates are
//! in metres.
//!
//! # Models and MVP limits
//!
//! The default model is [`PnModel::Iau2006_2000B`]: IAU 2006 P03 precession
//! (`eraPfw06`) combined with IAU 2000B nutation (`eraNut00b`). This is not
//! ERFA `eraPnm00b` (which uses IAU 2000 precession). [`PnModel::Iau2006_2000A`]
//! combines P03 precession with IAU 2006/2000A nutation (`eraNut06a`) and
//! matches ERFA `eraPnm06a`; it requires the `iau2000a` feature, and without
//! that feature every function using it returns [`FrameError::ModelUnavailable`]
//! (the 2000A tables in `tables_2000a.rs` are not compiled).
//!
//! Polar motion and the CIO locator derivative are zero in the MVP rates, as
//! specified in the design; `Qdot` and the exact Earth rotation rate are
//! included. Precession-nutation and frame matrices use analytic derivatives
//! of the P03 and IAU 2000B polynomials/series.
//!
//! # ERFA attribution
//!
//! Formulas and generated tables are derived from ERFA v2.0.1
//! (BSD-3-Clause), Copyright (C) 2013-2023 NumFOCUS Foundation; see
//! `LICENSE-ERFA` in the crate root. The tables in `tables.rs` and, with the
//! `iau2000a` feature, `tables_2000a.rs` are generated from the vendored ERFA
//! sources by `cargo xtask erfa gen` and are not edited by hand.
//!
//! # `no_std`, allocation and `unsafe`
//!
//! The crate is unconditionally `#![no_std]`, does not use `alloc`, and is
//! `#![forbid(unsafe_code)]`. Deterministic sine, cosine, square root and
//! arctangent are taken from the doc-hidden `octant_time::__math` module so
//! that `octant-frames` has no platform `libm`/`std` dependency.
//!
//! # Example
//!
//! ```
//! use octant_frames::{PnModel, icrs_to_equator_j2000};
//!
//! let transform = icrs_to_equator_j2000();
//! assert!(transform.matrix().is_orthonormal(1e-15));
//! let _ = PnModel::default();
//! ```

#![no_std]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod ciel;
mod consts;
mod error;
mod frame;
mod fund_args;
mod fw;
mod geodetic;
mod mat;
mod math_bridge;
mod nutation;
mod observer;
mod rot;
mod s06;
mod sidereal;
mod tables;
#[cfg(feature = "iau2000a")]
mod tables_2000a;
mod terrestrial;

pub use ciel::{
    c2ixys, ecliptic_j2000_to_equator_j2000, ecliptic_j2000_to_icrs,
    equator_j2000_to_ecliptic_j2000, equator_j2000_to_icrs, gcrs_to_cirs, icrs_to_ecliptic_j2000,
    icrs_to_equator_j2000, icrs_to_equator_of_date, icrs_to_true_equator_of_date,
};
pub use error::FrameError;
pub use frame::{
    Cirs, EclipticJ2000, EquatorJ2000, EquatorOfDate, Gcrs, Icrs, Itrs, PnModel, ReferenceFrame,
    Tirs, Transform, TrueEquatorOfDate,
};
pub use fund_args::{fad03, fae03, faf03, fal03, falp03, faom03, fapa03, fave03};
pub use fw::{
    EPS0_J2000, Fw06, frame_bias, fw2m, obl06, obl06_rate_per_day, pfw06, pnm, precession_bias,
};
pub use geodetic::{GeodeticWgs84, ItrsMeters, geodetic_to_itrs, itrs_to_geodetic};
pub use mat::Mat3;
pub use nutation::{Nutation, nut00b};
#[cfg(feature = "iau2000a")]
pub use nutation::{nut00a, nut06a};
pub use observer::{ObserverGcrs, observer_gcrs};
pub use octant_time::EarthOrientation;
pub use rot::Rot3;
pub use s06::s06;
pub use sidereal::{eors, era00, gast06, gmst06};
pub use terrestrial::{gcrs_to_itrs, itrs_to_gcrs, pom00, sp00};
