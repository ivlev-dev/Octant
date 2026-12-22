//! Astrometry, light time, aberration, light deflection and apparent places.
//!
//! `octant-apparent` is unconditionally `#![no_std]`, allocation-free and
//! `#![forbid(unsafe_code)]`. It depends only on `octant-core`,
//! `octant-time`, `octant-frames` and `octant-stars`; ephemeris states are
//! passed through plain structures and closures, so there is no dependency on
//! SPK/JPL/planetary/lunar crates.
//!
//! # What is implemented
//!
//! * Ephemeris-independent states [`BarycentricState`], [`GeometricState`]
//!   and [`EarthSunState`] (BCRS/ICRS axes, AU and AU/day TDB).
//! * [`Site`] and [`ObserverState`] built from TAI/UTC, an explicit
//!   `LeapTable`, an explicit `EopTable`, an `octant_frames::PnModel` and an Earth/Sun
//!   ephemeris adapter.
//! * ERFA v2.0.1 ports of [`ab`] (`eraAb`), [`ld`]/[`ldsun`]
//!   (`eraLd`/`eraLdsun`), [`pmpx`], [`pmsafe`], [`starpm`], [`starpv`] and
//!   [`pvstar`].
//! * Light-time iteration for bodies with bounded iterations and a typed
//!   non-convergence error; [`apparent_body`], [`apparent_body_geometric`]
//!   and [`geometric_body`]/[`astrometric_body`] stages.
//! * Apparent-place chain for stars [`apparent_star`]/`StarExt::apparent`
//!   (`eraAtciq`-style `pmpx` + `ldsun` + `ab` + `Q`) and the validated
//!   [`Star`] type re-exported from `octant-stars`.
//!
//! # MVP limits
//!
//! * Planetary light deflectors, second-order relativistic terms and the
//!   topocentric `TDB - TT` term are not implemented. `TDB - TT` uses the
//!   geocentric model from `octant-time`.
//! * The 3D-exact star propagation branch is reserved:
//!   [`StarApparentOptions::exact_space_motion`] returns
//!   [`ApparentError::UnsupportedOption`]. The `pmpx`/`pmsafe` chain is
//!   ERFA-compatible; near the celestial poles the RA coordinate rate
//!   `dα/dt` is never formed (`μ_α*`/3D tangent vector is used instead).
//! * Horizontal coordinates, refraction and rise/set belong to the separate
//!   `octant-observer` crate; [`ApparentPlace`] already includes diurnal
//!   aberration so downstream code must not apply aberration again.
//!
//! # Features
//!
//! * `iau2000a` propagates `octant-frames/iau2000a`, enabling
//!   `PnModel::Iau2006_2000A` (off by default).
//!
//! # ERFA attribution
//!
//! Formulas are derived from ERFA v2.0.1 (BSD-3-Clause), Copyright (C)
//! 2013-2023 NumFOCUS Foundation; see `LICENSE-ERFA` in the crate root.
//!
//! # Example
//!
//! ```
//! use octant_apparent::{BarycentricState, C_AU_PER_DAY};
//!
//! let state = BarycentricState::from_km([1.0e8, 0.0, 0.0], [0.0, 29.78, 0.0])
//!     .expect("valid state");
//! assert!((state.position_au[0] - 1.0e8 / 149_597_870.7).abs() < 1e-12);
//! let _ = C_AU_PER_DAY;
//! ```

#![no_std]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(test)]
extern crate std;

mod error;
mod light;
mod observer;
mod relativity;
mod star;
mod state;
mod step;

pub use error::{ApparentError, ObserverError};
pub use light::{DEFAULT_LIGHT_TIME_MAX_ITER, DEFAULT_LIGHT_TIME_TOL_DAYS, LightTimeOptions};
pub use observer::{ObserverState, Site};
pub use octant_stars::{CatalogEpoch, Star, StarError};
pub use relativity::{ERFA_SRS_AU, ab, ld, ldsun};
pub use star::{
    PropagatedStar, ProperMotionResult, StarApparentOptions, StarExt, StarPropagationOptions,
    StarPv, StarWarnings, apparent_star, apparent_star_with_options, astrometric_star, pmpx,
    pmsafe, propagate_star, pvstar, starpm, starpv,
};
pub use state::{
    AU_M, BarycentricState, C_AU_PER_DAY, EarthSunState, GeometricState, SECONDS_PER_DAY,
};
pub use step::{
    ApparentBodyOptions, ApparentPlace, AstrometricPlace, BarycentricEphemeris, Deflection,
    GeometricEphemeris, GeometricPlace, apparent_body, apparent_body_geometric, astrometric_body,
    geometric_body,
};
