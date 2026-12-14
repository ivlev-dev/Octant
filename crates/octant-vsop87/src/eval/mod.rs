//! Series evaluation: the `T^alpha` bookkeeping around the shared kernels.
//!
//! A section stores a schema-6 revision-2 linear per-term bank. Term `i`
//! contributes `S_i*sin(F_i) + C_i*cos(F_i)` with `F_i = phi0_i + phi1_i*T`;
//! VSOP87 stores `S = 0`, `C = A`, `phi0 = B` and `phi1 = C`, so the whole
//! section is `sum(A * cos(B + C*T))`. The analytical derivative with respect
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
use octant_data::{Container, LinearView, Schema6View};
use octant_series::KernelSet;

/// Number of terms decoded into the stack buffers per kernel call.
///
/// The buffers hold the three planes (`phi0`, `phi1`, `C`) plus the scalar tail
/// of every section. 64 terms keep the working set at 1.5 KiB, well inside L1,
/// and give the AVX2 kernel sixteen full vectors per call.
const TERM_CHUNK: usize = 16;

/// Returns the linear view of a schema-6 section.
///
/// The dataset validator rejects every other layout, so a failure here means
/// the container was mutated after validation; an empty view keeps evaluation
/// safe and deterministic.
pub(crate) fn linear_view<'a>(section: &octant_data::Section<'a>) -> Option<LinearView<'a>> {
    let bank = section.schema6_bank().ok()?;
    match bank.view() {
        Schema6View::Linear(view) => Some(view),
        Schema6View::MultiArg(_) => None,
    }
}

/// Upper bound on `|phi0 + phi1*T|` over every term of `container`.
///
/// The bound is `max|phi0| + max|phi1| * max|T|`: conservative, but it costs
/// one pass over the phase planes, the same order as the structural validation
/// that already reads every term.
pub(crate) fn max_argument(container: &Container<'_>) -> f64 {
    let mut max_phase0 = 0.0_f64;
    let mut max_phase1 = 0.0_f64;
    let mut max_t = 0.0_f64;
    for section in container.sections() {
        max_t = max_t
            .max(millennia(section.validity_start))
            .max(millennia(section.validity_end));
        if let Some(view) = linear_view(&section) {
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
fn millennia(jd: f64) -> f64 {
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
pub(crate) fn linear_sums(kernel: KernelSet, view: &LinearView<'_>, t: f64) -> (f64, f64) {
    let phase0 = view.phase0_plane();
    let phase1 = view.phase1_plane();
    let cosine = view.cosine_plane();
    let count = view.len();

    // The shipped containers are 64-byte aligned little-endian data, so the
    // shared kernel reads the planes in place. Unaligned or big-endian input
    // (for example a container embedded in a larger buffer) takes the stack
    // decode below.
    if let (Some(p0), Some(p1), Some(c)) = (phase0.as_slice(), phase1.as_slice(), cosine.as_slice())
    {
        return kernel.linear_phase(p0, p1, c, true, t);
    }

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

/// Evaluates [`linear_sums`] for four time arguments.
///
/// The planes are decoded once per chunk and reused by the four kernel calls.
pub(crate) fn linear_sums4(
    kernel: KernelSet,
    view: &LinearView<'_>,
    ts: [f64; 4],
) -> [(f64, f64); 4] {
    let phase0 = view.phase0_plane();
    let phase1 = view.phase1_plane();
    let cosine = view.cosine_plane();
    let count = view.len();

    if let (Some(p0), Some(p1), Some(c)) = (phase0.as_slice(), phase1.as_slice(), cosine.as_slice())
    {
        let mut sums = [(0.0, 0.0); 4];
        for (lane, t) in ts.iter().enumerate() {
            sums[lane] = kernel.linear_phase(p0, p1, c, true, *t);
        }
        return sums;
    }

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
            let (value, rate) = kernel.linear_phase(&p0[..len], &p1[..len], &c[..len], true, *t);
            sums[lane].0 += value;
            sums[lane].1 += rate;
        }
        base += len;
    }
    sums
}

/// Evaluates `sum(C*cos(phi0 + phi1*T)) * T^alpha`.
pub(crate) fn position_terms(kernel: KernelSet, view: &LinearView<'_>, t: f64, alpha: u8) -> f64 {
    linear_sums(kernel, view, t).0 * integer_power(t, u32::from(alpha))
}

/// Evaluates the position and its time derivative in AU/day.
///
/// `alpha == 0` is handled without dividing by `T`, so `T = 0` is safe.
pub(crate) fn state_terms(
    kernel: KernelSet,
    view: &LinearView<'_>,
    t: f64,
    alpha: u8,
) -> (f64, f64) {
    let (cosine, sine) = linear_sums(kernel, view, t);
    apply_alpha(cosine, sine, alpha, t)
}

/// Evaluates the position and derivative for four time arguments at once.
pub(crate) fn state_terms4(
    kernel: KernelSet,
    view: &LinearView<'_>,
    ts: [f64; 4],
    alpha: u8,
) -> ([f64; 4], [f64; 4]) {
    let sums = linear_sums4(kernel, view, ts);
    let mut position = [0.0; 4];
    let mut velocity = [0.0; 4];
    for lane in 0..4 {
        let (p, v) = apply_alpha(sums[lane].0, sums[lane].1, alpha, ts[lane]);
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
