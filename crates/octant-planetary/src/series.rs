//! Per-body series storage and the two accumulation strategies.
//!
//! A section of a schema-6 revision-3 container holds one coordinate (`a`,
//! `l`, `k`, `h`, `q`, `p`) for one time power. Its contribution is
//!
//! ```text
//! sum_i (S_i·sin(φ0_i + φ1_i·t) + C_i·cos(φ0_i + φ1_i·t)) · t^alpha
//! ```
//!
//! The bank stores the deduplicated `(φ0, φ1)` table and the per-term `u16`
//! argument indices in the file, so both are zero-copy [`ArgumentTable`] and
//! [`U16Array`] planes. Revision 3 may store `S` and `C` as one interleaved
//! `[S_i, C_i]` pair plane (`INTERLEAVED_SC`), may omit an all-zero plane
//! behind `ZERO_S`/`ZERO_C`, or may keep separate `S` and `C` planes.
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
//!
//! # Multi-date blocking
//!
//! The batch entry points evaluate four dates together as four lanes of one
//! [`BodyData::elements_shared_4dates`] pass: the term planes `S`, `C` and
//! `index` are read once per four dates, the phase planes are read once to
//! produce a `4 × arguments` table, and the shared `sin`/`cos` kernel fills one
//! date-interleaved row per argument. The summation keeps the same per-date
//! four-lane term grouping as [`BodyData::elements_shared`], so the blocked
//! path is bit-identical to four single-date calls. A trailing group of fewer
//! than four dates uses the single-date path.

use alloc::vec::Vec;

use octant_data::{DataError, F64Array, U16Array};

use crate::eval::{Elements, normalise};
use crate::theory::Body;
use octant_series::{FourDateTrig, KernelSet};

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
    /// Number of terms.
    count: usize,
    /// `u16` argument index per term.
    index: U16Array<'a>,
    /// Sine amplitude plane (contiguous, strided or logical zero).
    sine: F64Array<'a>,
    /// Cosine amplitude plane (contiguous, strided or logical zero).
    cosine: F64Array<'a>,
    /// Interleaved `[S_i, C_i]` pair plane when `INTERLEAVED_SC` is set.
    pair: Option<F64Array<'a>>,
    /// Whether `S` is a logical all-zero plane.
    zero_s: bool,
    /// Whether `C` is a logical all-zero plane.
    zero_c: bool,
}

impl<'a> SectionData<'a> {
    /// Creates a section from a schema-6 revision-3 bank.
    ///
    /// Rejects mismatched plane lengths (including a pair plane that is not
    /// `2 * count` elements or an interleaved view with a zero component).
    pub(crate) fn new(
        coordinate: u8,
        alpha: u8,
        count: usize,
        index: U16Array<'a>,
        sine: F64Array<'a>,
        cosine: F64Array<'a>,
        pair: Option<F64Array<'a>>,
    ) -> Result<Self, DataError> {
        let pair_len = count.checked_mul(2).ok_or(DataError::InvalidSection)?;
        if index.len() != count || sine.len() != count || cosine.len() != count {
            return Err(DataError::InvalidSection);
        }
        if let Some(pair) = pair {
            if pair.len() != pair_len || sine.is_zero() || cosine.is_zero() {
                return Err(DataError::InvalidSection);
            }
        }
        let zero_s = sine.is_zero();
        let zero_c = cosine.is_zero();
        Ok(Self {
            coordinate,
            alpha,
            count,
            index,
            sine,
            cosine,
            pair,
            zero_s,
            zero_c,
        })
    }

    /// Number of terms.
    #[must_use]
    pub(crate) fn len(&self) -> usize {
        self.count
    }

