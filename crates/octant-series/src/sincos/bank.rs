//! Multi-argument term banks (`term_schema` 3/6 columns).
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
        let phases_len = self.count.checked_mul(8);
        let multipliers_len = self
            .count
            .checked_mul(self.arg_count)
            .and_then(|terms| terms.checked_mul(2));
        phases_len == Some(self.phases.len()) && multipliers_len == Some(self.multipliers.len())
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

#[cfg(test)]
mod tests {
    use super::MultiArgBank;

    #[test]
    fn is_consistent_accepts_an_exact_bank() {
        let phases = [0_u8; 16];
        let multipliers = [0_u8; 8];
        let bank = MultiArgBank {
            phases: &phases,
            multipliers: &multipliers,
            count: 2,
            arg_count: 2,
            cosine: false,
        };
        assert!(bank.is_consistent());
    }

    #[test]
    fn is_consistent_rejects_overflowing_lengths() {
        let bank = MultiArgBank {
            phases: &[],
            multipliers: &[],
            count: usize::MAX,
            arg_count: 2,
            cosine: false,
        };
        assert!(!bank.is_consistent());

        let bank = MultiArgBank {
            phases: &[],
            multipliers: &[],
            count: usize::MAX,
            arg_count: usize::MAX,
            cosine: false,
        };
        assert!(!bank.is_consistent());
    }
}
