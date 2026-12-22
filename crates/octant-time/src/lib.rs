//! Two-part epochs, time scales, calendar conversion and Earth orientation.
//!
//! `octant-time` is the time foundation for the Octant ephemeris workspace.
//! It is unconditionally `#![no_std]`, allocation-free and
//! `#![forbid(unsafe_code)]`, with no external dependencies other than
//! `octant-core`. Deterministic `sin`/`cos`/`sqrt`/`atan2` implementations
//! avoid platform `libm` so numerical results are reproducible.
//!
//! # Time scales
//!
//! [`Epoch<S>`] tags a two-part epoch (`day: i64` since MJD 51544 plus
//! `sec: f64` in `[0, 86400)`, or `[0, 86401)` on a UTC leap day) with one of
//! the sealed scale markers [`Tai`], [`Tt`], [`Tdb`], [`Tcg`], [`Tcb`],
//! [`Utc`] or [`Ut1`]. The crate keeps its own sealed [`TimeScale`] trait so
//! that the single-`f64` [`octant_core::JulianDate`] contract is untouched;
//! only an explicit bridge exists for `Epoch<Tdb>`.
//!
//! Conversion graph:
//!
//! ```text
//! TAI <-> TT <-> TDB <-> TCB
//!  |      |
//!  |      +-> TCG
//!  +<-> UTC <-> UT1 (always via TAI and an EopTable)
//! ```
//!
//! * TAI ↔ TT is the exact 32.184 s offset.
//! * TT ↔ TDB uses the full 787-term Fairhead–Bretagnon series plus the JPL
//!   planetary-mass correction (`tdb_minus_tt_geocentric`).
//! * TCG/TCB use the IAU 2000 rate constants `L_G`, `L_B` and the 1977
//!   reference epoch.
//! * UTC ↔ TAI requires an explicit [`LeapTable`] (the built-in
//!   [`LeapTable::iers`] covers 1960–2017).
//! * UT1 ↔ TAI interpolates `UT1 - TAI` from an explicit [`EopTable`] and
//!   never interpolates across a leap second.
//!
//! # Calendar and ISO 8601
//!
//! [`Calendar::Julian`] and [`Calendar::Gregorian`] are selected explicitly;
//! no automatic reform is applied. Astronomical year numbering is used
//! (`year 0 = 1 BCE`), and dates are supported from `-4799` to `9999`.
//! [`parse_iso8601`] parses the extended `YYYY-MM-DDTHH:MM:SS[.frac][Z]`
//! form; [`Epoch::<Utc>::parse_utc_iso8601`] and
//! [`Epoch::<Utc>::format_utc_iso8601`] validate leap seconds against a
//! table. Formatting writes into a caller-provided byte buffer.
//!
//! # Errors
//!
//! All fallible operations return [`TimeError`], a `#[non_exhaustive]` enum
//! implementing [`core::error::Error`].
//!
//! # Example
//!
//! ```
//! use octant_time::{Epoch, LeapTable, Tdb, Tt};
//!
//! let tt = Epoch::<Tt>::from_jd_parts(2_451_545.0, 0.0).expect("J2000 TT");
//! let tdb: Epoch<Tdb> = tt.to_tdb();
//! assert!((tdb.difference(tt.to_tdb()).expect("finite").to_seconds()).abs() == 0.0);
//!
//! let leap = LeapTable::iers();
//! let utc = Epoch::<octant_time::Utc>::parse_utc_iso8601(
//!     "2016-12-31T23:59:60.5Z",
//!     &leap,
//! )
//! .expect("leap second");
//! assert_eq!(utc.to_tai(&leap).expect("TAI").seconds_of_day(), 36.5);
//! ```
//!
//! # ERFA attribution
//!
//! Time-scale formulas and generated tables are derived from ERFA v2.0.1
//! (BSD-3-Clause), Copyright (C) 2013-2023 NumFOCUS Foundation; see
//! `LICENSE-ERFA` in the crate root. The generated `tables.rs` file is
//! produced by `cargo xtask erfa gen` and must not be edited by hand.
//!
//! # `no_std` and features
//!
//! The crate has no Cargo features and never links `std` or `libm`. The only
//! dependency is `octant-core` with default features disabled.
//!
//! # Related documentation
//!
//! * `docs/design/time-frames.md` — architectural specification for
//!   `octant-time` and `octant-frames`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(test)]
extern crate std;

mod calendar;
mod eop;
mod epoch;
mod error;
mod leap;
mod math;
mod scale;
mod tables;
mod tdb;

pub use calendar::{
    Calendar, CivilDate, CivilDateTime, GREGORIAN_REFORM_MJD, MAX_DAY, MAX_YEAR, MIN_DAY, MIN_YEAR,
    days_in_month, format_iso8601, is_leap_year, mjd_to_ymd, parse_iso8601, ymd_to_mjd,
};
pub use eop::{EarthOrientation, Eop, EopSample, EopTable};
pub use epoch::{Epoch, TimeDelta};
pub use error::TimeError;
pub use leap::{LeapEntry, LeapTable};
pub use scale::{Tai, Tcb, Tcg, Tdb, TimeScale, Tt, UniformScale, Ut1, Utc};
pub use tdb::{ELB, ELG, TDB0, TTMTAI, tdb_minus_tt_geocentric};

/// Radians per arcsecond (`180 / (pi * 3600)`), from ERFA `erfam.h` `DAS2R`.
pub const DAS2R: f64 = 4.848_136_811_095_36e-6;

/// Two pi in radians, from ERFA `erfam.h` `D2PI`.
pub const D2PI: f64 = core::f64::consts::TAU;

/// Deterministic mathematics facade for `octant-frames`.
///
/// This module is hidden and not part of the stable public API. It exposes
/// the same pure-`no_std` kernels used internally by `octant-time` so that
/// downstream Octant crates do not duplicate or replace them.
#[doc(hidden)]
pub mod __math {
    /// Sine of `x` (radians).
    #[must_use]
    pub fn sin(x: f64) -> f64 {
        crate::math::sin(x)
    }

    /// Cosine of `x` (radians).
    #[must_use]
    pub fn cos(x: f64) -> f64 {
        crate::math::cos(x)
    }

    /// Sine and cosine of `x` (radians).
    ///
    /// Finite inputs always produce finite results via Payne–Hanek
    /// reduction for large magnitudes; non-finite inputs return `NaN`.
    #[must_use]
    pub fn sin_cos(x: f64) -> (f64, f64) {
        crate::math::sin_cos(x)
    }

    /// Square root.
    #[must_use]
    pub fn sqrt(x: f64) -> f64 {
        crate::math::sqrt(x)
    }

    /// Two-argument arctangent in `(-pi, pi]`.
    #[must_use]
    pub fn atan2(y: f64, x: f64) -> f64 {
        crate::math::atan2(y, x)
    }

    /// One-argument arctangent in `(-pi/2, pi/2)`.
    #[must_use]
    pub fn atan(x: f64) -> f64 {
        crate::math::atan(x)
    }

    /// Exact IEEE-754 floating-point remainder with the sign of `x`.
    #[must_use]
    pub fn fmod(x: f64, y: f64) -> f64 {
        crate::math::fmod(x, y)
    }

    /// Floor toward negative infinity.
    #[must_use]
    pub fn floor(x: f64) -> f64 {
        crate::math::floor(x)
    }
}