    /// Sums this section at one date with the shared argument table.
    ///
    /// `trig` holds one interleaved `(sin, cos)` pair per distinct argument.
    /// Native little-endian planes take the slice fast path; the byte-decoding
    /// fallback uses the same four-lane grouping and fold order, so both are
    /// bit-identical.
    pub(crate) fn sum_terms(&self, trig: &[[f64; 2]]) -> f64 {
        let count = self.count;
        if let Some(pair) = self.pair {
            if let (Some(pairs), Some(index)) = (pair.as_slice(), self.index.as_slice()) {
                return sum_terms_slices_pairs(&pairs[..count * 2], &index[..count], trig);
            }
            return sum_terms_planes_pairs(pair, self.index, count, trig);
        }
        if self.zero_s && self.zero_c {
            return 0.0;
        }
        if self.zero_s {
            if let (Some(cosine), Some(index)) = (self.cosine.as_slice(), self.index.as_slice()) {
                return sum_terms_slices_cosine(&cosine[..count], &index[..count], trig);
            }
            return sum_terms_planes_cosine(self.cosine, self.index, count, trig);
        }
        if self.zero_c {
            if let (Some(sine), Some(index)) = (self.sine.as_slice(), self.index.as_slice()) {
                return sum_terms_slices_sine(&sine[..count], &index[..count], trig);
            }
            return sum_terms_planes_sine(self.sine, self.index, count, trig);
        }
        if let (Some(sine), Some(cosine), Some(index)) = (
            self.sine.as_slice(),
            self.cosine.as_slice(),
            self.index.as_slice(),
        ) {
            return sum_terms_slices_u16(&sine[..count], &cosine[..count], &index[..count], trig);
        }
        sum_terms_planes_u16(self.sine, self.cosine, self.index, count, trig)
    }

    /// Sums this section at four dates in one term pass.
    ///
    /// `trig` holds one four-date row per distinct argument. Fast paths use
    /// the `u16`/interleaved pair kernels; zero-plane and byte-decoding
    /// fallbacks keep the same four-lane grouping and fold order, so every
    /// path is bit-identical to the single-date accumulation.
    pub(crate) fn sum_terms_4dates(&self, trig: &[FourDateTrig], kernel: KernelSet) -> [f64; 4] {
        let count = self.count;
        if let Some(pair) = self.pair {
            if let (Some(pairs), Some(index)) = (pair.as_slice(), self.index.as_slice()) {
                return kernel.sum_terms_4dates_pairs(&pairs[..count * 2], &index[..count], trig);
            }
            return sum_terms_planes_pairs_4dates(pair, self.index, count, trig);
        }
        if self.zero_s && self.zero_c {
            return [0.0; 4];
        }
        if self.zero_s {
            if let (Some(cosine), Some(index)) = (self.cosine.as_slice(), self.index.as_slice()) {
                return sum_terms_4dates_cosine(&cosine[..count], &index[..count], trig);
            }
            return sum_terms_planes_cosine_4dates(self.cosine, self.index, count, trig);
        }
        if self.zero_c {
            if let (Some(sine), Some(index)) = (self.sine.as_slice(), self.index.as_slice()) {
                return sum_terms_4dates_sine(&sine[..count], &index[..count], trig);
            }
            return sum_terms_planes_sine_4dates(self.sine, self.index, count, trig);
        }
        if let (Some(sine), Some(cosine), Some(index)) = (
            self.sine.as_slice(),
            self.cosine.as_slice(),
            self.index.as_slice(),
        ) {
            return kernel.sum_terms_4dates_u16(
                &sine[..count],
                &cosine[..count],
                &index[..count],
                trig,
            );
        }
        sum_terms_planes_u16_4dates(self.sine, self.cosine, self.index, count, trig)
    }

