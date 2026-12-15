//! Decoded series and the public audit view.
//!
//! The schema-6 revision-3 container stores the theory in two shapes:
//!
//! * the main problem (ELP1–3) as one multi-argument bank per section: raw `A`,
//!   phase `B`, `i16` multipliers, the six source coefficients `B1..B6`,
//!   `cal.b` and the five DE200/LE200 calibration partials. The published data
//!   omit the all-zero phase and bias planes through `BANK_FLAG_ZERO_B` and
//!   `BANK_FLAG_ZERO_CAL_B`; the calibration partials remain present and
//!   still alter the effective amplitudes;
//! * every perturbation series (ELP4–36) as a linear per-term bank:
//!   `S*sin(phi0 + phi1*t) + C*cos(phi0 + phi1*t)`, with `S = A`, `C = 0`
//!   (omitted through `BANK_FLAG_ZERO_C`) and `phi0`/`phi1` already reduced to
//!   Julian centuries by the converter.
//!
//! [`MainSeries`] keeps the borrowed [`MultiArgView`] plus the calibrated
//! amplitudes (they do not depend on the date), and [`LinearSeries`] keeps the
//! four amplitude/phase planes. [`SeriesAudit`] is the public, ergonomic view
//! used by tests and by users who want to inspect a term.

use alloc::vec::Vec;

use octant_data::{F64Array, LinearView, MultiArgView};

use crate::model::{ARG_COUNT, ARG_NAMES, CAL_DELTAS};

/// A borrowed or, on a foreign-endian host, decoded `f64` plane.
///
/// `F64Array::as_slice` is zero-copy only on a little-endian target with the
/// required alignment. The bank planes are 64-byte aligned in practice, so the
/// shipped data is always borrowed; the owned fallback keeps other hosts
/// correct without an allocation in the evaluation path.
#[derive(Clone, Debug)]
pub(crate) enum Plane<'a> {
    /// Native slice into the container.
    Borrowed(&'a [f64]),
    /// Decoded copy.
    Owned(Vec<f64>),
    /// Logical all-zero plane (`ZERO_C`/`ZERO_B`/...): no bytes, no allocation.
    Zero(usize),
}

impl<'a> Plane<'a> {
    fn from_array(array: F64Array<'a>) -> Self {
        if array.is_zero() {
            return Self::Zero(array.len());
        }
        match array.as_slice() {
            Some(slice) => Self::Borrowed(slice),
            None => Self::Owned(array.iter().collect()),
        }
    }

    /// Returns the plane as a native slice.
    ///
    /// A zero plane has no backing slice and returns `&[]`; callers must use
    /// [`Plane::get`] or [`Plane::len`] when a zero plane is possible.
    #[inline(always)]
    pub(crate) fn as_slice(&self) -> &[f64] {
        match self {
            Self::Borrowed(slice) => slice,
            Self::Owned(values) => values,
            Self::Zero(_) => &[],
        }
    }

    /// Returns the element at `index`, or `None` when out of bounds.
    #[inline]
    pub(crate) fn get(&self, index: usize) -> Option<f64> {
        match self {
            Self::Borrowed(slice) => slice.get(index).copied(),
            Self::Owned(values) => values.get(index).copied(),
            Self::Zero(len) => (index < *len).then_some(0.0),
        }
    }

    /// Returns whether the plane is a logical all-zero plane.
    #[inline]
    pub(crate) fn is_zero(&self) -> bool {
        matches!(self, Self::Zero(_))
    }

    /// Returns the number of values.
    #[inline]
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Borrowed(slice) => slice.len(),
            Self::Owned(values) => values.len(),
            Self::Zero(len) => *len,
        }
    }
}

/// Metadata common to both bank shapes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SeriesMeta {
    /// ELP file number.
    pub(crate) series_id: u16,
    /// Coordinate index: 1 = longitude, 2 = latitude, 3 = distance.
    pub(crate) coordinate: u8,
    /// Amplitude power of `t`.
    pub(crate) t_power: u8,
    /// Whether the section is declared as a cosine series.
    pub(crate) cosine: bool,
    /// Argument polynomial degree.
    pub(crate) arg_max_power: u8,
    /// Fundamental argument identifiers, in multiplier order.
    pub(crate) arg_ids: [u8; ARG_COUNT],
    /// Number of used entries of [`SeriesMeta::arg_ids`].
    pub(crate) arg_count: usize,
}

