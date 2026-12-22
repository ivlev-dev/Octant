//! Series evaluation: the `T^alpha` bookkeeping around the shared kernels.
//!
//! A section stores a universal v4 linear per-term bank (`term_schema = 8`,
//! `OCTBANK4`, `bank_version = 4`). Term `i`
//! contributes `S_i*sin(F_i) + C_i*cos(F_i)` with `F_i = phi0_i + phi1_i*T`;
//! VSOP87 stores `S = 0` (normally as a `ZERO_S` plane without bytes),
//! `C = A`, `phi0 = B` and `phi1 = C`, so the whole section is
//! `sum(A * cos(B + C*T))`. A `ZERO_C` bank stores no cosine plane and
//! evaluates to `0.0` without calling the kernel. The analytical derivative with respect
//! to `T` is
//!
//! ```text
//! dP/dT = alpha * T^(alpha-1) * sum(A cos(...)) - T^alpha * sum(A C sin(...))
//! ```
//!
//! and velocity in AU/day is `dP/dT / 365250`.
//!
//! The `sin`/`cos` work and the SIMD dispatch come from [`octant_series`]'s
//! [`KernelSet::linear_phase`]; this module decodes the container's
//! little-endian planes and applies the `T^alpha` factors. Planes are copied
//! into fixed-size stack buffers once per chunk, so evaluation allocates
//! nothing and works on unaligned container bytes.
//!
//! A dataset picks its [`KernelSet`] once, at load time, from the largest
//! argument its terms can produce.

use octant_core::{DAYS_PER_JULIAN_MILLENNIUM, JD_J2000};
#[cfg(test)]
use octant_data::Schema6View;
use octant_data::{F64Array, LinearView};
use octant_series::KernelSet;

/// Number of terms decoded into the stack buffers per kernel call.
///
/// The buffers hold the three planes (`phi0`, `phi1`, `C`) plus the scalar tail
/// of every section. 16 terms keep the working set at 384 bytes (six arrays of
/// 16 `f64` values), well inside L1, and give the AVX2 kernel four full vectors
/// per call.
const TERM_CHUNK: usize = 16;

/// Returns the linear view of a universal v4 analytical section.
///
/// The dataset validator rejects every other layout, so a failure here means
/// the container was mutated after validation; an empty view keeps evaluation
/// safe and deterministic.
#[cfg(test)]
pub(crate) fn linear_view<'a>(section: &octant_data::Section<'a>) -> Option<LinearView<'a>> {
    let bank = section.schema6_bank().ok()?;
    match bank.view() {
        Schema6View::Linear(view) => Some(view),
        Schema6View::MultiArg(_) => None,
        _ => None,
    }
}

/// Pre-resolved phase and amplitude planes of one cached section.
///
/// The fast variant borrows the container bytes as native `f64` slices once at
/// load time. The encoded variant keeps the byte planes for unaligned or
/// foreign-endian containers and decodes them in chunks during evaluation.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Planes<'a> {
    /// Zero-copy native slices.
    Native {
        phase0: &'a [f64],
        phase1: &'a [f64],
        cosine: &'a [f64],
    },
    /// Little-endian byte planes that cannot be viewed as native slices.
    Encoded {
        phase0: F64Array<'a>,
        phase1: F64Array<'a>,
        cosine: F64Array<'a>,
    },
    /// A `ZERO_C` section: the amplitude is a logical all-zero plane, so every
    /// evaluation returns `(0.0, 0.0)` without touching the phase planes or
    /// calling the kernel.
    Zero,
}

impl<'a> Planes<'a> {
    /// Empty placeholder used to initialise the fixed-size dataset cache.
    pub(crate) const EMPTY: Self = Self::Native {
        phase0: &[],
        phase1: &[],
        cosine: &[],
    };

    /// Resolves a validated linear view into cached planes.
    pub(crate) fn from_view(view: &LinearView<'a>) -> Self {
        if !view.has_cosine_plane() {
            return Self::Zero;
        }
        let phase0 = view.phase0_plane();
        let phase1 = view.phase1_plane();
        let cosine = view.cosine_plane();
        if let (Some(phase0), Some(phase1), Some(cosine)) =
            (phase0.as_slice(), phase1.as_slice(), cosine.as_slice())
        {
            Self::Native {
                phase0,
                phase1,
                cosine,
            }
        } else {
            Self::Encoded {
                phase0,
                phase1,
                cosine,
            }
        }
    }
}