    /// Sums this section at `t` with four consecutive terms per sine/cosine
    /// call (the [`Strategy::Dense`](crate::Strategy::Dense) path).
    pub(crate) fn dense_sum(
        &self,
        t: f64,
        kernel: KernelSet,
        arguments: &ArgumentTable<'a>,
    ) -> f64 {
        if self.zero_s && self.zero_c {
            return 0.0;
        }
        if let Some(pair) = self.pair {
            if let (Some(pairs), Some(index)) = (pair.as_slice(), self.index.as_slice()) {
                let pairs = &pairs[..self.count * 2];
                let index = &index[..self.count];
                return self.dense_with(t, kernel, arguments, |i| {
                    let base = i * 2;
                    (pairs[base], pairs[base + 1], index[i])
                });
            }
            return self.dense_with(t, kernel, arguments, |i| {
                (
                    pair.get(i * 2).unwrap_or(0.0),
                    pair.get(i * 2 + 1).unwrap_or(0.0),
                    self.index.get(i).unwrap_or(0),
                )
            });
        }
        if self.zero_s {
            if let (Some(cosine), Some(index)) = (self.cosine.as_slice(), self.index.as_slice()) {
                let cosine = &cosine[..self.count];
                let index = &index[..self.count];
                return self.dense_with(t, kernel, arguments, |i| (0.0, cosine[i], index[i]));
            }
            return self.dense_with(t, kernel, arguments, |i| {
                (
                    0.0,
                    self.cosine.get(i).unwrap_or(0.0),
                    self.index.get(i).unwrap_or(0),
                )
            });
        }
        if self.zero_c {
            if let (Some(sine), Some(index)) = (self.sine.as_slice(), self.index.as_slice()) {
                let sine = &sine[..self.count];
                let index = &index[..self.count];
                return self.dense_with(t, kernel, arguments, |i| (sine[i], 0.0, index[i]));
            }
            return self.dense_with(t, kernel, arguments, |i| {
                (
                    self.sine.get(i).unwrap_or(0.0),
                    0.0,
                    self.index.get(i).unwrap_or(0),
                )
            });
        }
        if let (Some(sine), Some(cosine), Some(index)) = (
            self.sine.as_slice(),
            self.cosine.as_slice(),
            self.index.as_slice(),
        ) {
            let sine = &sine[..self.count];
            let cosine = &cosine[..self.count];
            let index = &index[..self.count];
            return self.dense_with(t, kernel, arguments, |i| (sine[i], cosine[i], index[i]));
        }
        self.dense_with(t, kernel, arguments, |i| {
            (
                self.sine.get(i).unwrap_or(0.0),
                self.cosine.get(i).unwrap_or(0.0),
                self.index.get(i).unwrap_or(0),
            )
        })
    }

    /// Shared dense loop over a layout-specific term getter.
    fn dense_with(
        &self,
        t: f64,
        kernel: KernelSet,
        arguments: &ArgumentTable<'a>,
        term: impl Fn(usize) -> (f64, f64, u16),
    ) -> f64 {
        let count = self.count;
        let mut acc = [0.0_f64; LANES];
        let mut done = 0;
        while done + LANES <= count {
            let mut phases = [0.0_f64; LANES];
            let mut s = [0.0_f64; LANES];
            let mut c = [0.0_f64; LANES];
            for lane in 0..LANES {
                let (s_lane, c_lane, argument) = term(done + lane);
                let (phase0, phase1) = arguments.pair(usize::from(argument)).unwrap_or((0.0, 0.0));
                phases[lane] = phase0 + phase1 * t;
                s[lane] = s_lane;
                c[lane] = c_lane;
            }
            let (sin, cos) = kernel.sin_cos4(phases);
            for lane in 0..LANES {
                acc[lane] += contribution(
                    s[lane],
                    c[lane],
                    sin[lane],
                    cos[lane],
                    self.zero_s,
                    self.zero_c,
                );
            }
            done += LANES;
        }
        for (offset, lane_acc) in acc.iter_mut().enumerate().take(count - done) {
            let (s_term, c_term, argument) = term(done + offset);
            let (phase0, phase1) = arguments.pair(usize::from(argument)).unwrap_or((0.0, 0.0));
            let phase = phase0 + phase1 * t;
            let (sin, cos) = kernel.sin_cos(phase);
            *lane_acc += contribution(s_term, c_term, sin, cos, self.zero_s, self.zero_c);
        }
        fold_acc(acc)
    }
}