/// One main-problem series (ELP1–3): a multi-argument bank.
#[derive(Clone, Debug)]
pub(crate) struct MainSeries<'a> {
    /// ELP file number (`series_id`, 1..=3).
    pub(crate) series_id: u16,
    /// Coordinate index: 1 = longitude (arcsec), 2 = latitude (arcsec),
    /// 3 = distance (km).
    pub(crate) coordinate: u8,
    /// Amplitude power of `t` (`0` for the main problem).
    pub(crate) t_power: u8,
    /// `true` for the ELP3 cosine series.
    pub(crate) cosine: bool,
    /// Argument polynomial degree (`4` for the main problem).
    pub(crate) arg_max_power: u8,
    /// Fundamental argument identifiers, in multiplier order.
    pub(crate) arg_ids: [u8; ARG_COUNT],
    /// Number of used entries of [`MainSeries::arg_ids`].
    pub(crate) arg_count: usize,
    /// Number of source coefficient columns (B1..B6).
    pub(crate) coefficient_count: usize,
    /// Effective amplitudes `A_eff`, one per term.
    amplitudes: Vec<f64>,
    view: MultiArgView<'a>,
}

impl<'a> MainSeries<'a> {
    /// Builds the series from a validated multi-argument view.
    pub(crate) fn new(meta: SeriesMeta, view: MultiArgView<'a>) -> Self {
        let amplitudes = (0..view.len())
            .map(|index| effective_amplitude(&view, index))
            .collect();
        let coefficient_count = usize::from(view.coefficient_count());
        Self {
            series_id: meta.series_id,
            coordinate: meta.coordinate,
            t_power: meta.t_power,
            cosine: meta.cosine,
            arg_max_power: meta.arg_max_power,
            arg_ids: meta.arg_ids,
            arg_count: meta.arg_count,
            coefficient_count,
            amplitudes,
            view,
        }
    }

    /// Number of terms.
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.view.len()
    }

    /// The borrowed multi-argument bank.
    #[inline]
    pub(crate) fn view(&self) -> &MultiArgView<'a> {
        &self.view
    }

    /// The effective amplitudes, one per term.
    #[inline]
    pub(crate) fn amplitudes(&self) -> &[f64] {
        &self.amplitudes
    }

    /// Raw amplitude `A` of term `index`.
    #[inline]
    fn amplitude(&self, index: usize) -> f64 {
        self.view.amplitude(index).unwrap_or(f64::NAN)
    }

    /// Calibrated amplitude `A_eff` of term `index`.
    #[inline]
    fn effective_amplitude(&self, index: usize) -> f64 {
        self.amplitudes.get(index).copied().unwrap_or(f64::NAN)
    }

    /// Phase `B` of term `index`, radians.
    #[inline]
    fn phase(&self, index: usize) -> f64 {
        self.view.phase(index).unwrap_or(f64::NAN)
    }

    /// Multiplier of fundamental argument `arg` for term `index`.
    #[inline]
    fn multiplier(&self, index: usize, arg: usize) -> i16 {
        self.view.multiplier(index, arg).unwrap_or(0)
    }

    /// Source coefficient `coef` of term `index` (audit only).
    #[inline]
    fn coefficient(&self, index: usize, coef: usize) -> f64 {
        self.view.coefficient(index, coef).unwrap_or(f64::NAN)
    }

    /// Index of the first term with the given multipliers, if present.
    fn find_term(&self, multipliers: &[i16]) -> Option<usize> {
        (0..self.len()).find(|&index| {
            multipliers
                .iter()
                .enumerate()
                .all(|(arg, &value)| self.multiplier(index, arg) == value)
                && (multipliers.len()..self.arg_count).all(|arg| self.multiplier(index, arg) == 0)
        })
    }
}

