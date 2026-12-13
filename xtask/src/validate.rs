//! Numerical validation of VSOP87 terms against the redundant data columns.
//!
//! The raw files carry both representations of a periodic term:
//!
//! ```text
//! T^alpha * (S sin(phi) + K cos(phi)),  phi = sum_i a_i * lambda_i(T)
//! T^alpha * A * cos(B + C*T)
//! ```
//!
//! with `lambda_i(T) = lambda0_i + rate_i * T`. The converter stores only
//! `A`, `B`, `C`; `S`, `K` and the twelve integer multipliers are checked here.
//!
//! Sign convention: the files store a non-negative frequency `C = |sum a_i
//! rate_i|`. Because `cos` is even, a negative sum is represented by negating
//! the whole phase:
//!
//! ```text
//! B =  (phi0 - atan2(S, K))   if sum a_i rate_i >= 0
//! B = -(phi0 - atan2(S, K))   if sum a_i rate_i <  0
//! ```
//!
//! This was verified against all 208 823 terms; the residual bounds are
//! `|A - hypot(S,K)| <= 1.2e-11`, `|B - B_expected| * A <= 1.5e-10` and
//! `|C - |C_expected|| <= 1.8e-10`.

use std::f64::consts::{PI, TAU};

/// Mean longitudes at J2000 (radians), from `vsop87.doc`.
const LAMBDA0: [f64; 12] = [
    4.402_608_842_40,
    3.176_146_696_89,
    1.753_470_459_53,
    6.203_476_112_91,
    0.599_546_497_39,
    0.874_016_756_50,
    5.481_293_871_59,
    5.311_886_286_76,
    5.198_466_741_03,
    1.627_905_233_37,
    2.355_555_898_27,
    3.810_344_546_97,
];

/// Mean longitudes rates (radians per Julian millennium), from `vsop87.doc`.
const LAMBDA_RATE: [f64; 12] = [
    26_087.903_141_574_2,
    10_213.285_546_211_0,
    6_283.075_849_991_4,
    3_340.612_426_699_8,
    529.690_965_094_6,
    213.299_095_438_0,
    74.781_598_567_3,
    38.133_035_637_8,
    77_713.771_468_120_5,
    84_334.661_581_308_3,
    83_286.914_269_553_6,
    83_997.091_135_595_4,
];

/// Maximum accepted `|A - hypot(S, K)|` (absolute).
pub const AMPLITUDE_TOLERANCE: f64 = 1e-9;
/// Maximum accepted `|B - B_expected| * A` (radians * AU).
pub const PHASE_TOLERANCE: f64 = 1e-8;
/// Maximum accepted `|C - |C_expected||` (radians per millennium).
pub const FREQUENCY_TOLERANCE: f64 = 1e-7;
/// Sorting tolerance for `|S| + |K|`: the printed 11-decimal coefficients can
/// differ by one unit in the last place at ties.
pub const SORT_TOLERANCE: f64 = 1e-9;

/// The validated representation of one term.
#[derive(Clone, Copy, Debug)]
pub struct Term {
    /// Amplitude `sqrt(S^2 + K^2)` (mathematically `hypot(S, K)`).
    pub a: f64,
    /// Phase in radians.
    pub b: f64,
    /// Non-negative frequency in radians per Julian millennium.
    pub c: f64,
}

/// Validates one term and returns its container representation.
///
/// `a_file` is the redundant `A` column; the stored amplitude is recomputed as
/// `hypot(S, K)` per the container specification.
pub fn validate_term(
    multipliers: [i32; 12],
    s: f64,
    k: f64,
    a_file: f64,
    b: f64,
    c: f64,
) -> Result<Term, String> {
    if !s.is_finite() || !k.is_finite() || !a_file.is_finite() || !b.is_finite() || !c.is_finite() {
        return Err("non-finite coefficient".to_string());
    }

    // `sqrt(S^2 + K^2)` is used instead of `f64::hypot`: hypot may delegate to
    // the platform libm and differ by one ulp across systems, which would break
    // byte-for-byte reproducibility. VSOP87 amplitudes are far from overflow.
    let a = (s * s + k * k).sqrt();
    if (a - a_file).abs() > AMPLITUDE_TOLERANCE {
        return Err(format!(
            "A={a_file} does not match hypot(S,K)={a} (tolerance {AMPLITUDE_TOLERANCE})"
        ));
    }

    let mut phi0 = 0.0;
    let mut frequency = 0.0;
    for (multiplier, (lambda0, rate)) in multipliers.iter().zip(LAMBDA0.iter().zip(LAMBDA_RATE)) {
        let m = f64::from(*multiplier);
        phi0 += m * lambda0;
        frequency += m * rate;
    }

    let expected_c = frequency.abs();
    if (c - expected_c).abs() > FREQUENCY_TOLERANCE {
        return Err(format!(
            "C={c} does not match |sum(a_i*lambda_i')|={expected_c} (tolerance {FREQUENCY_TOLERANCE})"
        ));
    }

    let delta = s.atan2(k);
    let expected_b = if frequency >= 0.0 {
        phi0 - delta
    } else {
        delta - phi0
    };
    let phase_error = angular_distance(b, expected_b);
    if phase_error * a > PHASE_TOLERANCE {
        return Err(format!(
            "B={b} deviates from expected phase {expected_b} by {phase_error} rad \
             (amplitude {a}, tolerance {} rad*AU)",
            PHASE_TOLERANCE
        ));
    }

    Ok(Term { a, b, c })
}

/// Smallest angular distance between two angles, in `[0, PI]`.
fn angular_distance(a: f64, b: f64) -> f64 {
    let mut difference = (a - b).rem_euclid(TAU);
    if difference > PI {
        difference = TAU - difference;
    }
    difference
}

/// `|S| + |K|`, the raw-file ordering key.
pub fn sort_weight(s: f64, k: f64) -> f64 {
    s.abs() + k.abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mults(values: [i32; 12]) -> [i32; 12] {
        values
    }

    #[test]
    fn accepts_known_mercury_term() {
        // First term of VSOP87A.mer.
        let term = validate_term(
            mults([1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            0.002_287_971_62,
            0.375_455_946_07,
            0.375_462_917_28,
            4.396_515_069_42,
            26_087.903_141_574_2,
        )
        .expect("valid term");
        assert!(term.a > 0.0);
        assert_eq!(term.c, 26_087.903_141_574_2);
    }

    #[test]
    fn rejects_wrong_amplitude() {
        let error = validate_term([0; 12], 3.0, 4.0, 6.0, 0.0, 0.0).unwrap_err();
        assert!(error.contains("hypot"));
    }

    #[test]
    fn rejects_wrong_frequency() {
        let error = validate_term(
            mults([1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            0.0,
            1.0,
            1.0,
            0.0,
            1.0,
        )
        .unwrap_err();
        assert!(error.contains("C="));
    }

    #[test]
    fn angular_distance_wraps() {
        assert!((angular_distance(0.0, TAU - 0.1) - 0.1).abs() < 1e-12);
        assert!((angular_distance(0.0, 0.0)).abs() < 1e-12);
    }
}
