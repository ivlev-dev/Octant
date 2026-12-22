//! Four-lane Chebyshev Clenshaw kernels.
//!
//! The functions in this module evaluate Chebyshev expansions of the first
//! kind `sum c_k T_k(x)` and, when requested, the derivative
//! `sum_{k>=1} k c_k U_{k-1}(x)` using Clenshaw's recurrence. They exist for
//! numerical ephemeris banks where the four lanes are four dates (or four
//! independent polynomial records) and the coefficient chain is the hot loop.
//!
//! The runtime dispatch mirrors the `sincos` kernels: AVX2 + FMA when available,
//! SSE4.1 + FMA otherwise, and the portable scalar implementation as the final
//! fallback. The `force-scalar` feature disables SIMD selection without
//! removing the compiled kernels. An explicit [`Strategy`] can be passed to the
//! `*_with` functions to compare or pin a kernel.
//!
//! # Accuracy and panics
//!
//! The FMA kernels differ from the scalar Clenshaw chain only in rounding of
//! the last few ULPs; the tests pin that agreement for random coefficients and
//! abscissae in `[-1, 1]`. The shared-coefficient functions panic if `count` is
//! larger than the coefficient slice; the query functions treat a lane whose
//! slice is shorter than the longest slice as having zero higher coefficients.
//! No function allocates or uses `unsafe` outside the audited x86 module.

use super::Strategy;

/// Portable scalar Clenshaw evaluation of `sum c_k T_k(x)`.
fn scalar_value(coeffs: &[f64], x: f64) -> f64 {
    if coeffs.is_empty() {
        return 0.0;
    }
    let two_x = 2.0 * x;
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

/// Portable scalar Clenshaw evaluation of the value and derivative.
fn scalar_state(coeffs: &[f64], x: f64) -> (f64, f64) {
    if coeffs.is_empty() {
        return (0.0, 0.0);
    }
    let two_x = 2.0 * x;
    let mut b1 = 0.0;
    let mut b2 = 0.0;
    let mut d1 = 0.0;
    let mut d2 = 0.0;
    let mut k = coeffs.len() - 1;
    while k >= 1 {
        let c = coeffs[k];
        let b0 = two_x * b1 - b2 + c;
        b2 = b1;
        b1 = b0;
        let d0 = two_x * d1 - d2 + (k as f64) * c;
        d2 = d1;
        d1 = d0;
        k -= 1;
    }
    (x * b1 - b2 + coeffs[0], d1)
}

fn shared_scalar(coeffs: &[f64], count: usize, x: [f64; 4], derivative: bool) -> [f64; 4] {
    let slice = &coeffs[..count];
    if derivative {
        let mut out = [0.0; 4];
        for lane in 0..4 {
            out[lane] = scalar_state(slice, x[lane]).1;
        }
        out
    } else {
        let mut out = [0.0; 4];
        for lane in 0..4 {
            out[lane] = scalar_value(slice, x[lane]);
        }
        out
    }
}

fn shared_state_scalar(coeffs: &[f64], count: usize, x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    let slice = &coeffs[..count];
    let mut value = [0.0; 4];
    let mut deriv = [0.0; 4];
    for lane in 0..4 {
        let pair = scalar_state(slice, x[lane]);
        value[lane] = pair.0;
        deriv[lane] = pair.1;
    }
    (value, deriv)
}

fn query_scalar(polys: [&[f64]; 4], x: [f64; 4], derivative: bool) -> [f64; 4] {
    let mut out = [0.0; 4];
    for lane in 0..4 {
        out[lane] = if derivative {
            scalar_state(polys[lane], x[lane]).1
        } else {
            scalar_value(polys[lane], x[lane])
        };
    }
    out
}

fn query_state_scalar(polys: [&[f64]; 4], x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    let mut value = [0.0; 4];
    let mut deriv = [0.0; 4];
    for lane in 0..4 {
        let pair = scalar_state(polys[lane], x[lane]);
        value[lane] = pair.0;
        deriv[lane] = pair.1;
    }
    (value, deriv)
}

fn scalar_3comp_value(coeffs: &[f64], count: usize, x: f64) -> [f64; 3] {
    let mut out = [0.0; 3];
    if count == 0 {
        return out;
    }
    for component in 0..3 {
        let slice = &coeffs[component * count..(component + 1) * count];
        out[component] = scalar_value(slice, x);
    }
    out
}

fn scalar_3comp_state(coeffs: &[f64], count: usize, x: f64) -> ([f64; 3], [f64; 3]) {
    let mut value = [0.0; 3];
    let mut deriv = [0.0; 3];
    if count == 0 {
        return (value, deriv);
    }
    for component in 0..3 {
        let slice = &coeffs[component * count..(component + 1) * count];
        let pair = scalar_state(slice, x);
        value[component] = pair.0;
        deriv[component] = pair.1;
    }
    (value, deriv)
}

fn shared_3comp_value_scalar(coeffs: &[f64], count: usize, x: [f64; 4]) -> [[f64; 4]; 3] {
    let mut values = [[0.0; 4]; 3];
    if count == 0 {
        return values;
    }
    for component in 0..3 {
        let slice = &coeffs[component * count..(component + 1) * count];
        for lane in 0..4 {
            values[component][lane] = scalar_value(slice, x[lane]);
        }
    }
    values
}

fn shared_3comp_state_scalar(
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
) -> ([[f64; 4]; 3], [[f64; 4]; 3]) {
    let mut values = [[0.0; 4]; 3];
    let mut ders = [[0.0; 4]; 3];
    if count == 0 {
        return (values, ders);
    }
    for component in 0..3 {
        let slice = &coeffs[component * count..(component + 1) * count];
        for lane in 0..4 {
            let (value, deriv) = scalar_state(slice, x[lane]);
            values[component][lane] = value;
            ders[component][lane] = deriv;
        }
    }
    (values, ders)
}

fn query_3comp_value_scalar(polys: &[[&[f64]; 4]; 3], count: usize, x: [f64; 4]) -> [[f64; 4]; 3] {
    let mut values = [[0.0; 4]; 3];
    if count == 0 {
        return values;
    }
    for component in 0..3 {
        for lane in 0..4 {
            values[component][lane] = scalar_value(&polys[component][lane][..count], x[lane]);
        }
    }
    values
}

fn query_3comp_state_scalar(
    polys: &[[&[f64]; 4]; 3],
    count: usize,
    x: [f64; 4],
) -> ([[f64; 4]; 3], [[f64; 4]; 3]) {
    let mut values = [[0.0; 4]; 3];
    let mut ders = [[0.0; 4]; 3];
    if count == 0 {
        return (values, ders);
    }
    for component in 0..3 {
        for lane in 0..4 {
            let (value, deriv) = scalar_state(&polys[component][lane][..count], x[lane]);
            values[component][lane] = value;
            ders[component][lane] = deriv;
        }
    }
    (values, ders)
}

/// Resolves a requested strategy to a concrete kernel this CPU can run.
fn resolve(strategy: Strategy) -> Strategy {
    match strategy {
        Strategy::Auto => Strategy::select(0.0),
        Strategy::Avx2 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                if !cfg!(feature = "force-scalar") && super::x86::avx2_available() {
                    return Strategy::Avx2;
                }
            }
            Strategy::Scalar
        }
        Strategy::Sse41 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                if !cfg!(feature = "force-scalar") && super::x86::sse41_available() {
                    return Strategy::Sse41;
                }
            }
            Strategy::Scalar
        }
        _ => Strategy::Scalar,
    }
}

