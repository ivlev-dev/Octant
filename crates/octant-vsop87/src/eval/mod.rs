//! Series evaluation: the `T^alpha` bookkeeping around the shared kernels.
//!
//! A section stores `A`, `B`, `C` triples as little-endian `f64` values. Its
//! contribution is `A * cos(B + C*T) * T^alpha`; the analytical derivative with
//! respect to `T` is
//!
//! ```text
//! dP/dT = alpha * T^(alpha-1) * sum(A cos(...)) - T^alpha * sum(A C sin(...))
//! ```
//!
//! and velocity in AU/day is `dP/dT / 365250`.
//!
//! The `sin`/`cos` calls and the SIMD dispatch come from [`octant_series`]; the
//! term loop, the `T^alpha` factors and the argument-range guard are VSOP87's.
//! A dataset picks its [`KernelSet`] once, at load time, from the largest
//! argument its terms can produce.

use octant_core::{DAYS_PER_JULIAN_MILLENNIUM, JD_J2000};
use octant_data::Container;
use octant_series::{KernelSet, TripleBank};

#[cfg(feature = "prepared")]
use octant_series::TripleSoa;

/// Size of one term record in bytes for schema `V1` sections.
pub(crate) const TERM_SIZE: usize = 24;

/// Upper bound on `|B + C*T|` over every term of `container`.
///
/// The bound is `max|B| + max|C| * max|T|`: conservative, but it costs one pass
/// over the term bytes, the same order as the structural validation that already
/// reads every term.
pub(crate) fn max_argument(container: &Container<'_>) -> f64 {
    let mut max_b = 0.0_f64;
    let mut max_c = 0.0_f64;
    let mut max_t = 0.0_f64;
    for section in container.sections() {
        max_t = max_t
            .max(millennia(section.validity_start))
            .max(millennia(section.validity_end));
        for term in section.terms.chunks_exact(TERM_SIZE) {
            max_b = max_b.max(read_term(term, 8).abs());
            max_c = max_c.max(read_term(term, 16).abs());
        }
    }
    max_b + max_c * max_t
}

/// `|T|` in Julian millennia for a Julian date.
fn millennia(jd: f64) -> f64 {
    ((jd - JD_J2000) / DAYS_PER_JULIAN_MILLENNIUM).abs()
}

/// Reads a little-endian `f64` from a term record.
#[inline(always)]
pub(crate) fn read_term(term: &[u8], offset: usize) -> f64 {
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&term[offset..offset + 8]);
    f64::from_le_bytes(bytes)
}

/// Fused multiply-add when the target has it, plain arithmetic otherwise.
///
/// The shared crate keeps the same helper private to its kernels; the `T^alpha`
/// bookkeeping is the only other place that benefits from it.
#[inline(always)]
fn fma(a: f64, b: f64, c: f64) -> f64 {
    #[cfg(all(feature = "std", target_feature = "fma"))]
    {
        a.mul_add(b, c)
    }
    #[cfg(not(all(feature = "std", target_feature = "fma")))]
    {
        a * b + c
    }
}

/// Evaluates `sum A cos(B + C*T)` for one section.
///
/// The term loop is the shared `term_schema` 1 kernel: four terms per vector,
/// the coefficients read once and the accumulators kept in registers.
pub(crate) fn cosine_sum(kernel: KernelSet, terms: &[u8], t: f64) -> f64 {
    kernel.triple_cosine1(&TripleBank { terms }, t)
}

/// Evaluates `(sum A cos, sum A C sin)` for one section.
pub(crate) fn sums(kernel: KernelSet, terms: &[u8], t: f64) -> (f64, f64) {
    kernel.triple_epochs1(&TripleBank { terms }, t)
}

/// Evaluates `sum(A cos(B + C*T)) * T^alpha`.
pub(crate) fn position_terms(kernel: KernelSet, terms: &[u8], t: f64, alpha: u8) -> f64 {
    cosine_sum(kernel, terms, t) * integer_power(t, u32::from(alpha))
}