/// One perturbation series (ELP4–36): a linear per-term bank.
#[derive(Clone, Debug)]
pub(crate) struct LinearSeries<'a> {
    /// ELP file number (`series_id`, 4..=36).
    pub(crate) series_id: u16,
    /// Coordinate index: 1 = longitude, 2 = latitude, 3 = distance.
    pub(crate) coordinate: u8,
    /// Amplitude power of `t` (`0..=2`).
    pub(crate) t_power: u8,
    /// Section kind: `true` for a cosine section (never set by the shipped data).
    pub(crate) cosine: bool,
    /// Argument polynomial degree (`1` for the perturbations).
    pub(crate) arg_max_power: u8,
    /// Fundamental argument identifiers (audit metadata; the reduced phases
    /// already include the argument values).
    pub(crate) arg_ids: [u8; ARG_COUNT],
    /// Number of used entries of [`LinearSeries::arg_ids`].
    pub(crate) arg_count: usize,
    /// Sine amplitudes `S`.
    s: Plane<'a>,
    /// Cosine amplitudes `C`.
    c: Plane<'a>,
    /// Phase at `t = 0`, radians.
    phi0: Plane<'a>,
    /// Phase rate, radians per Julian century.
    phi1: Plane<'a>,
    /// Whether the sine plane contributes at all. A `ZERO_S` bank skips the
    /// sine pass instead of reading the logical zero plane as a slice.
    pub(crate) has_sine: bool,
    /// Whether the cosine plane contributes at all. The shipped data sets
    /// `ZERO_C`, so the kernel never reads a cosine plane or runs the second
    /// pass.
    pub(crate) has_cosine: bool,
}

impl<'a> LinearSeries<'a> {
    /// Builds the series from a validated per-term linear view.
    pub(crate) fn new(meta: SeriesMeta, view: LinearView<'a>) -> Self {
        let s = Plane::from_array(view.sine_plane());
        let c = if view.has_cosine_plane() {
            Plane::from_array(view.cosine_plane())
        } else {
            Plane::Zero(view.len())
        };
        let phi0 = Plane::from_array(view.phase0_plane());
        let phi1 = Plane::from_array(view.phase1_plane());
        let has_sine = !s.is_zero();
        let has_cosine = !c.is_zero() && c.as_slice().iter().any(|value| *value != 0.0);
        Self {
            series_id: meta.series_id,
            coordinate: meta.coordinate,
            t_power: meta.t_power,
            cosine: meta.cosine,
            arg_max_power: meta.arg_max_power,
            arg_ids: meta.arg_ids,
            arg_count: meta.arg_count,
            s,
            c,
            phi0,
            phi1,
            has_sine,
            has_cosine,
        }
    }

    /// Number of terms.
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.s.len()
    }

    /// Sine amplitudes `S`.
    #[inline]
    pub(crate) fn sine(&self) -> &[f64] {
        self.s.as_slice()
    }

    /// Cosine amplitudes `C`.
    #[inline]
    pub(crate) fn cosine_plane(&self) -> &[f64] {
        self.c.as_slice()
    }

    /// Phase at `t = 0`.
    #[inline]
    pub(crate) fn phase0(&self) -> &[f64] {
        self.phi0.as_slice()
    }

    /// Phase rate per Julian century.
    #[inline]
    pub(crate) fn phase1(&self) -> &[f64] {
        self.phi1.as_slice()
    }

    /// Sine amplitude of term `index`.
    #[inline]
    fn amplitude(&self, index: usize) -> f64 {
        self.s.get(index).unwrap_or(f64::NAN)
    }

    /// Cosine amplitude of term `index` (`0.0` for a `ZERO_C` plane in range).
    #[inline]
    fn cosine_amplitude(&self, index: usize) -> f64 {
        self.c.get(index).unwrap_or(f64::NAN)
    }

    /// Phase at `t = 0` of term `index`.
    #[inline]
    fn phase(&self, index: usize) -> f64 {
        self.phi0.get(index).unwrap_or(f64::NAN)
    }

    /// Phase rate of term `index`.
    #[inline]
    fn phase_rate(&self, index: usize) -> f64 {
        self.phi1.get(index).unwrap_or(f64::NAN)
    }
}

