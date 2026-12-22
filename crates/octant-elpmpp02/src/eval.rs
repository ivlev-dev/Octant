//! Numerical core: multi-argument sums, frame rotation and state assembly.
//!
//! # Series semantics
//!
//! Every section is a multi-argument bank
//!
//! ```text
//! sum_i A_i * trig(B_i + sum_j m_ij * arg_j(t)) * t^p
//! ```
//!
//! with `trig = sin` (`kind = 2`) or `cos` (`kind = 3`, main distance),
//! `p = alpha` and the thirteen fundamental arguments of [`crate::model`].
//!
//! Longitude and latitude are in arcseconds, distance in kilometres; the
//! distance sum is scaled by `a405/aelp` exactly as in `ELPMPP02.for`.

use crate::dataset::Elpmpp02;
use crate::kernel::KernelKind;
use crate::model::{A_405, A_ELP, ARCSEC_PER_RAD, Model};
use crate::precession::Precession;
use octant_series::KernelSet;

/// Value and first derivative of one spherical component.
///
/// The derivative is with respect to Julian centuries.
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

/// Everything a state evaluation needs from the dataset, resolved once.
#[derive(Clone, Copy)]
pub(crate) struct Evaluation<'a, 'd> {
    /// The validated dataset.
    pub(crate) dataset: &'a Elpmpp02<'d>,
    /// Which kernel to run.
    pub(crate) kind: KernelKind,
    /// The resolved `sin`/`cos` kernel.
    pub(crate) kernel: KernelSet,
}

/// `t^p` and `d/dt t^p` for `p = 0..=3`.
#[inline]
fn powers(t: f64) -> [(f64, f64); 4] {
    let t2 = t * t;
    [(1.0, 0.0), (t, 1.0), (t2, 2.0 * t), (t2 * t, 3.0 * t2)]
}

/// Mean longitude `W1(t)` and its derivative, radians and radians/century.
#[inline]
fn mean_longitude(model: &Model, t: f64) -> (f64, f64) {
    let [c0, c1, c2, c3, c4] = model.w1_poly;
    let value = c0 + t * (c1 + t * (c2 + t * (c3 + t * c4)));
    let rate = c1 + t * (2.0 * c2 + t * (3.0 * c3 + t * 4.0 * c4));
    (value, rate)
}

/// Evaluates all series at one date and returns date-frame spherical sums.
fn spherical(evaluation: &Evaluation<'_, '_>, t: f64) -> [Component; 3] {
    let Evaluation {
        dataset,
        kind,
        kernel,
    } = *evaluation;
    let _ = kind;
    let powers = powers(t);
    let mut components = [Component::default(); 3];

    for series in dataset.series_internal() {
        let (sum, rate) = crate::kernel::accumulate(series, dataset.polynomials(series), t, kernel);
        let (power, power_rate) = powers[usize::from(series.t_power)];
        components[usize::from(series.coordinate) - 1]
            .add(sum * power, rate * power + sum * power_rate);
    }

    components
}

/// Assembles the J2000 Cartesian state for one date.
pub(crate) fn state_at_century(evaluation: &Evaluation<'_, '_>, t: f64) -> CenturyState {
    let model = evaluation.dataset.model();
    let components = spherical(evaluation, t);
    assemble(model, components, t)
}

/// Turns the three date-frame spherical sums into the J2000 Cartesian state.
fn assemble(model: &Model, components: [Component; 3], t: f64) -> CenturyState {
    let (w1, w1_rate) = mean_longitude(model, t);
    let longitude = components[0].value / ARCSEC_PER_RAD + w1;
    let longitude_rate = components[0].rate / ARCSEC_PER_RAD + w1_rate;
    let latitude = components[1].value / ARCSEC_PER_RAD;
    let latitude_rate = components[1].rate / ARCSEC_PER_RAD;
    let scale = A_405 / A_ELP;
    let distance = components[2].value * scale;
    let distance_rate = components[2].rate * scale;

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
    let per_day = 1.0 / crate::model::DAYS_PER_JULIAN_CENTURY;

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
    let per_day = 1.0 / crate::model::DAYS_PER_JULIAN_CENTURY;
    crate::LunarCartesianState {
        x_km: state.position[0],
        y_km: state.position[1],
        z_km: state.position[2],
        vx_km_per_day: state.velocity[0] * per_day,
        vy_km_per_day: state.velocity[1] * per_day,
        vz_km_per_day: state.velocity[2] * per_day,
    }
}
