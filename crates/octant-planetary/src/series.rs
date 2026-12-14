//! Per-body series storage and the two accumulation strategies.
//!
//! A section of a schema-5 or schema-6 container holds one coordinate (`a`,
//! `l`, `k`, `h`, `q`, `p`) for one time power. Its contribution is
//!
//! ```text
//! sum_i (S_i·sin(φ0_i + φ1_i·t) + C_i·cos(φ0_i + φ1_i·t)) · t^alpha
//! ```
//!
//! The two schemas differ only in how the `(φ0, φ1)` pairs are stored:
//!
//! * schema 5 stores a pair per term; the loader deduplicates them into a
//!   [`ArgumentTable::Owned`] and builds a per-term index at load time;
//! * schema 6 stores the deduplicated table and the per-term `u32` indices in
//!   the file, so both are zero-copy [`ArgumentTable::Shared`] planes.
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

use octant_data::{F64Array, U32Array};

use crate::eval::{Elements, normalise};
use crate::theory::Body;
use octant_series::KernelSet;

/// Number of terms evaluated per sine/cosine call.
pub(crate) const LANES: usize = 4;

/// Per-term index into the body argument table.
#[derive(Clone)]
pub(crate) enum TermIndex<'a> {
    /// Deduplicated at load time from a schema-5 bank.
    Owned(Vec<u32>),
    /// Stored in a schema-6 `u32` plane.
    Shared(U32Array<'a>),
}

impl TermIndex<'_> {
    /// Number of terms.
    #[must_use]
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Owned(values) => values.len(),
            Self::Shared(values) => values.len(),
        }
    }

    /// Argument index of term `i`; `0` is impossible for a validated bank.
    #[must_use]
    pub(crate) fn get(&self, index: usize) -> u32 {
        match self {
            Self::Owned(values) => values.get(index).copied().unwrap_or(0),
            Self::Shared(values) => values.get(index).unwrap_or(0),
        }
    }
}

/// Distinct `(φ0, φ1)` pairs of one body.
#[derive(Clone)]
pub(crate) enum ArgumentTable<'a> {
    /// Built in memory from a schema-5 bank at load time.
    Owned(Vec<(f64, f64)>),
    /// Two zero-copy `f64` planes of a schema-6 container.
    Shared {
        /// Constant-phase plane.
        phase0: F64Array<'a>,
        /// Phase-rate plane.
        phase1: F64Array<'a>,
    },
}

impl ArgumentTable<'_> {
    /// Number of distinct arguments.
    #[must_use]
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Owned(values) => values.len(),
            Self::Shared { phase0, .. } => phase0.len(),
        }
    }

    /// `(φ0, φ1)` of argument `index`.
    #[must_use]
    pub(crate) fn pair(&self, index: usize) -> Option<(f64, f64)> {
        match self {
            Self::Owned(values) => values.get(index).copied(),
            Self::Shared { phase0, phase1 } => Some((phase0.get(index)?, phase1.get(index)?)),
        }
    }
}

/// One section: one coordinate of one body for one time power.
#[derive(Clone)]
pub(crate) struct SectionData<'a> {
    /// Coordinate component 1..=6.
    pub(crate) coordinate: u8,
    /// Time power.
    pub(crate) alpha: u8,
    /// Argument index per term.
    index: TermIndex<'a>,
    /// Constant phase plane of a schema-5 term (absent for schema 6).
    phase0: Option<F64Array<'a>>,
    /// Phase rate plane of a schema-5 term (absent for schema 6).
    phase1: Option<F64Array<'a>>,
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
    /// Creates a section from a schema-5 bank and its load-time index.
    pub(crate) fn new_owned(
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
            index: TermIndex::Owned(index),
            phase0: Some(phase0),
            phase1: Some(phase1),
            sine,
            cosine,
        }
    }

    /// Creates a section from a schema-6 bank (zero-copy index plane).
    pub(crate) fn new_shared(
        coordinate: u8,
        alpha: u8,
        index: U32Array<'a>,
        sine: F64Array<'a>,
        cosine: F64Array<'a>,
    ) -> Self {
        Self {
            coordinate,
            alpha,
            index: TermIndex::Shared(index),
            phase0: None,
            phase1: None,
            sine,
            cosine,
        }
    }

    /// `(φ0, φ1)` of term `index`, from the section or the shared table.
    #[inline]
    fn phase_of(&self, index: usize, arguments: &ArgumentTable<'a>) -> (f64, f64) {
        match (self.phase0, self.phase1) {
            (Some(phase0), Some(phase1)) => (
                phase0.get(index).unwrap_or(0.0),
                phase1.get(index).unwrap_or(0.0),
            ),
            _ => arguments
                .pair(self.index.get(index) as usize)
                .unwrap_or((0.0, 0.0)),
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
            let sum = match &section.index {
                TermIndex::Owned(index) => sum_terms(
                    section.sine,
                    section.cosine,
                    index.iter().copied(),
                    sin,
                    cos,
                    scale,
                ),
                TermIndex::Shared(index) => sum_terms(
                    section.sine,
                    section.cosine,
                    index
                        .as_bytes()
                        .chunks_exact(4)
                        .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap_or([0; 4]))),
                    sin,
                    cos,
                    scale,
                ),
            };
            out[coordinate] += sum;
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
            // One accumulator in term order, exactly like the shared path, so
            // the two strategies are bit-identical.
            let mut sum = 0.0_f64;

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
                    sum += scale * (s[lane] * sin[lane] + c[lane] * cos[lane]);
                }
                done += LANES;
            }
            for index in done..count {
                let (phase0, phase1) = section.phase_of(index, &self.arguments);
                let phase = phase0 + phase1 * t;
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

/// Gathers `Σ scale·(S·sin[arg] + C·cos[arg])` in term order.
fn sum_terms(
    sine: F64Array<'_>,
    cosine: F64Array<'_>,
    index: impl Iterator<Item = u32>,
    sin: &[f64],
    cos: &[f64],
    scale: f64,
) -> f64 {
    let mut sum = 0.0_f64;
    let sines = sine.as_bytes().chunks_exact(8);
    let cosines = cosine.as_bytes().chunks_exact(8);
    for ((s_bytes, c_bytes), argument) in sines.zip(cosines).zip(index) {
        let s = f64::from_le_bytes(s_bytes.try_into().unwrap_or([0; 8]));
        let c = f64::from_le_bytes(c_bytes.try_into().unwrap_or([0; 8]));
        let argument = argument as usize;
        sum += scale * (s * sin[argument] + c * cos[argument]);
    }
    sum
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