/// Computes `A_eff = A + cal.b + Σ partials[k] * Δ[k]`.
///
/// A `ZERO_CAL_B` calibrated bank still returns `Some(0.0)` from
/// `calibration_bias`, so the bias term is zero while the required partial
/// plane keeps contributing.
fn effective_amplitude(view: &MultiArgView<'_>, index: usize) -> f64 {
    let raw = view.amplitude(index).unwrap_or(f64::NAN);
    let Some(bias) = view.calibration_bias(index) else {
        return raw;
    };
    let mut value = raw + bias;
    for (parameter, delta) in CAL_DELTAS.iter().enumerate() {
        if let Some(partial) = view.calibration_partial(index, parameter) {
            value += partial * delta;
        }
    }
    value
}

/// Internal discriminator of the two container shapes.
#[derive(Clone, Copy, Debug)]
pub(crate) enum SeriesRef<'a> {
    /// Main problem, ELP1–3.
    Main(&'a MainSeries<'a>),
    /// Perturbation series, ELP4–36.
    Linear(&'a LinearSeries<'a>),
}

/// Read-only audit view of one ELP series.
///
/// The main problem exposes the raw and calibrated amplitude, the phase, the
/// multipliers and the source coefficients. A linear perturbation series
/// exposes `S`, `C`, `phi0` and `phi1`; the multiplier, coefficient and period
/// columns do not exist in a schema-6 linear bank, so the corresponding
/// accessors are `None`/empty.
///
/// Obtained from [`Elp82b::series`](crate::Elp82b::series); the reference is
/// valid as long as the dataset borrows the container bytes.
///
/// # Examples
///
/// ```no_run
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # #[cfg(all(feature = "std", feature = "mmap"))]
/// # {
/// use octant_elp2000::File;
///
/// let file = File::open_from_env()?;
/// let moon = file.dataset()?;
/// let elp1 = moon.series(1).expect("ELP1");
/// assert_eq!(elp1.id(), 1);
/// assert_eq!(elp1.arg_max_power(), 4);
/// assert!(elp1.is_main());
/// # }
/// # Ok(())
/// # }
/// # #[cfg(not(all(feature = "std", feature = "mmap")))]
/// # fn main() {}
/// ```
#[derive(Clone, Copy, Debug)]
pub struct SeriesAudit<'a> {
    pub(crate) series: SeriesRef<'a>,
}

