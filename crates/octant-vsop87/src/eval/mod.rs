//! Series evaluation: kernel selection, argument bookkeeping and the `T^alpha`
//! factors.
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
//! # Kernels
//!
//! The three sums above are the only hot loop in the crate, so they are
//! provided by selectable kernels:
//!
//! * [`scalar`] — portable, no `unsafe`, `no_std` compatible, own polynomial
//!   `sin`/`cos`;
//! * [`x86`] — AVX2+FMA (4 lanes) and SSE4.1+FMA (2 lanes) intrinsics, chosen at
//!   run time with `is_x86_feature_detected!`;
//! * [`reference`] — the platform `sin`/`cos`, used when a container's arguments
//!   are outside the range the polynomial reduction supports, and as the
//!   accuracy oracle in tests.
//!
//! Kernel choice is made once per dataset construction and stored as function
//! pointers, so the hot path is a predictable indirect call per section.

mod coeffs;
mod reference;
mod scalar;
mod sincos;
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
mod x86;

use octant_core::{DAYS_PER_JULIAN_MILLENNIUM, JD_J2000};
use octant_data::Container;

/// Size of one term record in bytes for schema `V1` sections.
pub(crate) const TERM_SIZE: usize = 24;

/// Largest argument magnitude the fast kernels reduce accurately.
///
/// Two constraints meet here:
///
/// * `k = rint(x * 2/pi)` must be the true nearest integer, which needs
///   `|k| * 2^-53` well below `0.5`;
/// * the non-fused reduction (targets without hardware FMA) subtracts
///   `|k| * 7.5e-8` from a value of the same magnitude, so its rounding error
///   grows as `|k|`: `7e-18` at the VSOP87 limit, `4.4e-16` (2 ULP of unity) at
///   `1e8`, and noticeably worse beyond that.
///
/// `1e8` therefore bounds *both* reduction paths at 2 ULP or better. For the
/// shipped data the load-time bound above reaches `2.82e6` (VSOP87B), `2.50e6`
/// (D) and `2.35e6` (A/C/E), while the actual maximum over terms at a body's
/// validity edge is `1.9e6`, leaving a factor of 35. Anything beyond `1e8`
/// falls back to [`reference`], whose `sin`/`cos` accept any finite argument.
pub(crate) const MAX_SAFE_ARGUMENT: f64 = 100_000_000.0;

/// Which kernel a [`Kernels`] value points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KernelKind {
    /// Portable scalar kernel.
    Scalar,
    /// Platform `sin`/`cos` reference kernel.
    Reference,
    /// SSE4.1 + FMA, two lanes.
    ///
    /// Only constructed where the SIMD kernels are compiled in, but named by
    /// [`KernelKind::name`] on every target so that diagnostics and the
    /// measurement hooks can report the full set.
    #[cfg_attr(not(all(feature = "simd", target_arch = "x86_64")), allow(dead_code))]
    Sse41,
    /// AVX2 + FMA, four lanes.
    #[cfg_attr(not(all(feature = "simd", target_arch = "x86_64")), allow(dead_code))]
    Avx2,
}

impl KernelKind {
    /// Stable name used by benchmarks and diagnostics.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Scalar => "scalar",
            Self::Reference => "reference",
            Self::Sse41 => "sse4.1",
            Self::Avx2 => "avx2",
        }
    }
}

/// One section's cosine and sine sums for four time arguments.
type State4Fn = fn(&[u8], [f64; 4]) -> ([f64; 4], [f64; 4]);

/// The selected per-section kernels.
///
/// Every function takes the raw term bytes of one section and returns the
/// unnormalised cosine sum (`position`) and sine sum (`velocity` numerator);
/// the `T^alpha` and derivative bookkeeping happens in [`state_terms`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Kernels {
    kind: KernelKind,
    state: fn(&[u8], f64) -> (f64, f64),
    position: fn(&[u8], f64) -> f64,
    state4: State4Fn,
}

impl Kernels {
    /// Builds a kernel set; used by the per-implementation constants.
    pub(crate) const fn new(
        kind: KernelKind,
        state: fn(&[u8], f64) -> (f64, f64),
        position: fn(&[u8], f64) -> f64,
        state4: State4Fn,
    ) -> Self {
        Self {
            kind,
            state,
            position,
            state4,
        }
    }

