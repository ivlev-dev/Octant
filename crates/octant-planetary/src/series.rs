//! Per-body series storage and the two accumulation strategies.
//!
//! A section of a schema-5 bank holds one coordinate (`a`, `l`, `k`, `h`, `q`,
//! `p`) for one time power. Its contribution is
//!
//! ```text
//! sum_i (S_i·sin(φ0_i + φ1_i·t) + C_i·cos(φ0_i + φ1_i·t)) · t^alpha
//! ```
//!
//! # Two strategies
//!
//! The same `(φ0, φ1)` pair appears in up to six coordinates and several time
//! powers: measured reuse is 7.96x for VSOP2013 and 12.36x for TOP2010.
//!
//! * [`Strategy::Shared`] evaluates `sin`/`cos` once per **distinct argument**
//!   and gathers the value for every term. With the AVX2 kernel the arguments
//!   are processed four at a time.
//! * [`Strategy::Dense`] evaluates four **consecutive terms** per call, reading
//!   the phase planes sequentially. It is the diagnostic/reference path: it is
//!   about 3x slower than `Shared` but needs no index table.
//!
//! Both accumulate per section into a local sum and then add it to the element.
//! That order is not cosmetic: at `|t| = 6.5` the mean longitude reaches
//! 1.5e5 rad (one ULP is 3e-11 rad), so adding every term into the large
//! accumulator instead costs about 7e-10 rad and 2e-10 au in position.

use alloc::vec::Vec;

use octant_data::F64Array;

use crate::eval::{Elements, normalise};
use crate::kernel::KernelKind;
use crate::theory::Body;

/// Number of terms evaluated per sine/cosine call.
pub(crate) const LANES: usize = 4;

/// One section: one coordinate of one body for one time power.
#[derive(Clone)]
pub(crate) struct SectionData<'a> {
    /// Coordinate component 1..=6.
    pub(crate) coordinate: u8,
    /// Time power.
    pub(crate) alpha: u8,
    /// Argument index per term (shared strategy).
    pub(crate) index: Vec<u32>,
    /// Constant phase plane.
    phase0: F64Array<'a>,
    /// Phase rate plane.
    phase1: F64Array<'a>,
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
    /// Creates a section from its decoded planes.
    pub(crate) fn new(
        coordinate: u8,
        alpha: u8,
        index: Vec<u32>,
        phase0: F64Array<'a>,
        phase1: F64Array<'a>,
        sine: F64Array<'a>,
        cosine: F64Array<'a>,
    ) -> Self {
        Self {
            coordinate,
            alpha,
            index,
            phase0,
            phase1,
            sine,
            cosine,
        }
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
    pub(crate) arguments: Vec<(f64, f64)>,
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

    /// Elements at `t` (Julian millennia) with the shared argument table.
    ///
    /// `sin`/`cos` must hold `self.arguments.len()` values.
    pub(crate) fn elements_shared(&self, t: f64, sin: &[f64], cos: &[f64]) -> Elements {
        let mut powers = [1.0_f64; 21];
        for index in 1..21 {
            powers[index] = t * powers[index - 1];
        }
        let mut out = [0.0_f64; 6];
        for section in &self.sections {
            let scale = powers[usize::from(section.alpha)];
            let coordinate = usize::from(section.coordinate) - 1;
            let mut sum = 0.0_f64;
            let sines = section.sine.as_bytes().chunks_exact(8);
            let cosines = section.cosine.as_bytes().chunks_exact(8);
            for ((s_bytes, c_bytes), &argument) in sines.zip(cosines).zip(section.index.iter()) {
                let s = f64::from_le_bytes(s_bytes.try_into().unwrap_or([0; 8]));
                let c = f64::from_le_bytes(c_bytes.try_into().unwrap_or([0; 8]));
                let argument = argument as usize;
                sum += scale * (s * sin[argument] + c * cos[argument]);
            }
            out[coordinate] += sum;
        }
        out[1] = normalise(out[1]);
        out
    }

    /// Elements at `t` with four consecutive terms per kernel call.
    pub(crate) fn elements_dense(&self, t: f64, kernel: KernelKind) -> Elements {
        let mut powers = [1.0_f64; 21];
        for index in 1..21 {
            powers[index] = t * powers[index - 1];
        }
        let mut out = [0.0_f64; 6];
        for section in &self.sections {
            let scale = powers[usize::from(section.alpha)];
            let coordinate = usize::from(section.coordinate) - 1;
            let count = section.len();
            // One accumulator in term order, exactly like the shared path, so
            // the two strategies are bit-identical.
            let mut sum = 0.0_f64;

            let mut phase0 = section.phase0.as_bytes().chunks_exact(8);
            let mut phase1 = section.phase1.as_bytes().chunks_exact(8);
            let mut sine = section.sine.as_bytes().chunks_exact(8);
            let mut cosine = section.cosine.as_bytes().chunks_exact(8);
            let mut done = 0;
            while done + LANES <= count {
                let mut phases = [0.0_f64; LANES];
                let mut s = [0.0_f64; LANES];
                let mut c = [0.0_f64; LANES];
                for lane in 0..LANES {
                    phases[lane] = next(&mut phase0) + next(&mut phase1) * t;
                    s[lane] = next(&mut sine);
                    c[lane] = next(&mut cosine);
                }
                let (sin, cos) = kernel.sin_cos4(phases);
                for lane in 0..LANES {
                    sum += scale * (s[lane] * sin[lane] + c[lane] * cos[lane]);
                }
                done += LANES;
            }
            for _ in done..count {
                let phase = next(&mut phase0) + next(&mut phase1) * t;
                let (s, c) = (next(&mut sine), next(&mut cosine));
                let (sin, cos) = kernel.sin_cos(phase);
                sum += scale * (s * sin + c * cos);
            }
            out[coordinate] += sum;
        }
        out[1] = normalise(out[1]);
        out
    }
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
