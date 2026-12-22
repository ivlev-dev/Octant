//! Decoded ELP/MPP02 sections.
//!
//! Every section is a multi-argument `OCTBANK4` bank:
//!
//! * the main-problem longitude/latitude banks use the four Delaunay
//!   arguments (`arg_ids = [D, lp, l, F]`, `t_power = 0`);
//! * the distance main bank is the cosine section (`kind = 3`);
//! * the perturbation banks use all thirteen arguments
//!   (`arg_ids = 0..=12`), store `A = sqrt(S² + C²)` and `B = atan2(C, S)` and
//!   carry their time power in `alpha = 0..=3`.
//!
//! Calibration is already materialised into the main-problem amplitudes by the
//! converter (it depends only on the variant constants, not on the date), and
//! the fundamental-argument polynomials are expanded once per term into
//! degree-4 phase coefficients during dataset construction. The evaluator
//! therefore needs neither the multipliers nor the argument values at run time.

use alloc::vec::Vec;

use octant_data::F64Array;

/// A borrowed or decoded `f64` amplitude plane.
#[derive(Clone, Debug)]
pub(crate) enum Plane<'a> {
    /// Native slice into the container.
    Borrowed(&'a [f64]),
    /// Decoded copy (foreign-endian or unaligned host).
    Owned(Vec<f64>),
    /// Logical all-zero plane (`ZERO_A`): no bytes, no allocation.
    Zero,
}

impl<'a> Plane<'a> {
    pub(crate) fn from_array(array: F64Array<'a>) -> Self {
        if array.is_zero() {
            return Self::Zero;
        }
        match array.as_slice() {
            Some(slice) => Self::Borrowed(slice),
            None => Self::Owned(array.iter().collect()),
        }
    }

    #[inline(always)]
    pub(crate) fn as_slice(&self) -> &[f64] {
        match self {
            Self::Borrowed(slice) => slice,
            Self::Owned(values) => values,
            Self::Zero => &[],
        }
    }

    #[inline]
    pub(crate) fn is_zero(&self) -> bool {
        matches!(self, Self::Zero)
    }
}

/// One decoded multi-argument section.
#[derive(Clone, Debug)]
pub(crate) struct Series<'a> {
    /// `series_id`: 1 = main problem, 2..=5 = perturbations by time power.
    pub(crate) series_id: u16,
    /// Coordinate component: 1 longitude, 2 latitude, 3 distance.
    pub(crate) coordinate: u8,
    /// Time power `alpha` of the whole bank.
    pub(crate) t_power: u8,
    /// Whether the section is a cosine series (main distance only).
    pub(crate) cosine: bool,
    /// Number of terms in the section.
    count: usize,
    /// Start of this section's five phase-coefficient planes in the dataset.
    pub(crate) poly_offset: usize,
    /// Effective amplitudes (calibration already applied to the main problem).
    amplitudes: Plane<'a>,
}

impl<'a> Series<'a> {
    pub(crate) fn new(
        series_id: u16,
        coordinate: u8,
        t_power: u8,
        cosine: bool,
        count: usize,
        poly_offset: usize,
        amplitudes: Plane<'a>,
    ) -> Self {
        Self {
            series_id,
            coordinate,
            t_power,
            cosine,
            count,
            poly_offset,
            amplitudes,
        }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.count
    }

    #[inline]
    pub(crate) fn amplitudes(&self) -> &[f64] {
        self.amplitudes.as_slice()
    }

    #[inline]
    pub(crate) fn amplitudes_are_zero(&self) -> bool {
        self.amplitudes.is_zero()
    }
}
