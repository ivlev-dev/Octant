//! Multi-argument term banks (schema-6 `MultiArg` columns).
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
//! the ELP2000 main problem and of the planetary multi-argument schema-6 banks,
//! so the loop lives here and the theories only supply the columns and the
//! calibrated amplitudes.
//!
//! The columns are the container's: `phases` are `count` little-endian `f64`
//! phase offsets in radians and `multipliers` are `arg_count` rows of `count`
//! little-endian `i16` multipliers (row-major). The effective amplitudes are
//! already materialised by the caller, because the theory may apply a
//! calibration to them. The returned `(value, rate)` pair is the sum and its
//! derivative with respect to the theory time variable; `values` are the
//! fundamental arguments in radians and `value_rates` their derivatives per
//! unit of that variable.
//!
//! # Accuracy
//!
//! The AVX2 iteration converts the `i16` multipliers exactly, so the phase
//! matches the scalar kernel; the accumulation order differs, which the
//! cross-kernel tests pin at `1e-10` relative on the rate (the rate carries the
//! multiplier factor, which amplifies the last bits).

use super::KernelSet;

/// Column layout of a multi-argument SoA bank.
///
/// The struct is a plain description of the raw little-endian columns; it does
/// not validate or copy them. Call [`MultiArgBank::is_consistent`] or let
/// [`KernelSet::multi_arg_phase`] assert consistency before evaluation. The
/// struct is `Clone`/`Copy` and borrows the container bytes.
///
/// # Example
///
/// ```
/// use octant_series::{KernelSet, MultiArgBank, Strategy};
///
/// let phases = 0.0_f64.to_le_bytes();
/// let multipliers = 1_i16.to_le_bytes();
/// let bank = MultiArgBank {
///     phases: &phases,
///     multipliers: &multipliers,
///     count: 1,
///     arg_count: 1,
///     cosine: false,
/// };
/// assert!(bank.is_consistent());
/// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
/// let (value, rate) = kernel.multi_arg_phase(&bank, &[0.0], &[1.0], &[1.0]);
/// assert!(value.abs() < 1e-15);
/// assert!((rate - 1.0).abs() < 1e-15);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct MultiArgBank<'a> {
    /// `count` little-endian `f64` phase offsets in radians.
    ///
    /// Must have exactly `4 * count` bytes for a consistent bank, or be empty
    /// to represent a missing (`ZERO_B`) phase plane whose phases are all
    /// `0.0`.
    pub phases: &'a [u8],
    /// `arg_count` rows of `count` little-endian `i16` multipliers, row-major.
    ///
    /// Element `(arg, term)` lives at `arg * count + term`; the plane must have
    /// exactly `count * arg_count * 2` bytes.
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
    ///
    /// Verifies overflow-safely that `multipliers.len() == count * arg_count
    /// * 2` and that `phases` either has exactly `count * 8` bytes or is empty
    /// (a missing `ZERO_B` plane, meaning every phase offset is `0.0`).
    #[must_use]
    pub fn is_consistent(&self) -> bool {
        let phases_ok =
            self.phases.is_empty() || self.count.checked_mul(8) == Some(self.phases.len());
        let multipliers_len = self
            .count
            .checked_mul(self.arg_count)
            .and_then(|terms| terms.checked_mul(2));
        phases_ok && multipliers_len == Some(self.multipliers.len())
    }
}

impl KernelSet {
    /// Evaluates a multi-argument bank.
    ///
    /// Computes `sum_i A_i * trig(phase_i + Σ_j m_ji * value_j)` and its
    /// derivative with respect to the theory time variable. `values` (radians)
    /// and `value_rates` (per unit time) hold one entry per fundamental
    /// argument in multiplier-row order; `amplitudes` holds one effective
    /// amplitude per term in the section's units. `trig` is `cos` when
    /// [`MultiArgBank::cosine`] is true and `sin` otherwise. The bank columns
    /// are read in place without allocating. An empty [`MultiArgBank::phases`]
    /// slice represents a missing (`ZERO_B`) phase plane: every phase starts
    /// at `0.0`, so `phase_i = Σ_j m_ji * value_j` without touching any phase
    /// bytes.
    ///
    /// # Panics
    ///
    /// Panics when the bank columns are inconsistent
    /// ([`MultiArgBank::is_consistent`] returns false) or when `values`,
    /// `value_rates` or `amplitudes` do not have one entry per argument/term.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{KernelSet, MultiArgBank, Strategy};
    ///
    /// let phases = [0.0_f64.to_le_bytes()].concat();
    /// let multipliers = [2_i16.to_le_bytes()].concat();
    /// let bank = MultiArgBank {
    ///     phases: &phases,
    ///     multipliers: &multipliers,
    ///     count: 1,
    ///     arg_count: 1,
    ///     cosine: false,
    /// };
    /// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    /// let (value, rate) = kernel.multi_arg_phase(&bank, &[0.25], &[0.0], &[1.0]);
    /// assert!((value - (0.5_f64).sin()).abs() < 1e-15);
    /// assert!(rate.abs() < 1e-15);
    /// ```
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
    let zero_phases = bank.phases.is_empty();
    for (index, &gain) in amplitudes.iter().enumerate() {
        let mut phase = if zero_phases {
            0.0
        } else {
            phase_at(bank.phases, index)
        };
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
    fn is_consistent_accepts_an_empty_zero_phase_plane() {
        let multipliers = [0_u8; 8];
        let bank = MultiArgBank {
            phases: &[],
            multipliers: &multipliers,
            count: 2,
            arg_count: 2,
            cosine: false,
        };
        assert!(bank.is_consistent());

        let empty = MultiArgBank {
            phases: &[],
            multipliers: &[],
            count: 0,
            arg_count: 2,
            cosine: true,
        };
        assert!(empty.is_consistent());
    }

    #[test]
    fn is_consistent_rejects_bad_phase_and_multiplier_lengths() {
        let multipliers = [0_u8; 8];
        // A non-empty phase plane must still be exactly `count * 8` bytes.
        let short_phases = MultiArgBank {
            phases: &[0_u8; 4],
            multipliers: &multipliers,
            count: 2,
            arg_count: 2,
            cosine: false,
        };
        assert!(!short_phases.is_consistent());

        // An empty zero-phase plane still requires a consistent multiplier
        // plane.
        let bad_multipliers = MultiArgBank {
            phases: &[],
            multipliers: &[0_u8; 6],
            count: 2,
            arg_count: 2,
            cosine: false,
        };
        assert!(!bad_multipliers.is_consistent());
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
