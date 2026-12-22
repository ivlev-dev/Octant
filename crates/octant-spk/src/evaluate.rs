//! Numerical bank evaluators for encodings 1 through 7.

use octant_core::JD_J2000;
#[cfg(feature = "std")]
use octant_data::NUMERIC_FLAG_STORED_VELOCITY;
use octant_data::ids::NumericEncoding;
use octant_data::{
    ChebTableRecord, F64Array, NUMERIC_FLAG_LAGRANGE, NUMERIC_FLAG_LAGRANGE18,
    NUMERIC_FLAG_NORMALIZED_KM, NUMERIC_FLAG_UNIFORM_GRID, NumericBank, StatePlanes,
};
#[cfg(feature = "std")]
use octant_series::sincos::chebyshev::ChebKernel;
use octant_series::sincos::chebyshev::{chebyshev_eval_3comp_state, chebyshev_eval_3comp_value};

use crate::error::EvalError;
use crate::math;
use crate::workspace::Workspace;

const SECONDS_PER_DAY: f64 = 86_400.0;
const MAX_COEFFICIENTS: usize = 64;
const MAX_TABULAR_WINDOW: usize = 128;

/// Reciprocals of small positive integers used by uniform tabular kernels.
const INV_SMALL: [f64; MAX_TABULAR_WINDOW + 1] = [
    0.0,
    1.0,
    0.5,
    0.3333333333333333,
    0.25,
    0.2,
    0.16666666666666666,
    0.14285714285714285,
    0.125,
    0.1111111111111111,
    0.1,
    0.09090909090909091,
    0.08333333333333333,
    0.07692307692307693,
    0.07142857142857142,
    0.06666666666666667,
    0.0625,
    0.058823529411764705,
    0.05555555555555555,
    0.05263157894736842,
    0.05,
    0.047619047619047616,
    0.045454545454545456,
    0.043478260869565216,
    0.041666666666666664,
    0.04,
    0.038461538461538464,
    0.037037037037037035,
    0.03571428571428571,
    0.034482758620689655,
    0.03333333333333333,
    0.03225806451612903,
    0.03125,
    0.030303030303030304,
    0.029411764705882353,
    0.02857142857142857,
    0.027777777777777776,
    0.02702702702702703,
    0.02631578947368421,
    0.02564102564102564,
    0.025,
    0.024390243902439025,
    0.023809523809523808,
    0.023255813953488372,
    0.022727272727272728,
    0.022222222222222223,
    0.021739130434782608,
    0.02127659574468085,
    0.020833333333333332,
    0.02040816326530612,
    0.02,
    0.0196078431372549,
    0.019230769230769232,
    0.018867924528301886,
    0.018518518518518517,
    0.01818181818181818,
    0.017857142857142856,
    0.017543859649122806,
    0.017241379310344827,
    0.01694915254237288,
    0.016666666666666666,
    0.01639344262295082,
    0.016129032258064516,
    0.015873015873015872,
    0.015625,
    0.015384615384615385,
    0.015151515151515152,
    0.014925373134328358,
    0.014705882352941176,
    0.014492753623188406,
    0.014285714285714285,
    0.014084507042253521,
    0.013888888888888888,
    0.0136986301369863,
    0.013513513513513514,
    0.013333333333333334,
    0.013157894736842105,
    0.012987012987012988,
    0.01282051282051282,
    0.012658227848101266,
    0.0125,
    0.012345679012345678,
    0.012195121951219513,
    0.012048192771084338,
    0.011904761904761904,
    0.011764705882352941,
    0.011627906976744186,
    0.011494252873563218,
    0.011363636363636364,
    0.011235955056179775,
    0.011111111111111112,
    0.01098901098901099,
    0.010869565217391304,
    0.010752688172043012,
    0.010638297872340425,
    0.010526315789473684,
    0.010416666666666666,
    0.010309278350515464,
    0.01020408163265306,
    0.010101010101010102,
    0.01,
    0.009900990099009901,
    0.00980392156862745,
    0.009708737864077669,
    0.009615384615384616,
    0.009523809523809525,
    0.009433962264150943,
    0.009345794392523364,
    0.009259259259259259,
    0.009174311926605505,
    0.00909090909090909,
    0.009009009009009009,
    0.008928571428571428,
    0.008849557522123894,
    0.008771929824561403,
    0.008695652173913044,
    0.008620689655172414,
    0.008547008547008548,
    0.00847457627118644,
    0.008403361344537815,
    0.008333333333333333,
    0.008264462809917356,
    0.00819672131147541,
    0.008130081300813009,
    0.008064516129032258,
    0.008,
    0.007936507936507936,
    0.007874015748031496,
    0.0078125,
];

/// Internal state in km and km/s relative to the bank center.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct RawState {
    pub position: [f64; 3],
    pub velocity: [f64; 3],
}

impl RawState {
    pub(crate) const ZERO: Self = Self {
        position: [0.0; 3],
        velocity: [0.0; 3],
    };

    pub(crate) fn add(self, other: Self) -> Self {
        Self {
            position: [
                self.position[0] + other.position[0],
                self.position[1] + other.position[1],
                self.position[2] + other.position[2],
            ],
            velocity: [
                self.velocity[0] + other.velocity[0],
                self.velocity[1] + other.velocity[1],
                self.velocity[2] + other.velocity[2],
            ],
        }
    }

    pub(crate) fn sub(self, other: Self) -> Self {
        Self {
            position: [
                self.position[0] - other.position[0],
                self.position[1] - other.position[1],
                self.position[2] - other.position[2],
            ],
            velocity: [
                self.velocity[0] - other.velocity[0],
                self.velocity[1] - other.velocity[1],
                self.velocity[2] - other.velocity[2],
            ],
        }
    }
}

/// Precomputed constants of a type 17 equinoctial-elements bank.
///
/// The orbital constants, pole orientation and transform coefficients depend
/// only on the bank's element vector, not on the query epoch.
#[cfg(feature = "std")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct EquinoctialFast {
    epoch: f64,
    a: f64,
    h0: f64,
    k0: f64,
    lambda0: f64,
    p0: f64,
    q0: f64,
    dlpdt: f64,
    mldt: f64,
    nodedt: f64,
    prate: f64,
    nfac: f64,
    // Rows of the equator -> inertial transformation.
    m00: f64,
    m01: f64,
    m02: f64,
    m10: f64,
    m11: f64,
    m12: f64,
    m21: f64,
    m22: f64,
}

#[cfg(feature = "std")]
impl EquinoctialFast {
    pub(crate) fn from_bank(bank: &NumericBank<'_>) -> Option<Self> {
        if bank.encoding() != NumericEncoding::Elements {
            return None;
        }
        let elements = bank.aux_params()?;
        if elements.len() != 12 {
            return None;
        }
        let mut params = [0.0_f64; 12];
        if let Some(slice) = elements.as_slice() {
            params.copy_from_slice(slice.get(..12)?);
        } else {
            for (index, slot) in params.iter_mut().enumerate() {
                *slot = elements.get(index)?;
            }
        }
        let epoch = params[0];
        let a = params[1];
        let h0 = params[2];
        let k0 = params[3];
        let ecc = math::sqrt(h0 * h0 + k0 * k0);
        if a <= 0.0 || ecc > 0.9 {
            return None;
        }
        let lambda0 = params[4];
        let p0 = params[5];
        let q0 = params[6];
        let dlpdt = params[7];
        let mldt = params[8];
        let nodedt = params[9];
        let rapole = params[10];
        let decpol = params[11];
        let (sa, ca) = math::sin_cos(rapole);
        let (sd, cd) = math::sin_cos(decpol);
        let prate = dlpdt - nodedt;
        let nfac = 1.0 - dlpdt / mldt;
        Some(Self {
            epoch,
            a,
            h0,
            k0,
            lambda0,
            p0,
            q0,
            dlpdt,
            mldt,
            nodedt,
            prate,
            nfac,
            m00: -sa,
            m01: -ca * sd,
            m02: ca * cd,
            m10: ca,
            m11: -sa * sd,
            m12: sa * cd,
            m21: cd,
            m22: sd,
        })
    }

    #[cfg(any(feature = "std", feature = "libm"))]
    #[inline]
    pub(crate) fn eval(&self, et: f64) -> Result<RawState, EvalError> {
        let dt = et - self.epoch;
        let dlp = dt * self.dlpdt;
        let (san, can) = math::sin_cos(dlp);
        let h = self.h0 * can + self.k0 * san;
        let k = self.k0 * can - self.h0 * san;
        let node = dt * self.nodedt;
        let (sn, cn) = math::sin_cos(node);
        let p = self.p0 * cn + self.q0 * sn;
        let q = self.q0 * cn - self.p0 * sn;
        let b_denom = math::sqrt(1.0 - h * h - k * k);
        let b = 1.0 / (b_denom + 1.0);
        let di = 1.0 / (p * p + 1.0 + q * q);
        let vf = [(1.0 - p * p + q * q) * di, 2.0 * p * q * di, -2.0 * p * di];
        let vg = [2.0 * p * q * di, (p * p + 1.0 - q * q) * di, 2.0 * q * di];
        let two_pi = core::f64::consts::TAU;
        let ml = self.lambda0 + ((self.mldt * dt) % two_pi);
        let eecan = kepleq(ml, h, k);
        let (sf, cf) = math::sin_cos(eecan);
        let x1 = self.a * ((1.0 - b * h * h) * cf + (h * k * b * sf - k));
        let y1 = self.a * ((1.0 - b * k * k) * sf + (h * k * b * cf - h));
        let rb = h * sf + k * cf;
        let r = self.a * (1.0 - rb);
        let ra = self.mldt * self.a * self.a / r;
        let dx1 = ra * (-sf + h * b * rb);
        let dy1 = ra * (cf - k * b * rb);
        let dx = self.nfac * dx1 - self.prate * y1;
        let dy = self.nfac * dy1 + self.prate * x1;
        let xhold_pos = [
            x1 * vf[0] + y1 * vg[0],
            x1 * vf[1] + y1 * vg[1],
            x1 * vf[2] + y1 * vg[2],
        ];
        let temp = [-self.nodedt * xhold_pos[1], self.nodedt * xhold_pos[0], 0.0];
        let xhold_vel = [
            temp[0] + dx * vf[0] + dy * vg[0],
            temp[1] + dx * vf[1] + dy * vg[1],
            temp[2] + dx * vf[2] + dy * vg[2],
        ];
        Ok(RawState {
            position: [
                self.m00 * xhold_pos[0] + self.m01 * xhold_pos[1] + self.m02 * xhold_pos[2],
                self.m10 * xhold_pos[0] + self.m11 * xhold_pos[1] + self.m12 * xhold_pos[2],
                self.m21 * xhold_pos[1] + self.m22 * xhold_pos[2],
            ],
            velocity: [
                self.m00 * xhold_vel[0] + self.m01 * xhold_vel[1] + self.m02 * xhold_vel[2],
                self.m10 * xhold_vel[0] + self.m11 * xhold_vel[1] + self.m12 * xhold_vel[2],
                self.m21 * xhold_vel[1] + self.m22 * xhold_vel[2],
            ],
        })
    }
}

pub(crate) fn jd_from_et(et: f64) -> f64 {
    JD_J2000 + et / SECONDS_PER_DAY
}

pub(crate) fn et_from_jd(jd: f64) -> f64 {
    (jd - JD_J2000) * SECONDS_PER_DAY
}

fn out_of_range(bank: &NumericBank<'_>, et: f64) -> EvalError {
    EvalError::OutOfRange {
        target: bank.target(),
        center: bank.center(),
        start_jd: f64::NAN,
        end_jd: f64::NAN,
        jd: jd_from_et(et),
    }
}

/// Evaluates a numerical bank at `et` (TDB seconds past J2000).
pub(crate) fn eval_bank(
    bank: &NumericBank<'_>,
    et: f64,
    workspace: &mut Workspace,
) -> Result<RawState, EvalError> {
    match bank.encoding() {
        NumericEncoding::ChebUniformFixed => eval_cheb_uniform_fixed(bank, et),
        NumericEncoding::ChebTable => eval_cheb_table(bank, et, workspace),
        NumericEncoding::ChebVelocity => eval_cheb_velocity(bank, et),
        NumericEncoding::Tabular => eval_tabular(bank, et, workspace),
        NumericEncoding::Mda => eval_mda(bank, et, workspace),
        NumericEncoding::Kepler => eval_kepler(bank, et),
        NumericEncoding::Elements => eval_elements(bank, et),
        _ => Err(EvalError::UnsupportedEncoding {
            encoding: bank.encoding().id(),
        }),
    }
}

// ------------------------------------------------------------------ Chebyshev

fn clenshaw_slice(coeffs: &[f64], x: f64, derivative: bool) -> f64 {
    if coeffs.is_empty() {
        return 0.0;
    }
    let two_x = 2.0 * x;
    if derivative {
        let mut b1 = 0.0;
        let mut b2 = 0.0;
        let mut k = coeffs.len() - 1;
        while k >= 1 {
            let b0 = two_x * b1 - b2 + (k as f64) * coeffs[k];
            b2 = b1;
            b1 = b0;
            k -= 1;
        }
        b1
    } else {
        let mut b1 = 0.0;
        let mut b2 = 0.0;
        let mut k = coeffs.len() - 1;
        while k >= 1 {
            let b0 = two_x * b1 - b2 + coeffs[k];
            b2 = b1;
            b1 = b0;
            k -= 1;
        }
        x * b1 - b2 + coeffs[0]
    }
}

fn cheb_component(
    plane: &F64Array<'_>,
    component: usize,
    count: usize,
    x: f64,
    derivative: bool,
) -> Result<f64, EvalError> {
    if count == 0 {
        return Ok(0.0);
    }
    let start = component
        .checked_mul(count)
        .ok_or(EvalError::InvalidRecord)?;
    if let Some(values) = plane.as_slice() {
        if let Some(coeffs) = values.get(start..start + count) {
            return Ok(clenshaw_slice(coeffs, x, derivative));
        }
    }
    let mut coeffs = [0.0_f64; MAX_COEFFICIENTS];
    if count > MAX_COEFFICIENTS {
        return Err(EvalError::InvalidRecord);
    }
    for k in 0..count {
        coeffs[k] = plane.get(start + k).ok_or(EvalError::InvalidRecord)?;
    }
    Ok(clenshaw_slice(&coeffs[..count], x, derivative))
}

