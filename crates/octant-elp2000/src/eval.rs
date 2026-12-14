//! The numerical core: spherical sums, frame rotation, and state assembly.
//!
//! # Series semantics
//!
//! Every section is a sum of terms
//!
//! ```text
//! sum_i A_eff(i) * trig(B_i + sum_j m_ij * arg_j(t)) * t^p
//! ```
//!
//! with `trig = sin` (`kind = 2`) or `cos` (`kind = 3`), `p = alpha` and
//! `A_eff = A + cal.b + sum_k partials_k * Delta_k` for the calibrated main
//! problem. Longitude and latitude are in arcseconds, distance in kilometres;
//! the distance sum is scaled by `A0/A_TH` exactly as in the reference Fortran.
//!
//! # Derivatives
//!
//! Differentiating the term with respect to the Julian century `t` gives
//!
//! ```text
//! d/dt [A t^p trig(y)] = A (p t^(p-1) trig(y) + t^p trig'(y) y')
//! ```
//!
//! so each series accumulates the value sum and the sum of
//! `A_eff * y' * trig'(y)` once, and the `t^p` factor (and its derivative) is
//! applied per series afterwards.
//!
//! # Frame
//!
//! The series produce spherical coordinates referred to the mean ecliptic and
//! equinox *of date*; the notice's `P/Q` rotation maps them to the mean
//! dynamical ecliptic and inertial equinox of J2000.

use crate::args::Args;
use crate::dataset::Elp82b;
use crate::kernel::KernelKind;
use crate::model::{A_0, A_TH, ARCSEC_PER_RAD, DAYS_PER_JULIAN_CENTURY, W1_POLY};
use crate::precession::Precession;
use octant_series::KernelSet;

/// Value and first derivative of one spherical component.
///
/// The derivative is with respect to Julian centuries. `value` is arcseconds for
/// longitude/latitude and kilometres for the distance.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Component {
    pub(crate) value: f64,
    pub(crate) rate: f64,
}

impl Component {
    #[inline]
    fn add(&mut self, value: f64, rate: f64) {
        self.value += value;
        self.rate += rate;
    }
}

/// J2000 Cartesian position and velocity in century time units.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CenturyState {
    /// J2000 Cartesian position, km.
    pub(crate) position: [f64; 3],
    /// J2000 Cartesian velocity, km per Julian century.
    pub(crate) velocity: [f64; 3],
}

/// Whether the derived linear-phase cache is used for the perturbation series.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PhaseMode {
    /// Use the cache when the dataset built one.
    Auto,
    /// Always evaluate the container's multipliers.
    #[cfg_attr(not(feature = "bench-kernels"), allow(dead_code))]
    Direct,
}

/// Everything a state evaluation needs from the dataset, resolved once.
///
/// Grouping the dataset and the kernel choice keeps [`spherical`] and
/// [`state_at_century`] readable (and below the argument-count lint) while the
/// date-dependent inputs (`args`, `t`) stay explicit.
#[derive(Clone, Copy)]
pub(crate) struct Evaluation<'a, 'd> {
    /// The validated dataset.
    pub(crate) dataset: &'a Elp82b<'d>,
    /// Whether the derived linear-phase cache is used.
    pub(crate) phase_mode: PhaseMode,
    /// Which loop shape to run.
    pub(crate) kind: KernelKind,
    /// The resolved `sin`/`cos` kernel (256-bit AVX2 on supported x86-64).
    pub(crate) kernel: KernelSet,
}

/// `t^p` and `d/dt t^p` for `p = 0..=2`.
#[inline]
fn powers(t: f64) -> [(f64, f64); 3] {
    [(1.0, 0.0), (t, 1.0), (t * t, 2.0 * t)]
}

/// Mean longitude `W1(t)` and its derivative, radians and radians/century.
#[inline]
fn mean_longitude(t: f64) -> (f64, f64) {
    let [c0, c1, c2, c3, c4] = W1_POLY;
    (
        c0 + t * (c1 + t * (c2 + t * (c3 + t * c4))),
        c1 + t * (2.0 * c2 + t * (3.0 * c3 + t * 4.0 * c4)),
    )
}

/// Evaluates all series at one date and returns the date-frame spherical sums.
fn spherical(evaluation: &Evaluation<'_, '_>, args: &Args, t: f64) -> [Component; 3] {
    let Evaluation {
        dataset,
        phase_mode,
        kind,
        kernel,
    } = *evaluation;
    let series = dataset.views();
    let amplitudes = dataset.amplitude_columns();
    let linear = dataset.linear();
    let powers = powers(t);
    let mut components = [Component::default(); 3];
    let use_linear = linear.is_some() && phase_mode == PhaseMode::Auto;

    for (section, view) in series.iter().enumerate() {
        if use_linear && linear.is_some_and(|cache| cache.covers(section)) {
            continue;
        }
        let (argument_values, argument_rates) = args.for_max_power(view.arg_max_power);
        let (sum, rate) = crate::kernel::accumulate(
            view,
            &amplitudes[section],
            argument_values,
            argument_rates,
            kind,
            kernel,
        );
        let (power, power_rate) = powers[usize::from(view.t_power)];
        components[usize::from(view.coordinate) - 1]
            .add(sum * power, rate * power + sum * power_rate);
    }

    if use_linear {
        if let Some(cache) = linear {
            for view in &cache.series {
                let (sum, rate) = crate::kernel::accumulate_linear(view, t, kind, kernel);
                let (power, power_rate) = powers[usize::from(view.t_power)];
                components[view.coordinate].add(sum * power, rate * power + sum * power_rate);
            }
        }
    }

    components
}

