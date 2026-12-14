//! Decoded series, the audit view, and the derived linear-phase cache.
//!
//! The container stores each ELP file as one `term_schema = 3` SoA bank
//! (amplitude, phase, multipliers, source coefficients, calibration, period).
//! [`SeriesView`] keeps the raw column bytes so the kernels can read them
//! without per-accessor overhead; [`SeriesAudit`] is the public, ergonomic view
//! used by tests and by users who want to inspect a term.
//!
//! # Linear-phase cache
//!
//! 35 227 of the 37 872 terms (93 %) come from perturbation series whose
//! argument polynomials stop at `t^1`. For those the phase is *linear*:
//!
//! ```text
//! y_i(t) = B_i + sum_j m_ij * (c_j0 + c_j1 t) = phi0_i + phi1_i * t
//! ```
//!
//! so `phi0`/`phi1`/`A_eff` can be precomputed at load time and the hot loop
//! degenerates to two multiply-adds, one `sin_cos`, and two multiply-adds for
//! the derivative — the same reduction the official `ELP82B_2` performs with its
//! `zone`/`per*` arrays, and the shape of `octant-data`'s `LinearPhaseBank`
//! (`term_schema = 5`). The cache is built by [`crate::Elp82b::from_bytes`] with
//! the `linear-phase` feature (default) and costs about 845 KiB for the shipped
//! data.

use alloc::{vec, vec::Vec};

use crate::bytes::{f64_at, i16_at};
use crate::model::{ARG_COUNT, ARG_NAMES, ARG_POLY, CAL_DELTAS};

/// One decoded ELP series.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SeriesView<'a> {
    /// ELP file number (`series_id`, 1..36).
    pub(crate) series_id: u16,
    /// Coordinate index: 1 = longitude (arcsec), 2 = latitude (arcsec),
    /// 3 = distance (km).
    pub(crate) coordinate: u8,
    /// Amplitude power of `t` (`0..=2`).
    pub(crate) t_power: u8,
    /// `true` for a cosine series (ELP3 and its 3-aligned siblings).
    pub(crate) cosine: bool,
    /// Argument polynomial degree (`4` for the main problem, `1` otherwise).
    pub(crate) arg_max_power: u8,
    /// Fundamental argument identifiers, in multiplier order.
    pub(crate) arg_ids: [u8; ARG_COUNT],
    /// Number of used entries of [`SeriesView::arg_ids`].
    pub(crate) arg_count: usize,
    /// Number of terms.
    pub(crate) count: usize,
    amplitudes: &'a [u8],
    phases: &'a [u8],
    multipliers: &'a [u8],
    coefficients: Option<&'a [u8]>,
    calibration_bias: Option<&'a [u8]>,
    calibration_partials: Option<&'a [u8]>,
    periods: Option<&'a [u8]>,
}

impl<'a> SeriesView<'a> {
    /// Builds a view from a decoded container section.
    pub(crate) fn from_section(
        section: octant_data::Section<'a>,
        bank: &octant_data::TermBank<'a>,
    ) -> Option<Self> {
        let mut arg_ids = [0_u8; ARG_COUNT];
        arg_ids.copy_from_slice(&section.arg_ids[..ARG_COUNT]);
        Some(Self {
            series_id: section.series_id,
            coordinate: section.coordinate,
            t_power: section.alpha,
            cosine: section.kind == KIND_COSINE,
            arg_max_power: section.arg_max_power,
            arg_ids,
            arg_count: usize::from(section.arg_count),
            count: bank.len(),
            amplitudes: bank.amplitudes()?.as_bytes(),
            phases: bank.phases()?.as_bytes(),
            multipliers: bank.multipliers()?.as_bytes(),
            coefficients: bank.coefficients().map(|array| array.as_bytes()),
            calibration_bias: bank.calibration_biases().map(|array| array.as_bytes()),
            calibration_partials: bank.calibration_partials().map(|array| array.as_bytes()),
            periods: bank.periods().map(|array| array.as_bytes()),
        })
    }

    /// Amplitude `A` of term `index`.
    #[inline(always)]
    pub(crate) fn amplitude(&self, index: usize) -> f64 {
        f64_at(self.amplitudes, index)
    }

    /// Phase `B` of term `index`, radians.
    #[inline(always)]
    pub(crate) fn phase(&self, index: usize) -> f64 {
        f64_at(self.phases, index)
    }

    /// Multiplier of fundamental argument `arg` for term `index`.
    #[inline(always)]
    pub(crate) fn multiplier(&self, index: usize, arg: usize) -> i16 {
        i16_at(self.multipliers, arg * self.count + index)
    }