fn uniform_index(bank: &NumericBank<'_>, et: f64) -> Option<usize> {
    let n = bank.record_count();
    let step = bank.grid_step_sec();
    let init = bank.grid_init_sec();
    if n == 0 || !(step > 0.0) || !et.is_finite() {
        return None;
    }
    let end = init + n as f64 * step;
    if et < init || et > end {
        return None;
    }
    let mut index = math::floor((et - init) * bank.grid_inv_step_sec()) as i64;
    if index < 0 {
        index = 0;
    }
    if index >= n as i64 {
        index = n as i64 - 1;
    }
    while index > 0 && et < init + index as f64 * step {
        index -= 1;
    }
    while index + 1 < n as i64 && et >= init + (index + 1) as f64 * step {
        index += 1;
    }
    let start = init + index as f64 * step;
    let record_end = start + step;
    if et < start || (index + 1 < n as i64 && et >= record_end) {
        return None;
    }
    if index + 1 == n as i64 && et > record_end {
        return None;
    }
    Some(index as usize)
}

fn eval_cheb_3comp_record(
    position: &F64Array<'_>,
    velocity_plane: Option<F64Array<'_>>,
    kp: usize,
    x: f64,
    radius: f64,
    stored: bool,
) -> Result<RawState, EvalError> {
    if let Some(values) = position.as_slice() {
        if let Some(pos_coeffs) = values.get(0..3 * kp) {
            let (position_out, derivatives) = chebyshev_eval_3comp_state(pos_coeffs, kp, x);
            let velocity_out = if stored {
                let velocity = velocity_plane.ok_or(EvalError::InvalidRecord)?;
                let values = velocity.as_slice().ok_or(EvalError::InvalidRecord)?;
                let vel_coeffs = values.get(0..3 * kp).ok_or(EvalError::InvalidRecord)?;
                chebyshev_eval_3comp_value(vel_coeffs, kp, x)
            } else {
                [
                    derivatives[0] / radius,
                    derivatives[1] / radius,
                    derivatives[2] / radius,
                ]
            };
            return Ok(RawState {
                position: position_out,
                velocity: velocity_out,
            });
        }
    }
    let mut state = RawState::ZERO;
    for component in 0..3 {
        state.position[component] = cheb_component(position, component, kp, x, false)?;
        if stored {
            let velocity = velocity_plane.ok_or(EvalError::InvalidRecord)?;
            state.velocity[component] = cheb_component(&velocity, component, kp, x, false)?;
        } else {
            state.velocity[component] = cheb_component(position, component, kp, x, true)? / radius;
        }
    }
    Ok(state)
}

fn eval_cheb_uniform_fixed(bank: &NumericBank<'_>, et: f64) -> Result<RawState, EvalError> {
    let Some(index) = uniform_index(bank, et) else {
        return Err(out_of_range(bank, et));
    };
    let record = bank
        .uniform_record(index)
        .ok_or_else(|| out_of_range(bank, et))?;
    let kp = record.position_coefficients();
    let stored = record.has_stored_velocity();
    let mid = bank.grid_init_sec() + (index as f64 + 0.5) * bank.grid_step_sec();
    let radius = 0.5 * bank.grid_step_sec();
    let x = (et - mid) / radius;
    eval_cheb_3comp_record(&record.position(), record.velocity(), kp, x, radius, stored)
}

/// Precomputed zero-copy view of a `ChebUniformFixed` bank.
///
/// The coefficient block of record 0 is turned into one contiguous `f64` slice
/// covering every record, so the hot path avoids rebuilding `NumericBank` and
/// `F64Array` views for every evaluation. Only available with `std`; the
/// generic evaluator remains the fallback when the payload is not a native
/// aligned `f64` slice.
#[cfg(feature = "std")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChebFast<'a> {
    coeffs: &'a [f64],
    pos_coeffs: usize,
    stored: bool,
    stride_f64: usize,
    init_sec: f64,
    step_sec: f64,
    inv_step_sec: f64,
    inv_radius: f64,
    records: usize,
    kernel: ChebKernel,
}

#[cfg(feature = "std")]
impl<'a> ChebFast<'a> {
    pub(crate) fn from_bank(bank: &NumericBank<'a>) -> Option<Self> {
        if bank.encoding() != NumericEncoding::ChebUniformFixed {
            return None;
        }
        let records = bank.record_count();
        let pos_coeffs = usize::from(bank.pos_coeffs());
        let stored = bank.has_flag(NUMERIC_FLAG_STORED_VELOCITY);
        let stride_bytes = bank.record_stride() as usize;
        if records == 0
            || pos_coeffs == 0
            || pos_coeffs > MAX_COEFFICIENTS
            || stride_bytes == 0
            || stride_bytes % 8 != 0
        {
            return None;
        }
        let stride_f64 = stride_bytes / 8;
        let payload_f64 = 3 * pos_coeffs * if stored { 2 } else { 1 };
        if stride_f64 < payload_f64 {
            return None;
        }
        let step = bank.grid_step_sec();
        let inv_step = bank.grid_inv_step_sec();
        if !(step > 0.0) || !(inv_step > 0.0) {
            return None;
        }
        let record0 = bank.uniform_record(0)?;
        let base_slice = record0.position().as_slice()?;
        let bank_bytes = bank.bank_bytes();
        let offset = (base_slice.as_ptr() as usize).checked_sub(bank_bytes.as_ptr() as usize)?;
        let tail = bank_bytes.get(offset..)?;
        let coeffs = F64Array::new(tail).as_slice()?;
        let need = (records - 1)
            .checked_mul(stride_f64)?
            .checked_add(payload_f64)?;
        if coeffs.len() < need {
            return None;
        }
        Some(Self {
            coeffs,
            pos_coeffs,
            stored,
            stride_f64,
            init_sec: bank.grid_init_sec(),
            step_sec: step,
            inv_step_sec: inv_step,
            inv_radius: 1.0 / (0.5 * step),
            records,
            kernel: ChebKernel::select(),
        })
    }

    #[inline(always)]
    pub(crate) fn uniform_index(&self, et: f64) -> Option<usize> {
        if !et.is_finite() {
            return None;
        }
        let n = self.records;
        let init = self.init_sec;
        let step = self.step_sec;
        let end = init + n as f64 * step;
        if et < init || et > end {
            return None;
        }
        let ratio = (et - init) * self.inv_step_sec;
        let mut index = ratio as i64;
        if index < 0 {
            index = 0;
        }
        if index >= n as i64 {
            index = n as i64 - 1;
        }
        let mut start = init + index as f64 * step;
        if et < start {
            if index > 0 {
                index -= 1;
                start = init + index as f64 * step;
            }
            if et < start {
                return self.uniform_index_slow(et);
            }
        } else if index + 1 < n as i64 && et >= start + step {
            index += 1;
            start = init + index as f64 * step;
            if et >= start + step && index + 1 < n as i64 {
                return self.uniform_index_slow(et);
            }
        }
        let record_end = start + step;
        if et < start || (index + 1 < n as i64 && et >= record_end) {
            return self.uniform_index_slow(et);
        }
        if index + 1 == n as i64 && et > record_end {
            return None;
        }
        Some(index as usize)
    }

    /// Boundary fallback using direct division, only reached if the reciprocal
    /// grid step rounds a record index by more than one.
    #[cold]
    fn uniform_index_slow(&self, et: f64) -> Option<usize> {
        let n = self.records;
        let init = self.init_sec;
        let step = self.step_sec;
        let mut index = ((et - init) / step).floor() as i64;
        if index < 0 {
            index = 0;
        }
        if index >= n as i64 {
            index = n as i64 - 1;
        }
        let start = init + index as f64 * step;
        if et < start {
            if index == 0 {
                return None;
            }
            index -= 1;
        } else if index + 1 < n as i64 && et >= start + step {
            index += 1;
        }
        let start = init + index as f64 * step;
        let record_end = start + step;
        if et < start || (index + 1 < n as i64 && et >= record_end) {
            return None;
        }
        if index + 1 == n as i64 && et > record_end {
            return None;
        }
        Some(index as usize)
    }

    #[inline(always)]
    fn record_start(&self, index: usize) -> usize {
        index * self.stride_f64
    }

    #[inline]
    pub(crate) fn coverage_sec(&self) -> (f64, f64) {
        (
            self.init_sec,
            self.init_sec + self.records as f64 * self.step_sec,
        )
    }

    #[inline(always)]
    fn x_for(&self, et: f64, index: usize) -> f64 {
        let mid = self.init_sec + (index as f64 + 0.5) * self.step_sec;
        (et - mid) * self.inv_radius
    }

    #[inline]
    pub(crate) fn eval(&self, et: f64) -> Result<RawState, EvalError> {
        let index = self.uniform_index(et).ok_or(EvalError::OutOfRange {
            target: 0,
            center: 0,
            start_jd: f64::NAN,
            end_jd: f64::NAN,
            jd: jd_from_et(et),
        })?;
        let start = self.record_start(index);
        let kp = self.pos_coeffs;
        let payload = 3 * kp;
        let pos_slice = self
            .coeffs
            .get(start..start + payload)
            .ok_or(EvalError::InvalidRecord)?;
        let x = self.x_for(et, index);
        let (position, derivatives) = self.kernel.eval_3comp_state(pos_slice, kp, x);
        let velocity = if self.stored {
            let vel_slice = self
                .coeffs
                .get(start + payload..start + 2 * payload)
                .ok_or(EvalError::InvalidRecord)?;
            self.kernel.eval_3comp_value(vel_slice, kp, x)
        } else {
            let inv = self.inv_radius;
            [
                derivatives[0] * inv,
                derivatives[1] * inv,
                derivatives[2] * inv,
            ]
        };
        Ok(RawState { position, velocity })
    }

    #[inline]
    pub(crate) fn eval_4(&self, ets: &[f64; 4]) -> Option<[RawState; 4]> {
        let mut indices = [0_usize; 4];
        let mut x = [0.0_f64; 4];
        for lane in 0..4 {
            let index = self.uniform_index(ets[lane])?;
            indices[lane] = index;
            x[lane] = self.x_for(ets[lane], index);
        }
        let kp = self.pos_coeffs;
        let payload = 3 * kp;
        let mut out = [RawState::ZERO; 4];
        let same_record =
            indices[0] == indices[1] && indices[0] == indices[2] && indices[0] == indices[3];
        if same_record {
            let start = self.record_start(indices[0]);
            let pos_slice = self.coeffs.get(start..start + payload)?;
            let (positions, derivatives) = self.kernel.eval_4dates_3comp_state(pos_slice, kp, x);
            let velocities = if self.stored {
                let vel_slice = self.coeffs.get(start + payload..start + 2 * payload)?;
                Some(self.kernel.eval_4dates_3comp_value(vel_slice, kp, x))
            } else {
                None
            };
            let inv = self.inv_radius;
            for component in 0..3 {
                for lane in 0..4 {
                    out[lane].position[component] = positions[component][lane];
                    out[lane].velocity[component] = match &velocities {
                        Some(velocities) => velocities[component][lane],
                        None => derivatives[component][lane] * inv,
                    };
                }
            }
        } else {
            let mut polys: [[&[f64]; 4]; 3] = [[&[]; 4]; 3];
            for component in 0..3 {
                for lane in 0..4 {
                    let start = self.record_start(indices[lane]) + component * kp;
                    polys[component][lane] = self.coeffs.get(start..start + kp)?;
                }
            }
            let (positions, derivatives) = self.kernel.eval_4queries_3comp_state(polys, kp, x);
            let velocities = if self.stored {
                let mut vel_polys: [[&[f64]; 4]; 3] = [[&[]; 4]; 3];
                for component in 0..3 {
                    for lane in 0..4 {
                        let start = self.record_start(indices[lane]) + payload + component * kp;
                        vel_polys[component][lane] = self.coeffs.get(start..start + kp)?;
                    }
                }
                Some(self.kernel.eval_4queries_3comp_value(vel_polys, kp, x))
            } else {
                None
            };
            let inv = self.inv_radius;
            for component in 0..3 {
                for lane in 0..4 {
                    out[lane].position[component] = positions[component][lane];
                    out[lane].velocity[component] = match &velocities {
                        Some(velocities) => velocities[component][lane],
                        None => derivatives[component][lane] * inv,
                    };
                }
            }
        }
        Some(out)
    }
}

#[inline]
fn clenshaw_3comp_value(coeffs: &[f64], count: usize, x: f64) -> [f64; 3] {
    if count == 0 {
        return [0.0; 3];
    }
    let two_x = 2.0 * x;
    let mut b0 = [0.0_f64; 3];
    let mut b1 = [0.0_f64; 3];
    let mut b2 = [0.0_f64; 3];
    let mut k = count - 1;
    while k >= 1 {
        for c in 0..3 {
            b0[c] = two_x * b1[c] - b2[c] + coeffs[c * count + k];
            b2[c] = b1[c];
            b1[c] = b0[c];
        }
        k -= 1;
    }
    let mut out = [0.0_f64; 3];
    for c in 0..3 {
        out[c] = x * b1[c] - b2[c] + coeffs[c * count];
    }
    out
}

#[inline]
fn clenshaw_3comp_state(coeffs: &[f64], count: usize, x: f64) -> ([f64; 3], [f64; 3]) {
    if count == 0 {
        return ([0.0; 3], [0.0; 3]);
    }
    let two_x = 2.0 * x;
    let mut b1 = [0.0_f64; 3];
    let mut b2 = [0.0_f64; 3];
    let mut d1 = [0.0_f64; 3];
    let mut d2 = [0.0_f64; 3];
    let mut k = count - 1;
    while k >= 1 {
        let kf = k as f64;
        for c in 0..3 {
            let coeff = coeffs[c * count + k];
            let b0 = two_x * b1[c] - b2[c] + coeff;
            b2[c] = b1[c];
            b1[c] = b0;
            let d0 = two_x * d1[c] - d2[c] + kf * coeff;
            d2[c] = d1[c];
            d1[c] = d0;
        }
        k -= 1;
    }
    let mut values = [0.0_f64; 3];
    for c in 0..3 {
        values[c] = x * b1[c] - b2[c] + coeffs[c * count];
    }
    (values, d1)
}

