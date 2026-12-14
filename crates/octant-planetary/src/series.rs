//! Per-body series storage and the two accumulation strategies.
//!
//! A section of a schema-6 revision-2 container holds one coordinate (`a`,
//! `l`, `k`, `h`, `q`, `p`) for one time power. Its contribution is
//!
//! ```text
//! sum_i (S_i·sin(φ0_i + φ1_i·t) + C_i·cos(φ0_i + φ1_i·t)) · t^alpha
//! ```
//!
//! The bank stores the deduplicated `(φ0, φ1)` table and the per-term `u32`
//! argument indices in the file, so both are zero-copy [`ArgumentTable`] and
//! [`U32Array`] planes.
//!
//! # Two strategies
//!
//! The same `(φ0, φ1)` pair appears in up to six coordinates and several time
//! powers: measured reuse is 7.96x for VSOP2013 and 12.36x for TOP2010.
//!
//! * [`Strategy::Shared`] evaluates `sin`/`cos` once per **distinct argument**
//!   and gathers the value for every term. With the AVX2 kernel the arguments
//!   are processed four at a time.
//! * [`Strategy::Dense`] evaluates four **consecutive terms** per call, walking
//!   the term order and gathering the argument of each. It is the
//!   diagnostic/reference path: it is about 3x slower than `Shared`.
//!
//! Both accumulate per section into a local sum and then add it to the element.
//! That order is not cosmetic: at `|t| = 6.5` the mean longitude reaches
//! 1.5e5 rad (one ULP is 3e-11 rad), so adding every term into the large
//! accumulator instead costs about 7e-10 rad and 2e-10 au in position.

use alloc::vec::Vec;

use octant_data::{F64Array, U32Array};

use crate::eval::{Elements, normalise};
use crate::theory::Body;
use octant_series::KernelSet;

/// Number of terms evaluated per sine/cosine call.
pub(crate) const LANES: usize = 4;

/// Distinct `(φ0, φ1)` pairs of one body.
#[derive(Clone, Copy)]
pub(crate) struct ArgumentTable<'a> {
    /// Constant-phase plane.
    pub(crate) phase0: F64Array<'a>,
    /// Phase-rate plane.
    pub(crate) phase1: F64Array<'a>,
}

impl ArgumentTable<'_> {
    /// Number of distinct arguments.
    #[must_use]
    pub(crate) fn len(&self) -> usize {
        self.phase0.len()
    }

    /// `(φ0, φ1)` of argument `index`.
    #[must_use]
    pub(crate) fn pair(&self, index: usize) -> Option<(f64, f64)> {
        Some((self.phase0.get(index)?, self.phase1.get(index)?))
    }
}

/// One section: one coordinate of one body for one time power.
#[derive(Clone, Copy)]
pub(crate) struct SectionData<'a> {
    /// Coordinate component 1..=6.
    pub(crate) coordinate: u8,
    /// Time power.
    pub(crate) alpha: u8,
    /// Argument index per term.
    index: U32Array<'a>,
    /// Sine amplitude plane.
    sine: F64Array<'a>,
    /// Cosine amplitude plane.
    cosine: F64Array<'a>,
}

impl SectionData<'_> {
    /// Number of terms.
    #[must_use]
    pub(crate) fn len(&self) -> usize {
        self.index.len()
    }
}

impl<'a> SectionData<'a> {
    /// Creates a section from a schema-6 revision-2 bank.
    pub(crate) fn new(
        coordinate: u8,
        alpha: u8,
        index: U32Array<'a>,
        sine: F64Array<'a>,
        cosine: F64Array<'a>,
    ) -> Self {
        Self {
            coordinate,
            alpha,
            index,
            sine,
            cosine,
        }
    }

    /// `(φ0, φ1)` of term `index`, from the shared body table.
    #[inline]
    fn phase_of(&self, index: usize, arguments: &ArgumentTable<'a>) -> (f64, f64) {
        arguments
            .pair(self.index.get(index).unwrap_or(0) as usize)
            .unwrap_or((0.0, 0.0))
    }
}

/// One body with its shared argument table.
#[derive(Clone)]
pub(crate) struct BodyData<'a> {
    /// The body.
    pub(crate) body: Body,
    /// `sqrt(GM_body + GM_sun)`.
    pub(crate) rgm: f64,
    /// Distinct `(φ0, φ1)` pairs of this body.
    pub(crate) arguments: ArgumentTable<'a>,
    /// Sections in container order (coordinate, then alpha).
    pub(crate) sections: Vec<SectionData<'a>>,
    /// Validity window from the container (JD TDB).
    pub(crate) validity: (f64, f64),
}

