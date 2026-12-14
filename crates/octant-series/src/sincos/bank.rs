//! Multi-argument term banks (`term_schema` 3/5 columns).
//!
//! A multi-argument bank stores, for every term `i`:
//!
//! ```text
//! phase_i = phase0_i + sum_j m_ji * value_j
//! sum     = sum_i A_i * trig(phase_i)
//! rate    = sum_i A_i * (sum_j m_ji * value_rate_j) * trig'(phase_i)
//! ```
//!
//! with `trig = cos` for a cosine bank and `sin` otherwise. It is the shape of
//! the ELP2000 main problem and of the planetary `term_schema` 2/3/5 sections,
//! so the loop lives here and the theories only supply the columns.
//!
//! The columns are the container's: `phases` are little-endian `f64` and
//! `multipliers` are `arg_count` rows of little-endian `i16`. The effective
//! amplitudes are already materialised by the caller, because the theory may
//! apply a calibration to them.
//!
//! # Accuracy
//!
//! The AVX2 iteration converts the `i16` multipliers exactly, so the phase
//! matches the scalar kernel; the accumulation order differs, which the
//! cross-kernel tests pin at `1e-10` relative on the rate (the rate carries the
//! multiplier factor, which amplifies the last bits).

use super::KernelSet;

/// Column layout of a multi-argument SoA bank.
#[derive(Clone, Copy, Debug)]
pub struct MultiArgBank<'a> {
    /// `count` little-endian `f64` phase offsets.
    pub phases: &'a [u8],
    /// `arg_count` rows of `count` little-endian `i16` multipliers, row-major.
    pub multipliers: &'a [u8],
    /// Number of terms; also the row stride of `multipliers`.
    pub count: usize,
    /// Number of fundamental arguments.
    pub arg_count: usize,
    /// `true` to accumulate `cos`, `false` for `sin`.
    pub cosine: bool,
}

impl MultiArgBank<'_> {
    /// Checks that the columns describe exactly `count` terms.
    #[must_use]
    pub fn is_consistent(&self) -> bool {
        self.phases.len() == self.count * 8
            && self.multipliers.len() == self.count * self.arg_count * 2
    }
}

impl KernelSet {
    /// Evaluates a multi-argument bank.
    ///
    /// `values` and `value_rates` hold one entry per fundamental argument (in
    /// multiplier-row order), `amplitudes` one effective amplitude per term.
    ///
    /// # Panics
    ///
    /// Panics when the slice lengths do not match the bank.
    #[inline]
    #[must_use]
    pub fn multi_arg_phase(
        self,
        bank: &MultiArgBank<'_>,
        values: &[f64],
        value_rates: &[f64],
        amplitudes: &[f64],
    ) -> (f64, f64) {
        assert!(bank.is_consistent(), "inconsistent multi-argument bank");
        assert_eq!(values.len(), bank.arg_count, "one value per argument");
        assert_eq!(
            value_rates.len(),
            bank.arg_count,
            "one value rate per argument"
        );
        assert_eq!(amplitudes.len(), bank.count, "one amplitude per term");
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some(result) =
                super::x86::multi_arg(self.strategy(), bank, values, value_rates, amplitudes)
            {
                return result;
            }
        }
        let _ = self;
        portable(bank, values, value_rates, amplitudes)
    }
}

/// Reads the `f64` at `index` from a little-endian column.
#[inline(always)]
pub(crate) fn phase_at(column: &[u8], index: usize) -> f64 {
    let start = index * 8;
    f64::from_le_bytes([
        column[start],
        column[start + 1],
        column[start + 2],
        column[start + 3],
        column[start + 4],
        column[start + 5],
        column[start + 6],
        column[start + 7],
    ])
}

/// Reads the `i16` at `index` from a little-endian column.
#[inline(always)]
pub(crate) fn multiplier_at(column: &[u8], index: usize) -> i16 {
    let start = index * 2;
    i16::from_le_bytes([column[start], column[start + 1]])
}

/// Portable evaluation: one term at a time, shared by every non-SIMD target.
pub(crate) fn portable(
    bank: &MultiArgBank<'_>,
    values: &[f64],
    value_rates: &[f64],
    amplitudes: &[f64],
) -> (f64, f64) {
    let mut sum = 0.0;
    let mut rate = 0.0;
    for (index, &gain) in amplitudes.iter().enumerate() {
        let mut phase = phase_at(bank.phases, index);
        let mut phase_rate = 0.0;
        for argument in 0..bank.arg_count {
            let multiplier = f64::from(multiplier_at(
                bank.multipliers,
                argument * bank.count + index,
            ));
            phase += multiplier * values[argument];
            phase_rate += multiplier * value_rates[argument];
        }
        let (sine, cosine) = super::portable::sin_cos(phase);
        if bank.cosine {
            sum += gain * cosine;
            rate -= gain * phase_rate * sine;
        } else {
            sum += gain * sine;
            rate += gain * phase_rate * cosine;
        }
    }
    (sum, rate)
}