    /// Picks the kernels for a validated container.
    ///
    /// Containers whose arguments could exceed [`MAX_SAFE_ARGUMENT`] use the
    /// [`reference`] kernels: the polynomial reduction would silently lose
    /// quadrant accuracy there, and a wrong ephemeris is worse than a slow one.
    pub(crate) fn select(container: &Container<'_>) -> Self {
        if max_argument(container) <= MAX_SAFE_ARGUMENT {
            Self::detect()
        } else {
            reference::KERNELS
        }
    }

    /// Returns the best kernel the current CPU supports.
    fn detect() -> Self {
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        if !cfg!(feature = "force-scalar") {
            if let Some(kernels) = x86::detect() {
                return kernels;
            }
        }
        scalar::KERNELS
    }

    /// Kind of the selected kernel.
    pub(crate) const fn kind(self) -> KernelKind {
        self.kind
    }

    /// Cosine sum of one section.
    fn cosine_sum(self, terms: &[u8], t: f64) -> f64 {
        (self.position)(terms, t)
    }

    /// Cosine and sine sums of one section.
    fn sums(self, terms: &[u8], t: f64) -> (f64, f64) {
        (self.state)(terms, t)
    }

    /// Cosine and sine sums of one section for four time arguments at once.
    fn sums4(self, terms: &[u8], ts: [f64; 4]) -> ([f64; 4], [f64; 4]) {
        (self.state4)(terms, ts)
    }

    /// Kernel set for an explicitly requested kind.
    ///
    /// Used by the measurement hook (`bench-kernels`) and by tests; returns
    /// `None` when the CPU cannot run the requested kernel.
    #[cfg(any(test, feature = "bench-kernels"))]
    pub(crate) fn for_kind(kind: KernelKind) -> Option<Self> {
        match kind {
            KernelKind::Scalar => Some(scalar::KERNELS),
            KernelKind::Reference => Some(reference::KERNELS),
            KernelKind::Sse41 | KernelKind::Avx2 => {
                #[cfg(all(feature = "simd", target_arch = "x86_64"))]
                {
                    x86::for_kind(kind)
                }
                #[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
                {
                    None
                }
            }
        }
    }
}

/// Upper bound on `|B + C*T|` over every term of `container`.
///
/// The bound is `max|B| + max|C| * max|T|`, which is conservative but exact
/// enough for the range check; it costs one pass over the term bytes, the same
/// order as the structural validation that already reads every term.
pub(crate) fn max_argument(container: &Container<'_>) -> f64 {
    let mut max_b = 0.0_f64;
    let mut max_c = 0.0_f64;
    let mut max_t = 0.0_f64;
    for section in container.sections() {
        max_t = max_t
            .max(millennia(section.validity_start))
            .max(millennia(section.validity_end));
        for term in section.terms.chunks_exact(TERM_SIZE) {
            max_b = max_b.max(scalar::read_term(term, 8).abs());
            max_c = max_c.max(scalar::read_term(term, 16).abs());
        }
    }
    max_b + max_c * max_t
}

/// `|T|` in Julian millennia for a Julian date.
fn millennia(jd: f64) -> f64 {
    ((jd - JD_J2000) / DAYS_PER_JULIAN_MILLENNIUM).abs()
}

/// Evaluates `sum(A cos(B + C*T)) * T^alpha`.
pub(crate) fn position_terms(kernels: &Kernels, terms: &[u8], t: f64, alpha: u8) -> f64 {
    kernels.cosine_sum(terms, t) * integer_power(t, u32::from(alpha))
}

/// Evaluates the position and its time derivative in AU/day.
///
/// `alpha == 0` is handled without dividing by `T`, so `T = 0` is safe.
pub(crate) fn state_terms(kernels: &Kernels, terms: &[u8], t: f64, alpha: u8) -> (f64, f64) {
    let (cosine_sum, sine_sum) = kernels.sums(terms, t);
    apply_alpha(cosine_sum, sine_sum, alpha, t)
}

/// Evaluates the position and derivative for four time arguments at once.
pub(crate) fn state_terms4(
    kernels: &Kernels,
    terms: &[u8],
    ts: [f64; 4],
    alpha: u8,
) -> ([f64; 4], [f64; 4]) {
    let (cosine_sums, sine_sums) = kernels.sums4(terms, ts);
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
        sincos::fma(lift, cosine_sum, -(sine_sum * t_power))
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