/// Evaluates one Chebyshev expansion at four abscissae.
///
/// `coeffs[..count]` are ascending Chebyshev coefficients `c_0..c_{count-1}`.
/// When `derivative` is `true`, returns `sum k c_k U_{k-1}(x)`, the derivative
/// with respect to `x`. The default dispatch uses AVX2+FMA, then SSE4.1+FMA,
/// then the portable scalar chain.
///
/// # Panics
///
/// Panics when `count > coeffs.len()`.
#[must_use]
pub fn chebyshev_eval_4dates(
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
    derivative: bool,
) -> [f64; 4] {
    chebyshev_eval_4dates_with(Strategy::Auto, coeffs, count, x, derivative)
}

/// Evaluates one Chebyshev expansion at four abscissae with an explicit
/// strategy. Unsupported strategies fall back to the scalar kernel.
///
/// # Panics
///
/// Panics when `count > coeffs.len()`.
#[must_use]
pub fn chebyshev_eval_4dates_with(
    strategy: Strategy,
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
    derivative: bool,
) -> [f64; 4] {
    assert!(
        count <= coeffs.len(),
        "coefficient count exceeds slice length"
    );
    match resolve(strategy) {
        Strategy::Avx2 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                return super::x86::cheb_shared_avx2(coeffs, count, x, derivative);
            }
            #[allow(unreachable_code)]
            shared_scalar(coeffs, count, x, derivative)
        }
        Strategy::Sse41 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                if !derivative {
                    return super::x86::cheb_shared_sse(coeffs, count, x, derivative);
                }
            }
            shared_scalar(coeffs, count, x, derivative)
        }
        _ => shared_scalar(coeffs, count, x, derivative),
    }
}

/// Evaluates one Chebyshev expansion and its derivative at four abscissae.
///
/// Returns `(value, derivative)` arrays; the derivative uses
/// `d T_k / dx = k U_{k-1}(x)`. This saves a second coefficient pass for
/// Chebyshev position/velocity records.
///
/// # Panics
///
/// Panics when `count > coeffs.len()`.
#[must_use]
pub fn chebyshev_eval_4dates_state(
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
) -> ([f64; 4], [f64; 4]) {
    chebyshev_eval_4dates_state_with(Strategy::Auto, coeffs, count, x)
}

