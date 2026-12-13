//! Portable kernels: no `unsafe`, no `libm`, usable from `no_std`.
//!
//! These are the fallback for non-x86 targets, for `force-scalar` builds and for
//! `no_std` users. They use the crate's own [`sin_cos`](super::sincos::sin_cos)
//! and the target-gated [`fma`](super::sincos::fma), so they never call the
//! software correctly-rounded `f64::mul_add`.

use super::sincos::{fma, sin_cos};
use super::{KernelKind, Kernels, TERM_SIZE};

/// The portable kernel set.
pub(crate) const KERNELS: Kernels = Kernels::new(KernelKind::Scalar, state, position, state4);

/// Reads a little-endian `f64` from a term record.
#[inline(always)]
pub(crate) fn read_term(term: &[u8], offset: usize) -> f64 {
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&term[offset..offset + 8]);
    f64::from_le_bytes(bytes)
}

/// Number of term records in a section.
#[cfg(test)]
fn term_count(terms: &[u8]) -> usize {
    terms.len() / TERM_SIZE
}

/// `(sum A cos(B + C*T), sum A C sin(B + C*T))`.
fn state(terms: &[u8], t: f64) -> (f64, f64) {
    let mut cosine_sum = 0.0;
    let mut sine_sum = 0.0;
    for term in terms.chunks_exact(TERM_SIZE) {
        let a = read_term(term, 0);
        let b = read_term(term, 8);
        let c = read_term(term, 16);
        let (sin, cos) = sin_cos(fma(c, t, b));
        cosine_sum = fma(a, cos, cosine_sum);
        sine_sum = fma(a * c, sin, sine_sum);
    }
    (cosine_sum, sine_sum)
}

/// `sum A cos(B + C*T)`.
fn position(terms: &[u8], t: f64) -> f64 {
    let mut cosine_sum = 0.0;
    for term in terms.chunks_exact(TERM_SIZE) {
        let a = read_term(term, 0);
        let b = read_term(term, 8);
        let c = read_term(term, 16);
        let (_, cos) = sin_cos(fma(c, t, b));
        cosine_sum = fma(a, cos, cosine_sum);
    }
    cosine_sum
}

/// Four time arguments at once; one lane per argument.
fn state4(terms: &[u8], ts: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    let mut cosine_sums = [0.0; 4];
    let mut sine_sums = [0.0; 4];
    for term in terms.chunks_exact(TERM_SIZE) {
        let a = read_term(term, 0);
        let b = read_term(term, 8);
        let c = read_term(term, 16);
        for (lane, &t) in ts.iter().enumerate() {
            let (sin, cos) = sin_cos(fma(c, t, b));
            cosine_sums[lane] = fma(a, cos, cosine_sums[lane]);
            sine_sums[lane] = fma(a * c, sin, sine_sums[lane]);
        }
    }
    (cosine_sums, sine_sums)
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    fn terms(values: &[(f64, f64, f64)]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(values.len() * TERM_SIZE);
        for (a, b, c) in values {
            bytes.extend_from_slice(&a.to_le_bytes());
            bytes.extend_from_slice(&b.to_le_bytes());
            bytes.extend_from_slice(&c.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn counts_whole_records_only() {
        let bytes = terms(&[(1.0, 0.0, 0.0), (2.0, 0.0, 0.0)]);
        assert_eq!(term_count(&bytes), 2);
        // A trailing partial record is ignored rather than panicking; the
        // container parser rejects such sections long before we get here.
        assert_eq!(term_count(&bytes[..bytes.len() - 1]), 1);
    }

    #[test]
    fn sums_are_ordered_as_written() {
        let bytes = terms(&[(1.0, 0.0, 0.0), (2.0, 0.0, 0.0), (-0.5, 0.0, 0.0)]);
        let (cosine, sine) = state(&bytes, 0.0);
        assert_eq!(cosine, 2.5);
        assert_eq!(sine, 0.0);
        assert_eq!(position(&bytes, 0.0), 2.5);
    }

    #[test]
    fn four_lanes_match_four_single_calls() {
        let bytes = terms(&[(0.3, 0.1, 0.7), (-1.2, 2.0, -0.4), (0.05, -0.3, 2.1)]);
        let ts = [0.0, 0.5, -1.25, 3.0];
        let (cosine, sine) = state4(&bytes, ts);
        for (lane, t) in ts.iter().enumerate() {
            let (single_cosine, single_sine) = state(&bytes, *t);
            assert_eq!(cosine[lane], single_cosine);
            assert_eq!(sine[lane], single_sine);
        }
    }
}