/// Upper bound on `|phi0 + phi1*T|` over every contributing term of
/// `container` (a `ZERO_C` section has no amplitude and is skipped).
///
/// The bound is `max|phi0| + max|phi1| * max|T|`: conservative, but it costs
/// one pass over the phase planes, the same order as the structural validation
/// that already reads every term.
#[cfg(all(test, feature = "std"))]
pub(crate) fn max_argument(container: &octant_data::Container<'_>) -> f64 {
    let mut max_phase0 = 0.0_f64;
    let mut max_phase1 = 0.0_f64;
    let mut max_t = 0.0_f64;
    for section in container.sections() {
        max_t = max_t
            .max(millennia(section.validity_start))
            .max(millennia(section.validity_end));
        if let Some(view) = linear_view(&section) {
            if !view.has_cosine_plane() {
                continue;
            }
            for value in view.phase0_plane().iter() {
                max_phase0 = max_phase0.max(value.abs());
            }
            for value in view.phase1_plane().iter() {
                max_phase1 = max_phase1.max(value.abs());
            }
        }
    }
    max_phase0 + max_phase1 * max_t
}

/// `|T|` in Julian millennia for a Julian date.
pub(crate) fn millennia(jd: f64) -> f64 {
    ((jd - JD_J2000) / DAYS_PER_JULIAN_MILLENNIUM).abs()
}

/// Fused multiply-add when the target has it, plain arithmetic otherwise.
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

/// Evaluates `(sum C*cos(phi0 + phi1*T), -sum C*phi1*sin(phi0 + phi1*T))`.
pub(crate) fn linear_sums_planes(kernel: KernelSet, planes: &Planes<'_>, t: f64) -> (f64, f64) {
    match *planes {
        // The shipped containers are 64-byte aligned little-endian data, so the
        // shared kernel reads the planes in place. Unaligned or big-endian input
        // (for example a container embedded in a larger buffer) takes the stack
        // decode below.
        Planes::Native {
            phase0,
            phase1,
            cosine,
        } => kernel.linear_phase(phase0, phase1, cosine, true, t),
        Planes::Encoded {
            phase0,
            phase1,
            cosine,
        } => {
            let count = phase0.len();
            let mut p0 = [0.0_f64; TERM_CHUNK];
            let mut p1 = [0.0_f64; TERM_CHUNK];
            let mut c = [0.0_f64; TERM_CHUNK];
            let mut value = 0.0;
            let mut rate = 0.0;

            let mut base = 0;
            while base < count {
                let len = TERM_CHUNK.min(count - base);
                for index in 0..len {
                    let slot = base + index;
                    p0[index] = phase0.get(slot).unwrap_or(0.0);
                    p1[index] = phase1.get(slot).unwrap_or(0.0);
                    c[index] = cosine.get(slot).unwrap_or(0.0);
                }
                let (chunk_value, chunk_rate) =
                    kernel.linear_phase(&p0[..len], &p1[..len], &c[..len], true, t);
                value += chunk_value;
                rate += chunk_rate;
                base += len;
            }
            (value, rate)
        }
        Planes::Zero => (0.0, 0.0),
    }
}

/// Evaluates [`linear_sums_planes`] for four time arguments.
///
/// The planes are decoded once per chunk and reused by the four kernel calls.
pub(crate) fn linear_sums4_planes(
    kernel: KernelSet,
    planes: &Planes<'_>,
    ts: [f64; 4],
) -> [(f64, f64); 4] {
    match *planes {
        Planes::Native {
            phase0,
            phase1,
            cosine,
        } => {
            let mut sums = [(0.0, 0.0); 4];
            for (lane, t) in ts.iter().enumerate() {
                sums[lane] = kernel.linear_phase(phase0, phase1, cosine, true, *t);
            }
            sums
        }
        Planes::Encoded {
            phase0,
            phase1,
            cosine,
        } => {
            let count = phase0.len();
            let mut p0 = [0.0_f64; TERM_CHUNK];
            let mut p1 = [0.0_f64; TERM_CHUNK];
            let mut c = [0.0_f64; TERM_CHUNK];
            let mut sums = [(0.0, 0.0); 4];

            let mut base = 0;
            while base < count {
                let len = TERM_CHUNK.min(count - base);
                for index in 0..len {
                    let slot = base + index;
                    p0[index] = phase0.get(slot).unwrap_or(0.0);
                    p1[index] = phase1.get(slot).unwrap_or(0.0);
                    c[index] = cosine.get(slot).unwrap_or(0.0);
                }
                for (lane, t) in ts.iter().enumerate() {
                    let (value, rate) =
                        kernel.linear_phase(&p0[..len], &p1[..len], &c[..len], true, *t);
                    sums[lane].0 += value;
                    sums[lane].1 += rate;
                }
                base += len;
            }
            sums
        }
        Planes::Zero => [(0.0, 0.0); 4],
    }
}