    /// Raw amplitude column bytes.
    #[inline(always)]
    #[cfg_attr(not(all(feature = "simd", target_arch = "x86_64")), allow(dead_code))]
    pub(crate) fn amplitude_bytes(&self) -> &'a [u8] {
        self.amplitudes
    }

    /// Raw phase column bytes.
    #[inline(always)]
    pub(crate) fn phase_bytes(&self) -> &'a [u8] {
        self.phases
    }

    /// Raw multiplier rows (`m[j*count + i]`, little-endian `i16`).
    #[inline(always)]
    pub(crate) fn multiplier_bytes(&self) -> &'a [u8] {
        self.multipliers
    }

    /// Raw constant calibration-bias column, if calibrated.
    #[inline(always)]
    #[cfg_attr(not(all(feature = "simd", target_arch = "x86_64")), allow(dead_code))]
    pub(crate) fn calibration_bias_bytes(&self) -> Option<&'a [u8]> {
        self.calibration_bias
    }

    /// Raw calibration partial-derivative rows, if calibrated.
    #[inline(always)]
    #[cfg_attr(not(all(feature = "simd", target_arch = "x86_64")), allow(dead_code))]
    pub(crate) fn calibration_partials_bytes(&self) -> Option<&'a [u8]> {
        self.calibration_partials
    }

    /// Effective amplitude of term `index` for the fixed DE200/LE200 deltas.
    ///
    /// `A_eff = A + cal.b + sum(partials[k] * Delta[k])`, with the partials
    /// ordered `DELNU, DELNP, DELG, DELE, DELEP`.
    #[inline]
    pub(crate) fn effective_amplitude(&self, index: usize) -> f64 {
        let raw = self.amplitude(index);
        match (self.calibration_bias, self.calibration_partials) {
            (Some(bias), Some(partials)) => {
                let mut value = raw + f64_at(bias, index);
                for (parameter, delta) in CAL_DELTAS.iter().enumerate() {
                    value += f64_at(partials, parameter * self.count + index) * delta;
                }
                value
            }
            _ => raw,
        }
    }

    /// Number of source coefficient columns (B1..B6).
    #[inline]
    pub(crate) fn coefficient_count(&self) -> usize {
        match self.coefficients {
            Some(bytes) if self.count > 0 => bytes.len() / (8 * self.count),
            _ => 0,
        }
    }

    /// Source coefficient `coef` of term `index` (audit only).
    #[inline]
    pub(crate) fn coefficient(&self, index: usize, coef: usize) -> f64 {
        match self.coefficients {
            Some(bytes) => f64_at(bytes, coef * self.count + index),
            None => f64::NAN,
        }
    }

    /// Optional period of term `index`, years (audit only).
    #[inline]
    pub(crate) fn period(&self, index: usize) -> Option<f64> {
        self.periods.map(|bytes| f64_at(bytes, index))
    }
}

/// Read-only audit view of one ELP series.
///
/// The main API only exposes positions; this view exists so tests, the
/// converter's checks and downstream audits can inspect individual terms
/// (`A`, `A_eff`, phase, multipliers, source coefficients, period).
#[derive(Clone, Copy, Debug)]
pub struct SeriesAudit<'a> {
    pub(crate) series: &'a SeriesView<'a>,
}

impl SeriesAudit<'_> {
    /// ELP file number (1..36).
    #[must_use]
    pub fn id(&self) -> u16 {
        self.series.series_id
    }

    /// Coordinate: 1 = longitude, 2 = latitude, 3 = distance.
    #[must_use]
    pub fn coordinate(&self) -> u8 {
        self.series.coordinate
    }

    /// Amplitude power of `t`.
    #[must_use]
    pub fn t_power(&self) -> u8 {
        self.series.t_power
    }

    /// Whether the series is a cosine series.
    #[must_use]
    pub fn is_cosine(&self) -> bool {
        self.series.cosine
    }

    /// Argument polynomial degree.
    #[must_use]
    pub fn arg_max_power(&self) -> u8 {
        self.series.arg_max_power
    }

    /// Fundamental argument identifiers.
    #[must_use]
    pub fn arg_ids(&self) -> &[u8] {
        &self.series.arg_ids[..self.series.arg_count]
    }

    /// Fundamental argument names, in multiplier order.
    #[must_use]
    pub fn arg_names(&self) -> Vec<&'static str> {
        self.arg_ids()
            .iter()
            .map(|&id| ARG_NAMES[usize::from(id)])
            .collect()
    }

    /// Number of terms.
    #[must_use]
    pub fn len(&self) -> usize {
        self.series.count
    }

    /// Whether the series is empty (never true for the official data).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.series.count == 0
    }

    /// Multiplier of argument `arg` for term `index`.
    #[must_use]
    pub fn multiplier(&self, index: usize, arg: usize) -> i16 {
        self.series.multiplier(index, arg)
    }

    /// Raw amplitude `A`.
    #[must_use]
    pub fn amplitude(&self, index: usize) -> f64 {
        self.series.amplitude(index)
    }

    /// Calibrated amplitude `A_eff` (equals `A` for uncalibrated series).
    #[must_use]
    pub fn effective_amplitude(&self, index: usize) -> f64 {
        self.series.effective_amplitude(index)
    }

    /// Phase `B`, radians.
    #[must_use]
    pub fn phase(&self, index: usize) -> f64 {
        self.series.phase(index)
    }

    /// Source coefficients `B1..B6` (empty for perturbations).
    #[must_use]
    pub fn coefficients(&self, index: usize) -> Vec<f64> {
        (0..self.series.coefficient_count())
            .map(|coefficient| self.series.coefficient(index, coefficient))
            .collect()
    }

    /// Optional period of the term, years (audit only; not used in evaluation).
    #[must_use]
    pub fn period(&self, index: usize) -> Option<f64> {
        self.series.period(index)
    }

    /// Index of the first term with the given multipliers, if present.
    ///
    /// Missing trailing arguments are treated as zero.
    #[must_use]
    pub fn find_term(&self, multipliers: &[i16]) -> Option<usize> {
        (0..self.series.count).find(|&index| {
            multipliers
                .iter()
                .enumerate()
                .all(|(arg, &value)| self.series.multiplier(index, arg) == value)
                && (multipliers.len()..self.series.arg_count)
                    .all(|arg| self.series.multiplier(index, arg) == 0)
        })
    }
}