/// Like [`chebyshev_eval_4dates_state`] with an explicit strategy.
///
/// # Panics
///
/// Panics when `count > coeffs.len()`.
#[must_use]
pub fn chebyshev_eval_4dates_state_with(
    strategy: Strategy,
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
) -> ([f64; 4], [f64; 4]) {
    assert!(
        count <= coeffs.len(),
        "coefficient count exceeds slice length"
    );
    match resolve(strategy) {
        Strategy::Avx2 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                return super::x86::cheb_shared_state_avx2(coeffs, count, x);
            }
            #[allow(unreachable_code)]
            shared_state_scalar(coeffs, count, x)
        }
        Strategy::Sse41 => {
            // The two-lane SSE path implements the derivative of independent
            // polynomials; for a shared chain fall back to scalar on CPUs
            // without AVX2 (SSE4.1-only x86 is not a shipped target here).
            shared_state_scalar(coeffs, count, x)
        }
        _ => shared_state_scalar(coeffs, count, x),
    }
}

/// Evaluates four independent Chebyshev expansions at four abscissae.
///
/// Lane `lane` evaluates `polys[lane]` at `x[lane]`. Missing coefficients above
/// a lane's slice length are treated as zero, so records of different orders
/// can be mixed. Returns the value, or the derivative when `derivative` is
/// `true`.
#[must_use]
pub fn chebyshev_eval_4queries(polys: [&[f64]; 4], x: [f64; 4], derivative: bool) -> [f64; 4] {
    chebyshev_eval_4queries_with(Strategy::Auto, polys, x, derivative)
}

/// Like [`chebyshev_eval_4queries`] with an explicit strategy.
#[must_use]
pub fn chebyshev_eval_4queries_with(
    strategy: Strategy,
    polys: [&[f64]; 4],
    x: [f64; 4],
    derivative: bool,
) -> [f64; 4] {
    match resolve(strategy) {
        Strategy::Avx2 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                return super::x86::cheb_queries_avx2(polys, x, derivative);
            }
            #[allow(unreachable_code)]
            query_scalar(polys, x, derivative)
        }
        Strategy::Sse41 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                return super::x86::cheb_queries_sse(polys, x, derivative);
            }
            #[allow(unreachable_code)]
            query_scalar(polys, x, derivative)
        }
        _ => query_scalar(polys, x, derivative),
    }
}

/// Evaluates four independent Chebyshev expansions and their derivatives.
///
/// Returns `(value, derivative)`, lane by lane.
#[must_use]
pub fn chebyshev_eval_4queries_state(polys: [&[f64]; 4], x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    chebyshev_eval_4queries_state_with(Strategy::Auto, polys, x)
}

/// Like [`chebyshev_eval_4queries_state`] with an explicit strategy.
#[must_use]
pub fn chebyshev_eval_4queries_state_with(
    strategy: Strategy,
    polys: [&[f64]; 4],
    x: [f64; 4],
) -> ([f64; 4], [f64; 4]) {
    match resolve(strategy) {
        Strategy::Avx2 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                return super::x86::cheb_queries_state_avx2(polys, x);
            }
            #[allow(unreachable_code)]
            query_state_scalar(polys, x)
        }
        Strategy::Sse41 => {
            // Reuse the SSE query kernel for both value and derivative by
            // calling it twice; still avoids scalar trig-free reduction only
            // in the SIMD arithmetic path.
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                let value = super::x86::cheb_queries_sse(polys, x, false);
                let deriv = super::x86::cheb_queries_sse(polys, x, true);
                return (value, deriv);
            }
            #[allow(unreachable_code)]
            query_state_scalar(polys, x)
        }
        _ => query_state_scalar(polys, x),
    }
}

/// Evaluates three packed Chebyshev expansions and their derivatives at one
/// abscissa.
///
/// `coeffs` holds `[component 0][component 1][component 2]`, each block
/// `count` ascending coefficients. Returns `(values, derivatives)`; the
/// derivative uses `d T_k / dx = k U_{k-1}(x)`.
///
/// # Panics
///
/// Panics when `3 * count > coeffs.len()`.
#[must_use]
pub fn chebyshev_eval_3comp_state(coeffs: &[f64], count: usize, x: f64) -> ([f64; 3], [f64; 3]) {
    chebyshev_eval_3comp_state_with(Strategy::Auto, coeffs, count, x)
}

/// Like [`chebyshev_eval_3comp_state`] with an explicit strategy.
///
/// # Panics
///
/// Panics when `3 * count > coeffs.len()`.
#[must_use]
pub fn chebyshev_eval_3comp_state_with(
    strategy: Strategy,
    coeffs: &[f64],
    count: usize,
    x: f64,
) -> ([f64; 3], [f64; 3]) {
    assert!(
        count.saturating_mul(3) <= coeffs.len(),
        "coefficient count exceeds slice length"
    );
    if count == 0 {
        return ([0.0; 3], [0.0; 3]);
    }
    match resolve(strategy) {
        Strategy::Avx2 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                return super::x86::cheb_3comp_state_avx2(coeffs, count, x);
            }
            #[allow(unreachable_code)]
            scalar_3comp_state(coeffs, count, x)
        }
        _ => scalar_3comp_state(coeffs, count, x),
    }
}