/// Evaluates `sum(C*cos(phi0 + phi1*T)) * T^alpha`.
pub(crate) fn position_terms_planes(
    kernel: KernelSet,
    planes: &Planes<'_>,
    t: f64,
    alpha: u8,
) -> f64 {
    linear_sums_planes(kernel, planes, t).0 * integer_power(t, u32::from(alpha))
}

/// Evaluates the position and its time derivative in AU/day.
///
/// `alpha == 0` is handled without dividing by `T`, so `T = 0` is safe.
pub(crate) fn state_terms_planes(
    kernel: KernelSet,
    planes: &Planes<'_>,
    t: f64,
    alpha: u8,
) -> (f64, f64) {
    let (cosine, sine) = linear_sums_planes(kernel, planes, t);
    apply_alpha(cosine, sine, alpha, t)
}

/// Evaluates the position and derivative for four time arguments at once.
pub(crate) fn state_terms4_planes(
    kernel: KernelSet,
    planes: &Planes<'_>,
    ts: [f64; 4],
    alpha: u8,
) -> ([f64; 4], [f64; 4]) {
    let sums = linear_sums4_planes(kernel, planes, ts);
    let mut position = [0.0; 4];
    let mut velocity = [0.0; 4];
    for lane in 0..4 {
        let (p, v) = apply_alpha(sums[lane].0, sums[lane].1, alpha, ts[lane]);
        position[lane] = p;
        velocity[lane] = v;
    }
    (position, velocity)
}

/// Evaluates `sum(C*cos(phi0 + phi1*T))` for a zero-copy view.
#[cfg(all(test, feature = "std"))]
pub(crate) fn linear_sums(kernel: KernelSet, view: &LinearView<'_>, t: f64) -> (f64, f64) {
    linear_sums_planes(kernel, &Planes::from_view(view), t)
}

/// Evaluates `sum(C*cos(phi0 + phi1*T)) * T^alpha` for a zero-copy view.
#[cfg(all(test, feature = "std"))]
pub(crate) fn position_terms(kernel: KernelSet, view: &LinearView<'_>, t: f64, alpha: u8) -> f64 {
    position_terms_planes(kernel, &Planes::from_view(view), t, alpha)
}

/// Evaluates the position and derivative for a zero-copy view.
#[cfg(all(test, feature = "std"))]
pub(crate) fn state_terms(
    kernel: KernelSet,
    view: &LinearView<'_>,
    t: f64,
    alpha: u8,
) -> (f64, f64) {
    state_terms_planes(kernel, &Planes::from_view(view), t, alpha)
}

/// Evaluates the position and derivative for four times for a zero-copy view.
#[cfg(all(test, feature = "std"))]
pub(crate) fn state_terms4(
    kernel: KernelSet,
    view: &LinearView<'_>,
    ts: [f64; 4],
    alpha: u8,
) -> ([f64; 4], [f64; 4]) {
    state_terms4_planes(kernel, &Planes::from_view(view), ts, alpha)
}

/// Applies `T^alpha` to the raw cosine/sine sums and converts to AU/day.
fn apply_alpha(cosine_sum: f64, sine_sum: f64, alpha: u8, t: f64) -> (f64, f64) {
    let t_power = integer_power(t, u32::from(alpha));
    let position = cosine_sum * t_power;
    let derivative = if alpha == 0 {
        sine_sum
    } else {
        let lift = f64::from(alpha) * integer_power(t, u32::from(alpha) - 1);
        fma(lift, cosine_sum, sine_sum * t_power)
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