/// A section of `term_schema` 1: `A, B, C` triples.
///
/// Every theory evaluates these as `A*cos(B + C*t)`, so a four-epoch kernel is
/// shared: the coefficients are read once and reused for all four dates, and the
/// whole term runs through one vector.
#[derive(Clone, Copy, Debug)]
pub struct TripleBank<'a> {
    /// The raw section payload: `count` little-endian `(A, B, C)` triples.
    pub terms: &'a [u8],
}

impl TripleBank<'_> {
    /// Number of whole terms in the payload.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.terms.len() / 24
    }
}

impl KernelSet {
    /// `(sum A*cos(B + C*t), sum A*C*sin(B + C*t))` at one epoch.
    ///
    /// Four terms per vector: the triples are transposed into three vectors, the
    /// phase is one fused multiply-add away and the accumulators stay in
    /// registers until the end of the section.
    #[inline]
    #[must_use]
    pub fn triple_epochs1(self, bank: &TripleBank<'_>, t: f64) -> (f64, f64) {
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some(result) = super::x86::triple_epochs1(self.strategy(), bank, t, true) {
                return result;
            }
        }
        let _ = self;
        triple_epochs1_portable(bank, t)
    }

    /// `sum A*cos(B + C*t)` at one epoch.
    #[inline]
    #[must_use]
    pub fn triple_cosine1(self, bank: &TripleBank<'_>, t: f64) -> f64 {
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some((cosine, _)) = super::x86::triple_epochs1(self.strategy(), bank, t, false) {
                return cosine;
            }
        }
        let _ = self;
        triple_epochs1_portable(bank, t).0
    }

    /// Per-epoch `(sum A*cos(B + C*t), sum A*C*sin(B + C*t))`.
    ///
    /// The result of lane `e` corresponds to `epochs[e]`; the coefficients are
    /// read once for all four dates.
    #[inline]
    #[must_use]
    pub fn triple_epochs4(self, bank: &TripleBank<'_>, epochs: [f64; 4]) -> ([f64; 4], [f64; 4]) {
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some(result) = super::x86::triple_epochs4(self.strategy(), bank, epochs) {
                return result;
            }
        }
        let _ = self;
        triple_epochs4_portable(bank, epochs)
    }
}

/// Reads the `f64` at `offset` from a term record.
#[inline(always)]
pub(crate) fn triple_value(terms: &[u8], offset: usize) -> f64 {
    f64::from_le_bytes([
        terms[offset],
        terms[offset + 1],
        terms[offset + 2],
        terms[offset + 3],
        terms[offset + 4],
        terms[offset + 5],
        terms[offset + 6],
        terms[offset + 7],
    ])
}

/// Portable one-epoch evaluation of a triple bank.
pub(crate) fn triple_epochs1_portable(bank: &TripleBank<'_>, t: f64) -> (f64, f64) {
    let mut cosine = 0.0;
    let mut sine = 0.0;
    for index in 0..bank.count() {
        let base = index * 24;
        let amplitude = triple_value(bank.terms, base);
        let phase0 = triple_value(bank.terms, base + 8);
        let frequency = triple_value(bank.terms, base + 16);
        let (sin, cos) = super::portable::sin_cos(phase0 + frequency * t);
        cosine += amplitude * cos;
        sine += amplitude * frequency * sin;
    }
    (cosine, sine)
}

/// Portable four-epoch evaluation of a triple bank.
pub(crate) fn triple_epochs4_portable(
    bank: &TripleBank<'_>,
    epochs: [f64; 4],
) -> ([f64; 4], [f64; 4]) {
    let mut cosine = [0.0_f64; 4];
    let mut sine = [0.0_f64; 4];
    for index in 0..bank.count() {
        let base = index * 24;
        let amplitude = triple_value(bank.terms, base);
        let phase0 = triple_value(bank.terms, base + 8);
        let frequency = triple_value(bank.terms, base + 16);
        let carrier = amplitude * frequency;
        for lane in 0..4 {
            let (sin, cos) = super::portable::sin_cos(phase0 + frequency * epochs[lane]);
            cosine[lane] += amplitude * cos;
            sine[lane] += carrier * sin;
        }
    }
    (cosine, sine)
}
