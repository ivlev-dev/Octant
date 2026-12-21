//! ELP/MPP02 lunar theory: geocentric positions and analytical velocities.
//!
//! The crate evaluates the official ELP/MPP02 semi-analytical lunar theory of
//! Chapront & Francou (2003, A&A 404, 735; IMCCE/SYRTE files, December 2002)
//! from a universal v5 `.octant` container (`format_version = 5`,
//! `term_schema = 8`, `OCTBANK4` `bank_version = 4`, `arg_set = 2`). Two
//! calibration variants are supported, selected by `param_set` and reported by
//! [`Elpmpp02::variant`]:
//!
//! * [`Variant::Llr`] (`param_set = 2`) — constants fitted to LLR observations
//!   1970–2001 (recommended, the "new analytical ELP");
//! * [`Variant::De405`] (`param_set = 3`) — constants fitted to DE405 over
//!   1950–2060 plus the Table 6 secular corrections for long-range DE406
//!   agreement.
//!
//! # Units, frame and time
//!
//! * Time is [`JulianDate<Tdb>`](octant_core::JulianDate) (TDB); the internal
//!   variable is `t = (JD - 2451545)/36525` Julian centuries
//!   (`time_unit = 2`).
//! * [`LunarState`] is geocentric spherical in the inertial mean ecliptic and
//!   equinox of **J2000**: longitude/latitude in arcseconds, distance in km,
//!   rates per day. Longitude is normalised to `[0, 1_296_000)` arcseconds.
//! * [`LunarCartesianState`] is the same frame in km and km/day.
//! * There is no light-time, aberration or nutation.
//!
//! # Formula
//!
//! The container stores the main problem as 4-argument multi-argument banks
//! (calibrated amplitudes materialised by the converter, phase `Σ m·Delaunay`)
//! and the three perturbation files grouped by time power `0..=3` as
//! 13-argument banks (`A = sqrt(S²+C²)`, `B = atan2(C,S)`). Evaluation sums
//! `A * trig(B + Σ m_j arg_j(t)) * t^p`: the argument polynomials are expanded
//! once per term into degree-4 `t^k` coefficients at dataset construction (the
//! same algebra and Fortran `READFILE` accumulation order as `ELPMPP02.for`),
//! then evaluated per date in full `f64`. The evaluator adds `W1(t)` to
//! longitude, scales distance by `a405/aelp`, converts spherical to Cartesian
//! and applies the Laskar `P/Q` precession rotation to the J2000 ecliptic. The date-frame `pA + Δp·t` terms of the PDF are
//! not added separately: the Fortran builds the spherical coordinates from the
//! series plus `W1` and applies the Laskar `P/Q` rotation; `Δp` enters only
//! the `ζ` argument polynomial.
//!
//! # Validity and extrapolation
//!
//! The container publishes a conservative project window of `J2000 ± 4000`
//! Julian years (JD `990545` … `3912545`); the notice publishes no validity
//! interval. `state*` reject dates outside it with [`EvalError::OutOfRange`];
//! [`Elpmpp02::extrapolate`] returns a borrowed [`Extrapolating`] view that
//! skips the range check.
//!
//! # Data provenance
//!
//! The ELP/MPP02 coefficient files are fetched from
//! `https://polac.obspm.fr/pub/2_lunar_solutions/2_elpmpp02/` into a user
//! cache by `scripts/fetch-elpmpp02.sh` and converted by
//! `cargo xtask elpmpp02 convert`. They are **fetch-only** and not committed
//! or vendored; no explicit open licence is published for the data, so treat
//! it as IMCCE/SYRTE data under their usage conditions. The crate code is
//! MIT OR Apache-2.0.
//!
//! # `no_std`
//!
//! Outside `std`, enable `libm` and evaluate from a byte slice
//! (`from_bytes`/`from_store`); the crate emits `compile_error!` without
//! `std` or `libm` because the spherical conversion needs `sqrt`/`atan2`.

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

extern crate alloc;

#[cfg(all(not(feature = "std"), not(feature = "libm")))]
compile_error!("ELP/MPP02 evaluation without `std` requires the `libm` feature for sqrt/atan2");

#[cfg(all(feature = "parallel", not(feature = "std")))]
compile_error!("the `parallel` feature requires `std`");

#[cfg(feature = "libm")]
const _: fn(f64) -> f64 = libm::sin;

#[cfg(test)]
mod args;
mod dataset;
mod error;
mod eval;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
mod file;
mod kernel;
mod math;
mod model;
mod precession;
mod series;