fn eval_cheb_table(
    bank: &NumericBank<'_>,
    et: f64,
    workspace: &mut Workspace,
) -> Result<RawState, EvalError> {
    if !et.is_finite() || bank.record_count() == 0 {
        return Err(out_of_range(bank, et));
    }
    let pointer = bank.bank_bytes().as_ptr() as usize;
    let mut cached_record = None;
    if let Some(cache) = workspace.cheb_table {
        if cache.bank_ptr == pointer && cache.index < bank.record_count() {
            if let Some(record) = bank.table_record(cache.index) {
                let start = record.start_seconds();
                let end = record.end_seconds();
                if start <= et && et <= end {
                    let first = if cache.index == 0 {
                        true
                    } else {
                        bank.table_record(cache.index - 1)
                            .is_some_and(|previous| previous.end_seconds() < et)
                    };
                    if first {
                        cached_record = Some(record);
                    }
                }
            }
        }
    }
    let record = if let Some(record) = cached_record {
        record
    } else {
        let (record, index) =
            find_table_record_with_index(bank, et).ok_or_else(|| out_of_range(bank, et))?;
        workspace.cheb_table = Some(crate::workspace::ChebTableCache {
            bank_ptr: pointer,
            index,
        });
        record
    };
    let count = record.position_coefficients();
    let radius = record.radius_sec();
    let x = (et - record.midpoint_sec()) / radius;
    let position = record.position();
    let mut state = RawState::ZERO;
    if let Some(velocity_plane) = record.velocity() {
        let velocity_count = record.velocity_coefficients();
        if let (Some(pos_values), Some(vel_values)) =
            (position.as_slice(), velocity_plane.as_slice())
        {
            if let (Some(pos_coeffs), Some(vel_coeffs)) = (
                pos_values.get(..3 * count),
                vel_values.get(..3 * velocity_count),
            ) {
                state.position = clenshaw_3comp_value(pos_coeffs, count, x);
                state.velocity = clenshaw_3comp_value(vel_coeffs, velocity_count, x);
                return Ok(state);
            }
        }
        for component in 0..3 {
            state.position[component] = cheb_component(&position, component, count, x, false)?;
            state.velocity[component] =
                cheb_component(&velocity_plane, component, velocity_count, x, false)?;
        }
    } else {
        if let Some(pos_values) = position.as_slice() {
            if let Some(pos_coeffs) = pos_values.get(..3 * count) {
                let (values, derivatives) = clenshaw_3comp_state(pos_coeffs, count, x);
                state.position = values;
                for component in 0..3 {
                    state.velocity[component] = derivatives[component] / radius;
                }
                return Ok(state);
            }
        }
        for component in 0..3 {
            state.position[component] = cheb_component(&position, component, count, x, false)?;
            state.velocity[component] =
                cheb_component(&position, component, count, x, true)? / radius;
        }
    }
    Ok(state)
}