/// Evaluates three packed Chebyshev expansions at one abscissa.
///
/// # Panics
///
/// Panics when `3 * count > coeffs.len()`.
#[must_use]
pub fn chebyshev_eval_3comp_value(coeffs: &[f64], count: usize, x: f64) -> [f64; 3] {
    chebyshev_eval_3comp_value_with(Strategy::Auto, coeffs, count, x)
}

/// Like [`chebyshev_eval_3comp_value`] with an explicit strategy.
///
/// # Panics
///
/// Panics when `3 * count > coeffs.len()`.
#[must_use]
pub fn chebyshev_eval_3comp_value_with(
    strategy: Strategy,
    coeffs: &[f64],
    count: usize,
    x: f64,
) -> [f64; 3] {
    assert!(
        count.saturating_mul(3) <= coeffs.len(),
        "coefficient count exceeds slice length"
    );
    if count == 0 {
        return [0.0; 3];
    }
    match resolve(strategy) {
        Strategy::Avx2 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                return super::x86::cheb_3comp_value_avx2(coeffs, count, x);
            }
            #[allow(unreachable_code)]
            scalar_3comp_value(coeffs, count, x)
        }
        _ => scalar_3comp_value(coeffs, count, x),
    }
}

/// Evaluates three packed Chebyshev expansions and their derivatives at four
/// abscissae sharing the same coefficients.
///
/// Returns `(values, derivatives)` indexed `[component][lane]`.
///
/// # Panics
///
/// Panics when `3 * count > coeffs.len()`.
#[must_use]
pub fn chebyshev_eval_4dates_3comp_state(
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
) -> ([[f64; 4]; 3], [[f64; 4]; 3]) {
    chebyshev_eval_4dates_3comp_state_with(Strategy::Auto, coeffs, count, x)
}

/// Like [`chebyshev_eval_4dates_3comp_state`] with an explicit strategy.
///
/// # Panics
///
/// Panics when `3 * count > coeffs.len()`.
#[must_use]
pub fn chebyshev_eval_4dates_3comp_state_with(
    strategy: Strategy,
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
) -> ([[f64; 4]; 3], [[f64; 4]; 3]) {
    assert!(
        count.saturating_mul(3) <= coeffs.len(),
        "coefficient count exceeds slice length"
    );
    if count == 0 {
        return ([[0.0; 4]; 3], [[0.0; 4]; 3]);
    }
    match resolve(strategy) {
        Strategy::Avx2 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                return super::x86::cheb_4dates_3comp_state_avx2(coeffs, count, x);
            }
            #[allow(unreachable_code)]
            shared_3comp_state_scalar(coeffs, count, x)
        }
        _ => shared_3comp_state_scalar(coeffs, count, x),
    }
}

/// Evaluates three packed Chebyshev expansions at four abscissae sharing the
/// same coefficients.
///
/// Returns values indexed `[component][lane]`.
///
/// # Panics
///
/// Panics when `3 * count > coeffs.len()`.
#[must_use]
pub fn chebyshev_eval_4dates_3comp_value(
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
) -> [[f64; 4]; 3] {
    chebyshev_eval_4dates_3comp_value_with(Strategy::Auto, coeffs, count, x)
}

/// Like [`chebyshev_eval_4dates_3comp_value`] with an explicit strategy.
///
/// # Panics
///
/// Panics when `3 * count > coeffs.len()`.
#[must_use]
pub fn chebyshev_eval_4dates_3comp_value_with(
    strategy: Strategy,
    coeffs: &[f64],
    count: usize,
    x: [f64; 4],
) -> [[f64; 4]; 3] {
    assert!(
        count.saturating_mul(3) <= coeffs.len(),
        "coefficient count exceeds slice length"
    );
    if count == 0 {
        return [[0.0; 4]; 3];
    }
    match resolve(strategy) {
        Strategy::Avx2 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                return super::x86::cheb_4dates_3comp_value_avx2(coeffs, count, x);
            }
            #[allow(unreachable_code)]
            shared_3comp_value_scalar(coeffs, count, x)
        }
        _ => shared_3comp_value_scalar(coeffs, count, x),
    }
}

/// Evaluates three component polynomial families at four abscissae, each lane
/// using its own coefficient slices of length `count`.
///
/// Returns `(values, derivatives)` indexed `[component][lane]`.
///
/// # Panics
///
/// Panics when any slice is shorter than `count`.
#[must_use]
pub fn chebyshev_eval_4queries_3comp_state(
    polys: [[&[f64]; 4]; 3],
    count: usize,
    x: [f64; 4],
) -> ([[f64; 4]; 3], [[f64; 4]; 3]) {
    chebyshev_eval_4queries_3comp_state_with(Strategy::Auto, polys, count, x)
}