/// Evaluates the position and its time derivative in AU/day.
///
/// `alpha == 0` is handled without dividing by `T`, so `T = 0` is safe.
pub(crate) fn state_terms(kernel: KernelSet, terms: &[u8], t: f64, alpha: u8) -> (f64, f64) {
    let (cosine, sine) = sums(kernel, terms, t);
    apply_alpha(cosine, sine, alpha, t)
}

/// Evaluates the position and derivative for four time arguments at once.
///
/// The term loop is the shared `term_schema` 1 four-epoch kernel: the
/// coefficients are read once and reused for all four dates, four lanes per
/// AVX2 vector.
pub(crate) fn state_terms4(
    kernel: KernelSet,
    terms: &[u8],
    ts: [f64; 4],
    alpha: u8,
) -> ([f64; 4], [f64; 4]) {
    let bank = TripleBank { terms };
    let (cosine_sums, sine_sums) = kernel.triple_epochs4(&bank, ts);
    let mut position = [0.0; 4];
    let mut velocity = [0.0; 4];
    for lane in 0..4 {
        let (p, v) = apply_alpha(cosine_sums[lane], sine_sums[lane], alpha, ts[lane]);
        position[lane] = p;
        velocity[lane] = v;
    }
    (position, velocity)
}

/// Evaluates `sum(A cos(B + C*T)) * T^alpha` for a SoA section.
#[cfg(feature = "prepared")]
pub(crate) fn position_terms_soa(
    kernel: KernelSet,
    bank: &TripleSoa<'_>,
    t: f64,
    alpha: u8,
) -> f64 {
    kernel.triple_soa_cosine1(bank, t) * integer_power(t, u32::from(alpha))
}

/// Evaluates the position and its time derivative for a SoA section.
#[cfg(feature = "prepared")]
pub(crate) fn state_terms_soa(
    kernel: KernelSet,
    bank: &TripleSoa<'_>,
    t: f64,
    alpha: u8,
) -> (f64, f64) {
    let (cosine, sine) = kernel.triple_soa_epochs1(bank, t);
    apply_alpha(cosine, sine, alpha, t)
}

/// Evaluates the position and derivative of a SoA section for four dates.
#[cfg(feature = "prepared")]
pub(crate) fn state_terms4_soa(
    kernel: KernelSet,
    bank: &TripleSoa<'_>,
    ts: [f64; 4],
    alpha: u8,
) -> ([f64; 4], [f64; 4]) {
    let (cosine_sums, sine_sums) = kernel.triple_soa_epochs4(bank, ts);
    let mut position = [0.0; 4];
    let mut velocity = [0.0; 4];
    for lane in 0..4 {
        let (p, v) = apply_alpha(cosine_sums[lane], sine_sums[lane], alpha, ts[lane]);
        position[lane] = p;
        velocity[lane] = v;
    }
    (position, velocity)
}

/// Applies `T^alpha` to the raw cosine/sine sums and converts to AU/day.
fn apply_alpha(cosine_sum: f64, sine_sum: f64, alpha: u8, t: f64) -> (f64, f64) {
    let t_power = integer_power(t, u32::from(alpha));
    let position = cosine_sum * t_power;
    let derivative = if alpha == 0 {
        -sine_sum
    } else {
        let lift = f64::from(alpha) * integer_power(t, u32::from(alpha) - 1);
        fma(lift, cosine_sum, -(sine_sum * t_power))
    };
    (position, derivative / DAYS_PER_JULIAN_MILLENNIUM)
}

/// Integer power without the `std`-only `f64::powi`.
fn integer_power(base: f64, exponent: u32) -> f64 {
    let mut result = 1.0;
    let mut factor = base;
    let mut remaining = exponent;
    while remaining > 0 {
        if remaining & 1 == 1 {
            result *= factor;
        }
        factor *= factor;
        remaining >>= 1;
    }
    result
}

#[cfg(all(test, feature = "std"))]
mod tests;