impl SeriesAudit<'_> {
    /// ELP file number (1..36).
    #[must_use]
    pub fn id(&self) -> u16 {
        match self.series {
            SeriesRef::Main(series) => series.series_id,
            SeriesRef::Linear(series) => series.series_id,
        }
    }

    /// Coordinate: 1 = longitude, 2 = latitude, 3 = distance.
    #[must_use]
    pub fn coordinate(&self) -> u8 {
        match self.series {
            SeriesRef::Main(series) => series.coordinate,
            SeriesRef::Linear(series) => series.coordinate,
        }
    }

    /// Amplitude power of `t`.
    #[must_use]
    pub fn t_power(&self) -> u8 {
        match self.series {
            SeriesRef::Main(series) => series.t_power,
            SeriesRef::Linear(series) => series.t_power,
        }
    }

    /// Whether the section is declared as a cosine series.
    #[must_use]
    pub fn is_cosine(&self) -> bool {
        match self.series {
            SeriesRef::Main(series) => series.cosine,
            SeriesRef::Linear(series) => series.cosine,
        }
    }

    /// Whether this is a main-problem (multi-argument) series.
    #[must_use]
    pub fn is_main(&self) -> bool {
        matches!(self.series, SeriesRef::Main(_))
    }

    /// Whether this is a linear perturbation series.
    #[must_use]
    pub fn is_linear(&self) -> bool {
        matches!(self.series, SeriesRef::Linear(_))
    }

    /// Argument polynomial degree.
    #[must_use]
    pub fn arg_max_power(&self) -> u8 {
        match self.series {
            SeriesRef::Main(series) => series.arg_max_power,
            SeriesRef::Linear(series) => series.arg_max_power,
        }
    }

    /// Fundamental argument identifiers.
    #[must_use]
    pub fn arg_ids(&self) -> &[u8] {
        match self.series {
            SeriesRef::Main(series) => &series.arg_ids[..series.arg_count],
            SeriesRef::Linear(series) => &series.arg_ids[..series.arg_count],
        }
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
        match self.series {
            SeriesRef::Main(series) => series.len(),
            SeriesRef::Linear(series) => series.len(),
        }
    }

    /// Whether the series is empty (never true for the official data).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Raw amplitude `A` for the main problem, sine amplitude `S` for a linear
    /// perturbation series.
    #[must_use]
    pub fn amplitude(&self, index: usize) -> f64 {
        match self.series {
            SeriesRef::Main(series) => series.amplitude(index),
            SeriesRef::Linear(series) => series.amplitude(index),
        }
    }

    /// Cosine amplitude `C` of a linear perturbation series (`0` for the main
    /// problem, whose bank has no cosine plane).
    #[must_use]
    pub fn cosine_amplitude(&self, index: usize) -> f64 {
        match self.series {
            SeriesRef::Main(_) => 0.0,
            SeriesRef::Linear(series) => series.cosine_amplitude(index),
        }
    }

    /// Calibrated amplitude `A_eff` (equals `A` for perturbations).
    #[must_use]
    pub fn effective_amplitude(&self, index: usize) -> f64 {
        match self.series {
            SeriesRef::Main(series) => series.effective_amplitude(index),
            SeriesRef::Linear(series) => series.amplitude(index),
        }
    }

    /// Phase `B` of a main term, or `phi0` of a linear term, radians.
    #[must_use]
    pub fn phase(&self, index: usize) -> f64 {
        match self.series {
            SeriesRef::Main(series) => series.phase(index),
            SeriesRef::Linear(series) => series.phase(index),
        }
    }

    /// Phase rate `phi1` of a linear term, radians per Julian century.
    ///
    /// `None` for the main problem, whose phase is a degree-4 polynomial.
    #[must_use]
    pub fn phase_rate(&self, index: usize) -> Option<f64> {
        match self.series {
            SeriesRef::Main(_) => None,
            SeriesRef::Linear(series) => Some(series.phase_rate(index)),
        }
    }

    /// Multiplier of argument `arg` for term `index`.
    ///
    /// `None` for a linear perturbation series, which stores reduced phases
    /// instead of multipliers.
    #[must_use]
    pub fn multiplier(&self, index: usize, arg: usize) -> Option<i16> {
        match self.series {
            SeriesRef::Main(series) => Some(series.multiplier(index, arg)),
            SeriesRef::Linear(_) => None,
        }
    }

    /// Source coefficients `B1..B6` (empty for perturbations).
    #[must_use]
    pub fn coefficients(&self, index: usize) -> Vec<f64> {
        match self.series {
            SeriesRef::Main(series) => (0..series.coefficient_count)
                .map(|coefficient| series.coefficient(index, coefficient))
                .collect(),
            SeriesRef::Linear(_) => Vec::new(),
        }
    }

    /// Optional period of the term, years.
    ///
    /// Always `None`: the schema-6 revision-3 banks cannot store the
    /// audit-only period column. `check` cross-checks `phi1` against the
    /// published period during conversion.
    #[must_use]
    pub fn period(&self, _index: usize) -> Option<f64> {
        None
    }

    /// Index of the first term with the given multipliers, if present.
    ///
    /// Missing trailing arguments are treated as zero. Returns `None` for a
    /// linear perturbation series, which has no multiplier plane.
    #[must_use]
    pub fn find_term(&self, multipliers: &[i16]) -> Option<usize> {
        match self.series {
            SeriesRef::Main(series) => series.find_term(multipliers),
            SeriesRef::Linear(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plane_decodes_a_little_endian_array() {
        let mut bytes = Vec::new();
        for value in [1.5_f64, -2.25, 0.0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let plane = Plane::from_array(F64Array::new(&bytes));
        assert_eq!(plane.len(), 3);
        assert_eq!(plane.as_slice(), &[1.5, -2.25, 0.0]);
    }

    #[test]
    fn zero_plane_is_logical_without_backing_bytes() {
        let plane = Plane::Zero(3);
        assert!(plane.is_zero());
        assert_eq!(plane.len(), 3);
        assert_eq!(plane.get(0), Some(0.0));
        assert_eq!(plane.get(2), Some(0.0));
        assert_eq!(plane.get(3), None);
        assert!(plane.as_slice().is_empty());
    }
}