/// Like [`chebyshev_eval_4queries_3comp_state`] with an explicit strategy.
///
/// # Panics
///
/// Panics when any slice is shorter than `count`.
#[must_use]
pub fn chebyshev_eval_4queries_3comp_state_with(
    strategy: Strategy,
    polys: [[&[f64]; 4]; 3],
    count: usize,
    x: [f64; 4],
) -> ([[f64; 4]; 3], [[f64; 4]; 3]) {
    for family in &polys {
        for slice in family {
            assert!(
                slice.len() >= count,
                "coefficient count exceeds slice length"
            );
        }
    }
    if count == 0 {
        return ([[0.0; 4]; 3], [[0.0; 4]; 3]);
    }
    match resolve(strategy) {
        Strategy::Avx2 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                return super::x86::cheb_4queries_3comp_state_avx2(&polys, count, x);
            }
            #[allow(unreachable_code)]
            query_3comp_state_scalar(&polys, count, x)
        }
        _ => query_3comp_state_scalar(&polys, count, x),
    }
}

/// Evaluates three component polynomial families at four abscissae, each lane
/// using its own coefficient slices of length `count`.
///
/// Returns values indexed `[component][lane]`.
///
/// # Panics
///
/// Panics when any slice is shorter than `count`.
#[must_use]
pub fn chebyshev_eval_4queries_3comp_value(
    polys: [[&[f64]; 4]; 3],
    count: usize,
    x: [f64; 4],
) -> [[f64; 4]; 3] {
    chebyshev_eval_4queries_3comp_value_with(Strategy::Auto, polys, count, x)
}

/// Like [`chebyshev_eval_4queries_3comp_value`] with an explicit strategy.
///
/// # Panics
///
/// Panics when any slice is shorter than `count`.
#[must_use]
pub fn chebyshev_eval_4queries_3comp_value_with(
    strategy: Strategy,
    polys: [[&[f64]; 4]; 3],
    count: usize,
    x: [f64; 4],
) -> [[f64; 4]; 3] {
    for family in &polys {
        for slice in family {
            assert!(
                slice.len() >= count,
                "coefficient count exceeds slice length"
            );
        }
    }
    if count == 0 {
        return [[0.0; 4]; 3];
    }
    match resolve(strategy) {
        Strategy::Avx2 => {
            #[cfg(all(feature = "simd", target_arch = "x86_64"))]
            {
                return super::x86::cheb_4queries_3comp_value_avx2(&polys, count, x);
            }
            #[allow(unreachable_code)]
            query_3comp_value_scalar(&polys, count, x)
        }
        _ => query_3comp_value_scalar(&polys, count, x),
    }
}

/// A Chebyshev kernel strategy resolved once per dataset or handle.
///
/// [`ChebKernel::select`] performs the CPU feature detection once; the
/// evaluation methods then dispatch directly without re-querying the CPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChebKernel {
    strategy: Strategy,
}

impl ChebKernel {
    /// Resolves the best available kernel for this CPU (honouring
    /// `force-scalar` and the `simd` feature).
    #[must_use]
    pub fn select() -> Self {
        Self {
            strategy: resolve(Strategy::Auto),
        }
    }

    /// Returns the resolved concrete strategy.
    #[must_use]
    pub const fn strategy(self) -> Strategy {
        self.strategy
    }

    /// Evaluates three packed expansions and their derivatives at one point.
    ///
    /// # Panics
    ///
    /// Panics when `3 * count > coeffs.len()`.
    #[must_use]
    pub fn eval_3comp_state(self, coeffs: &[f64], count: usize, x: f64) -> ([f64; 3], [f64; 3]) {
        assert!(
            count.saturating_mul(3) <= coeffs.len(),
            "coefficient count exceeds slice length"
        );
        if count == 0 {
            return ([0.0; 3], [0.0; 3]);
        }
        match self.strategy {
            Strategy::Avx2 => {
                #[cfg(all(feature = "simd", target_arch = "x86_64"))]
                {
                    return super::x86::cheb_3comp_state_avx2(coeffs, count, x);
                }
                #[allow(unreachable_code)]
                scalar_3comp_state(coeffs, count, x)
            }
            _ => scalar_3comp_state(coeffs, count, x),
        }
    }

    /// Evaluates three packed expansions at one point.
    ///
    /// # Panics
    ///
    /// Panics when `3 * count > coeffs.len()`.
    #[must_use]
    pub fn eval_3comp_value(self, coeffs: &[f64], count: usize, x: f64) -> [f64; 3] {
        assert!(
            count.saturating_mul(3) <= coeffs.len(),
            "coefficient count exceeds slice length"
        );
        if count == 0 {
            return [0.0; 3];
        }
        match self.strategy {
            Strategy::Avx2 => {
                #[cfg(all(feature = "simd", target_arch = "x86_64"))]
                {
                    return super::x86::cheb_3comp_value_avx2(coeffs, count, x);
                }
                #[allow(unreachable_code)]
                scalar_3comp_value(coeffs, count, x)
            }
            _ => scalar_3comp_value(coeffs, count, x),
        }
    }