pub use dataset::{
    BODY_ID, Elpmpp02, Extrapolating, FILE_ENV, FILE_NAME, FILE_NAMES, FRAME, PARALLEL_MIN_DATES,
    THEORY_ID,
};
pub use error::EvalError;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub use file::File;
pub use model::{ARG_NAMES, Calibration, Variant};

/// Geocentric lunar state in spherical coordinates (J2000 ecliptic).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LunarState {
    /// Ecliptic longitude, arcseconds, normalised to `[0, 1_296_000)`.
    pub longitude_arcsec: f64,
    /// Ecliptic latitude, arcseconds.
    pub latitude_arcsec: f64,
    /// Geocentric distance, kilometres.
    pub distance_km: f64,
    /// Longitude rate, arcseconds per day.
    pub longitude_rate_arcsec_per_day: f64,
    /// Latitude rate, arcseconds per day.
    pub latitude_rate_arcsec_per_day: f64,
    /// Radial velocity, kilometres per day.
    pub distance_rate_km_per_day: f64,
}

impl LunarState {
    /// Returns the angular position as `[longitude, latitude]` arcseconds.
    #[must_use]
    pub const fn angles_arcsec(&self) -> [f64; 2] {
        [self.longitude_arcsec, self.latitude_arcsec]
    }

    /// Returns the angular rates as `[dlambda, dbeta]` arcseconds per day.
    #[must_use]
    pub const fn angle_rates_arcsec_per_day(&self) -> [f64; 2] {
        [
            self.longitude_rate_arcsec_per_day,
            self.latitude_rate_arcsec_per_day,
        ]
    }
}

/// Geocentric lunar state in Cartesian coordinates (J2000 ecliptic).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LunarCartesianState {
    /// X, kilometres.
    pub x_km: f64,
    /// Y, kilometres.
    pub y_km: f64,
    /// Z, kilometres.
    pub z_km: f64,
    /// X velocity, kilometres per day.
    pub vx_km_per_day: f64,
    /// Y velocity, kilometres per day.
    pub vy_km_per_day: f64,
    /// Z velocity, kilometres per day.
    pub vz_km_per_day: f64,
}

impl LunarCartesianState {
    /// Returns the position as `[x, y, z]` in km.
    #[must_use]
    pub const fn position(&self) -> [f64; 3] {
        [self.x_km, self.y_km, self.z_km]
    }

    /// Returns the velocity as `[vx, vy, vz]` in km/day.
    #[must_use]
    pub const fn velocity(&self) -> [f64; 3] {
        [self.vx_km_per_day, self.vy_km_per_day, self.vz_km_per_day]
    }
}

/// Measurement hooks for benchmarks and cross-kernel tests.
///
/// This module is **not part of the stable API**; available only with the
/// `bench-kernels` feature.
#[cfg(feature = "bench-kernels")]
#[doc(hidden)]
pub mod bench {
    /// Kernel selector for the measurement hooks.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Kernel {
        /// Whatever the dispatcher picked for this dataset.
        Auto,
        /// Portable scalar kernel.
        Scalar,
        /// Portable default loop (same `KernelSet` multi-argument path).
        Lanes4,
        /// AVX2 + FMA shared kernel.
        Avx2,
    }

    impl Kernel {
        /// Every selector, whether or not this CPU supports it.
        pub const ALL: [Self; 4] = [Self::Auto, Self::Scalar, Self::Lanes4, Self::Avx2];

        /// Whether this CPU and build can run `kernel`.
        #[must_use]
        pub fn supports(self) -> bool {
            match self {
                Self::Auto | Self::Scalar | Self::Lanes4 => true,
                Self::Avx2 => crate::kernel::avx2_available(),
            }
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    #[test]
    fn state_types_are_plain_data() {
        let state = LunarState {
            longitude_arcsec: 1.0,
            latitude_arcsec: 2.0,
            distance_km: 384_400.0,
            longitude_rate_arcsec_per_day: 3.0,
            latitude_rate_arcsec_per_day: 4.0,
            distance_rate_km_per_day: 5.0,
        };
        assert_eq!(state.angles_arcsec(), [1.0, 2.0]);
        assert_eq!(state.angle_rates_arcsec_per_day(), [3.0, 4.0]);
        let cartesian = LunarCartesianState {
            x_km: 1.0,
            y_km: 2.0,
            z_km: 3.0,
            vx_km_per_day: 4.0,
            vy_km_per_day: 5.0,
            vz_km_per_day: 6.0,
        };
        assert_eq!(cartesian.position(), [1.0, 2.0, 3.0]);
        assert_eq!(cartesian.velocity(), [4.0, 5.0, 6.0]);
    }
}