/// One perturbation series reduced to linear phases.
#[derive(Clone, Debug)]
pub(crate) struct LinearSeries {
    /// Coordinate: 0 = longitude, 1 = latitude, 2 = distance.
    pub(crate) coordinate: usize,
    /// Amplitude power of `t`.
    pub(crate) t_power: u8,
    /// `A * cos(y)` instead of `A * sin(y)`.
    pub(crate) cosine: bool,
    /// Phase at `t = 0`, radians.
    pub(crate) phi0: Vec<f64>,
    /// Phase rate, radians per Julian century.
    pub(crate) phi1: Vec<f64>,
    /// Effective amplitudes.
    pub(crate) amplitude: Vec<f64>,
}

/// Derived linear-phase cache over the perturbation series.
#[derive(Clone, Debug)]
pub(crate) struct LinearCache {
    pub(crate) series: Vec<LinearSeries>,
    /// Section indices evaluated by the cache (skipped by the direct kernel).
    pub(crate) covered: Vec<bool>,
    pub(crate) terms: usize,
}

impl LinearCache {
    /// Builds the cache from the decoded series.
    #[cfg_attr(not(feature = "linear-phase"), allow(dead_code))]
    pub(crate) fn build(views: &[SeriesView<'_>]) -> Self {
        let mut series = Vec::new();
        let mut covered = vec![false; views.len()];
        let mut terms = 0;

        for (section, view) in views.iter().enumerate() {
            if view.arg_max_power > 1 {
                continue;
            }
            covered[section] = true;
            terms += view.count;
            let count = view.count;
            let mut phi0 = Vec::with_capacity(count);
            let mut phi1 = Vec::with_capacity(count);
            let mut amplitude = Vec::with_capacity(count);
            let linear = view.arg_max_power >= 1;
            for index in 0..count {
                let mut phase0 = view.phase(index);
                let mut phase1 = 0.0;
                for (position, &argument) in view.arg_ids[..view.arg_count].iter().enumerate() {
                    let multiplier = f64::from(view.multiplier(index, position));
                    let poly = ARG_POLY[usize::from(argument)];
                    phase0 += multiplier * poly[0];
                    if linear {
                        phase1 += multiplier * poly[1];
                    }
                }
                phi0.push(phase0);
                phi1.push(phase1);
                amplitude.push(view.effective_amplitude(index));
            }
            series.push(LinearSeries {
                coordinate: usize::from(view.coordinate) - 1,
                t_power: view.t_power,
                cosine: view.cosine,
                phi0,
                phi1,
                amplitude,
            });
        }

        Self {
            series,
            covered,
            terms,
        }
    }

    /// Number of terms carried by the cache.
    #[must_use]
    pub(crate) fn term_count(&self) -> usize {
        self.terms
    }

    /// Returns whether `section` is evaluated by the cache.
    #[inline]
    pub(crate) fn covers(&self, section: usize) -> bool {
        self.covered.get(section).copied().unwrap_or(false)
    }
}

/// Container kind identifiers used by the theory-level validation.
pub(crate) mod wire {
    /// Series kind: `A * sin(B + sum(m*arg)) * t^alpha`.
    pub(crate) const KIND_SINE: u8 = 2;
    /// Series kind: `A * cos(B + sum(m*arg)) * t^alpha`.
    pub(crate) const KIND_COSINE: u8 = 3;
}

pub(crate) use wire::{KIND_COSINE, KIND_SINE};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_ids() {
        assert_eq!(KIND_SINE, 2);
        assert_eq!(KIND_COSINE, 3);
    }

    #[test]
    fn i16_multiplier_layout_matches_the_bank() {
        // `m[j*count + i]` — checked against a hand-built column.
        let mut column = Vec::new();
        for value in [0_i16, 1, -2, 3, 4, -5] {
            column.extend_from_slice(&value.to_le_bytes());
        }
        // count = 2, arg 0 = [0, 1], arg 1 = [-2, 3], arg 2 = [4, -5].
        let read = |arg: usize, index: usize| i16_at(&column, arg * 2 + index);
        assert_eq!(read(0, 0), 0);
        assert_eq!(read(0, 1), 1);
        assert_eq!(read(1, 0), -2);
        assert_eq!(read(1, 1), 3);
        assert_eq!(read(2, 1), -5);
    }
}