    /// Evaluates three packed expansions and their derivatives at four dates.
    ///
    /// # Panics
    ///
    /// Panics when `3 * count > coeffs.len()`.
    #[must_use]
    pub fn eval_4dates_3comp_state(
        self,
        coeffs: &[f64],
        count: usize,
        x: [f64; 4],
    ) -> ([[f64; 4]; 3], [[f64; 4]; 3]) {
        assert!(
            count.saturating_mul(3) <= coeffs.len(),
            "coefficient count exceeds slice length"
        );
        if count == 0 {
            return ([[0.0; 4]; 3], [[0.0; 4]; 3]);
        }
        match self.strategy {
            Strategy::Avx2 => {
                #[cfg(all(feature = "simd", target_arch = "x86_64"))]
                {
                    return super::x86::cheb_4dates_3comp_state_avx2(coeffs, count, x);
                }
                #[allow(unreachable_code)]
                shared_3comp_state_scalar(coeffs, count, x)
            }
            _ => shared_3comp_state_scalar(coeffs, count, x),
        }
    }

    /// Evaluates three packed expansions at four dates.
    ///
    /// # Panics
    ///
    /// Panics when `3 * count > coeffs.len()`.
    #[must_use]
    pub fn eval_4dates_3comp_value(
        self,
        coeffs: &[f64],
        count: usize,
        x: [f64; 4],
    ) -> [[f64; 4]; 3] {
        assert!(
            count.saturating_mul(3) <= coeffs.len(),
            "coefficient count exceeds slice length"
        );
        if count == 0 {
            return [[0.0; 4]; 3];
        }
        match self.strategy {
            Strategy::Avx2 => {
                #[cfg(all(feature = "simd", target_arch = "x86_64"))]
                {
                    return super::x86::cheb_4dates_3comp_value_avx2(coeffs, count, x);
                }
                #[allow(unreachable_code)]
                shared_3comp_value_scalar(coeffs, count, x)
            }
            _ => shared_3comp_value_scalar(coeffs, count, x),
        }
    }

    /// Evaluates three expansion families at four independent records.
    ///
    /// # Panics
    ///
    /// Panics when any slice is shorter than `count`.
    #[must_use]
    pub fn eval_4queries_3comp_state(
        self,
        polys: [[&[f64]; 4]; 3],
        count: usize,
        x: [f64; 4],
    ) -> ([[f64; 4]; 3], [[f64; 4]; 3]) {
        for family in &polys {
            for slice in family {
                assert!(
                    slice.len() >= count,
                    "coefficient count exceeds slice length"
                );
            }
        }
        if count == 0 {
            return ([[0.0; 4]; 3], [[0.0; 4]; 3]);
        }
        match self.strategy {
            Strategy::Avx2 => {
                #[cfg(all(feature = "simd", target_arch = "x86_64"))]
                {
                    return super::x86::cheb_4queries_3comp_state_avx2(&polys, count, x);
                }
                #[allow(unreachable_code)]
                query_3comp_state_scalar(&polys, count, x)
            }
            _ => query_3comp_state_scalar(&polys, count, x),
        }
    }

    /// Evaluates three expansion families at four independent records.
    ///
    /// # Panics
    ///
    /// Panics when any slice is shorter than `count`.
    #[must_use]
    pub fn eval_4queries_3comp_value(
        self,
        polys: [[&[f64]; 4]; 3],
        count: usize,
        x: [f64; 4],
    ) -> [[f64; 4]; 3] {
        for family in &polys {
            for slice in family {
                assert!(
                    slice.len() >= count,
                    "coefficient count exceeds slice length"
                );
            }
        }
        if count == 0 {
            return [[0.0; 4]; 3];
        }
        match self.strategy {
            Strategy::Avx2 => {
                #[cfg(all(feature = "simd", target_arch = "x86_64"))]
                {
                    return super::x86::cheb_4queries_3comp_value_avx2(&polys, count, x);
                }
                #[allow(unreachable_code)]
                query_3comp_value_scalar(&polys, count, x)
            }
            _ => query_3comp_value_scalar(&polys, count, x),
        }
    }
}

