//! Core types shared by all Octant ephemeris backends.
//!
//! The crate is `no_std`, allocation-free and contains no `unsafe` code. It
//! provides:
//!
//! * [`JulianDate`] with the [`Tdb`] time scale,
//! * [`Cartesian`], [`Spherical`] and [`State`] coordinate containers,
//! * [`Frame`] identifiers,
//! * [`AU_KM`], the exact astronomical unit in kilometres,
//! * [`TimeError`].
//!
//! # Time scales
//!
//! VSOP87 is parameterised by barycentric dynamical time (TDB) expressed as a
//! Julian date. TDB and terrestrial time (TT) differ by periodic terms below
//! 2 ms, which is negligible for the accuracy of VSOP87; TT and UTC differ by
//! a time-varying number of leap seconds. This crate therefore only provides
//! the [`Tdb`] scale, and callers that start from UTC must convert explicitly
//! before constructing a [`JulianDate`].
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
pub const AU_KM: f64 = 149_597_870.7;