fn find_table_record_with_index<'a>(
    bank: &NumericBank<'a>,
    et: f64,
) -> Option<(ChebTableRecord<'a>, usize)> {
    if !et.is_finite() || bank.record_count() == 0 {
        return None;
    }
    let n = bank.record_count();
    let mut start = 0_usize;
    let mut end = n;
    if let Some(index) = bank.block_index() {
        let blocks = index.len();
        let mut low = 0_usize;
        let mut high = blocks;
        if let Some(values) = index.as_slice() {
            let values = values.get(..blocks)?;
            while low < high {
                let mid = low + (high - low) / 2;
                if values[mid] < et {
                    low = mid + 1;
                } else {
                    high = mid;
                }
            }
        } else {
            while low < high {
                let mid = low + (high - low) / 2;
                let block_end = index.get(mid)?;
                if block_end < et {
                    low = mid + 1;
                } else {
                    high = mid;
                }
            }
        }
        if low >= blocks {
            return None;
        }
        start = low * 64;
        end = ((low + 1) * 64).min(n);
    }
    let mut low = start;
    let mut high = end;
    while low < high {
        let mid = low + (high - low) / 2;
        let record = bank.table_record(mid)?;
        if record.end_seconds() < et {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    if low >= n {
        return None;
    }
    let record = bank.table_record(low)?;
    (record.start_seconds() <= et && et <= record.end_seconds()).then_some((record, low))
}

/// Exact port of SPICE CHBIGR: value and indefinite integral zero at `mid`.
fn chbigr(coeffs: &[f64], mid: f64, radius: f64, et: f64) -> Result<(f64, f64), EvalError> {
    let nterms = coeffs.len();
    if nterms == 0 || !(radius > 0.0) {
        return Err(EvalError::InvalidRecord);
    }
    let degp = nterms - 1;
    let s = (et - mid) / radius;
    let s2 = s * 2.0;
    let a2 = if nterms >= 3 {
        coeffs[0] - coeffs[2] * 0.5
    } else {
        coeffs[0]
    };
    let adegp1 = if degp >= 2 {
        coeffs[degp - 1] * 0.5 / degp as f64
    } else {
        0.0
    };
    let adegp2 = if degp >= 1 {
        coeffs[degp] * 0.5 / (degp + 1) as f64
    } else {
        0.0
    };
    let mut f = [0.0_f64; 3];
    let mut z = [0.0_f64; 3];
    let mut w = [0.0_f64; 3];
    f[0] = if degp == 0 { a2 } else { adegp2 };
    z[0] = f[0];
    let mut i = nterms;
    while i > 1 {
        let ai = if i == 2 {
            a2
        } else if i < nterms {
            (coeffs[i - 2] - coeffs[i]) * 0.5 / (i - 1) as f64
        } else {
            adegp1
        };
        f[2] = f[1];
        f[1] = f[0];
        f[0] = ai + (s2 * f[1] - f[2]);
        z[2] = z[1];
        z[1] = z[0];
        z[0] = ai - z[2];
        w[2] = w[1];
        w[1] = w[0];
        w[0] = coeffs[i - 1] + (s2 * w[1] - w[2]);
        i -= 1;
    }
    let c0 = z[1];
    let integral = radius * (c0 + s * f[0] - f[1]);
    let value = coeffs[0] + (s * w[0] - w[1]);
    Ok((value, integral))
}

fn eval_cheb_velocity(bank: &NumericBank<'_>, et: f64) -> Result<RawState, EvalError> {
    let Some(index) = uniform_index(bank, et) else {
        return Err(out_of_range(bank, et));
    };
    let record = bank
        .velocity_record(index)
        .ok_or_else(|| out_of_range(bank, et))?;
    let k = usize::from(bank.pos_coeffs());
    let per_component = k + 1;
    let normalized = bank.has_flag(NUMERIC_FLAG_NORMALIZED_KM);
    let (pos_scale, vel_scale) = if normalized {
        (1.0, 1.0)
    } else {
        (bank.dscale(), bank.dscale() / bank.tscale())
    };
    let mid = bank.grid_init_sec() + (index as f64 + 0.5) * bank.grid_step_sec();
    let radius = 0.5 * bank.grid_step_sec();
    let mut state = RawState::ZERO;
    let mut coeffs = [0.0_f64; MAX_COEFFICIENTS];
    for component in 0..3 {
        let base = component * per_component;
        for slot in 0..k {
            coeffs[slot] = record.get(base + slot).ok_or(EvalError::InvalidRecord)?;
        }
        let position_mid = record.get(base + k).ok_or(EvalError::InvalidRecord)?;
        let (velocity, integral) = chbigr(&coeffs[..k], mid, radius, et)?;
        state.velocity[component] = velocity * vel_scale;
        state.position[component] = position_mid * pos_scale + integral * vel_scale;
    }
    Ok(state)
}

/// Three-component Clenshaw recurrence for a type 20 velocity Chebyshev record.
///
/// Each component holds `k` velocity coefficients and the midpoint position;
/// the operations and their order are identical to [`chbigr`] per component,
/// but the three independent recurrences are interleaved in one loop to hide
/// the float division/recursion latency and avoid three separate passes.
#[cfg(feature = "std")]
#[inline]
fn chbigr3(
    record: &[f64],
    per_component: usize,
    s: f64,
    radius: f64,
) -> Result<([f64; 3], [f64; 3]), EvalError> {
    let k = per_component
        .checked_sub(1)
        .ok_or(EvalError::InvalidRecord)?;
    if k == 0 || record.len() < 3 * per_component || !(radius > 0.0) || k > MAX_COEFFICIENTS {
        return Err(EvalError::InvalidRecord);
    }
    let degp = k - 1;
    let s2 = s * 2.0;
    let p0 = record
        .get(..per_component)
        .ok_or(EvalError::InvalidRecord)?;
    let p1 = record
        .get(per_component..2 * per_component)
        .ok_or(EvalError::InvalidRecord)?;
    let p2 = record
        .get(2 * per_component..3 * per_component)
        .ok_or(EvalError::InvalidRecord)?;
    let planes = [p0, p1, p2];
    let mut f0 = [0.0_f64; 3];
    let mut f1 = [0.0_f64; 3];
    let mut z1 = [0.0_f64; 3];
    let mut w0 = [0.0_f64; 3];
    let mut w1 = [0.0_f64; 3];
    let mut a2 = [0.0_f64; 3];
    let mut adegp1 = [0.0_f64; 3];
    for c in 0..3 {
        let p = planes[c];
        let a2_c = if k >= 3 { p[0] - p[2] * 0.5 } else { p[0] };
        let adegp1_c = if degp >= 2 {
            p[degp - 1] * 0.5 / degp as f64
        } else {
            0.0
        };
        let adegp2_c = if degp >= 1 {
            p[degp] * 0.5 / (degp + 1) as f64
        } else {
            0.0
        };
        f0[c] = if degp == 0 { a2_c } else { adegp2_c };
        a2[c] = a2_c;
        adegp1[c] = adegp1_c;
    }
    let mut z0 = f0;
    macro_rules! step {
        ($c:expr, $ai:expr, $i:expr) => {{
            let c = $c;
            let ai = $ai;
            let nf = ai + (s2 * f0[c] - f1[c]);
            f1[c] = f0[c];
            f0[c] = nf;
            let nz = ai - z1[c];
            z1[c] = z0[c];
            z0[c] = nz;
            let nw = planes[c][$i - 1] + (s2 * w0[c] - w1[c]);
            w1[c] = w0[c];
            w0[c] = nw;
        }};
    }
    if k >= 3 {
        for c in 0..3 {
            let ai = adegp1[c];
            step!(c, ai, k);
        }
        let mut i = k - 1;
        while i >= 3 {
            let inv_scale = (i - 1) as f64;
            for c in 0..3 {
                let p = planes[c];
                let ai = (p[i - 2] - p[i]) * 0.5 / inv_scale;
                step!(c, ai, i);
            }
            i -= 1;
        }
    }
    if k >= 2 {
        for c in 0..3 {
            let ai = a2[c];
            step!(c, ai, 2);
        }
    }
    let mut value = [0.0_f64; 3];
    let mut integral = [0.0_f64; 3];
    for c in 0..3 {
        let c0 = z1[c];
        integral[c] = radius * (c0 + s * f0[c] - f1[c]);
        value[c] = planes[c][0] + (s * w0[c] - w1[c]);
    }
    Ok((value, integral))
}

/// Precomputed zero-copy view of a `ChebVelocity` bank (SPK type 20).
///
/// Converts the per-record layout into one contiguous `f64` slice and keeps
/// the grid/scaling constants so single and batch evaluations bypass the
/// generic `NumericBank` record views and stack coefficient copies.
#[cfg(feature = "std")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChebVelocityFast<'a> {
    coeffs: &'a [f64],
    k: usize,
    per_component: usize,
    stride_f64: usize,
    init_sec: f64,
    step_sec: f64,
    inv_step_sec: f64,
    radius: f64,
    records: usize,
    pos_scale: f64,
    vel_scale: f64,
}

#[cfg(feature = "std")]
impl<'a> ChebVelocityFast<'a> {
    pub(crate) fn from_bank(bank: &NumericBank<'a>) -> Option<Self> {
        if bank.encoding() != NumericEncoding::ChebVelocity {
            return None;
        }
        let k = usize::from(bank.pos_coeffs());
        let records = bank.record_count();
        let stride_bytes = bank.record_stride() as usize;
        if k == 0
            || k > MAX_COEFFICIENTS
            || records == 0
            || stride_bytes == 0
            || stride_bytes % 8 != 0
        {
            return None;
        }
        let per_component = k + 1;
        let payload = 3 * per_component;
        let stride_f64 = stride_bytes / 8;
        if stride_f64 < payload {
            return None;
        }
        let step = bank.grid_step_sec();
        let inv_step = bank.grid_inv_step_sec();
        if !(step > 0.0) || !(inv_step > 0.0) {
            return None;
        }
        let record0 = bank.velocity_record(0)?;
        let base_slice = record0.as_slice()?;
        let bank_bytes = bank.bank_bytes();
        let offset = (base_slice.as_ptr() as usize).checked_sub(bank_bytes.as_ptr() as usize)?;
        let tail = bank_bytes.get(offset..)?;
        let coeffs = F64Array::new(tail).as_slice()?;
        let need = (records - 1)
            .checked_mul(stride_f64)?
            .checked_add(payload)?;
        if coeffs.len() < need {
            return None;
        }
        let normalized = bank.has_flag(NUMERIC_FLAG_NORMALIZED_KM);
        let (pos_scale, vel_scale) = if normalized {
            (1.0, 1.0)
        } else {
            (bank.dscale(), bank.dscale() / bank.tscale())
        };
        Some(Self {
            coeffs,
            k,
            per_component,
            stride_f64,
            init_sec: bank.grid_init_sec(),
            step_sec: step,
            inv_step_sec: inv_step,
            radius: 0.5 * step,
            records,
            pos_scale,
            vel_scale,
        })
    }

    #[inline(always)]
    pub(crate) fn uniform_index(&self, et: f64) -> Option<usize> {
        if !et.is_finite() {
            return None;
        }
        let n = self.records;
        let init = self.init_sec;
        let step = self.step_sec;
        let end = init + n as f64 * step;
        if et < init || et > end {
            return None;
        }
        let ratio = (et - init) * self.inv_step_sec;
        let mut index = ratio as i64;
        if index < 0 {
            index = 0;
        }
        if index >= n as i64 {
            index = n as i64 - 1;
        }
        let mut start = init + index as f64 * step;
        if et < start {
            if index > 0 {
                index -= 1;
                start = init + index as f64 * step;
            }
            if et < start {
                return self.uniform_index_slow(et);
            }
        } else if index + 1 < n as i64 && et >= start + step {
            index += 1;
            start = init + index as f64 * step;
            if et >= start + step && index + 1 < n as i64 {
                return self.uniform_index_slow(et);
            }
        }
        let record_end = start + step;
        if et < start || (index + 1 < n as i64 && et >= record_end) {
            return self.uniform_index_slow(et);
        }
        if index + 1 == n as i64 && et > record_end {
            return None;
        }
        Some(index as usize)
    }

    #[cold]
    fn uniform_index_slow(&self, et: f64) -> Option<usize> {
        let n = self.records;
        let init = self.init_sec;
        let step = self.step_sec;
        let mut index = ((et - init) / step).floor() as i64;
        if index < 0 {
            index = 0;
        }
        if index >= n as i64 {
            index = n as i64 - 1;
        }
        let start = init + index as f64 * step;
        if et < start {
            if index == 0 {
                return None;
            }
            index -= 1;
        } else if index + 1 < n as i64 && et >= start + step {
            index += 1;
        }
        let start = init + index as f64 * step;
        let record_end = start + step;
        if et < start || (index + 1 < n as i64 && et >= record_end) {
            return None;
        }
        if index + 1 == n as i64 && et > record_end {
            return None;
        }
        Some(index as usize)
    }

    #[inline]
    pub(crate) fn coverage_sec(&self) -> (f64, f64) {
        (
            self.init_sec,
            self.init_sec + self.records as f64 * self.step_sec,
        )
    }

    #[inline]
    pub(crate) fn eval(&self, et: f64) -> Result<RawState, EvalError> {
        let index = self.uniform_index(et).ok_or(EvalError::OutOfRange {
            target: 0,
            center: 0,
            start_jd: f64::NAN,
            end_jd: f64::NAN,
            jd: jd_from_et(et),
        })?;
        let start = index * self.stride_f64;
        let record = self
            .coeffs
            .get(start..start + 3 * self.per_component)
            .ok_or(EvalError::InvalidRecord)?;
        let mid = self.init_sec + (index as f64 + 0.5) * self.step_sec;
        let s = (et - mid) / self.radius;
        let (value, integral) = chbigr3(record, self.per_component, s, self.radius)?;
        let mut out = RawState::ZERO;
        for component in 0..3 {
            let position_mid = record[component * self.per_component + self.k];
            out.velocity[component] = value[component] * self.vel_scale;
            out.position[component] =
                position_mid * self.pos_scale + integral[component] * self.vel_scale;
        }
        Ok(out)
    }

    #[inline]
    pub(crate) fn eval_4(&self, ets: &[f64; 4]) -> Option<[RawState; 4]> {
        let mut out = [RawState::ZERO; 4];
        for lane in 0..4 {
            out[lane] = self.eval(ets[lane]).ok()?;
        }
        Some(out)
    }
}

/// Compact precomputed view of any fast Chebyshev encoding.
#[cfg(feature = "std")]
#[derive(Clone, Copy, Debug)]
pub(crate) enum FastCheb<'a> {
    /// Uniform fixed-order Chebyshev bank (encoding 1).
    Uniform(ChebFast<'a>),
    /// Velocity-only Chebyshev bank (encoding 3).
    Velocity(ChebVelocityFast<'a>),
}

#[cfg(feature = "std")]
impl<'a> FastCheb<'a> {
    pub(crate) fn from_bank(bank: &NumericBank<'a>) -> Option<Self> {
        if let Some(fast) = ChebFast::from_bank(bank) {
            return Some(Self::Uniform(fast));
        }
        ChebVelocityFast::from_bank(bank).map(Self::Velocity)
    }

    #[inline]
    pub(crate) fn eval(&self, et: f64) -> Result<RawState, EvalError> {
        match self {
            Self::Uniform(fast) => fast.eval(et),
            Self::Velocity(fast) => fast.eval(et),
        }
    }

    #[inline]
    pub(crate) fn eval_4(&self, ets: &[f64; 4]) -> Option<[RawState; 4]> {
        match self {
            Self::Uniform(fast) => fast.eval_4(ets),
            Self::Velocity(fast) => fast.eval_4(ets),
        }
    }

    #[inline]
    pub(crate) fn coverage_sec(&self) -> (f64, f64) {
        match self {
            Self::Uniform(fast) => fast.coverage_sec(),
            Self::Velocity(fast) => fast.coverage_sec(),
        }
    }

    #[inline]
    pub(crate) const fn is_uniform(&self) -> bool {
        matches!(self, Self::Uniform(_))
    }
}

/// SIMD batch evaluation of four dates for one ChebUniformFixed bank.
///
/// Returns `None` when any date is out of range or the coefficient plane is
/// not aligned as `f64` (caller falls back to scalar evaluation).
#[cfg(feature = "std")]
pub(crate) fn eval_cheb_uniform_fixed_4(
    bank: &NumericBank<'_>,
    ets: &[f64; 4],
) -> Option<[RawState; 4]> {
    if bank.encoding() != NumericEncoding::ChebUniformFixed {
        return None;
    }
    let kp = usize::from(bank.pos_coeffs());
    if kp == 0 || kp > MAX_COEFFICIENTS {
        return None;
    }
    let stored = bank.has_flag(NUMERIC_FLAG_STORED_VELOCITY);
    let mut indices = [0_usize; 4];
    let mut x = [0.0_f64; 4];
    let radius = 0.5 * bank.grid_step_sec();
    for lane in 0..4 {
        let index = uniform_index(bank, ets[lane])?;
        indices[lane] = index;
        let mid = bank.grid_init_sec() + (index as f64 + 0.5) * bank.grid_step_sec();
        x[lane] = (ets[lane] - mid) / radius;
    }
    let same_record =
        indices[0] == indices[1] && indices[0] == indices[2] && indices[0] == indices[3];
    let mut out = [RawState::ZERO; 4];
    if same_record {
        let record = bank.uniform_record(indices[0])?;
        let position_values = record.position().as_slice()?;
        let velocity_values = if stored {
            Some(record.velocity()?.as_slice()?)
        } else {
            None
        };
        for component in 0..3 {
            let start = component * kp;
            let pos_slice = position_values.get(start..start + kp)?;
            let (positions, derivatives) =
                octant_series::chebyshev_eval_4dates_state(pos_slice, kp, x);
            let velocities = if let Some(velocity_values) = velocity_values {
                let vel_slice = velocity_values.get(start..start + kp)?;
                octant_series::chebyshev_eval_4dates(vel_slice, kp, x, false)
            } else {
                [
                    derivatives[0] / radius,
                    derivatives[1] / radius,
                    derivatives[2] / radius,
                    derivatives[3] / radius,
                ]
            };
            for lane in 0..4 {
                out[lane].position[component] = positions[lane];
                out[lane].velocity[component] = velocities[lane];
            }
        }
    } else {
        let mut records = [bank.uniform_record(indices[0])?; 4];
        for lane in 1..4 {
            records[lane] = bank.uniform_record(indices[lane])?;
        }
        let pos_values = [
            records[0].position().as_slice()?,
            records[1].position().as_slice()?,
            records[2].position().as_slice()?,
            records[3].position().as_slice()?,
        ];
        let vel_values = if stored {
            Some([
                records[0].velocity()?.as_slice()?,
                records[1].velocity()?.as_slice()?,
                records[2].velocity()?.as_slice()?,
                records[3].velocity()?.as_slice()?,
            ])
        } else {
            None
        };
        for component in 0..3 {
            let start = component * kp;
            let pos_slices = [
                pos_values[0].get(start..start + kp)?,
                pos_values[1].get(start..start + kp)?,
                pos_values[2].get(start..start + kp)?,
                pos_values[3].get(start..start + kp)?,
            ];
            let (positions, derivatives) =
                octant_series::chebyshev_eval_4queries_state(pos_slices, x);
            let velocities = if let Some(vel_values) = vel_values {
                let vel_slices = [
                    vel_values[0].get(start..start + kp)?,
                    vel_values[1].get(start..start + kp)?,
                    vel_values[2].get(start..start + kp)?,
                    vel_values[3].get(start..start + kp)?,
                ];
                octant_series::chebyshev_eval_4queries(vel_slices, x, false)
            } else {
                [
                    derivatives[0] / radius,
                    derivatives[1] / radius,
                    derivatives[2] / radius,
                    derivatives[3] / radius,
                ]
            };
            for lane in 0..4 {
                out[lane].position[component] = positions[lane];
                out[lane].velocity[component] = velocities[lane];
            }
        }
    }
    Some(out)
}

// -------------------------------------------------------------------- Tabular

fn tabular_bracket(
    bank: &NumericBank<'_>,
    tags: F64Array<'_>,
    et: f64,
    workspace: &mut Workspace,
) -> Result<usize, EvalError> {
    let n = bank.record_count();
    if n == 0 {
        return Err(EvalError::InvalidRecord);
    }
    let pointer = bank.bank_bytes().as_ptr() as usize;
    if let Some(cache) = workspace.tabular {
        if cache.bank_ptr == pointer {
            let less = cache.low;
            let valid = if less == 0 {
                et <= cache.high_epoch
            } else if less >= n {
                et > cache.low_epoch
            } else {
                et > cache.low_epoch && et <= cache.high_epoch
            };
            if valid {
                return Ok(less);
            }
        }
    }
    let tag_slice = tags.as_slice();
    let tag_at = |index: usize| -> Result<f64, EvalError> {
        if let Some(values) = tag_slice {
            values.get(index).copied().ok_or(EvalError::InvalidRecord)
        } else {
            tags.get(index).ok_or(EvalError::InvalidRecord)
        }
    };
    let mut low = 0_usize;
    let mut high = n;
    if let Some(values) = tag_slice {
        let values = values.get(..n).ok_or(EvalError::InvalidRecord)?;
        while low < high {
            let mid = low + (high - low) / 2;
            if values[mid] < et {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
    } else {
        while low < high {
            let mid = low + (high - low) / 2;
            let value = tag_at(mid)?;
            if value < et {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
    }
    let less = low;
    let (lower_bound, upper_bound) = if less == 0 {
        (f64::NEG_INFINITY, tag_at(0)?)
    } else if less >= n {
        (tag_at(n - 1)?, f64::INFINITY)
    } else {
        (tag_at(less - 1)?, tag_at(less)?)
    };
    workspace.tabular = Some(crate::workspace::TabularBracket {
        bank_ptr: pointer,
        low: less,
        low_epoch: lower_bound,
        high_epoch: upper_bound,
    });
    Ok(less)
}

fn fill_windows3<const CAP: usize>(
    planes: &StatePlanes<'_>,
    first: usize,
    len: usize,
    base: usize,
    out: &mut [[f64; CAP]; 3],
) -> Result<(), EvalError> {
    for component in 0..3 {
        let plane = planes
            .plane(base + component)
            .ok_or(EvalError::InvalidRecord)?;
        if let Some(values) = plane.as_slice() {
            let window = values
                .get(first..first + len)
                .ok_or(EvalError::InvalidRecord)?;
            out[component][..len].copy_from_slice(window);
        } else {
            for slot in 0..len {
                out[component][slot] = plane.get(first + slot).ok_or(EvalError::InvalidRecord)?;
            }
        }
    }
    Ok(())
}

fn fill_hermite_windows3<const CAP: usize>(
    planes: &StatePlanes<'_>,
    first: usize,
    len: usize,
    base_value: usize,
    base_derivative: usize,
    out: &mut [[f64; CAP]; 3],
) -> Result<(), EvalError> {
    for component in 0..3 {
        let value_plane = planes
            .plane(base_value + component)
            .ok_or(EvalError::InvalidRecord)?;
        let derivative_plane = planes
            .plane(base_derivative + component)
            .ok_or(EvalError::InvalidRecord)?;
        if let (Some(values), Some(derivatives)) =
            (value_plane.as_slice(), derivative_plane.as_slice())
        {
            let value_window = values
                .get(first..first + len)
                .ok_or(EvalError::InvalidRecord)?;
            let derivative_window = derivatives
                .get(first..first + len)
                .ok_or(EvalError::InvalidRecord)?;
            for slot in 0..len {
                out[component][2 * slot] = value_window[slot];
                out[component][2 * slot + 1] = derivative_window[slot];
            }
        } else {
            for slot in 0..len {
                out[component][2 * slot] = value_plane
                    .get(first + slot)
                    .ok_or(EvalError::InvalidRecord)?;
                out[component][2 * slot + 1] = derivative_plane
                    .get(first + slot)
                    .ok_or(EvalError::InvalidRecord)?;
            }
        }
    }
    Ok(())
}

/// Three-component Lagrange interpolation on equally spaced abscissae.
fn lgresp3<const CAP: usize>(
    n: usize,
    first: f64,
    step: f64,
    yvals: [&[f64]; 3],
    x: f64,
) -> [f64; 3] {
    if n == 0 || step == 0.0 || yvals.iter().any(|values| values.len() != n) || n + 2 > CAP {
        return [0.0; 3];
    }
    let newx = (x - first) / step + 1.0;
    let mut work = [[0.0_f64; CAP]; 3];
    for c in 0..3 {
        work[c][..n].copy_from_slice(&yvals[c][..n]);
    }
    for j in 1..n {
        let count = n - j;
        let inv_j = 1.0 / j as f64;
        for i in 1..=count {
            let c1 = (i + j) as f64 - newx;
            let c2 = newx - i as f64;
            for c in 0..3 {
                work[c][i - 1] = (c1 * work[c][i - 1] + c2 * work[c][i]) * inv_j;
            }
        }
    }
    [work[0][0], work[1][0], work[2][0]]
}

/// Three-component Lagrange interpolation on arbitrary nodes.
///
/// Shares the node differences and coefficients across the three components
/// while keeping the per-component arithmetic (including the division) in the
/// same order as [`lgrint`].
fn lgrint3<const CAP: usize>(xvals: &[f64], yvals: [&[f64]; 3], x: f64) -> [f64; 3] {
    let n = xvals.len();
    if n == 0 || yvals.iter().any(|values| values.len() != n) || n > CAP {
        return [0.0; 3];
    }
    let mut work = [[0.0_f64; CAP]; 3];
    for c in 0..3 {
        work[c][..n].copy_from_slice(&yvals[c][..n]);
    }
    for j in 1..n {
        let count = n - j;
        for i in 0..count {
            let denom = xvals[i] - xvals[i + j];
            if denom == 0.0 {
                return [0.0; 3];
            }
            let c1 = x - xvals[i + j];
            let c2 = xvals[i] - x;
            for c in 0..3 {
                work[c][i] = (c1 * work[c][i] + c2 * work[c][i + 1]) / denom;
            }
        }
    }
    [work[0][0], work[1][0], work[2][0]]
}

/// Three-component nonuniform Lagrange interpolation using a cached plan.
fn lgrint_planned3(
    plan: &crate::workspace::HrmintPlan,
    yvals: [&[f64]; 3],
    x: f64,
) -> Result<[f64; 3], EvalError> {
    let n = plan.len;
    if n == 0 || yvals.iter().any(|values| values.len() != n) {
        return Err(EvalError::InvalidRecord);
    }
    let mut work = [[0.0_f64; 2 * crate::workspace::MAX_CACHED_TABULAR_NODES]; 3];
    for c in 0..3 {
        work[c][..n].copy_from_slice(&yvals[c][..n]);
    }
    for j in 1..n {
        let count = n - j;
        for i in 0..count {
            let inv = -plan.inv_diff[i][i + j];
            let c1 = x - plan.xs[i + j];
            let c2 = plan.xs[i] - x;
            for c in 0..3 {
                work[c][i] = (c1 * work[c][i] + c2 * work[c][i + 1]) * inv;
            }
        }
    }
    Ok([work[0][0], work[1][0], work[2][0]])
}

/// Three-component Hermite interpolation on arbitrary nodes (SPICE HRMINT).
fn hrmint3<const CAP: usize>(
    xvals: &[f64],
    yvals: [&[f64]; 3],
    x: f64,
) -> Result<[(f64, f64); 3], EvalError> {
    let n = xvals.len();
    if n == 0 || yvals.iter().any(|values| values.len() != 2 * n) || 2 * n + 2 > CAP {
        return Err(EvalError::InvalidRecord);
    }
    let n2 = 2 * n;
    let mut f = [[0.0_f64; CAP]; 3];
    let mut d = [[0.0_f64; CAP]; 3];
    for c in 0..3 {
        for i in 1..=n2 {
            f[c][i] = yvals[c][i - 1];
        }
    }
    for i in 1..n {
        let prev = 2 * i - 1;
        let this = 2 * i;
        let next = this + 1;
        let c1 = xvals[i] - x;
        let c2 = x - xvals[i - 1];
        let denom = xvals[i] - xvals[i - 1];
        if denom == 0.0 {
            return Err(EvalError::InvalidRecord);
        }
        let xm = x - xvals[i - 1];
        for c in 0..3 {
            d[c][prev] = f[c][this];
            d[c][this] = (f[c][next] - f[c][prev]) / denom;
            let temp = f[c][this] * xm + f[c][prev];
            f[c][this] = (c1 * f[c][prev] + c2 * f[c][next]) / denom;
            f[c][prev] = temp;
        }
    }
    let x_last = x - xvals[n - 1];
    for c in 0..3 {
        d[c][n2 - 1] = f[c][n2];
        f[c][n2 - 1] = f[c][n2] * x_last + f[c][n2 - 1];
    }
    for j in 2..n2 {
        for i in 1..=(n2 - j) {
            let xi = (i + 1) / 2;
            let xij = (i + j + 1) / 2;
            let c1 = xvals[xij - 1] - x;
            let c2 = x - xvals[xi - 1];
            let denom = xvals[xij - 1] - xvals[xi - 1];
            if denom == 0.0 {
                return Err(EvalError::InvalidRecord);
            }
            for c in 0..3 {
                d[c][i] = (c1 * d[c][i] + c2 * d[c][i + 1] + (f[c][i + 1] - f[c][i])) / denom;
                f[c][i] = (c1 * f[c][i] + c2 * f[c][i + 1]) / denom;
            }
        }
    }
    Ok([(f[0][1], d[0][1]), (f[1][1], d[1][1]), (f[2][1], d[2][1])])
}

/// Builds the cached inverse-denominator plan for a small nonuniform Hermite
/// window (`len <= MAX_CACHED_TABULAR_NODES`).
fn build_hrmint_plan(
    bank_ptr: usize,
    first: usize,
    tags: F64Array<'_>,
    len: usize,
) -> Result<crate::workspace::HrmintPlan, EvalError> {
    if len == 0 || len > crate::workspace::MAX_CACHED_TABULAR_NODES {
        return Err(EvalError::InvalidRecord);
    }
    let mut plan = crate::workspace::HrmintPlan {
        bank_ptr,
        first,
        len,
        ..crate::workspace::HrmintPlan::default()
    };
    if let Some(slice) = tags.as_slice() {
        let window = slice
            .get(first..first + len)
            .ok_or(EvalError::InvalidRecord)?;
        plan.xs[..len].copy_from_slice(window);
    } else {
        for i in 0..len {
            plan.xs[i] = tags.get(first + i).ok_or(EvalError::InvalidRecord)?;
        }
    }
    for i in 0..len {
        for j in (i + 1)..len {
            let denom = plan.xs[j] - plan.xs[i];
            if denom == 0.0 {
                return Err(EvalError::InvalidRecord);
            }
            plan.inv_diff[i][j] = 1.0 / denom;
        }
    }
    Ok(plan)
}

/// Three-component nonuniform Hermite interpolation using a cached plan.
fn hrmint_planned3(
    plan: &crate::workspace::HrmintPlan,
    yvals: [&[f64]; 3],
    x: f64,
) -> Result<[(f64, f64); 3], EvalError> {
    let n = plan.len;
    if n == 0 || yvals.iter().any(|values| values.len() != 2 * n) {
        return Err(EvalError::InvalidRecord);
    }
    let n2 = 2 * n;
    let mut f = [[0.0_f64; 2 * crate::workspace::MAX_CACHED_TABULAR_NODES + 2]; 3];
    let mut d = [[0.0_f64; 2 * crate::workspace::MAX_CACHED_TABULAR_NODES + 2]; 3];
    for c in 0..3 {
        for i in 1..=n2 {
            f[c][i] = yvals[c][i - 1];
        }
    }
    for i in 1..n {
        let prev = 2 * i - 1;
        let this = 2 * i;
        let next = this + 1;
        let c1 = plan.xs[i] - x;
        let c2 = x - plan.xs[i - 1];
        let inv = plan.inv_diff[i - 1][i];
        let xm = x - plan.xs[i - 1];
        for c in 0..3 {
            d[c][prev] = f[c][this];
            d[c][this] = (f[c][next] - f[c][prev]) * inv;
            let temp = f[c][this] * xm + f[c][prev];
            f[c][this] = (c1 * f[c][prev] + c2 * f[c][next]) * inv;
            f[c][prev] = temp;
        }
    }
    let x_last = x - plan.xs[n - 1];
    for c in 0..3 {
        d[c][n2 - 1] = f[c][n2];
        f[c][n2 - 1] = f[c][n2] * x_last + f[c][n2 - 1];
    }
    for j in 2..n2 {
        let count = n2 - j;
        for i in 1..=count {
            let xi = (i + 1) / 2;
            let xij = (i + j + 1) / 2;
            let c1 = plan.xs[xij - 1] - x;
            let c2 = x - plan.xs[xi - 1];
            let inv = plan.inv_diff[xi - 1][xij - 1];
            for c in 0..3 {
                d[c][i] = (c1 * d[c][i] + c2 * d[c][i + 1] + (f[c][i + 1] - f[c][i])) * inv;
                f[c][i] = (c1 * f[c][i] + c2 * f[c][i + 1]) * inv;
            }
        }
    }
    Ok([(f[0][1], d[0][1]), (f[1][1], d[1][1]), (f[2][1], d[2][1])])
}

/// Builds the Newton coefficients of the Hermite interpolating polynomial on
/// doubled nodes `x_0, x_0, x_1, x_1, ...` from node values and derivatives.
fn build_hermite_newton(
    inv_diff: &[[f64; crate::workspace::MAX_CACHED_TABULAR_NODES];
         crate::workspace::MAX_CACHED_TABULAR_NODES],
    yvals: &[f64],
    n: usize,
    coeffs: &mut [f64; 2 * crate::workspace::MAX_CACHED_TABULAR_NODES],
) {
    let n2 = 2 * n;
    let mut q = [[0.0_f64; 2 * crate::workspace::MAX_CACHED_TABULAR_NODES];
        2 * crate::workspace::MAX_CACHED_TABULAR_NODES];
    for row in 0..n2 {
        let node = row / 2;
        q[row][0] = yvals[2 * node];
    }
    for row in 1..n2 {
        for col in 1..=row {
            if col == 1 && row % 2 == 1 {
                q[row][col] = yvals[2 * (row / 2) + 1];
            } else {
                let hi = row / 2;
                let lo = (row - col) / 2;
                let inv = inv_diff[lo][hi];
                q[row][col] = (q[row][col - 1] - q[row - 1][col - 1]) * inv;
            }
        }
    }
    for k in 0..n2 {
        coeffs[k] = q[k][k];
    }
}

/// Evaluates a Newton-form Hermite polynomial and its derivative by Horner.
#[inline]
fn hermite_newton_eval(
    xs: &[f64; crate::workspace::MAX_CACHED_TABULAR_NODES],
    coeffs: &[f64; 2 * crate::workspace::MAX_CACHED_TABULAR_NODES],
    n2: usize,
    x: f64,
) -> (f64, f64) {
    let mut value = coeffs[n2 - 1];
    let mut deriv = 0.0_f64;
    let mut k = n2 - 1;
    while k > 0 {
        k -= 1;
        let dx = x - xs[k / 2];
        deriv = deriv * dx + value;
        value = value * dx + coeffs[k];
    }
    (value, deriv)
}

/// Three-component Hermite interpolation on equally spaced nodes.
fn hrmesp3<const CAP: usize>(
    n: usize,
    first: f64,
    step: f64,
    yvals: [&[f64]; 3],
    x: f64,
) -> Result<([f64; 3], [f64; 3]), EvalError> {
    if n == 0 || step == 0.0 || yvals.iter().any(|values| values.len() != 2 * n) || 2 * n + 2 > CAP
    {
        return Err(EvalError::InvalidRecord);
    }
    let newx = (x - first) / step + 1.0;
    let n2 = 2 * n;
    let mut f = [[0.0_f64; CAP]; 3];
    let mut d = [[0.0_f64; CAP]; 3];
    for c in 0..3 {
        for i in 1..=n2 {
            let value = yvals[c][i - 1];
            f[c][i] = if i % 2 == 1 { value } else { value * step };
        }
    }
    for i in 1..n {
        let prev = 2 * i - 1;
        let this = 2 * i;
        let next = this + 1;
        let c1 = (i + 1) as f64 - newx;
        let c2 = newx - i as f64;
        for c in 0..3 {
            d[c][prev] = f[c][this];
            d[c][this] = f[c][next] - f[c][prev];
            let temp = f[c][this] * (newx - i as f64) + f[c][prev];
            f[c][this] = c1 * f[c][prev] + c2 * f[c][next];
            f[c][prev] = temp;
        }
    }
    let x_last = newx - n as f64;
    for c in 0..3 {
        d[c][n2 - 1] = f[c][n2];
        f[c][n2 - 1] = f[c][n2] * x_last + f[c][n2 - 1];
    }
    for j in 2..n2 {
        for i in 1..=(n2 - j) {
            let xi = (i + 1) / 2;
            let xij = (i + j + 1) / 2;
            let c1 = xij as f64 - newx;
            let c2 = newx - xi as f64;
            let inv = INV_SMALL[xij - xi];
            for c in 0..3 {
                d[c][i] = (c1 * d[c][i] + c2 * d[c][i + 1] + (f[c][i + 1] - f[c][i])) * inv;
                f[c][i] = (c1 * f[c][i] + c2 * f[c][i + 1]) * inv;
            }
        }
    }
    Ok((
        [f[0][1], f[1][1], f[2][1]],
        [d[0][1] / step, d[1][1] / step, d[2][1] / step],
    ))
}

const SMALL_TABULAR_NODES: usize = crate::workspace::MAX_CACHED_TABULAR_NODES;
const SMALL_TABULAR_CAP: usize = SMALL_TABULAR_NODES + 2;
const LARGE_TABULAR_CAP: usize = MAX_TABULAR_WINDOW + 2;
const SMALL_HERMITE_LEN: usize = 2 * SMALL_TABULAR_NODES;
const LARGE_HERMITE_LEN: usize = 2 * MAX_TABULAR_WINDOW;
const SMALL_HERMITE_CAP: usize = 2 * SMALL_TABULAR_NODES + 2;
const LARGE_HERMITE_CAP: usize = 2 * MAX_TABULAR_WINDOW + 2;

fn eval_lgresp3_windows(
    planes: &StatePlanes<'_>,
    first: usize,
    len: usize,
    base: usize,
    start: f64,
    step: f64,
    et: f64,
) -> Result<[f64; 3], EvalError> {
    if len <= SMALL_TABULAR_NODES {
        let mut y = [[0.0_f64; SMALL_TABULAR_NODES]; 3];
        fill_windows3::<SMALL_TABULAR_NODES>(planes, first, len, base, &mut y)?;
        Ok(lgresp3::<SMALL_TABULAR_CAP>(
            len,
            start,
            step,
            [&y[0][..len], &y[1][..len], &y[2][..len]],
            et,
        ))
    } else {
        let mut y = [[0.0_f64; MAX_TABULAR_WINDOW]; 3];
        fill_windows3::<MAX_TABULAR_WINDOW>(planes, first, len, base, &mut y)?;
        Ok(lgresp3::<LARGE_TABULAR_CAP>(
            len,
            start,
            step,
            [&y[0][..len], &y[1][..len], &y[2][..len]],
            et,
        ))
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_hrmesp3_windows(
    planes: &StatePlanes<'_>,
    first: usize,
    len: usize,
    base_value: usize,
    base_derivative: usize,
    start: f64,
    step: f64,
    et: f64,
) -> Result<([f64; 3], [f64; 3]), EvalError> {
    if len <= SMALL_TABULAR_NODES {
        let mut y = [[0.0_f64; SMALL_HERMITE_LEN]; 3];
        fill_hermite_windows3::<SMALL_HERMITE_LEN>(
            planes,
            first,
            len,
            base_value,
            base_derivative,
            &mut y,
        )?;
        hrmesp3::<SMALL_HERMITE_CAP>(
            len,
            start,
            step,
            [&y[0][..2 * len], &y[1][..2 * len], &y[2][..2 * len]],
            et,
        )
    } else {
        let mut y = [[0.0_f64; LARGE_HERMITE_LEN]; 3];
        fill_hermite_windows3::<LARGE_HERMITE_LEN>(
            planes,
            first,
            len,
            base_value,
            base_derivative,
            &mut y,
        )?;
        hrmesp3::<LARGE_HERMITE_CAP>(
            len,
            start,
            step,
            [&y[0][..2 * len], &y[1][..2 * len], &y[2][..2 * len]],
            et,
        )
    }
}

fn eval_lgrint_planned3_windows(
    planes: &StatePlanes<'_>,
    first: usize,
    len: usize,
    base: usize,
    plan: &crate::workspace::HrmintPlan,
    et: f64,
) -> Result<[f64; 3], EvalError> {
    let mut y = [[0.0_f64; SMALL_TABULAR_NODES]; 3];
    fill_windows3::<SMALL_TABULAR_NODES>(planes, first, len, base, &mut y)?;
    lgrint_planned3(plan, [&y[0][..len], &y[1][..len], &y[2][..len]], et)
}

fn eval_hrmint_planned3_windows(
    planes: &StatePlanes<'_>,
    first: usize,
    len: usize,
    base_value: usize,
    base_derivative: usize,
    plan: &crate::workspace::HrmintPlan,
    et: f64,
) -> Result<[(f64, f64); 3], EvalError> {
    let mut y = [[0.0_f64; SMALL_HERMITE_LEN]; 3];
    fill_hermite_windows3::<SMALL_HERMITE_LEN>(
        planes,
        first,
        len,
        base_value,
        base_derivative,
        &mut y,
    )?;
    hrmint_planned3(
        plan,
        [&y[0][..2 * len], &y[1][..2 * len], &y[2][..2 * len]],
        et,
    )
}

fn eval_lgrint3_windows(
    planes: &StatePlanes<'_>,
    first: usize,
    len: usize,
    base: usize,
    xs: &[f64],
    et: f64,
) -> Result<[f64; 3], EvalError> {
    if len <= SMALL_TABULAR_NODES {
        let mut y = [[0.0_f64; SMALL_TABULAR_NODES]; 3];
        fill_windows3::<SMALL_TABULAR_NODES>(planes, first, len, base, &mut y)?;
        Ok(lgrint3::<SMALL_TABULAR_NODES>(
            xs,
            [&y[0][..len], &y[1][..len], &y[2][..len]],
            et,
        ))
    } else {
        let mut y = [[0.0_f64; MAX_TABULAR_WINDOW]; 3];
        fill_windows3::<MAX_TABULAR_WINDOW>(planes, first, len, base, &mut y)?;
        Ok(lgrint3::<MAX_TABULAR_WINDOW>(
            xs,
            [&y[0][..len], &y[1][..len], &y[2][..len]],
            et,
        ))
    }
}

fn eval_hrmint3_windows(
    planes: &StatePlanes<'_>,
    first: usize,
    len: usize,
    base_value: usize,
    base_derivative: usize,
    xs: &[f64],
    et: f64,
) -> Result<[(f64, f64); 3], EvalError> {
    if len <= SMALL_TABULAR_NODES {
        let mut y = [[0.0_f64; SMALL_HERMITE_LEN]; 3];
        fill_hermite_windows3::<SMALL_HERMITE_LEN>(
            planes,
            first,
            len,
            base_value,
            base_derivative,
            &mut y,
        )?;
        hrmint3::<SMALL_HERMITE_CAP>(
            xs,
            [&y[0][..2 * len], &y[1][..2 * len], &y[2][..2 * len]],
            et,
        )
    } else {
        let mut y = [[0.0_f64; LARGE_HERMITE_LEN]; 3];
        fill_hermite_windows3::<LARGE_HERMITE_LEN>(
            planes,
            first,
            len,
            base_value,
            base_derivative,
            &mut y,
        )?;
        hrmint3::<LARGE_HERMITE_CAP>(
            xs,
            [&y[0][..2 * len], &y[1][..2 * len], &y[2][..2 * len]],
            et,
        )
    }
}

fn eval_tabular(
    bank: &NumericBank<'_>,
    et: f64,
    workspace: &mut Workspace,
) -> Result<RawState, EvalError> {
    let planes = bank.state_planes().ok_or(EvalError::InvalidRecord)?;
    let n = planes.len();
    let components = planes.component_count();
    if components != 6 && components != 12 || n == 0 {
        return Err(EvalError::InvalidRecord);
    }
    let uniform = bank.has_flag(NUMERIC_FLAG_UNIFORM_GRID);
    let lagrange = bank.has_flag(NUMERIC_FLAG_LAGRANGE);
    let window18 = bank.has_flag(NUMERIC_FLAG_LAGRANGE18);
    let split = components == 12;
    let tags = bank.time_tags();
    if !uniform && tags.is_none() {
        return Err(EvalError::InvalidRecord);
    }

    // Locate the interpolating window [first, first + len).
    let (first, len) = if !uniform {
        let tags = tags.ok_or(EvalError::InvalidRecord)?;
        let less = tabular_bracket(bank, tags, et, workspace)?;
        if less == n {
            return Err(out_of_range(bank, et));
        }
        let low0 = if less == 0 { 0 } else { less - 1 };
        let high1 = (low0 + 1) + 1;
        let low1 = low0 + 1;
        let high0 = low0 + 1;
        if split || window18 {
            let window = if lagrange {
                usize::from(bank.degree_or_window()) + 1
            } else {
                usize::from(bank.degree_or_window())
            };
            let half = window / 2;
            let lsize = half.min(low1);
            let rsize = half.min(n.saturating_sub(high1) + 1);
            let first1 = low1 - lsize + 1;
            (first1 - 1, lsize + rsize)
        } else {
            let window = if lagrange {
                usize::from(bank.degree_or_window()) + 1
            } else {
                usize::from(bank.degree_or_window())
            };
            if window == 0 || window > n {
                return Err(EvalError::InvalidRecord);
            }
            let span = window - 1;
            let center1 = if window % 2 == 1 {
                if less == 0 {
                    low1
                } else if high0 >= n {
                    low1
                } else {
                    let e_low = tags.get(low0).ok_or(EvalError::InvalidRecord)?;
                    let e_high = tags.get(high0).ok_or(EvalError::InvalidRecord)?;
                    if (et - e_low).abs() < (et - e_high).abs() {
                        low1
                    } else {
                        low1 + 1
                    }
                }
            } else {
                low1
            };
            let max_first = n - span;
            let first1 = center1.saturating_sub(span / 2).clamp(1, max_first);
            (first1 - 1, window)
        }
    } else {
        if !(bank.grid_step_sec() > 0.0) {
            return Err(EvalError::InvalidRecord);
        }
        let window = if lagrange {
            usize::from(bank.degree_or_window()) + 1
        } else {
            usize::from(bank.degree_or_window())
        };
        if window == 0 || window > n {
            return Err(EvalError::InvalidRecord);
        }
        let span = window - 1;
        let ratio = (et - bank.grid_init_sec()) / bank.grid_step_sec();
        let center1 = if window % 2 == 1 {
            math::round(ratio) as i64 + 1
        } else {
            math::floor(ratio) as i64 + 1
        };
        let max_first = (n - span) as i64;
        let first1 = (center1 - (span / 2) as i64).clamp(1, max_first);
        ((first1 - 1) as usize, window)
    };
    if len == 0 || len > MAX_TABULAR_WINDOW || first + len > n {
        return Err(out_of_range(bank, et));
    }

    let mut state = RawState::ZERO;
    if split {
        if !uniform {
            let tags = tags.ok_or(EvalError::InvalidRecord)?;
            let bank_ptr = bank.bank_bytes().as_ptr() as usize;
            let can_plan = len <= SMALL_TABULAR_NODES;
            if can_plan {
                let cache_hit =
                    workspace
                        .hrmint
                        .as_ref()
                        .is_some_and(|plan: &crate::workspace::HrmintPlan| {
                            plan.bank_ptr == bank_ptr && plan.first == first && plan.len == len
                        });
                if !cache_hit {
                    let plan = build_hrmint_plan(bank_ptr, first, tags, len)?;
                    workspace.hrmint = Some(plan);
                }
                let plan = workspace.hrmint.as_ref().ok_or(EvalError::InvalidRecord)?;
                let positions = eval_hrmint_planned3_windows(&planes, first, len, 0, 3, plan, et)?;
                for component in 0..3 {
                    state.position[component] = positions[component].0;
                }
                let velocities = eval_hrmint_planned3_windows(&planes, first, len, 6, 9, plan, et)?;
                for component in 0..3 {
                    state.velocity[component] = velocities[component].0;
                }
            } else {
                let mut xs = [0.0_f64; MAX_TABULAR_WINDOW];
                if let Some(values) = tags.as_slice() {
                    let window = values
                        .get(first..first + len)
                        .ok_or(EvalError::InvalidRecord)?;
                    xs[..len].copy_from_slice(window);
                } else {
                    for slot in 0..len {
                        xs[slot] = tags.get(first + slot).ok_or(EvalError::InvalidRecord)?;
                    }
                }
                let positions = eval_hrmint3_windows(&planes, first, len, 0, 3, &xs[..len], et)?;
                for component in 0..3 {
                    state.position[component] = positions[component].0;
                }
                let velocities = eval_hrmint3_windows(&planes, first, len, 6, 9, &xs[..len], et)?;
                for component in 0..3 {
                    state.velocity[component] = velocities[component].0;
                }
            }
        } else {
            let start = bank.grid_init_sec() + first as f64 * bank.grid_step_sec();
            let step = bank.grid_step_sec();
            let (positions, _) = eval_hrmesp3_windows(&planes, first, len, 0, 3, start, step, et)?;
            for component in 0..3 {
                state.position[component] = positions[component];
            }
            let (velocities, _) = eval_hrmesp3_windows(&planes, first, len, 6, 9, start, step, et)?;
            for component in 0..3 {
                state.velocity[component] = velocities[component];
            }
        }
    } else if lagrange {
        if uniform {
            let start = bank.grid_init_sec() + first as f64 * bank.grid_step_sec();
            let step = bank.grid_step_sec();
            state.position = eval_lgresp3_windows(&planes, first, len, 0, start, step, et)?;
            state.velocity = eval_lgresp3_windows(&planes, first, len, 3, start, step, et)?;
        } else {
            let tags = tags.ok_or(EvalError::InvalidRecord)?;
            let bank_ptr = bank.bank_bytes().as_ptr() as usize;
            let can_plan = len <= SMALL_TABULAR_NODES;
            let cache_hit = can_plan
                && workspace
                    .hrmint
                    .as_ref()
                    .is_some_and(|plan: &crate::workspace::HrmintPlan| {
                        plan.bank_ptr == bank_ptr && plan.first == first && plan.len == len
                    });
            if can_plan && !cache_hit {
                let plan = build_hrmint_plan(bank_ptr, first, tags, len)?;
                workspace.hrmint = Some(plan);
            }
            if can_plan {
                let plan = workspace.hrmint.as_ref().ok_or(EvalError::InvalidRecord)?;
                state.position = eval_lgrint_planned3_windows(&planes, first, len, 0, plan, et)?;
                state.velocity = eval_lgrint_planned3_windows(&planes, first, len, 3, plan, et)?;
            } else {
                let mut xs = [0.0_f64; MAX_TABULAR_WINDOW];
                if let Some(values) = tags.as_slice() {
                    let window = values
                        .get(first..first + len)
                        .ok_or(EvalError::InvalidRecord)?;
                    xs[..len].copy_from_slice(window);
                } else {
                    for slot in 0..len {
                        xs[slot] = tags.get(first + slot).ok_or(EvalError::InvalidRecord)?;
                    }
                }
                state.position = eval_lgrint3_windows(&planes, first, len, 0, &xs[..len], et)?;
                state.velocity = eval_lgrint3_windows(&planes, first, len, 3, &xs[..len], et)?;
            }
        }
    } else if uniform {
        let start = bank.grid_init_sec() + first as f64 * bank.grid_step_sec();
        let step = bank.grid_step_sec();
        let (positions, velocities) =
            eval_hrmesp3_windows(&planes, first, len, 0, 3, start, step, et)?;
        state.position = positions;
        state.velocity = velocities;
    } else {
        let tags = tags.ok_or(EvalError::InvalidRecord)?;
        let bank_ptr = bank.bank_bytes().as_ptr() as usize;
        let can_plan = len <= SMALL_TABULAR_NODES;
        let cache_hit = can_plan
            && workspace
                .hrmint
                .as_ref()
                .is_some_and(|plan: &crate::workspace::HrmintPlan| {
                    plan.bank_ptr == bank_ptr && plan.first == first && plan.len == len
                });
        if can_plan && !cache_hit {
            let plan = build_hrmint_plan(bank_ptr, first, tags, len)?;
            workspace.hrmint = Some(plan);
        }
        let have_coeffs = cache_hit
            && workspace
                .hrmint
                .as_ref()
                .is_some_and(|plan| plan.coeff_valid);
        if have_coeffs {
            let plan = workspace.hrmint.as_ref().ok_or(EvalError::InvalidRecord)?;
            for component in 0..3 {
                let (position, velocity) =
                    hermite_newton_eval(&plan.xs, &plan.coeffs[component], 2 * len, et);
                state.position[component] = position;
                state.velocity[component] = velocity;
            }
            return Ok(state);
        }
        if can_plan {
            let build_coeffs = cache_hit;
            if build_coeffs {
                let mut y = [[0.0_f64; SMALL_HERMITE_LEN]; 3];
                fill_hermite_windows3::<SMALL_HERMITE_LEN>(&planes, first, len, 0, 3, &mut y)?;
                let plan = workspace.hrmint.as_mut().ok_or(EvalError::InvalidRecord)?;
                let xs_copy = plan.xs;
                for component in 0..3 {
                    let mut coeffs = [0.0_f64; 2 * SMALL_TABULAR_NODES];
                    build_hermite_newton(
                        &plan.inv_diff,
                        &y[component][..2 * len],
                        len,
                        &mut coeffs,
                    );
                    let (position, velocity) = hermite_newton_eval(&xs_copy, &coeffs, 2 * len, et);
                    plan.coeffs[component] = coeffs;
                    state.position[component] = position;
                    state.velocity[component] = velocity;
                }
                plan.coeff_valid = true;
            } else {
                let plan = workspace.hrmint.as_ref().ok_or(EvalError::InvalidRecord)?;
                let out = eval_hrmint_planned3_windows(&planes, first, len, 0, 3, plan, et)?;
                for component in 0..3 {
                    state.position[component] = out[component].0;
                    state.velocity[component] = out[component].1;
                }
            }
        } else {
            let mut xs = [0.0_f64; MAX_TABULAR_WINDOW];
            if let Some(values) = tags.as_slice() {
                let window = values
                    .get(first..first + len)
                    .ok_or(EvalError::InvalidRecord)?;
                xs[..len].copy_from_slice(window);
            } else {
                for slot in 0..len {
                    xs[slot] = tags.get(first + slot).ok_or(EvalError::InvalidRecord)?;
                }
            }
            let out = eval_hrmint3_windows(&planes, first, len, 0, 3, &xs[..len], et)?;
            for component in 0..3 {
                state.position[component] = out[component].0;
                state.velocity[component] = out[component].1;
            }
        }
    }
    Ok(state)
}

// ------------------------------------------------------------------------ MDA

fn mda_order(value: f64, min: i64, max: i64) -> Result<i64, EvalError> {
    if !value.is_finite() || value < min as f64 || value > max as f64 {
        return Err(EvalError::InvalidRecord);
    }
    let integer = value as i64;
    if integer as f64 != value {
        return Err(EvalError::InvalidRecord);
    }
    Ok(integer)
}

fn eval_mda(
    bank: &NumericBank<'_>,
    et: f64,
    workspace: &mut Workspace,
) -> Result<RawState, EvalError> {
    if !et.is_finite() {
        return Err(EvalError::NonFiniteTime);
    }
    let layout = bank.mda_layout().ok_or(EvalError::InvalidRecord)?;
    let dlsize = usize::from(layout.dlsize());
    let maxdim = usize::from(layout.maxdim());
    let tags = bank.time_tags().ok_or(EvalError::InvalidRecord)?;
    let n = bank.record_count();
    if n == 0 {
        return Err(EvalError::InvalidRecord);
    }
    let bank_ptr = bank.bank_bytes().as_ptr() as usize;
    let cached_bracket = workspace
        .mda
        .filter(|cache: &crate::workspace::MdaBracket| {
            cache.bank_ptr == bank_ptr && et > cache.low_epoch && et <= cache.epoch
        });
    // First final epoch >= et.
    let low = if let Some(cache) = cached_bracket {
        cache.index
    } else {
        let mut low = 0_usize;
        let mut high = n;
        if let Some(values) = tags.as_slice() {
            let values = values.get(..n).ok_or(EvalError::InvalidRecord)?;
            while low < high {
                let mid = low + (high - low) / 2;
                if values[mid] < et {
                    low = mid + 1;
                } else {
                    high = mid;
                }
            }
        } else {
            while low < high {
                let mid = low + (high - low) / 2;
                let epoch = tags.get(mid).ok_or(EvalError::InvalidRecord)?;
                if epoch < et {
                    low = mid + 1;
                } else {
                    high = mid;
                }
            }
        }
        if low >= n {
            return Err(out_of_range(bank, et));
        }
        let epoch = tags.get(low).ok_or(EvalError::InvalidRecord)?;
        let low_epoch = if low == 0 {
            f64::NEG_INFINITY
        } else {
            tags.get(low - 1).ok_or(EvalError::InvalidRecord)?
        };
        workspace.mda = Some(crate::workspace::MdaBracket {
            bank_ptr,
            index: low,
            epoch,
            low_epoch,
        });
        low
    };
    if low >= n {
        return Err(EvalError::InvalidRecord);
    }
    let hit_record =
        workspace
            .mda_record
            .as_ref()
            .is_some_and(|cache: &crate::workspace::MdaRecord| {
                cache.bank_ptr == bank_ptr && cache.index == low && cache.dlsize == dlsize
            });
    if !hit_record {
        let record = bank.mda_record(low).ok_or(EvalError::InvalidRecord)?;
        let mut rec_buf = [0.0_f64; 111];
        let rec: &[f64] = if let Some(slice) = record.as_slice() {
            slice.get(..dlsize).ok_or(EvalError::InvalidRecord)?
        } else {
            if dlsize > rec_buf.len() {
                return Err(EvalError::InvalidRecord);
            }
            for (slot, value) in rec_buf[..dlsize].iter_mut().enumerate() {
                *value = record.get(slot).ok_or(EvalError::InvalidRecord)?;
            }
            &rec_buf[..dlsize]
        };
        if !rec.iter().all(|value| value.is_finite()) {
            return Err(EvalError::InvalidRecord);
        }
        let kqmax1_index = 4 * maxdim + 7;
        let kqmax1 = mda_order(rec[kqmax1_index], 2, maxdim as i64 + 1)?;
        let mut parsed = crate::workspace::MdaRecord {
            bank_ptr,
            index: low,
            dlsize,
            tl: rec[0],
            ..crate::workspace::MdaRecord::default()
        };
        parsed.g[1..=maxdim].copy_from_slice(&rec[1..1 + maxdim]);
        let ref_base = maxdim + 1;
        parsed.refpos = [rec[ref_base], rec[ref_base + 2], rec[ref_base + 4]];
        parsed.refvel = [rec[ref_base + 1], rec[ref_base + 3], rec[ref_base + 5]];
        for component in 0..3 {
            let base = maxdim + 7 + component * maxdim;
            parsed.dt[component][1..=maxdim].copy_from_slice(&rec[base..base + maxdim]);
        }
        parsed.kqmax1 = kqmax1;
        parsed.kq = [
            mda_order(rec[kqmax1_index + 1], 1, maxdim as i64)?,
            mda_order(rec[kqmax1_index + 2], 1, maxdim as i64)?,
            mda_order(rec[kqmax1_index + 3], 1, maxdim as i64)?,
        ];
        workspace.mda_record = Some(parsed);
    }
    let cached = workspace
        .mda_record
        .as_ref()
        .ok_or(EvalError::InvalidRecord)?;
    let tl = cached.tl;
    let g = &cached.g;
    let refpos = cached.refpos;
    let refvel = cached.refvel;
    let dt = &cached.dt;
    let kqmax1_usize = usize::try_from(cached.kqmax1).map_err(|_| EvalError::InvalidRecord)?;
    if !(2..=maxdim + 1).contains(&kqmax1_usize) || !tl.is_finite() {
        return Err(EvalError::InvalidRecord);
    }
    let mut orders = [0_usize; 3];
    for component in 0..3 {
        let order = usize::try_from(cached.kq[component]).map_err(|_| EvalError::InvalidRecord)?;
        if order == 0 || order > maxdim {
            return Err(EvalError::InvalidRecord);
        }
        orders[component] = order;
    }
    let delta = et - tl;
    if !delta.is_finite() {
        return Err(EvalError::InvalidRecord);
    }
    let mut fc = [0.0_f64; 26];
    let mut wc = [0.0_f64; 26];
    let mut w = [0.0_f64; 27];
    fc[1] = 1.0;
    let mut tp = delta;
    let mq2 = kqmax1_usize - 2;
    for j in 1..=mq2 {
        let gj = g[j];
        if !gj.is_finite() || gj == 0.0 {
            return Err(EvalError::InvalidRecord);
        }
        let inv = 1.0 / gj;
        if !inv.is_finite() {
            return Err(EvalError::InvalidRecord);
        }
        fc[j + 1] = tp * inv;
        wc[j] = delta * inv;
        tp = delta + gj;
        if !tp.is_finite() {
            return Err(EvalError::InvalidRecord);
        }
    }
    const INV_INT: [f64; 27] = [
        0.0,
        1.0,
        1.0 / 2.0,
        1.0 / 3.0,
        1.0 / 4.0,
        1.0 / 5.0,
        1.0 / 6.0,
        1.0 / 7.0,
        1.0 / 8.0,
        1.0 / 9.0,
        1.0 / 10.0,
        1.0 / 11.0,
        1.0 / 12.0,
        1.0 / 13.0,
        1.0 / 14.0,
        1.0 / 15.0,
        1.0 / 16.0,
        1.0 / 17.0,
        1.0 / 18.0,
        1.0 / 19.0,
        1.0 / 20.0,
        1.0 / 21.0,
        1.0 / 22.0,
        1.0 / 23.0,
        1.0 / 24.0,
        1.0 / 25.0,
        1.0 / 26.0,
    ];
    for j in 1..=kqmax1_usize {
        w[j] = INV_INT[j];
    }
    let mut jx = 0_usize;
    let mut ks = kqmax1_usize - 1;
    while ks >= 2 {
        jx += 1;
        for j in 1..=jx {
            w[j + ks] = fc[j + 1] * w[j + ks - 1] - wc[j] * w[j + ks];
        }
        ks -= 1;
    }
    let mut state = RawState::ZERO;
    for component in 0..3 {
        let kqq = orders[component];
        let mut sum = 0.0;
        let mut j = kqq;
        while j >= 1 {
            sum += dt[component][j] * w[j + ks];
            j -= 1;
        }
        state.position[component] = refpos[component] + delta * (refvel[component] + delta * sum);
    }
    for j in 1..=jx {
        w[j + ks] = fc[j + 1] * w[j + ks - 1] - wc[j] * w[j + ks];
    }
    ks -= 1;
    for component in 0..3 {
        let kqq = orders[component];
        let mut sum = 0.0;
        let mut j = kqq;
        while j >= 1 {
            sum += dt[component][j] * w[j + ks];
            j -= 1;
        }
        state.velocity[component] = refvel[component] + delta * sum;
    }
    for component in 0..3 {
        if !state.position[component].is_finite() || !state.velocity[component].is_finite() {
            return Err(EvalError::InvalidRecord);
        }
    }
    Ok(state)
}

// --------------------------------------------------------------------- Kepler

fn stmp03(x: f64) -> (f64, f64, f64, f64) {
    if x < -1.0 {
        let z = math::sqrt(-x);
        let c0 = math::cosh(z);
        let c1 = math::sinh(z) / z;
        let c2 = (1.0 - c0) / x;
        let c3 = (1.0 - c1) / x;
        return (c0, c1, c2, c3);
    }
    if x > 1.0 {
        let z = math::sqrt(x);
        let (sin_z, cos_z) = math::sin_cos(z);
        let c0 = cos_z;
        let c1 = sin_z / z;
        let c2 = (1.0 - c0) / x;
        let c3 = (1.0 - c1) / x;
        return (c0, c1, c2, c3);
    }
    const PAIRS: [f64; 20] = [
        1.0 / 2.0,
        1.0 / 6.0,
        1.0 / 12.0,
        1.0 / 20.0,
        1.0 / 30.0,
        1.0 / 42.0,
        1.0 / 56.0,
        1.0 / 72.0,
        1.0 / 90.0,
        1.0 / 110.0,
        1.0 / 132.0,
        1.0 / 156.0,
        1.0 / 182.0,
        1.0 / 210.0,
        1.0 / 240.0,
        1.0 / 272.0,
        1.0 / 306.0,
        1.0 / 342.0,
        1.0 / 380.0,
        1.0 / 420.0,
    ];
    let mut c3 = 1.0;
    let mut i = 20_i32;
    while i >= 4 {
        c3 = 1.0 - x * PAIRS[(i - 1) as usize] * c3;
        i -= 2;
    }
    c3 = PAIRS[1] * c3;
    let mut c2 = 1.0;
    let mut i = 19_i32;
    while i >= 3 {
        c2 = 1.0 - x * PAIRS[(i - 1) as usize] * c2;
        i -= 2;
    }
    c2 = PAIRS[0] * c2;
    let c1 = 1.0 - x * c3;
    let c0 = 1.0 - x * c2;
    (c0, c1, c2, c3)
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: [f64; 3]) -> f64 {
    math::sqrt(dot(a, a))
}

#[cfg(any(feature = "std", feature = "libm"))]
fn normalize(a: [f64; 3]) -> Result<[f64; 3], EvalError> {
    let n = norm(a);
    if n == 0.0 || !n.is_finite() {
        return Err(EvalError::InvalidRecord);
    }
    Ok([a[0] / n, a[1] / n, a[2] / n])
}

fn clamp_bounded(x: f64, low: f64, high: f64) -> f64 {
    x.max(low).min(high)
}

/// Universal-variable two-body propagation (port of SPICE PROP2B).
fn prop2b(gm: f64, initial: RawState, dt: f64) -> Result<RawState, EvalError> {
    let pos = initial.position;
    let vel = initial.velocity;
    if !(gm > 0.0) || norm(pos) == 0.0 || norm(vel) == 0.0 {
        return Err(EvalError::InvalidRecord);
    }
    if dt == 0.0 {
        return Ok(initial);
    }
    let r0 = norm(pos);
    let rv = dot(pos, vel);
    let hvec = cross(pos, vel);
    let h2 = dot(hvec, hvec);
    if h2 == 0.0 {
        return Err(EvalError::InvalidRecord);
    }
    let tmp = cross(vel, hvec);
    let eqvec = [
        tmp[0] / gm - pos[0] / r0,
        tmp[1] / gm - pos[1] / r0,
        tmp[2] / gm - pos[2] / r0,
    ];
    let e = norm(eqvec);
    let q = h2 / (gm * (e + 1.0));
    let f = 1.0 - e;
    let b = math::sqrt(q / gm);
    let br0 = b * r0;
    let b2rv = b * b * rv;
    let bq = b * q;
    let qovr0 = q / r0;
    let maxc = 1.0_f64
        .max(br0.abs())
        .max(b2rv.abs())
        .max(bq.abs())
        .max((qovr0 / bq).abs());
    let bound = if f < 0.0 {
        let logmxc = math::log(maxc);
        let logdpm = math::log(f64::MAX / 2.0);
        let fixed = logdpm - logmxc;
        let rootf = math::sqrt(-f);
        let logf = math::log(-f);
        (fixed / rootf).min((fixed + 1.5 * logf) / rootf)
    } else {
        let logbnd = (math::log(1.5) + math::log(f64::MAX) - math::log(maxc)) / 3.0;
        math::exp(logbnd)
    };
    let kfun =
        |x: f64, c: (f64, f64, f64, f64)| x * (br0 * c.1 + x * (b2rv * c.2 + x * (bq * c.3)));
    let mut x = clamp_bounded(dt / bq, -bound, bound);
    let mut c = stmp03(f * x * x);
    let mut k = kfun(x, c);
    let (mut lower, mut upper);
    if dt < 0.0 {
        upper = 0.0;
        lower = x;
        while k > dt {
            upper = lower;
            lower *= 2.0;
            let oldx = x;
            x = clamp_bounded(lower, -bound, bound);
            if x == oldx {
                return Err(EvalError::InvalidRecord);
            }
            c = stmp03(f * x * x);
            k = kfun(x, c);
        }
    } else {
        lower = 0.0;
        upper = x;
        while k < dt {
            lower = upper;
            upper *= 2.0;
            let oldx = x;
            x = clamp_bounded(upper, -bound, bound);
            if x == oldx {
                return Err(EvalError::InvalidRecord);
            }
            c = stmp03(f * x * x);
            k = kfun(x, c);
        }
    }
    let _ = (lower, upper);
    let mut lo = lower;
    let mut hi = upper;
    let mid = 0.5 * (lo + hi);
    x = clamp_bounded(mid, lo, hi);
    c = stmp03(f * x * x);
    let mut count = 0_u32;
    let mut mostc = 1000_u32;
    while x > lo && x < hi && count < mostc {
        k = kfun(x, c);
        if k > dt {
            hi = x;
        } else if k < dt {
            lo = x;
        } else {
            hi = x;
            lo = x;
        }
        if mostc > 64 && hi != 0.0 && lo != 0.0 {
            mostc = 64;
            count = 0;
        }
        let mid = 0.5 * (lo + hi);
        x = clamp_bounded(mid, lo, hi);
        c = stmp03(f * x * x);
        count += 1;
    }
    let x2 = x * x;
    let x3 = x2 * x;
    let br = br0 * c.0 + x * (b2rv * c.1 + x * (bq * c.2));
    let pc = 1.0 - qovr0 * x2 * c.2;
    let vc = dt - bq * x3 * c.3;
    let pcdot = -(qovr0 / br) * x * c.1;
    let vcdot = 1.0 - bq / br * x2 * c.2;
    Ok(RawState {
        position: [
            pc * pos[0] + vc * vel[0],
            pc * pos[1] + vc * vel[1],
            pc * pos[2] + vc * vel[2],
        ],
        velocity: [
            pcdot * pos[0] + vcdot * vel[0],
            pcdot * pos[1] + vcdot * vel[1],
            pcdot * pos[2] + vcdot * vel[2],
        ],
    })
}

fn kepler_state_at(planes: &StatePlanes<'_>, index: usize) -> Result<RawState, EvalError> {
    let mut state = RawState::ZERO;
    for component in 0..3 {
        state.position[component] = planes
            .get(component, index)
            .ok_or(EvalError::InvalidRecord)?;
        state.velocity[component] = planes
            .get(component + 3, index)
            .ok_or(EvalError::InvalidRecord)?;
    }
    Ok(state)
}

fn eval_kepler(bank: &NumericBank<'_>, et: f64) -> Result<RawState, EvalError> {
    let planes = bank.state_planes().ok_or(EvalError::InvalidRecord)?;
    let n = planes.len();
    if n == 0 || bank.gm_km3_s2() <= 0.0 {
        return Err(EvalError::InvalidRecord);
    }
    let uniform = bank.has_flag(NUMERIC_FLAG_UNIFORM_GRID);
    let tags = bank.time_tags();
    if !uniform && tags.is_none() {
        return Err(EvalError::InvalidRecord);
    }
    let tag_at = |index: usize| -> Result<f64, EvalError> {
        if let Some(tags) = tags {
            tags.get(index).ok_or(EvalError::InvalidRecord)
        } else {
            Ok(bank.grid_init_sec() + index as f64 * bank.grid_step_sec())
        }
    };
    let less = if uniform {
        let first = tag_at(0)?;
        let last = tag_at(n - 1)?;
        if et <= first {
            0
        } else if et > last {
            n
        } else {
            let ratio = (et - bank.grid_init_sec()) / bank.grid_step_sec();
            let mut low = math::floor(ratio) as i64;
            if low < 0 {
                low = 0;
            }
            if low >= n as i64 {
                low = n as i64 - 1;
            }
            // Find the exact count of tags < et near the arithmetic guess.
            let mut index = low as usize;
            while index > 0 && tag_at(index)? >= et {
                index -= 1;
            }
            while index < n && tag_at(index)? < et {
                index += 1;
            }
            index
        }
    } else {
        let tags = tags.ok_or(EvalError::InvalidRecord)?;
        let mut low = 0_usize;
        let mut high = n;
        while low < high {
            let mid = low + (high - low) / 2;
            let value = tags.get(mid).ok_or(EvalError::InvalidRecord)?;
            if value < et {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        low
    };
    let (i1, i2, t1, t2) = if less == 0 {
        let t = tag_at(0)?;
        (0, 0, t, t)
    } else if less >= n {
        let t = tag_at(n - 1)?;
        (n - 1, n - 1, t, t)
    } else {
        let t1 = tag_at(less - 1)?;
        let t2 = tag_at(less)?;
        (less - 1, less, t1, t2)
    };
    let state1 = kepler_state_at(&planes, i1)?;
    let gm = bank.gm_km3_s2();
    if t1 == t2 {
        return prop2b(gm, state1, et - t1);
    }
    let state2 = kepler_state_at(&planes, i2)?;
    let s1 = prop2b(gm, state1, et - t1)?;
    let s2 = prop2b(gm, state2, et - t2)?;
    let denom = t2 - t1;
    let arg = (et - t1) * core::f64::consts::PI / denom;
    let dargdt = core::f64::consts::PI / denom;
    let (sin_arg, cos_arg) = math::sin_cos(arg);
    let w = 0.5 * cos_arg + 0.5;
    let dwdt = -0.5 * sin_arg * dargdt;
    let one_minus_w = 1.0 - w;
    let mut out = RawState::ZERO;
    for component in 0..3 {
        out.position[component] = w * s1.position[component] + one_minus_w * s2.position[component];
        out.velocity[component] = w * s1.velocity[component]
            + one_minus_w * s2.velocity[component]
            + dwdt * (s1.position[component] - s2.position[component]);
    }
    Ok(out)
}

// ------------------------------------------------------------------- Elements

#[cfg(any(feature = "std", feature = "libm"))]
fn rotate_about(vector: [f64; 3], axis: [f64; 3], theta: f64) -> [f64; 3] {
    let axis_norm = norm(axis);
    if axis_norm == 0.0 {
        return vector;
    }
    let x = [
        axis[0] / axis_norm,
        axis[1] / axis_norm,
        axis[2] / axis_norm,
    ];
    let projection = dot(vector, x);
    let p = [projection * x[0], projection * x[1], projection * x[2]];
    let v1 = [vector[0] - p[0], vector[1] - p[1], vector[2] - p[2]];
    let v2 = cross(x, v1);
    let (sin_t, cos_t) = math::sin_cos(theta);
    [
        p[0] + cos_t * v1[0] + sin_t * v2[0],
        p[1] + cos_t * v1[1] + sin_t * v2[1],
        p[2] + cos_t * v1[2] + sin_t * v2[2],
    ]
}

#[cfg(any(feature = "std", feature = "libm"))]
fn vector_separation(a: [f64; 3], b: [f64; 3]) -> f64 {
    let na = norm(a);
    let nb = norm(b);
    if na == 0.0 || nb == 0.0 {
        return 0.0;
    }
    let cosine = (dot(a, b) / (na * nb)).clamp(-1.0, 1.0);
    math::acos(cosine)
}

#[cfg(any(feature = "std", feature = "libm"))]
fn kpsolv(evec: [f64; 2]) -> f64 {
    let h = evec[0];
    let k = evec[1];
    let ecc2 = h * h + k * k;
    if ecc2 >= 1.0 {
        return 0.0;
    }
    let y0 = -h;
    let ecc = math::sqrt(ecc2);
    let (mut xl, mut xu) = if y0 > 0.0 {
        (-ecc, 0.0)
    } else if y0 < 0.0 {
        (0.0, ecc)
    } else {
        return 0.0;
    };
    let ratio = 1.0 / (1.0 - ecc);
    let maxit = (math::round(ratio) as i64).clamp(1, 32);
    let mut xm = 0.0;
    for _ in 0..maxit {
        xm = clamp_bounded(0.5 * (xl + xu), xl, xu);
        let (s, c) = math::sin_cos(xm);
        let yxm = xm - h * c - k * s;
        if yxm > 0.0 {
            xu = xm;
        } else {
            xl = xm;
        }
    }
    let mut x = xm;
    for _ in 0..5 {
        let (sinx, cosx) = math::sin_cos(x);
        let yx = x - h * cosx - k * sinx;
        let ypx = h * sinx + 1.0 - k * cosx;
        x -= yx / ypx;
    }
    x
}

#[cfg(any(feature = "std", feature = "libm"))]
fn kepleq(ml: f64, h: f64, k: f64) -> f64 {
    if h * h + k * k >= 0.81 {
        return 0.0;
    }
    let (sin_ml, cos_ml) = math::sin_cos(ml);
    let evec = [-h * cos_ml + k * sin_ml, h * sin_ml + k * cos_ml];
    ml + kpsolv(evec)
}

#[cfg(any(feature = "std", feature = "libm"))]
fn eval_elements_impl(params: &[f64], et: f64, state: &mut RawState) -> Result<(), EvalError> {
    if params.len() == 12 {
        // Type 17: equinoctial elements (port of SPKE17 + EQNCPV).
        let epoch = params[0];
        let eqel = &params[1..10];
        let a = eqel[0];
        let h0 = eqel[1];
        let k0 = eqel[2];
        let ecc = math::sqrt(h0 * h0 + k0 * k0);
        if a <= 0.0 || ecc > 0.9 {
            return Err(EvalError::InvalidRecord);
        }
        let rapole = params[10];
        let decpol = params[11];
        let (sa, ca) = math::sin_cos(rapole);
        let (sd, cd) = math::sin_cos(decpol);
        let dt = et - epoch;
        let dlpdt = eqel[6];
        let dlp = dt * dlpdt;
        let (san, can) = math::sin_cos(dlp);
        let h = h0 * can + k0 * san;
        let k = k0 * can - h0 * san;
        let nodedt = eqel[8];
        let node = dt * nodedt;
        let (sn, cn) = math::sin_cos(node);
        let p = eqel[4] * cn + eqel[5] * sn;
        let q = eqel[5] * cn - eqel[4] * sn;
        let mldt = eqel[7];
        let prate = dlpdt - nodedt;
        let b_denom = math::sqrt(1.0 - h * h - k * k);
        let b = 1.0 / (b_denom + 1.0);
        let di = 1.0 / (p * p + 1.0 + q * q);
        let vf = [(1.0 - p * p + q * q) * di, 2.0 * p * q * di, -2.0 * p * di];
        let vg = [2.0 * p * q * di, (p * p + 1.0 - q * q) * di, 2.0 * q * di];
        let two_pi = core::f64::consts::TAU;
        // Fortran MOD keeps the sign of the dividend; Rust `%` matches fmod.
        let ml = eqel[3] + ((mldt * dt) % two_pi);
        let eecan = kepleq(ml, h, k);
        let (sf, cf) = math::sin_cos(eecan);
        let x1 = a * ((1.0 - b * h * h) * cf + (h * k * b * sf - k));
        let y1 = a * ((1.0 - b * k * k) * sf + (h * k * b * cf - h));
        let rb = h * sf + k * cf;
        let r = a * (1.0 - rb);
        let ra = mldt * a * a / r;
        let dx1 = ra * (-sf + h * b * rb);
        let dy1 = ra * (cf - k * b * rb);
        let nfac = 1.0 - dlpdt / mldt;
        let dx = nfac * dx1 - prate * y1;
        let dy = nfac * dy1 + prate * x1;
        let xhold_pos = [
            x1 * vf[0] + y1 * vg[0],
            x1 * vf[1] + y1 * vg[1],
            x1 * vf[2] + y1 * vg[2],
        ];
        let temp = [-nodedt * xhold_pos[1], nodedt * xhold_pos[0], 0.0];
        let xhold_vel = [
            temp[0] + dx * vf[0] + dy * vg[0],
            temp[1] + dx * vf[1] + dy * vg[1],
            temp[2] + dx * vf[2] + dy * vg[2],
        ];
        // Rows of the equator -> inertial transformation.
        let transform = |v: [f64; 3]| -> [f64; 3] {
            [
                -sa * v[0] - ca * sd * v[1] + ca * cd * v[2],
                ca * v[0] - sa * sd * v[1] + sa * cd * v[2],
                cd * v[1] + sd * v[2],
            ]
        };
        state.position = transform(xhold_pos);
        state.velocity = transform(xhold_vel);
        Ok(())
    } else if params.len() == 17 {
        // Type 15: precessing conic (port of SPKE15).
        let epoch = params[0];
        let tp_raw = [params[1], params[2], params[3]];
        let pa_raw = [params[4], params[5], params[6]];
        let p = params[7];
        let ecc = params[8];
        let j2flg = params[9] as i64;
        let pv_raw = [params[10], params[11], params[12]];
        let gm = params[13];
        let oj2 = params[14];
        let rpl = params[15];
        if !(p > 0.0) || ecc < 0.0 || !(gm > 0.0) || rpl < 0.0 {
            return Err(EvalError::InvalidRecord);
        }
        let tp = normalize(tp_raw)?;
        let pa = normalize(pa_raw)?;
        let pv = normalize(pv_raw)?;
        if dot(pa, tp).abs() > 1e-5 {
            return Err(EvalError::InvalidRecord);
        }
        let near = p / (ecc + 1.0);
        let speed = math::sqrt(gm / p) * (ecc + 1.0);
        let state0_pos = [near * pa[0], near * pa[1], near * pa[2]];
        let cross_tp_pa = cross(tp, pa);
        let state0_vel = [
            speed * cross_tp_pa[0],
            speed * cross_tp_pa[1],
            speed * cross_tp_pa[2],
        ];
        let dt = et - epoch;
        let mut propagated = prop2b(
            gm,
            RawState {
                position: state0_pos,
                velocity: state0_vel,
            },
            dt,
        )?;
        if j2flg != 3 && oj2 != 0.0 && ecc < 1.0 && near > rpl {
            let oneme2 = 1.0 - ecc * ecc;
            let dmdt = oneme2 / p * math::sqrt(gm * oneme2 / p);
            let manom = dmdt * dt;
            let two_pi = core::f64::consts::TAU;
            let mut theta = manom % two_pi;
            if theta.abs() > core::f64::consts::PI {
                theta -= two_pi.copysign(theta);
            }
            let k2pi = manom - theta;
            let mut ta = vector_separation(pa, propagated.position);
            ta = ta.copysign(theta);
            ta += k2pi;
            let cosinc = dot(pv, tp);
            let z = ta * 1.5 * oj2 * (rpl / p) * (rpl / p);
            let dnode = -z * cosinc;
            let dperi = z * (cosinc * cosinc * 2.5 - 0.5);
            if j2flg != 1 {
                propagated.position = rotate_about(propagated.position, tp, dperi);
                propagated.velocity = rotate_about(propagated.velocity, tp, dperi);
            }
            if j2flg != 2 {
                propagated.position = rotate_about(propagated.position, pv, dnode);
                propagated.velocity = rotate_about(propagated.velocity, pv, dnode);
            }
        }
        *state = propagated;
        Ok(())
    } else {
        Err(EvalError::InvalidRecord)
    }
}

fn eval_elements(bank: &NumericBank<'_>, et: f64) -> Result<RawState, EvalError> {
    #[cfg(any(feature = "std", feature = "libm"))]
    {
        let elements = bank.aux_params().ok_or(EvalError::InvalidRecord)?;
        let count = elements.len();
        if count != 12 && count != 17 {
            return Err(EvalError::InvalidRecord);
        }
        let mut params = [0.0_f64; 17];
        for (index, slot) in params.iter_mut().enumerate().take(count) {
            *slot = elements.get(index).ok_or(EvalError::InvalidRecord)?;
        }
        let mut state = RawState::ZERO;
        eval_elements_impl(&params[..count], et, &mut state)?;
        Ok(state)
    }
    #[cfg(not(any(feature = "std", feature = "libm")))]
    {
        let _ = et;
        Err(EvalError::UnsupportedEncoding {
            encoding: bank.encoding().id(),
        })
    }
}