/// One term's contribution, skipping an all-zero plane explicitly.
#[inline(always)]
fn contribution(s: f64, c: f64, sin: f64, cos: f64, zero_s: bool, zero_c: bool) -> f64 {
    match (zero_s, zero_c) {
        (false, false) => s * sin + c * cos,
        (true, false) => c * cos,
        (false, true) => s * sin,
        (true, true) => 0.0,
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
            out[coordinate] += scale * section.sum_terms(trig);
        }
        out[1] = normalise(out[1]);
        out
    }

    /// Elements at four dates in one blocked pass over the shared table.
    ///
    /// `times` holds the four date variables `t` in the section time unit and
    /// `trig` must hold `self.arguments.len()` rows of
    /// `[sin(d0..d3), cos(d0..d3)]` (the layout of
    /// [`octant_series::KernelSet::sin_cos_4dates`]). The result is
    /// bit-identical to calling [`BodyData::elements_shared`] once per date.
    pub(crate) fn elements_shared_4dates(
        &self,
        times: [f64; 4],
        trig: &[FourDateTrig],
        kernel: KernelSet,
    ) -> [Elements; 4] {
        let mut powers = [[1.0_f64; 4]; 21];
        for alpha in 1..21 {
            for date in 0..4 {
                powers[alpha][date] = times[date] * powers[alpha - 1][date];
            }
        }
        let mut out = [[0.0_f64; 6]; 4];
        for section in &self.sections {
            let coordinate = usize::from(section.coordinate) - 1;
            let sums = section.sum_terms_4dates(trig, kernel);
            let alpha = usize::from(section.alpha);
            for date in 0..4 {
                out[date][coordinate] += powers[alpha][date] * sums[date];
            }
        }
        for elements in &mut out {
            elements[1] = normalise(elements[1]);
        }
        out
    }

    /// Combines precomputed per-section four-date sums into elements.
    ///
    /// `sums[section_index]` is the result of one section's
    /// [`SectionData::sum_terms_4dates`] pass. Sections are folded in container
    /// order exactly like [`BodyData::elements_shared_4dates`], so computing the
    /// sums in parallel yields bit-identical output.
    #[cfg(feature = "parallel")]
    pub(crate) fn elements_4dates_from_sums(
        &self,
        times: [f64; 4],
        sums: &[[f64; 4]],
    ) -> [Elements; 4] {
        let mut powers = [[1.0_f64; 4]; 21];
        for alpha in 1..21 {
            for date in 0..4 {
                powers[alpha][date] = times[date] * powers[alpha - 1][date];
            }
        }
        let mut out = [[0.0_f64; 6]; 4];
        for (section, sums) in self.sections.iter().zip(sums) {
            let coordinate = usize::from(section.coordinate) - 1;
            let alpha = usize::from(section.alpha);
            for date in 0..4 {
                out[date][coordinate] += powers[alpha][date] * sums[date];
            }
        }
        for elements in &mut out {
            elements[1] = normalise(elements[1]);
        }
        out
    }

    /// Computes every section's four-date sum in parallel across the shared
    /// argument table.
    ///
    /// Each section writes its own slot of `sums`; the caller folds the slots
    /// in container order. This keeps one four-date `trig` table shared by all
    /// workers instead of one larger table per worker, which is what makes the
    /// parallel batch path scale on small shared caches.
    #[cfg(feature = "parallel")]
    pub(crate) fn section_sums_4dates_parallel(
        &self,
        trig: &[FourDateTrig],
        kernel: KernelSet,
        sums: &mut [[f64; 4]],
    ) {
        use rayon::prelude::*;
        self.sections
            .par_iter()
            .zip(sums.par_iter_mut())
            .for_each(|(section, slot)| {
                *slot = section.sum_terms_4dates(trig, kernel);
            });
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
            let sum = section.dense_sum(t, kernel, &self.arguments);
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

/// Folds the four term-lane accumulators of four dates in the same order.
#[inline]
fn fold_4dates(acc: [[f64; 4]; LANES]) -> [f64; 4] {
    let mut out = [0.0_f64; 4];
    for date in 0..4 {
        out[date] = fold_acc([acc[0][date], acc[1][date], acc[2][date], acc[3][date]]);
    }
    out
}

/// Gathers `Σ (S·sin[arg] + C·cos[arg])` from native `u16` planes, four terms
/// per iteration with independent accumulators.
#[inline]
fn sum_terms_slices_u16(sine: &[f64], cosine: &[f64], index: &[u16], trig: &[[f64; 2]]) -> f64 {
    let mut acc = [0.0_f64; LANES];
    let mut s_chunks = sine.chunks_exact(LANES);
    let mut c_chunks = cosine.chunks_exact(LANES);
    let mut i_chunks = index.chunks_exact(LANES);

    for ((s, c), indices) in s_chunks
        .by_ref()
        .zip(c_chunks.by_ref())
        .zip(i_chunks.by_ref())
    {
        let sc0 = trig[usize::from(indices[0])];
        let sc1 = trig[usize::from(indices[1])];
        let sc2 = trig[usize::from(indices[2])];
        let sc3 = trig[usize::from(indices[3])];
        acc[0] += s[0] * sc0[0] + c[0] * sc0[1];
        acc[1] += s[1] * sc1[0] + c[1] * sc1[1];
        acc[2] += s[2] * sc2[0] + c[2] * sc2[1];
        acc[3] += s[3] * sc3[0] + c[3] * sc3[1];
    }

    let s_tail = s_chunks.remainder();
    let c_tail = c_chunks.remainder();
    let i_tail = i_chunks.remainder();
    for lane in 0..s_tail.len().min(c_tail.len()).min(i_tail.len()) {
        let sc = trig[usize::from(i_tail[lane])];
        acc[lane] += s_tail[lane] * sc[0] + c_tail[lane] * sc[1];
    }
    fold_acc(acc)
}

/// Gathers from one interleaved `[S_i, C_i]` pair plane, four terms per
/// iteration.
#[inline]
fn sum_terms_slices_pairs(pairs: &[f64], index: &[u16], trig: &[[f64; 2]]) -> f64 {
    let mut acc = [0.0_f64; LANES];
    let mut p_chunks = pairs.chunks_exact(LANES * 2);
    let mut i_chunks = index.chunks_exact(LANES);

    for (p, indices) in p_chunks.by_ref().zip(i_chunks.by_ref()) {
        let sc0 = trig[usize::from(indices[0])];
        let sc1 = trig[usize::from(indices[1])];
        let sc2 = trig[usize::from(indices[2])];
        let sc3 = trig[usize::from(indices[3])];
        acc[0] += p[0] * sc0[0] + p[1] * sc0[1];
        acc[1] += p[2] * sc1[0] + p[3] * sc1[1];
        acc[2] += p[4] * sc2[0] + p[5] * sc2[1];
        acc[3] += p[6] * sc3[0] + p[7] * sc3[1];
    }

    let p_tail = p_chunks.remainder();
    let i_tail = i_chunks.remainder();
    for lane in 0..i_tail.len().min(p_tail.len() / 2) {
        let sc = trig[usize::from(i_tail[lane])];
        acc[lane] += p_tail[lane * 2] * sc[0] + p_tail[lane * 2 + 1] * sc[1];
    }
    fold_acc(acc)
}

/// Gathers from the cosine plane only (`ZERO_S` bank), four terms per
/// iteration.
#[inline]
fn sum_terms_slices_cosine(cosine: &[f64], index: &[u16], trig: &[[f64; 2]]) -> f64 {
    let mut acc = [0.0_f64; LANES];
    let mut c_chunks = cosine.chunks_exact(LANES);
    let mut i_chunks = index.chunks_exact(LANES);
    for (c, indices) in c_chunks.by_ref().zip(i_chunks.by_ref()) {
        let sc0 = trig[usize::from(indices[0])];
        let sc1 = trig[usize::from(indices[1])];
        let sc2 = trig[usize::from(indices[2])];
        let sc3 = trig[usize::from(indices[3])];
        acc[0] += c[0] * sc0[1];
        acc[1] += c[1] * sc1[1];
        acc[2] += c[2] * sc2[1];
        acc[3] += c[3] * sc3[1];
    }
    let c_tail = c_chunks.remainder();
    let i_tail = i_chunks.remainder();
    for lane in 0..c_tail.len().min(i_tail.len()) {
        let sc = trig[usize::from(i_tail[lane])];
        acc[lane] += c_tail[lane] * sc[1];
    }
    fold_acc(acc)
}

/// Gathers from the sine plane only (`ZERO_C` bank), four terms per
/// iteration.
#[inline]
fn sum_terms_slices_sine(sine: &[f64], index: &[u16], trig: &[[f64; 2]]) -> f64 {
    let mut acc = [0.0_f64; LANES];
    let mut s_chunks = sine.chunks_exact(LANES);
    let mut i_chunks = index.chunks_exact(LANES);
    for (s, indices) in s_chunks.by_ref().zip(i_chunks.by_ref()) {
        let sc0 = trig[usize::from(indices[0])];
        let sc1 = trig[usize::from(indices[1])];
        let sc2 = trig[usize::from(indices[2])];
        let sc3 = trig[usize::from(indices[3])];
        acc[0] += s[0] * sc0[0];
        acc[1] += s[1] * sc1[0];
        acc[2] += s[2] * sc2[0];
        acc[3] += s[3] * sc3[0];
    }
    let s_tail = s_chunks.remainder();
    let i_tail = i_chunks.remainder();
    for lane in 0..s_tail.len().min(i_tail.len()) {
        let sc = trig[usize::from(i_tail[lane])];
        acc[lane] += s_tail[lane] * sc[0];
    }
    fold_acc(acc)
}

/// Byte-plane fallback for separate `S`/`C` planes that are not zero-copy
/// native slices (big-endian or unaligned). Same grouping and fold order as
/// [`sum_terms_slices_u16`].
#[inline]
fn sum_terms_planes_u16(
    sine: F64Array<'_>,
    cosine: F64Array<'_>,
    index: U16Array<'_>,
    count: usize,
    trig: &[[f64; 2]],
) -> f64 {
    let mut acc = [0.0_f64; LANES];
    let mut base = 0;
    while base + LANES <= count {
        for (lane, lane_acc) in acc.iter_mut().enumerate() {
            let i = base + lane;
            let sc = trig[usize::from(index.get(i).unwrap_or(0))];
            let s = sine.get(i).unwrap_or(0.0);
            let c = cosine.get(i).unwrap_or(0.0);
            *lane_acc += s * sc[0] + c * sc[1];
        }
        base += LANES;
    }
    for (offset, lane_acc) in acc.iter_mut().take(count - base).enumerate() {
        let i = base + offset;
        let sc = trig[usize::from(index.get(i).unwrap_or(0))];
        let s = sine.get(i).unwrap_or(0.0);
        let c = cosine.get(i).unwrap_or(0.0);
        *lane_acc += s * sc[0] + c * sc[1];
    }
    fold_acc(acc)
}

/// Byte-plane fallback for an interleaved pair plane that is not a native
/// slice. Same grouping and fold order as [`sum_terms_slices_pairs`].
#[inline]
fn sum_terms_planes_pairs(
    pair: F64Array<'_>,
    index: U16Array<'_>,
    count: usize,
    trig: &[[f64; 2]],
) -> f64 {
    let mut acc = [0.0_f64; LANES];
    let mut base = 0;
    while base + LANES <= count {
        for (lane, lane_acc) in acc.iter_mut().enumerate() {
            let i = base + lane;
            let sc = trig[usize::from(index.get(i).unwrap_or(0))];
            let s = pair.get(i * 2).unwrap_or(0.0);
            let c = pair.get(i * 2 + 1).unwrap_or(0.0);
            *lane_acc += s * sc[0] + c * sc[1];
        }
        base += LANES;
    }
    for (offset, lane_acc) in acc.iter_mut().take(count - base).enumerate() {
        let i = base + offset;
        let sc = trig[usize::from(index.get(i).unwrap_or(0))];
        let s = pair.get(i * 2).unwrap_or(0.0);
        let c = pair.get(i * 2 + 1).unwrap_or(0.0);
        *lane_acc += s * sc[0] + c * sc[1];
    }
    fold_acc(acc)
}

/// Byte-plane fallback for a `ZERO_S` bank (cosine plane only).
#[inline]
fn sum_terms_planes_cosine(
    cosine: F64Array<'_>,
    index: U16Array<'_>,
    count: usize,
    trig: &[[f64; 2]],
) -> f64 {
    let mut acc = [0.0_f64; LANES];
    let mut base = 0;
    while base + LANES <= count {
        for (lane, lane_acc) in acc.iter_mut().enumerate() {
            let i = base + lane;
            let sc = trig[usize::from(index.get(i).unwrap_or(0))];
            let c = cosine.get(i).unwrap_or(0.0);
            *lane_acc += c * sc[1];
        }
        base += LANES;
    }
    for (offset, lane_acc) in acc.iter_mut().take(count - base).enumerate() {
        let i = base + offset;
        let sc = trig[usize::from(index.get(i).unwrap_or(0))];
        let c = cosine.get(i).unwrap_or(0.0);
        *lane_acc += c * sc[1];
    }
    fold_acc(acc)
}

/// Byte-plane fallback for a `ZERO_C` bank (sine plane only).
#[inline]
fn sum_terms_planes_sine(
    sine: F64Array<'_>,
    index: U16Array<'_>,
    count: usize,
    trig: &[[f64; 2]],
) -> f64 {
    let mut acc = [0.0_f64; LANES];
    let mut base = 0;
    while base + LANES <= count {
        for (lane, lane_acc) in acc.iter_mut().enumerate() {
            let i = base + lane;
            let sc = trig[usize::from(index.get(i).unwrap_or(0))];
            let s = sine.get(i).unwrap_or(0.0);
            *lane_acc += s * sc[0];
        }
        base += LANES;
    }
    for (offset, lane_acc) in acc.iter_mut().take(count - base).enumerate() {
        let i = base + offset;
        let sc = trig[usize::from(index.get(i).unwrap_or(0))];
        let s = sine.get(i).unwrap_or(0.0);
        *lane_acc += s * sc[0];
    }
    fold_acc(acc)
}

/// Byte-plane fallback for four dates from separate `S`/`C` planes.
/// Same grouping and fold order as [`sum_terms_slices_u16`].
#[inline]
fn sum_terms_planes_u16_4dates(
    sine: F64Array<'_>,
    cosine: F64Array<'_>,
    index: U16Array<'_>,
    count: usize,
    trig: &[FourDateTrig],
) -> [f64; 4] {
    let mut acc = [[0.0_f64; 4]; LANES];
    for term in 0..count {
        let row = &trig[usize::from(index.get(term).unwrap_or(0))];
        let sin = row.sin();
        let cos = row.cos();
        let s = sine.get(term).unwrap_or(0.0);
        let c = cosine.get(term).unwrap_or(0.0);
        let lane = term % LANES;
        for date in 0..4 {
            acc[lane][date] += s * sin[date] + c * cos[date];
        }
    }
    fold_4dates(acc)
}

/// Byte-plane fallback for four dates from an interleaved pair plane.
#[inline]
fn sum_terms_planes_pairs_4dates(
    pair: F64Array<'_>,
    index: U16Array<'_>,
    count: usize,
    trig: &[FourDateTrig],
) -> [f64; 4] {
    let mut acc = [[0.0_f64; 4]; LANES];
    for term in 0..count {
        let row = &trig[usize::from(index.get(term).unwrap_or(0))];
        let sin = row.sin();
        let cos = row.cos();
        let s = pair.get(term * 2).unwrap_or(0.0);
        let c = pair.get(term * 2 + 1).unwrap_or(0.0);
        let lane = term % LANES;
        for date in 0..4 {
            acc[lane][date] += s * sin[date] + c * cos[date];
        }
    }
    fold_4dates(acc)
}

/// Scalar four-date sum for a `ZERO_S` bank with native cosine slice.
#[inline]
fn sum_terms_4dates_cosine(cosine: &[f64], index: &[u16], trig: &[FourDateTrig]) -> [f64; 4] {
    let mut acc = [[0.0_f64; 4]; LANES];
    for term in 0..cosine.len() {
        let row = &trig[usize::from(index[term])];
        let cos = row.cos();
        let c = cosine[term];
        let lane = term % LANES;
        for date in 0..4 {
            acc[lane][date] += c * cos[date];
        }
    }
    fold_4dates(acc)
}

/// Scalar four-date sum for a `ZERO_C` bank with native sine slice.
#[inline]
fn sum_terms_4dates_sine(sine: &[f64], index: &[u16], trig: &[FourDateTrig]) -> [f64; 4] {
    let mut acc = [[0.0_f64; 4]; LANES];
    for term in 0..sine.len() {
        let row = &trig[usize::from(index[term])];
        let sin = row.sin();
        let s = sine[term];
        let lane = term % LANES;
        for date in 0..4 {
            acc[lane][date] += s * sin[date];
        }
    }
    fold_4dates(acc)
}

/// Fallback four-date sum for a `ZERO_S` bank using byte decoding.
#[inline]
fn sum_terms_planes_cosine_4dates(
    cosine: F64Array<'_>,
    index: U16Array<'_>,
    count: usize,
    trig: &[FourDateTrig],
) -> [f64; 4] {
    let mut acc = [[0.0_f64; 4]; LANES];
    for term in 0..count {
        let row = &trig[usize::from(index.get(term).unwrap_or(0))];
        let cos = row.cos();
        let c = cosine.get(term).unwrap_or(0.0);
        let lane = term % LANES;
        for date in 0..4 {
            acc[lane][date] += c * cos[date];
        }
    }
    fold_4dates(acc)
}

/// Fallback four-date sum for a `ZERO_C` bank using byte decoding.
#[inline]
fn sum_terms_planes_sine_4dates(
    sine: F64Array<'_>,
    index: U16Array<'_>,
    count: usize,
    trig: &[FourDateTrig],
) -> [f64; 4] {
    let mut acc = [[0.0_f64; 4]; LANES];
    for term in 0..count {
        let row = &trig[usize::from(index.get(term).unwrap_or(0))];
        let sin = row.sin();
        let s = sine.get(term).unwrap_or(0.0);
        let lane = term % LANES;
        for date in 0..4 {
            acc[lane][date] += s * sin[date];
        }
    }
    fold_4dates(acc)
}