impl BodyData<'_> {
    /// Total number of terms.
    #[must_use]
    pub(crate) fn term_count(&self) -> usize {
        self.sections.iter().map(SectionData::len).sum()
    }

    /// Elements at `t` (in the section time unit) with the shared table.
    ///
    /// `trig` must hold `self.arguments.len()` interleaved `(sin, cos)` pairs.
    pub(crate) fn elements_shared(&self, t: f64, trig: &[[f64; 2]]) -> Elements {
        let mut powers = [1.0_f64; 21];
        for index in 1..21 {
            powers[index] = t * powers[index - 1];
        }
        let mut out = [0.0_f64; 6];
        for section in &self.sections {
            let scale = powers[usize::from(section.alpha)];
            let coordinate = usize::from(section.coordinate) - 1;
            let count = section
                .len()
                .min(section.sine.len())
                .min(section.cosine.len());
            let sum = if let (Some(sine), Some(cosine), Some(index)) = (
                section.sine.as_slice(),
                section.cosine.as_slice(),
                section.index.as_slice(),
            ) {
                sum_terms_slices(&sine[..count], &cosine[..count], &index[..count], trig)
            } else {
                sum_terms_planes(section.sine, section.cosine, section.index, count, trig)
            };
            out[coordinate] += scale * sum;
        }
        out[1] = normalise(out[1]);
        out
    }

    /// Elements at `t` with four consecutive terms per kernel call.
    pub(crate) fn elements_dense(&self, t: f64, kernel: KernelSet) -> Elements {
        let mut powers = [1.0_f64; 21];
        for index in 1..21 {
            powers[index] = t * powers[index - 1];
        }
        let mut out = [0.0_f64; 6];
        for section in &self.sections {
            let scale = powers[usize::from(section.alpha)];
            let coordinate = usize::from(section.coordinate) - 1;
            let count = section.len();
            // Four independent lane accumulators in term order, grouped
            // exactly like the shared path, so the two strategies are
            // bit-identical.
            let mut acc = [0.0_f64; LANES];

            let mut sine = section.sine.as_bytes().chunks_exact(8);
            let mut cosine = section.cosine.as_bytes().chunks_exact(8);
            let mut done = 0;
            while done + LANES <= count {
                let mut phases = [0.0_f64; LANES];
                let mut s = [0.0_f64; LANES];
                let mut c = [0.0_f64; LANES];
                for lane in 0..LANES {
                    let (phase0, phase1) = section.phase_of(done + lane, &self.arguments);
                    phases[lane] = phase0 + phase1 * t;
                    s[lane] = next(&mut sine);
                    c[lane] = next(&mut cosine);
                }
                let (sin, cos) = kernel.sin_cos4(phases);
                for lane in 0..LANES {
                    acc[lane] += s[lane] * sin[lane] + c[lane] * cos[lane];
                }
                done += LANES;
            }
            for (offset, index) in (done..count).enumerate() {
                let (phase0, phase1) = section.phase_of(index, &self.arguments);
                let phase = phase0 + phase1 * t;
                let (s, c) = (next(&mut sine), next(&mut cosine));
                let (sin, cos) = kernel.sin_cos(phase);
                acc[offset] += s * sin + c * cos;
            }
            let sum = (acc[0] + acc[1]) + (acc[2] + acc[3]);
            out[coordinate] += scale * sum;
        }
        out[1] = normalise(out[1]);
        out
    }
}

/// Folds the four lane accumulators in a fixed order.
#[inline(always)]
fn fold_acc(acc: [f64; LANES]) -> f64 {
    (acc[0] + acc[1]) + (acc[2] + acc[3])
}

/// Gathers `Σ (S·sin[arg] + C·cos[arg])` from native slices, four terms per
/// iteration with independent accumulators.
#[inline]
fn sum_terms_slices(sine: &[f64], cosine: &[f64], index: &[u32], trig: &[[f64; 2]]) -> f64 {
    let mut acc = [0.0_f64; LANES];
    let mut s_chunks = sine.chunks_exact(LANES);
    let mut c_chunks = cosine.chunks_exact(LANES);
    let mut i_chunks = index.chunks_exact(LANES);

    for ((s, c), indices) in s_chunks
        .by_ref()
        .zip(c_chunks.by_ref())
        .zip(i_chunks.by_ref())
    {
        let sc0 = trig[indices[0] as usize];
        let sc1 = trig[indices[1] as usize];
        let sc2 = trig[indices[2] as usize];
        let sc3 = trig[indices[3] as usize];
        acc[0] += s[0] * sc0[0] + c[0] * sc0[1];
        acc[1] += s[1] * sc1[0] + c[1] * sc1[1];
        acc[2] += s[2] * sc2[0] + c[2] * sc2[1];
        acc[3] += s[3] * sc3[0] + c[3] * sc3[1];
    }

    let s_tail = s_chunks.remainder();
    let c_tail = c_chunks.remainder();
    let i_tail = i_chunks.remainder();
    for lane in 0..s_tail.len().min(c_tail.len()).min(i_tail.len()) {
        let sc = trig[i_tail[lane] as usize];
        acc[lane] += s_tail[lane] * sc[0] + c_tail[lane] * sc[1];
    }
    fold_acc(acc)
}

/// Byte-plane fallback for targets or buffers that are not zero-copy native
/// slices (big-endian or unaligned planes). Same grouping and fold order as
/// [`sum_terms_slices`].
#[inline]
fn sum_terms_planes(
    sine: F64Array<'_>,
    cosine: F64Array<'_>,
    index: U32Array<'_>,
    count: usize,
    trig: &[[f64; 2]],
) -> f64 {
    let mut acc = [0.0_f64; LANES];
    let mut base = 0;
    while base + LANES <= count {
        for (lane, lane_acc) in acc.iter_mut().enumerate() {
            let i = base + lane;
            let sc = trig[index.get(i).unwrap_or(0) as usize];
            let s = sine.get(i).unwrap_or(0.0);
            let c = cosine.get(i).unwrap_or(0.0);
            *lane_acc += s * sc[0] + c * sc[1];
        }
        base += LANES;
    }
    for (offset, lane_acc) in acc.iter_mut().take(count - base).enumerate() {
        let i = base + offset;
        let sc = trig[index.get(i).unwrap_or(0) as usize];
        let s = sine.get(i).unwrap_or(0.0);
        let c = cosine.get(i).unwrap_or(0.0);
        *lane_acc += s * sc[0] + c * sc[1];
    }
    fold_acc(acc)
}

/// Reads the next little-endian `f64` from a chunk iterator.
#[inline]
fn next(chunks: &mut core::slice::ChunksExact<'_, u8>) -> f64 {
    f64::from_le_bytes(
        chunks
            .next()
            .and_then(|chunk| chunk.try_into().ok())
            .unwrap_or([0; 8]),
    )
}
