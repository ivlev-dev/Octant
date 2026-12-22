//! Star catalog astrometry types for Octant.
//!
//! `octant-stars` is a thin, unconditionally `#![no_std]` crate that defines
//! the validated catalog entry [`Star`] (ICRS/BCRS position, proper motion,
//! parallax, radial velocity and TDB reference epoch), the epoch helper
//! [`CatalogEpoch`], and [`StarError`].
//!
//! It deliberately contains no catalog parser, container format or loader in
//! the MVP: those are a later phase (see `docs/design/apparent-observer.md`
//! §6). The crate depends only on `octant-time` and uses the deterministic
//! `fmod` from `octant_time::__math`.
//!
//! # Units
//!
//! * Right ascension and declination: radians (`RA` is normalized to
//!   `[0, 2π)`).
//! * Proper motions: radians per Julian year; the RA component is
//!   `μ_α* = cos(dec) · dα/dt`.
//! * Parallax: arcseconds.
//! * Radial velocity: kilometres per second, positive receding.
//! * Reference epoch: [`octant_time::Epoch<octant_time::Tdb>`].
//!
//! # Example
//!
//! ```
//! use octant_stars::Star;
//!
//! let star = Star::from_julian_year_tdb(
//!     1.234, 0.789, 1.0e-5, -2.0e-5, 0.01, 10.0, 2000.0,
//! )
//! .expect("valid star");
//! assert!((star.dec_rad() - 0.789).abs() == 0.0);
//! ```

#![no_std]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod error;
mod star;

pub use error::StarError;
pub use star::{
    CatalogEpoch, DAYS_PER_JULIAN_YEAR, J2000_JULIAN_YEAR, Star, epoch_from_julian_year,
};
