//! EOP/leap-second parsers, refraction, horizontal coordinates and rise/set
//! searches for Octant.
//!
//! `octant-observer` builds on `octant-apparent`, `octant-frames` and
//! `octant-time` and is unconditionally allocation-free in its core. The
//! crate is `#![no_std]` unless the optional `std` feature is enabled;
//! `std` adds owned `EopFile`/`LeapFile` wrappers and bounded regular
//! file readers. No HTTP client or implicit data loading exists in the
//! library.
//!
//! # Contents
//!
//! * [`eop`] — strict allocation-free parsers for IERS/USNO `finals2000A`,
//!   IERS EOP 20 C04 (0h UTC in this MVP), `leap-seconds.list` and
//!   `tai-utc.dat`, plus optional owned `std` wrappers.
//! * [`Weather`], [`Refraction`] and [`refco`] — validated surface weather
//!   and the ERFA `eraRefco` refraction model (`A tan Z + B tan³ Z`).
//! * [`observe`] / [`ObservedPlace`] — CIRS→ITRS→local ENU transformation
//!   for an [`octant_apparent::ApparentPlace`], with optional refraction,
//!   azimuth/altitude, observed hour angle/declination/right ascension and
//!   equation of the origins. `ApparentPlace` already includes topocentric
//!   aberration; `observe` never applies aberration again.
//! * [`find_rise_set`] / [`find_meridional_transits`] — bracketing plus
//!   Brent refinement over a caller-supplied altitude/hour-angle closure,
//!   with polar classifications and typed errors.
//!
//! # MVP limits
//!
//! * EOP tables are sampled at 0h UTC; C04 rows with `HH == 12` are rejected
//!   ([`EopError::UnsupportedSampling`]).
//! * `finals2000A` predictions are rejected by default
//!   ([`PredictionPolicy::Reject`]).
//! * The standard refraction model is used only for true altitudes above
//!   3° with nonzero pressure. The design's `RefractionDomain` condition is
//!   surfaced as [`octant_apparent::ObserverError::OutOfRange`] because the
//!   shared error enum has no dedicated variant in this tree.
//! * `value` is not interpreted as a URL or path; the library performs no
//!   network access and reads no environment variables for data URLs.
//!
//! # `no_std`
//!
//! With default features the crate is `#![no_std]` and allocation-free. The
//! `std` feature adds only the file wrappers and reading helpers; the parser
//! and computation APIs remain independent of `std`.
//!
//! # Features
//!
//! * `std` — owned `EopFile`/`LeapFile` and bounded file reading.
//! * `iau2000a` — propagates `octant-apparent/iau2000a` for IAU 2006/2000A
//!   golden checks.
//!
//! # ERFA attribution
//!
//! The refraction and observed-place formulas are derived from ERFA v2.0.1
//! (BSD-3-Clause), Copyright (C) 2013-2023 NumFOCUS Foundation; see
//! `LICENSE-ERFA` in the crate root.
//!
//! # Example
//!
//! ```
//! use octant_observer::Weather;
//!
//! let standard = Weather::standard_optical();
//! assert!(standard.pressure_hpa > 0.0);
//! assert!(Weather::new(f64::NAN, 10.0, 0.5, 0.55).is_err());
//! ```

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(test)]
extern crate std;

mod error;
mod horizontal;
mod math;
mod refraction;
mod rise_set;
mod weather;

pub mod eop;

#[cfg(feature = "std")]
pub use eop::{EopFile, LeapFile};
pub use eop::{
    EopMeta, EopParseOptions, ParsedEop, ParsedLeap, PredictionPolicy, parse_c04_into,
    parse_finals2000a_into, parse_leap_dat_into, parse_leap_seconds_into,
};
pub use error::{EopError, RiseSetError};
pub use horizontal::{ObservedPlace, observe};
pub use refraction::{Refraction, refco};
pub use rise_set::{
    RiseSet, RiseSetKind, RiseSetOptions, TransitSet, find_meridional_transits, find_rise_set,
};
pub use weather::Weather;
