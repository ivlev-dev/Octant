//! Reference kernels built on the platform `sin`/`cos`.
//!
//! Two uses:
//!
//! * containers whose arguments exceed [`MAX_SAFE_ARGUMENT`](super::MAX_SAFE_ARGUMENT)
//!   fall back to these kernels, because the polynomial reduction cannot deliver
//!   the quadrant there;
//! * tests use them as the numerical oracle for the fast kernels.
//!
//! They are deliberately the most faithful implementation available: the
//! platform `sin`/`cos` and an unconditional correctly rounded `mul_add`. With
//! `std`, `f64::mul_add` lowers to hardware FMA; without it the software
//! implementation is slower but bit-identical, which is exactly what an oracle
//! should be.

use super::scalar::read_term;
use super::{KernelKind, Kernels, TERM_SIZE};

/// The reference kernel set.
pub(crate) const KERNELS: Kernels = Kernels::new(KernelKind::Reference, state, position, state4);

/// Correctly rounded fused multiply-add on every target.
///
/// `f64::mul_add` is `std`-only, so `no_std` builds use `libm::fma`; both are
/// correctly rounded, which is what makes this kernel the numerical oracle.
#[cfg(feature = "std")]
fn fma(a: f64, b: f64, c: f64) -> f64 {
    a.mul_add(b, c)
}

/// Correctly rounded fused multiply-add on every target.
#[cfg(all(not(feature = "std"), feature = "libm"))]
fn fma(a: f64, b: f64, c: f64) -> f64 {
    libm::fma(a, b, c)
}

/// Platform sine and cosine.
#[cfg(feature = "std")]
fn sin_cos(x: f64) -> (f64, f64) {
    x.sin_cos()
}

/// Platform sine and cosine.
#[cfg(all(not(feature = "std"), feature = "libm"))]
fn sin_cos(x: f64) -> (f64, f64) {
    libm::sincos(x)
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
