//! Core types shared by all Octant ephemeris backends.
//!
//! `octant-core` defines the vocabulary every other Octant crate speaks:
//! checked time values, coordinate containers, reference-frame identifiers and
//! the exact astronomical-unit constant. It is the smallest crate in the
//! workspace and has no dependencies.
//!
//! # Purpose and model
//!
//! An ephemeris evaluation produces a position (and optionally a velocity) at
//! an epoch. The crate models that with three layers:
//!
//! * time — [`JulianDate<S>`] tags a Julian date with a time scale through the
//!   zero-sized [`Scale`] marker. Only [`Tdb`] (barycentric dynamical time) is
//!   provided, because that is the argument of VSOP87, ELP2000-82B and the
//!   planetary theories shipped by Octant.
//! * space — [`Cartesian`] stores `(x, y, z)` in astronomical units and
//!   [`Spherical`] stores `(longitude, latitude, radius)` in radians and au.
//!   Both expose plain public fields and convert to `[f64; 3]`; no hidden
//!   normalisation or rounding is performed.
//! * state — [`State<C>`] pairs a position and a velocity of the same
//!   coordinate type. Units of the velocity are whatever the producer uses
//!   (Octant theories use au/day and radians/day).
//!
//! [`Frame`] names the reference frame a triple belongs to, and [`AU_KM`]
//! carries the exact IAU 2012 astronomical unit for converting between the
//! kilometre-based lunar theory and the au-based theories.
//!
//! # Units and invariants
//!
//! | Quantity | Unit |
//! |---|---|
//! | [`Cartesian`] coordinates | astronomical unit (au) |
//! | [`Spherical::longitude`], [`Spherical::latitude`] | radian |
//! | [`Spherical::radius`] | astronomical unit (au) |
//! | [`JulianDate`] | Julian date (days since 4713 BC) |
//! | [`AU_KM`] | kilometre per au (`149 597 870.7`) |
//!
//! Construction of [`JulianDate`] through [`JulianDate::from_jd`] rejects
//! `NaN` and infinities. Coordinate containers deliberately do not validate
//! their fields: they are plain value types, and a theory crate that produces a
//! non-finite value is responsible for reporting it. [`Spherical::normalized_longitude`]
//! is the only operation that rewrites a component; it reduces a finite
//! longitude to `[0, 2π)` and leaves `NaN` as `NaN`.
//!
//! # Time scales
//!
//! VSOP87 is parameterised by barycentric dynamical time (TDB) expressed as a
//! Julian date. TDB and terrestrial time (TT) differ by periodic terms with an
//! amplitude of about 1.7 ms, which is negligible for the accuracy of VSOP87;
//! TT and UTC differ by a time-varying number of leap seconds. This crate
//! therefore only provides the [`Tdb`] scale, and callers that start from UTC
//! must convert explicitly before constructing a [`JulianDate`].
//!
//! # Errors
//!
//! The only fallible operation here is [`JulianDate::from_jd`], which returns
//! [`TimeError::NonFinite`] for `NaN` and infinities. [`TimeError`] is
//! `#[non_exhaustive]` and implements [`core::error::Error`] without `std`.
//!
//! # `no_std`, allocation and `unsafe`
//!
//! The crate is unconditionally `#![no_std]`, allocation-free and
//! `#![forbid(unsafe_code)]`. It has no Cargo features. All public types are
//! `Copy` and cheap to pass by value; [`JulianDate<Tdb>`] has the same size as
//! an `f64`.
//!
//! # Example
//!
//! ```
//! use octant_core::{Cartesian, JulianDate, State, Tdb, JD_J2000};
//!
//! let jd = JulianDate::<Tdb>::from_jd(JD_J2000).expect("finite JD");
//! let position = Cartesian::new(1.0, 2.0, 3.0);
//! let state = State::new(position, Cartesian::new(0.0, 0.0, 0.0));
//! assert_eq!(state.position_array(), [1.0, 2.0, 3.0]);
//! assert_eq!(jd.julian_millennia(), 0.0);
//! ```
//!
//! Converting a spherical position and normalising its longitude:
//!
//! ```
//! use octant_core::Spherical;
//!
//! let position = Spherical::new(-core::f64::consts::FRAC_PI_2, 0.0, 1.0);
//! assert!((position.normalized_longitude() - 1.5 * core::f64::consts::PI).abs() < 1e-15);
//! assert_eq!(position.to_array(), [-core::f64::consts::FRAC_PI_2, 0.0, 1.0]);
//! ```
//!
//! # Related documentation
//!
//! * [docs/architecture.md](../../../docs/architecture.md) — crate graph, time
//!   scale decisions and the shared type model;
//! * [docs/system.md](../../../docs/system.md) — how coordinate frames and
//!   mixed systems are combined by the facade crate;
//! * [docs/container.md](../../../docs/container.md) — the on-disk identifiers
//!   returned by [`Frame::id`].

#![no_std]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(test)]
extern crate std;

mod coords;
mod error;
mod frame;
mod time;

pub use coords::{Cartesian, Spherical, State};
pub use error::TimeError;
pub use frame::Frame;
pub use time::{DAYS_PER_JULIAN_MILLENNIUM, JD_J2000, JulianDate, Scale, Tdb};

/// Kilometres in one astronomical unit.
///
/// The IAU 2012 resolution defines 1 au as exactly `149 597 870 700 m`, so the
/// value is exact in decimal and needs no accuracy qualifier. It converts the
/// kilometre-based lunar theory (ELP2000-82B) into the au-based frames of the
/// planetary theories without a rounded constant in the caller.
///
/// # Example
///
/// ```
/// use octant_core::AU_KM;
///
/// assert_eq!(AU_KM, 149_597_870.7);
/// assert_eq!(AU_KM * 1_000.0, 149_597_870_700.0);
/// ```
pub const AU_KM: f64 = 149_597_870.7;