/// Prefetches the cache line holding the start of `bytes` when SIMD kernels are
/// compiled and available. A no-op otherwise.
///
/// This is a scheduling hint only; it never affects results or faults.
pub fn prefetch(bytes: &[u8]) {
    #[cfg(all(feature = "simd", target_arch = "x86_64"))]
    if !cfg!(feature = "force-scalar") {
        super::x86::prefetch_read(bytes);
        return;
    }
    let _ = bytes;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_coeffs(order: usize) -> Vec<f64> {
        (0..order)
            .map(|k| ((k as f64) * 0.37 + 0.11).sin() / (1.0 + k as f64))
            .collect()
    }

    fn assert_close(a: [f64; 4], b: [f64; 4], tolerance: f64) {
        for lane in 0..4 {
            let scale = a[lane].abs().max(b[lane].abs()).max(1.0);
            assert!(
                (a[lane] - b[lane]).abs() <= tolerance * scale,
                "lane {lane}: {a:?} vs {b:?} (tolerance {tolerance})"
            );
        }
    }

    #[test]
    fn scalar_matches_direct_chebyshev() {
        // T0=1, T1=x, T2=2x^2-1, T3=4x^3-3x.
        let x = 0.37_f64;
        let coeffs = [1.5, -2.0, 0.75, 0.25];
        let value = scalar_value(&coeffs, x);
        let expected =
            1.5 + (-2.0) * x + 0.75 * (2.0 * x * x - 1.0) + 0.25 * (4.0 * x * x * x - 3.0 * x);
        assert!((value - expected).abs() < 1e-14);
        let (_, deriv) = scalar_state(&coeffs, x);
        let expected_d = -2.0 + 0.75 * 4.0 * x + 0.25 * (12.0 * x * x - 3.0);
        assert!((deriv - expected_d).abs() < 1e-14);
    }

    #[test]
    fn avx2_and_sse_agree_with_scalar() {
        let xs = [
            [-0.91, -0.13, 0.27, 0.88],
            [0.5, -0.5, 0.0, 1.0],
            [0.123456789, -0.987654321, 0.333333333, -0.777777777],
        ];
        for order in [1, 2, 3, 7, 16, 32] {
            let coeffs = sample_coeffs(order);
            for x in xs {
                let scalar_value =
                    chebyshev_eval_4dates_with(Strategy::Scalar, &coeffs, order, x, false);
                let scalar_deriv =
                    chebyshev_eval_4dates_with(Strategy::Scalar, &coeffs, order, x, true);
                let (scalar_v2, scalar_d2) =
                    chebyshev_eval_4dates_state_with(Strategy::Scalar, &coeffs, order, x);
                assert_eq!(scalar_value, scalar_v2);
                assert_eq!(scalar_deriv, scalar_d2);
                for strategy in [Strategy::Avx2, Strategy::Sse41] {
                    if !strategy.available() {
                        continue;
                    }
                    let value = chebyshev_eval_4dates_with(strategy, &coeffs, order, x, false);
                    let deriv = chebyshev_eval_4dates_with(strategy, &coeffs, order, x, true);
                    let (value2, deriv2) =
                        chebyshev_eval_4dates_state_with(strategy, &coeffs, order, x);
                    assert_close(value, scalar_value, 2e-14);
                    assert_close(deriv, scalar_deriv, 2e-13);
                    assert_close(value2, scalar_value, 2e-14);
                    assert_close(deriv2, scalar_deriv, 2e-13);
                }
            }
        }
    }

    #[test]
    fn queries_match_scalar_with_different_lengths() {
        let p0 = sample_coeffs(3);
        let p1 = sample_coeffs(9);
        let p2 = Vec::new();
        let p3 = sample_coeffs(1);
        let polys = [p0.as_slice(), p1.as_slice(), p2.as_slice(), p3.as_slice()];
        let x = [0.1, -0.4, 0.7, -0.9];
        let scalar_v = chebyshev_eval_4queries_with(Strategy::Scalar, polys, x, false);
        let scalar_d = chebyshev_eval_4queries_with(Strategy::Scalar, polys, x, true);
        for strategy in [Strategy::Avx2, Strategy::Sse41] {
            if !strategy.available() {
                continue;
            }
            let value = chebyshev_eval_4queries_with(strategy, polys, x, false);
            let deriv = chebyshev_eval_4queries_with(strategy, polys, x, true);
            let (value2, deriv2) = chebyshev_eval_4queries_state_with(strategy, polys, x);
            assert_close(value, scalar_v, 2e-14);
            assert_close(deriv, scalar_d, 2e-13);
            assert_close(value2, scalar_v, 2e-14);
            assert_close(deriv2, scalar_d, 2e-13);
        }
    }

    #[test]
    fn three_component_kernels_agree_with_scalar() {
        for order in [0, 1, 2, 3, 7, 13, 32] {
            let coeffs = sample_coeffs(3 * order);
            let x1 = 0.37;
            let x4 = [-0.91, -0.13, 0.27, 0.88];
            let scalar_v = chebyshev_eval_3comp_value_with(Strategy::Scalar, &coeffs, order, x1);
            let (scalar_sv, scalar_sd) =
                chebyshev_eval_3comp_state_with(Strategy::Scalar, &coeffs, order, x1);
            assert_eq!(scalar_v, scalar_sv);
            let scalar_4v =
                chebyshev_eval_4dates_3comp_value_with(Strategy::Scalar, &coeffs, order, x4);
            let (scalar_4sv, scalar_4sd) =
                chebyshev_eval_4dates_3comp_state_with(Strategy::Scalar, &coeffs, order, x4);
            assert_eq!(scalar_4v, scalar_4sv);

            // Four independent records for the query kernels.
            let p: Vec<Vec<f64>> = (0..4)
                .map(|lane| {
                    sample_coeffs(order)
                        .into_iter()
                        .map(|v| v + lane as f64)
                        .collect()
                })
                .collect();
            let polys = [
                [
                    p[0].as_slice(),
                    p[1].as_slice(),
                    p[2].as_slice(),
                    p[3].as_slice(),
                ],
                [
                    p[3].as_slice(),
                    p[0].as_slice(),
                    p[1].as_slice(),
                    p[2].as_slice(),
                ],
                [
                    p[1].as_slice(),
                    p[2].as_slice(),
                    p[3].as_slice(),
                    p[0].as_slice(),
                ],
            ];
            let scalar_qv =
                chebyshev_eval_4queries_3comp_value_with(Strategy::Scalar, polys, order, x4);
            let (scalar_qsv, scalar_qsd) =
                chebyshev_eval_4queries_3comp_state_with(Strategy::Scalar, polys, order, x4);
            assert_eq!(scalar_qv, scalar_qsv);

            for strategy in [Strategy::Avx2, Strategy::Sse41] {
                if !strategy.available() {
                    continue;
                }
                let value = chebyshev_eval_3comp_value_with(strategy, &coeffs, order, x1);
                let (sv, sd) = chebyshev_eval_3comp_state_with(strategy, &coeffs, order, x1);
                for c in 0..3 {
                    let mut tmp = [0.0; 4];
                    tmp[0] = value[c];
                    let mut sv4 = [0.0; 4];
                    sv4[0] = scalar_v[c];
                    assert_close(tmp, sv4, 2e-14);
                    let mut d4 = [0.0; 4];
                    d4[0] = sd[c];
                    let mut s4 = [0.0; 4];
                    s4[0] = scalar_sd[c];
                    assert_close(d4, s4, 2e-13);
                    assert_eq!(value[c], sv[c]);
                }
                let v4_0 = chebyshev_eval_4dates_3comp_value_with(strategy, &coeffs, order, x4);
                let (v4, d4) = chebyshev_eval_4dates_3comp_state_with(strategy, &coeffs, order, x4);
                let qv = chebyshev_eval_4queries_3comp_value_with(strategy, polys, order, x4);
                let (qsv, qsd) =
                    chebyshev_eval_4queries_3comp_state_with(strategy, polys, order, x4);
                for c in 0..3 {
                    assert_close(v4_0[c], scalar_4v[c], 2e-14);
                    assert_close(v4[c], scalar_4v[c], 2e-14);
                    assert_close(d4[c], scalar_4sd[c], 2e-13);
                    assert_close(qv[c], scalar_qv[c], 2e-14);
                    assert_close(qsv[c], scalar_qsv[c], 2e-14);
                    assert_close(qsd[c], scalar_qsd[c], 2e-13);
                }
            }
        }
    }

    #[test]
    fn cheb_kernel_matches_free_functions() {
        let kernel = ChebKernel::select();
        let coeffs = sample_coeffs(21);
        let (v, d) = kernel.eval_3comp_state(&coeffs, 7, 0.37);
        let (v2, d2) = chebyshev_eval_3comp_state(&coeffs, 7, 0.37);
        assert_eq!(v, v2);
        assert_eq!(d, d2);
        let x4 = [-0.9, -0.1, 0.4, 0.8];
        let (v4, d4) = kernel.eval_4dates_3comp_state(&coeffs, 7, x4);
        let (v42, d42) = chebyshev_eval_4dates_3comp_state(&coeffs, 7, x4);
        assert_eq!(v4, v42);
        assert_eq!(d4, d42);
        let p: Vec<Vec<f64>> = (0..4).map(|_| sample_coeffs(7)).collect();
        let polys = [
            [
                p[0].as_slice(),
                p[1].as_slice(),
                p[2].as_slice(),
                p[3].as_slice(),
            ],
            [
                p[3].as_slice(),
                p[0].as_slice(),
                p[1].as_slice(),
                p[2].as_slice(),
            ],
            [
                p[1].as_slice(),
                p[2].as_slice(),
                p[3].as_slice(),
                p[0].as_slice(),
            ],
        ];
        let (qv, qd) = kernel.eval_4queries_3comp_state(polys, 7, x4);
        let (qv2, qd2) = chebyshev_eval_4queries_3comp_state(polys, 7, x4);
        assert_eq!(qv, qv2);
        assert_eq!(qd, qd2);
    }

    #[test]
    fn prefetch_is_safe_on_empty_and_nonempty_slices() {
        prefetch(&[]);
        prefetch(&[0_u8; 64]);
    }
}