/// Assembles the J2000 Cartesian state for one date.
pub(crate) fn state_at_century(evaluation: &Evaluation<'_, '_>, t: f64) -> CenturyState {
    let args = Args::new(t);
    let components = spherical(evaluation, &args, t);
    assemble(components, t)
}

/// Turns the three date-frame spherical sums into the J2000 Cartesian state.
fn assemble(components: [Component; 3], t: f64) -> CenturyState {
    let (w1, w1_rate) = mean_longitude(t);
    let longitude = components[0].value / ARCSEC_PER_RAD + w1;
    let longitude_rate = components[0].rate / ARCSEC_PER_RAD + w1_rate;
    let latitude = components[1].value / ARCSEC_PER_RAD;
    let latitude_rate = components[1].rate / ARCSEC_PER_RAD;
    let scale = A_0 / A_TH;
    let distance = components[2].value * scale;
    let distance_rate = components[2].rate * scale;

    // Date-frame spherical -> date-frame Cartesian, with the analytic derivative.
    let (sin_lambda, cos_lambda) = crate::math::sincos(longitude);
    let (sin_beta, cos_beta) = crate::math::sincos(latitude);
    let cos_beta_cos_lambda = cos_beta * cos_lambda;
    let cos_beta_sin_lambda = cos_beta * sin_lambda;

    let position = [
        distance * cos_beta_cos_lambda,
        distance * cos_beta_sin_lambda,
        distance * sin_beta,
    ];
    let velocity = [
        distance_rate * cos_beta_cos_lambda
            - distance * sin_beta * latitude_rate * cos_lambda
            - distance * cos_beta_sin_lambda * longitude_rate,
        distance_rate * cos_beta_sin_lambda - distance * sin_beta * latitude_rate * sin_lambda
            + distance * cos_beta_cos_lambda * longitude_rate,
        distance_rate * sin_beta + distance * cos_beta * latitude_rate,
    ];

    let precession = Precession::new(t);
    CenturyState {
        position: precession.apply(position),
        velocity: precession.apply_rate(position, velocity),
    }
}

/// Converts a J2000 Cartesian state (km, km/century) to the spherical state.
pub(crate) fn spherical_from_cartesian(state: &CenturyState) -> crate::LunarState {
    let [x, y, z] = state.position;
    let [vx, vy, vz] = state.velocity;
    let per_day = 1.0 / DAYS_PER_JULIAN_CENTURY;

    let rho2 = x * x + y * y;
    let rho = crate::math::sqrt(rho2);
    let radius = crate::math::sqrt(rho2 + z * z);

    let mut longitude = crate::math::atan2(y, x);
    if longitude < 0.0 {
        longitude += core::f64::consts::TAU;
    }
    let latitude = crate::math::atan2(z, rho);

    let radius_rate = (x * vx + y * vy + z * vz) / radius;
    let longitude_rate = if rho2 > 0.0 {
        (x * vy - y * vx) / rho2
    } else {
        0.0
    };
    let latitude_rate = if rho > 0.0 {
        (vz - z * radius_rate / radius) / rho
    } else {
        0.0
    };

    crate::LunarState {
        longitude_arcsec: longitude * ARCSEC_PER_RAD,
        latitude_arcsec: latitude * ARCSEC_PER_RAD,
        distance_km: radius,
        longitude_rate_arcsec_per_day: longitude_rate * ARCSEC_PER_RAD * per_day,
        latitude_rate_arcsec_per_day: latitude_rate * ARCSEC_PER_RAD * per_day,
        distance_rate_km_per_day: radius_rate * per_day,
    }
}

/// Converts a J2000 Cartesian state (km, km/century) to km and km/day.
pub(crate) fn cartesian_from_century(state: &CenturyState) -> crate::LunarCartesianState {
    let per_day = 1.0 / DAYS_PER_JULIAN_CENTURY;
    crate::LunarCartesianState {
        x_km: state.position[0],
        y_km: state.position[1],
        z_km: state.position[2],
        vx_km_per_day: state.velocity[0] * per_day,
        vy_km_per_day: state.velocity[1] * per_day,
        vz_km_per_day: state.velocity[2] * per_day,
    }
}
