//! ELP2000-82B lunar theory: geocentric positions and analytical velocities.
//!
//! The crate evaluates the official ELP2000-82B series (36 files, 37 872 terms)
//! from a schema-6 revision-2 `elp82b.octant` container and reproduces the
//! reference Fortran (`ELP82B_1`/`ELP82B_2`, BDL MCJCGF.9601). It is `no_std`
//! compatible and performs no allocations while evaluating a state.
//!
//! # Units, frame and time
//!
//! * Time is a [`JulianDate<Tdb>`](octant_core::JulianDate); the internal variable
//!   is `t = (JD - 2451545)/36525` Julian centuries.
//! * [`LunarState`] is geocentric spherical in the mean dynamical ecliptic and
//!   inertial equinox of **J2000**: longitude and latitude in arcseconds,
//!   distance in kilometres, rates per day.
//! * [`LunarCartesianState`] is the same frame and epoch in km and km/day.
//! * There is no light-time, aberration or nutation: ELP82B itself ends at the
//!   J2000 ecliptic frame. Comparing with ICRS/DE440 needs an extra frame bias
//!   outside this crate.
//!
//! # Validity and extrapolation
//!
//! [`Elp82b::state`] and [`Elp82b::state_cartesian`] return
//! [`EvalError::OutOfRange`] outside the interval stored in the container
//! (`J2000 +/- 4000` Julian years for the official data). There is no clamping.
//! [`Elp82b::extrapolate`] returns a view whose methods evaluate outside the
//! interval on purpose.
//!
//! # Batch evaluation
//!
//! [`Elp82b::state_batch`] writes into a caller-provided slice and allocates
//! nothing; every date is validated before anything is written. With the
//! `parallel` feature and at least [`PARALLEL_MIN_DATES`] dates it spreads the
//! work over a rayon pool.
//!
//! # Calibration
//!
//! The main problem (ELP1–3) stores the published amplitude `A` plus five
//! partial derivatives with respect to the DE200/LE200 parameter deviations
//! `DELNU, DELNP, DELG, DELE, DELEP`; the evaluator forms
//! `A_eff = A + cal.b + sum(partials * Delta)`. The partial-derivative order
//! matches notice Table G (`B2 = dA/dDELG`, `B3 = dA/dDELE`,
//! `B4 = dA/dDELEP`), and the ELP3 distance term `-2A/3 * DELNU` is already
//! folded into the stored partial. Calibration is the difference between a
//! usable Moon and a sub-arcsecond error, so the crate pins the official
//! effective amplitudes in tests.
//!
//! # Kernels
//!
//! Series evaluation is the hot path, so the crate ships four implementations:
//!
//! * AVX2 + FMA, four terms at a time, with a vectorised `sin_cos`
//!   (x86-64 with `avx2` and `fma`);
//! * portable four-term lanes — the compiler vectorises the arithmetic
//!   (SSE2/SSE4.1 on x86-64, NEON on aarch64) but not the transcendental; this
//!   is the `no_std`, non-x86 and `force-scalar` path;
//! * a portable scalar loop, used as the correctness reference in tests;
//! * the platform `sin`/`cos` reference kernel (or `libm` outside `std`), for
//!   datasets whose stored coefficients and validity window can produce an
//!   argument beyond [`octant_series::LIMIT`].
//!
//! At load time [`Elp82b::from_bytes`] builds a conservative bound over the
//! stored coefficients and selects the kernel from the largest argument the
//! validity window can produce: `Reference` when the bound is `NaN` or exceeds
//! `LIMIT`, otherwise AVX2 when available, or portable four-term lanes with
//! `force-scalar` / no SIMD. The shipped container stays well below `LIMIT` and
//! selects AVX2. [`Elp82b::extrapolate`] can move `t` outside the stored
//! validity window, so evaluation re-checks the bound per state and switches to
//! `Reference` at run time before the polynomial reduction saturates.
//!
//! The container already stores the perturbation series (93 % of the terms,
//! whose phases are linear in `t`) as `S*sin(phi0 + phi1*t) + C*cos(phi0 +
//! phi1*t)`, so the hot loop performs no `i16` multiplier work for them.
//! Main-problem terms keep the degree-4 argument polynomials and the calibrated
//! amplitudes.
//!
//! # Features
//!
//! | feature | default | effect |
//! |---|---|---|
//! | `std` | yes | `std` support; required by `mmap`, `simd` and `parallel` |
//! | `mmap` | yes | memory-mapped file loading |
//! | `copy-fallback` | no | read the file into memory instead of mapping it |
//! | `simd` | yes | compile the AVX2 kernel and dispatch at run time |
//! | `force-scalar` | no | never select the intrinsic kernel |
//! | `parallel` | no | evaluate `state_batch` dates on a rayon pool |
//! | `libm` | no | `sin`/`cos`/`atan2` for `no_std` builds |
//! | `bench-kernels` | no | cross-kernel measurement hooks (not stable) |
//!
//! `force-scalar` only changes run-time selection, so the SIMD code stays
//! compiled and linted while CI exercises the portable path.
//!
//! # `no_std`
//!
//! Outside `std`, enable `libm` and evaluate from a byte slice:
//!
//! ```toml
//! octant-elp2000 = { version = "0.1", default-features = false, features = ["libm"] }
//! ```
//!
//! The dataset allocates its decoded section table, the calibrated main-problem
//! amplitudes and (on a foreign-endian host) a decoded copy of the linear
//! planes once at construction, so a `no_std` target needs an allocator;
//! evaluation itself is allocation-free.
//!
//! # `unsafe`
//!
//! The crate is `forbid(unsafe_code)`: the `sin`/`cos` kernels and their SIMD
//! dispatch live in [`octant_series`], and this crate keeps only the ELP-specific
//! term loop. The workspace allowlist is three files with five
//! `#[allow(unsafe_code)]` attributes, all outside the theory crates:
//! `octant-data/src/mmap.rs` (1, memory mapping),
//! `octant-data/src/container.rs` (3, checked zero-copy
//! `F64Array`/`I16Array`/`U32Array::as_slice` helpers) and
//! `octant-series/src/sincos/x86.rs` (1, AVX2/SSE4.1 intrinsics, only reachable
//! through `is_x86_feature_detected!`).
//!
//! # Numerical reproducibility
//!
//! The `.octant` data and its conversion are bit-for-bit reproducible
//! (`cargo xtask elp82b check`). Evaluation is **not** required to be
//! bit-identical across platforms or kernels: kernels use fused multiply-add
//! where available, different summation orders, and their own `sin`/`cos`
//! polynomials (1 ULP of unity for every kernel). Tests therefore compare with
//! tolerances; the measured spread between any two kernels is below
//! `2e-9` km on the shipped data.
//!
//! # Data provenance and licence
//!
//! The data under `data/elp82b/` is the ELP2000-82B lunar theory of
//! Chapront-Touzé & Chapront, distributed by IMCCE. It is **not** relicensed by
//! this crate; see `NOTICE` and `docs/elp2000.md`. The code is MIT OR
//! Apache-2.0.
//!
//! # Example
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(all(feature = "mmap"))]
//! # {
//! use octant_core::JulianDate;
//! use octant_elp2000::File;
//!
//! let file = File::open_from_env()?;
//! let moon = file.dataset()?;
//! let state = moon.state_cartesian(JulianDate::J2000)?;
//! println!("X = {:.1} km", state.x_km);
//! # let _ = state;
//! # }
//! # Ok(())
//! # }
//! ```

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

extern crate alloc;

#[cfg(all(not(feature = "std"), not(feature = "libm")))]
compile_error!("ELP2000-82B evaluation without `std` requires the `libm` feature for sqrt/atan2");

#[cfg(all(feature = "parallel", not(feature = "std")))]
compile_error!("the `parallel` feature requires `std`");

// Keep the optional dependency referenced in feature combinations where the
// `libm` branch is compiled out.
#[cfg(feature = "libm")]
const _: fn(f64) -> f64 = libm::sin;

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
    BODY_ID, Elp82b, Extrapolating, FILE_ENV, FILE_NAME, FRAME, PARALLEL_MIN_DATES, THEORY_ID,
};
pub use error::EvalError;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub use file::File;
pub use series::SeriesAudit;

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
/// This module is **not part of the stable API**: it exists so the workspace
/// benchmarks can compare kernels inside one process, and it is only available
/// with the `bench-kernels` feature. It may change in any release.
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
        /// Portable four-term lanes.
        Lanes4,
        /// AVX2 + FMA, four terms per vector.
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
