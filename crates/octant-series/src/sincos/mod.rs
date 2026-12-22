//! Sine/cosine kernels, coefficients and run-time dispatch.
//!
//! This module exposes the public kernel vocabulary ([`Strategy`],
//! [`KernelSet`], [`LIMIT`]), the portable free functions ([`sin_cos`],
//! [`sin_cos2`], [`sin_cos4`]), the reference fallback ([`reference_sin_cos`])
//! and the multi-argument bank module [`bank`]. The coefficient tables and
//! SIMD implementations are private implementation details.
//!
//! [`KernelSet`] also carries the batch primitives used by multi-date term
//! blocking: [`KernelSet::sin_cos_4dates`] evaluates four dates per argument
//! into an interleaved date-lane table, and [`KernelSet::sum_terms_4dates`],
//! [`KernelSet::sum_terms_4dates_u16`] and
//! [`KernelSet::sum_terms_4dates_pairs`] accumulate one term pass over that
//! table into four independent date sums. The single-date counterparts
//! [`KernelSet::sum_terms_1date_u16`],
//! [`KernelSet::sum_terms_1date_pairs`],
//! [`KernelSet::sum_terms_1date_sine`] and
//! [`KernelSet::sum_terms_1date_cosine`] sweep a linear term bank against an
//! interleaved `(sin, cos)` table with the same four-lane grouping and fold
//! order, so every kernel returns the same bits as the scalar loop.
//!
//! See the [crate documentation](crate) for the accuracy contract, units,
//! feature matrix and the `unsafe` boundary.

pub mod bank;
pub mod chebyshev;
mod coeffs;
mod portable;
mod reference;
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
mod x86;

/// Largest argument magnitude the polynomial kernels reduce accurately.
///
/// The value is expressed in radians. The reduction computes
/// `k = rint(x * 2/pi)` and then subtracts `k * pi/2` split into two (with FMA)
/// or three (without) constants. Two constraints meet here:
///
/// * `k` must be the true nearest integer, which needs `|k| * 2^-53` far below
///   `0.5`;
/// * the non-fused reduction subtracts `|k| * 7.5e-8` from a value of the same
///   magnitude, so its rounding error grows with `|k|`: `8.5e-18` at `2.8e6`
///   (the shipped theories) and `4.4e-16` (2 ULP of unity) at `1e8`.
///
/// Beyond `1e8` the quadrant itself becomes unreliable, so
/// [`Strategy::select`] falls back to [`Strategy::Reference`], whose platform
/// or `libm` `sin`/`cos` accept any finite argument (the portable fallback used
/// without `std` or `libm` shares this kernel's limit).
///
/// # Example
///
/// ```
/// use octant_series::{LIMIT, Strategy};
///
/// assert_eq!(LIMIT, 1e8);
/// assert_eq!(Strategy::select(LIMIT + 1.0), Strategy::Reference);
/// assert_eq!(Strategy::select(f64::NAN), Strategy::Reference);
/// ```
pub const LIMIT: f64 = 1e8;

/// Which `sin`/`cos` implementation to use.
///
/// The enum is `#[non_exhaustive]` so additional SIMD tiers or fallbacks can be
/// added without a breaking change; downstream matches should include a
/// wildcard arm. [`Strategy::ALL`] and [`Strategy::KERNELS`] enumerate the
/// variants known to this version.
///
/// # Example
///
/// ```
/// use octant_series::Strategy;
///
/// let strategy = Strategy::select(1.0);
/// assert!(strategy.available());
/// assert!(strategy.width() >= 1);
/// assert!(!strategy.name().is_empty());
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Strategy {
    /// Ask [`Strategy::select`] to choose from the CPU and the argument range.
    Auto,
    /// Platform (or `libm`) `sin`/`cos`; accepts any finite argument when
    /// `std` or `libm` is enabled, otherwise falls back to the portable kernel
    /// up to [`LIMIT`].
    Reference,
    /// Portable polynomial kernel, one argument at a time.
    Scalar,
    /// x86-64 SSE4.1 + FMA, two arguments at a time.
    Sse41,
    /// x86-64 AVX2 + FMA, four arguments at a time.
    Avx2,
}

impl Strategy {
    /// Every strategy known to this version, including [`Strategy::Auto`].
    pub const ALL: [Self; 5] = [
        Self::Auto,
        Self::Reference,
        Self::Scalar,
        Self::Sse41,
        Self::Avx2,
    ];

    /// The concrete kernels, from the most to the least portable.
    ///
    /// [`Strategy::Auto`] is intentionally absent: it names no kernel of its
    /// own.
    pub const KERNELS: [Self; 4] = [Self::Scalar, Self::Sse41, Self::Avx2, Self::Reference];

    /// Picks a kernel for a dataset whose largest argument is `max_argument`.
    ///
    /// `max_argument` is the largest absolute argument magnitude in radians the
    /// dataset can produce. A dataset that can produce arguments beyond
    /// [`LIMIT`] (or whose bound is not a number) gets [`Strategy::Reference`].
    /// Otherwise the best kernel the CPU supports is returned (AVX2+FMA, then
    /// SSE4.1+FMA), or [`Strategy::Scalar`] when SIMD is unavailable, the target
    /// is not x86-64, or the crate is built with `force-scalar`.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{LIMIT, Strategy};
    ///
    /// assert_ne!(Strategy::select(2.8e6), Strategy::Reference);
    /// assert_eq!(Strategy::select(LIMIT + 1.0), Strategy::Reference);
    /// assert_eq!(Strategy::select(f64::NAN), Strategy::Reference);
    /// ```
    #[must_use]
    pub fn select(max_argument: f64) -> Self {
        // `is_nan` first: an unknown magnitude must take the safe path, and a
        // plain `>` would let NaN through to the SIMD kernels.
        if max_argument.is_nan() || max_argument > LIMIT {
            return Self::Reference;
        }
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        if !cfg!(feature = "force-scalar") {
            if x86::avx2_available() {
                return Self::Avx2;
            }
            if x86::sse41_available() {
                return Self::Sse41;
            }
        }
        Self::Scalar
    }

    /// Whether this CPU and build can run `self`.
    ///
    /// [`Strategy::Auto`] is always available; it names no kernel of its own.
    /// [`Strategy::Scalar`] is always available on every target, and
    /// [`Strategy::Reference`] is always available (falling back to the
    /// portable kernel when neither `std` nor `libm` is enabled). `Sse41` and
    /// `Avx2` require the `simd` feature, x86-64 and runtime CPU support.
    #[must_use]
    pub fn available(self) -> bool {
        match self {
            // `Auto` names no kernel of its own: whatever `select` returns is
            // available by construction.
            Self::Auto => true,
            _ => self.kernels().is_some(),
        }
    }

    /// Stable lower-case name, used by diagnostics and benchmark output.
    ///
    /// The names are `"auto"`, `"reference"`, `"scalar"`, `"sse4.1"` and
    /// `"avx2"`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Reference => "reference",
            Self::Scalar => "scalar",
            Self::Sse41 => "sse4.1",
            Self::Avx2 => "avx2",
        }
    }

    /// Number of arguments one call evaluates in the widest form.
    ///
    /// `Avx2` returns 4, `Sse41` returns 2, and `Auto`, `Scalar` and
    /// `Reference` return 1.
    #[must_use]
    pub const fn width(self) -> usize {
        match self {
            Self::Avx2 => 4,
            Self::Sse41 => 2,
            Self::Auto | Self::Scalar | Self::Reference => 1,
        }
    }

    /// Resolves `self` to a kernel set, or `None` when the CPU cannot run it
    /// (or when `self` is [`Strategy::Auto`]).
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::Strategy;
    ///
    /// assert!(Strategy::Auto.kernels().is_none());
    /// assert!(Strategy::Scalar.kernels().is_some());
    /// ```
    #[must_use]
    pub fn kernels(self) -> Option<KernelSet> {
        match self {
            Self::Auto => None,
            Self::Reference => Some(reference::KERNELS),
            Self::Scalar => Some(portable::KERNELS),
            Self::Sse41 => {
                #[cfg(all(feature = "simd", target_arch = "x86_64"))]
                {
                    x86::sse41()
                }
                #[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
                {
                    None
                }
            }
            Self::Avx2 => {
                #[cfg(all(feature = "simd", target_arch = "x86_64"))]
                {
                    x86::avx2()
                }
                #[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
                {
                    None
                }
            }
        }
    }
}

/// Two arguments in, two `(sin, cos)` pairs out.
type TwoFn = fn([f64; 2]) -> ([f64; 2], [f64; 2]);
/// Four arguments in, four `(sin, cos)` pairs out.
type FourFn = fn([f64; 4]) -> ([f64; 4], [f64; 4]);
/// A batch of arguments in, `sin` and `cos` out.
type BatchFn = fn(&[f64], &mut [f64], &mut [f64]);
/// Four dates per argument in, interleaved `(sin4, cos4)` rows out.
type FourDateBatchFn = fn(&[f64], &mut [FourDateTrig]);

/// The four-date `sin`/`cos` values of one argument, aligned to a cache line.
///
/// The row is `[sin(d0), sin(d1), sin(d2), sin(d3), cos(d0), cos(d1), cos(d2),
/// cos(d3)]` and is `#[repr(C, align(64))]`, so a term lookup touches one
/// 64-byte cache line and the AVX2 term loop can use two aligned 256-bit loads.
/// [`KernelSet::sin_cos_4dates`] fills tables of these rows and
/// [`KernelSet::sum_terms_4dates`], [`KernelSet::sum_terms_4dates_u16`] and
/// [`KernelSet::sum_terms_4dates_pairs`] consume them.
///
/// # Example
///
/// ```
/// use octant_series::FourDateTrig;
///
/// let row = FourDateTrig::zero();
/// assert_eq!(row.sin(), [0.0; 4]);
/// assert_eq!(row.cos(), [0.0; 4]);
/// ```
#[repr(C, align(64))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FourDateTrig {
    pub(crate) values: [f64; 8],
}

impl FourDateTrig {
    /// A zero row.
    #[must_use]
    pub const fn zero() -> Self {
        Self { values: [0.0; 8] }
    }

    /// The four date sines, in date order.
    #[must_use]
    pub fn sin(&self) -> [f64; 4] {
        [
            self.values[0],
            self.values[1],
            self.values[2],
            self.values[3],
        ]
    }

    /// The four date cosines, in date order.
    #[must_use]
    pub fn cos(&self) -> [f64; 4] {
        [
            self.values[4],
            self.values[5],
            self.values[6],
            self.values[7],
        ]
    }
}

impl Default for FourDateTrig {
    fn default() -> Self {
        Self::zero()
    }
}

/// A `u16` term-index plane whose entries have been checked against a trig
/// table length once.
///
/// A token can only be created by [`KernelSet::validate_term_indices`], which
/// scans the whole index slice against the supplied table length. The
/// prevalidated single-date term-sum methods skip that scan on every call but
/// still require the `trig` table to hold at least
/// [`ValidatedTermIndices::table_len`] rows, so an out-of-bounds access stays
/// impossible and the public API remains safe.
///
/// The token borrows the index plane and is `Copy`, so a dataset can keep one
/// per section and reuse it for every evaluation. An empty index plane records
/// a required table length of zero and can be evaluated against an empty trig
/// table.
#[derive(Clone, Copy, Debug)]
pub struct ValidatedTermIndices<'a> {
    index: &'a [u16],
    table_len: usize,
}

impl<'a> ValidatedTermIndices<'a> {
    /// The validated `u16` index plane.
    #[must_use]
    pub const fn as_slice(&self) -> &'a [u16] {
        self.index
    }

    /// Number of indexed terms.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.index.len()
    }

    /// Whether the index plane has no terms.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// Minimum number of rows the trig table must have for these indices.
    ///
    /// This is the table length passed to
    /// [`KernelSet::validate_term_indices`], capped at `65_536` because every
    /// `u16` index is below that bound; it is zero for an empty plane.
    #[must_use]
    pub const fn table_len(&self) -> usize {
        self.table_len
    }
}

/// A resolved `sin`/`cos` implementation.
///
/// Cheap to copy (a strategy tag and five function pointers); hold one per
/// dataset instead of re-dispatching per call. `sin_cos` is always lane 0 of
/// `sin_cos4` for the kernels this crate builds, which is what lets a four-lane
/// term loop and a single-value call agree bit for bit. The set also carries a
/// batch entry point, the four-date batch/term-sum primitives and
/// linear-phase/multi-argument bank evaluators.
///
/// # Example
///
/// ```
/// use octant_series::{KernelSet, Strategy};
///
/// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar is portable");
/// let (sin, cos) = kernel.sin_cos(0.5);
/// assert!((sin - 0.5_f64.sin()).abs() < 1e-15);
/// assert!((cos - 0.5_f64.cos()).abs() < 1e-15);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct KernelSet {
    strategy: Strategy,
    one: fn(f64) -> (f64, f64),
    two: TwoFn,
    four: FourFn,
    batch: BatchFn,
    four_dates: FourDateBatchFn,
}

impl KernelSet {
    /// Assembles a kernel set from its parts.
    pub(crate) const fn new(
        strategy: Strategy,
        one: fn(f64) -> (f64, f64),
        two: TwoFn,
        four: FourFn,
        batch: BatchFn,
        four_dates: FourDateBatchFn,
    ) -> Self {
        Self {
            strategy,
            one,
            two,
            four,
            batch,
            four_dates,
        }
    }

    /// Picks a kernel for a dataset whose largest argument is `max_argument`.
    ///
    /// `max_argument` is in radians. See [`Strategy::select`]. When the
    /// strategy resolves to a kernel this CPU cannot run, this falls back to the
    /// portable one instead of failing.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{LIMIT, KernelSet, Strategy};
    ///
    /// assert_ne!(KernelSet::select(1.0).strategy(), Strategy::Reference);
    /// assert_eq!(KernelSet::select(LIMIT + 1.0).strategy(), Strategy::Reference);
    /// ```
    #[must_use]
    pub fn select(max_argument: f64) -> Self {
        let strategy = Strategy::select(max_argument);
        strategy.kernels().unwrap_or(portable::KERNELS)
    }

    /// Resolves an explicit strategy, or `None` when this CPU cannot run it.
    ///
    /// [`Strategy::Auto`] always returns `None`; use [`KernelSet::select`] to
    /// resolve it. [`Strategy::Scalar`] and [`Strategy::Reference`] always
    /// return `Some`.
    #[must_use]
    pub fn of(strategy: Strategy) -> Option<Self> {
        strategy.kernels()
    }

    /// The concrete strategy this set was built for.
    ///
    /// Never returns [`Strategy::Auto`].
    #[must_use]
    pub const fn strategy(self) -> Strategy {
        self.strategy
    }

    /// Stable name of the strategy, see [`Strategy::name`].
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.strategy.name()
    }

    /// `(sin x, cos x)` of one argument in radians.
    ///
    /// Results are within the accuracy contract of the chosen strategy; for
    /// arguments beyond [`LIMIT`] on a polynomial strategy the reduction is not
    /// valid and callers must select [`Strategy::Reference`] instead.
    #[inline]
    #[must_use]
    pub fn sin_cos(self, x: f64) -> (f64, f64) {
        (self.one)(x)
    }

    /// `(sin x, cos x)` of two arguments in radians.
    ///
    /// Each lane is independent; the result arrays follow the input order.
    #[inline]
    #[must_use]
    pub fn sin_cos2(self, x: [f64; 2]) -> ([f64; 2], [f64; 2]) {
        (self.two)(x)
    }

    /// `(sin x, cos x)` of four arguments in radians.
    ///
    /// Lane `0` agrees bit-for-bit with [`KernelSet::sin_cos`] for the same
    /// set, which lets four-lane and single-value term loops agree exactly.
    #[inline]
    #[must_use]
    pub fn sin_cos4(self, x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
        (self.four)(x)
    }

    /// Evaluates a linear-phase bank: `sum A*trig(phi0 + phi1*t)` and its
    /// derivative with respect to `t`.
    ///
    /// This is the shape of the schema-6 linear banks used by VSOP87, the
    /// ELP2000 derived perturbations and the planetary linear-phase cache: the
    /// phase is a first-order polynomial in `t` (radians for `phi0`, radians
    /// per unit `t` for `phi1`), so the whole series is one fused multiply-add
    /// away from its `sin`/`cos`. `cosine` selects `cos` (true) or `sin`
    /// (false) for the whole series. The returned pair is `(value, d value/dt)`.
    ///
    /// The three slices must have the same length; vector chunks use the
    /// selected strategy and the tail is evaluated with the scalar kernel.
    ///
    /// # Panics
    ///
    /// Panics if the slice lengths differ.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{KernelSet, Strategy};
    ///
    /// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    /// let (value, rate) = kernel.linear_phase(&[0.0], &[1.0], &[2.0], false, 0.0);
    /// assert!(value.abs() < 1e-15);
    /// assert!((rate - 2.0).abs() < 1e-15);
    /// ```
    #[inline]
    #[must_use]
    pub fn linear_phase(
        self,
        phi0: &[f64],
        phi1: &[f64],
        amplitude: &[f64],
        cosine: bool,
        t: f64,
    ) -> (f64, f64) {
        assert_eq!(phi0.len(), phi1.len(), "phi0 and phi1 lengths must match");
        assert_eq!(
            phi0.len(),
            amplitude.len(),
            "amplitude length must match the phases"
        );
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some(result) = x86::linear_phase(self.strategy, phi0, phi1, amplitude, cosine, t)
            {
                return result;
            }
        }
        let _ = self;
        portable::linear_phase(phi0, phi1, amplitude, cosine, t)
    }

    /// Evaluates a whole batch of arguments into `sin` and `cos`.
    ///
    /// This is the entry point a term loop should use: one call per chunk lets
    /// the kernel hoist its coefficient vectors out of the loop and keep the
    /// pipeline full, which a call per four arguments cannot do. The three
    /// slices must have the same length; arguments are in radians, outputs are
    /// written in place in input order.
    ///
    /// # Panics
    ///
    /// Panics if the slice lengths differ.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{KernelSet, Strategy};
    ///
    /// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    /// let mut sin = [0.0; 2];
    /// let mut cos = [0.0; 2];
    /// kernel.sin_cos_batch(&[0.0, 1.0], &mut sin, &mut cos);
    /// assert!(sin[0].abs() < 1e-15);
    /// assert!((cos[0] - 1.0).abs() < 1e-15);
    /// ```
    #[inline]
    pub fn sin_cos_batch(self, arguments: &[f64], sin: &mut [f64], cos: &mut [f64]) {
        assert_eq!(
            arguments.len(),
            sin.len(),
            "sin buffer length must match the arguments"
        );
        assert_eq!(
            arguments.len(),
            cos.len(),
            "cos buffer length must match the arguments"
        );
        (self.batch)(arguments, sin, cos);
    }

    /// Evaluates four dates per argument into an interleaved date-lane table.
    ///
    /// `arguments` holds `4 * out.len()` phase values: the four dates of
    /// argument `i` occupy `arguments[4*i..4*i+4]`. Each `out[i]` receives
    /// `[sin(d0), sin(d1), sin(d2), sin(d3), cos(d0), cos(d1), cos(d2),
    /// cos(d3)]`, so a later term pass over `out` can load the four-date sine
    /// and cosine vectors with two contiguous 256-bit loads per argument.
    ///
    /// The four lanes of an argument agree bit for bit with calling
    /// [`KernelSet::sin_cos`] on the same phase with the same kernel set, and
    /// batching per argument keeps the kernel's pair/coefficient
    /// amortisation. This is the phase-to-table step of multi-date term
    /// blocking.
    ///
    /// # Panics
    ///
    /// Panics if `arguments.len() != out.len() * 4`.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{KernelSet, Strategy};
    ///
    /// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    /// let arguments = [0.0, 1.0, 2.0, 3.0, -1.0, 0.5, 0.25, 2.0];
    /// let mut out = [octant_series::FourDateTrig::zero(); 2];
    /// kernel.sin_cos_4dates(&arguments, &mut out);
    /// let (sin, cos) = kernel.sin_cos(arguments[4]);
    /// assert_eq!(out[1].sin()[0].to_bits(), sin.to_bits());
    /// assert_eq!(out[1].cos()[0].to_bits(), cos.to_bits());
    /// ```
    #[inline]
    pub fn sin_cos_4dates(self, arguments: &[f64], out: &mut [FourDateTrig]) {
        assert_eq!(
            arguments.len(),
            out.len() * 4,
            "each four-date row needs exactly four phase arguments"
        );
        (self.four_dates)(arguments, out);
    }

    /// Sums a shared linear term bank for four dates in one term pass.
    ///
    /// The bank is `Σ_i S_i·sin_i(d) + C_i·cos_i(d)` for each date `d`, where
    /// `trig` is the date-lane table produced by
    /// [`KernelSet::sin_cos_4dates`]: `trig[arg]` holds
    /// `[sin_0..sin_3, cos_0..cos_3]` for argument `arg` and `index[i]` selects
    /// the argument of term `i`. The three term planes must have equal length.
    ///
    /// The accumulation order is exactly the four-lane term grouping used by a
    /// single-date shared pass: terms `i % 4 == k` accumulate into lane `k` in
    /// term order and the four lanes fold as `(lane0 + lane1) + (lane2 + lane3)`
    /// per date. Only the four dates run in parallel lanes, so the result is
    /// bit-identical to evaluating each date separately. The SIMD kernels use
    /// plain multiply/add (never fused into the accumulator) to preserve that
    /// bit-for-bit agreement.
    ///
    /// # Panics
    ///
    /// Panics if the three term planes have different lengths or if an index
    /// in `index` does not address `trig`.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{KernelSet, Strategy};
    ///
    /// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    /// let phases = [0.0, 0.25, 0.5, 0.75];
    /// let mut trig = [octant_series::FourDateTrig::zero(); 1];
    /// kernel.sin_cos_4dates(&phases, &mut trig);
    /// let sums = kernel.sum_terms_4dates(&[2.0], &[1.0], &[0], &trig);
    /// for (d, &x) in phases.iter().enumerate() {
    ///     let expected = 2.0 * x.sin() + x.cos();
    ///     assert!((sums[d] - expected).abs() < 1e-15);
    /// }
    /// ```
    #[inline]
    #[must_use]
    pub fn sum_terms_4dates(
        self,
        sine: &[f64],
        cosine: &[f64],
        index: &[u32],
        trig: &[FourDateTrig],
    ) -> [f64; 4] {
        assert_eq!(
            sine.len(),
            cosine.len(),
            "sine and cosine planes must have the same length"
        );
        assert_eq!(
            sine.len(),
            index.len(),
            "index plane must have the same length as the amplitudes"
        );
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some(result) = x86::sum_terms_4dates(self.strategy, sine, cosine, index, trig) {
                return result;
            }
        }
        let _ = self;
        portable::sum_terms_4dates(sine, cosine, index, trig)
    }

    /// Sums a shared linear term bank for four dates using `u16` argument
    /// indices.
    ///
    /// This is the `u16` index form of [`KernelSet::sum_terms_4dates`]: the
    /// bank is `Σ_i S_i·sin_i(d) + C_i·cos_i(d)` for each date `d`, `trig` is
    /// the date-lane table produced by [`KernelSet::sin_cos_4dates`], and
    /// `index[i]` selects the argument of term `i`. The accumulation order is
    /// the same four-lane term grouping (`i % 4` accumulator, folded as
    /// `(lane0 + lane1) + (lane2 + lane3)` per date) and the result is
    /// bit-identical to [`KernelSet::sum_terms_4dates`] for the same data
    /// whenever the indices fit in `u16`.
    ///
    /// Zero sine/cosine planes are not special-cased here: the caller passes
    /// matching-length slices (the empty bank has length zero on all three
    /// planes and sums to zero).
    ///
    /// # Panics
    ///
    /// Panics if `sine`, `cosine` and `index` have different lengths, or if an
    /// index in `index` does not address `trig`.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{KernelSet, Strategy};
    ///
    /// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    /// let phases = [0.0, 0.25, 0.5, 0.75];
    /// let mut trig = [octant_series::FourDateTrig::zero(); 1];
    /// kernel.sin_cos_4dates(&phases, &mut trig);
    /// let sums = kernel.sum_terms_4dates_u16(&[2.0], &[1.0], &[0_u16], &trig);
    /// for (d, &x) in phases.iter().enumerate() {
    ///     let expected = 2.0 * x.sin() + x.cos();
    ///     assert!((sums[d] - expected).abs() < 1e-15);
    /// }
    /// ```
    #[inline]
    #[must_use]
    pub fn sum_terms_4dates_u16(
        self,
        sine: &[f64],
        cosine: &[f64],
        index: &[u16],
        trig: &[FourDateTrig],
    ) -> [f64; 4] {
        assert_eq!(
            sine.len(),
            cosine.len(),
            "sine and cosine planes must have the same length"
        );
        assert_eq!(
            sine.len(),
            index.len(),
            "index plane must have the same length as the amplitudes"
        );
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some(result) =
                x86::sum_terms_4dates_u16(self.strategy, sine, cosine, index, trig)
            {
                return result;
            }
        }
        let _ = self;
        portable::sum_terms_4dates_u16(sine, cosine, index, trig)
    }

    /// Sums a shared linear term bank for four dates from interleaved `[S, C]`
    /// pairs using `u16` argument indices.
    ///
    /// `pairs` holds `[S_0, C_0, S_1, C_1, ...]`: `pairs.len()` must be twice
    /// the term count, and term `i` uses `pairs[2*i]` as the sine amplitude
    /// and `pairs[2*i + 1]` as the cosine amplitude. The semantics and
    /// accumulation order match [`KernelSet::sum_terms_4dates_u16`] exactly,
    /// so the result is bit-identical to it for the corresponding separate
    /// `sine`/`cosine` planes.
    ///
    /// # Panics
    ///
    /// Panics if `pairs.len() != index.len() * 2`, or if an index in `index`
    /// does not address `trig`.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{KernelSet, Strategy};
    ///
    /// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    /// let phases = [0.0, 0.25, 0.5, 0.75];
    /// let mut trig = [octant_series::FourDateTrig::zero(); 1];
    /// kernel.sin_cos_4dates(&phases, &mut trig);
    /// let sums = kernel.sum_terms_4dates_pairs(&[2.0, 1.0], &[0_u16], &trig);
    /// for (d, &x) in phases.iter().enumerate() {
    ///     let expected = 2.0 * x.sin() + x.cos();
    ///     assert!((sums[d] - expected).abs() < 1e-15);
    /// }
    /// ```
    #[inline]
    #[must_use]
    pub fn sum_terms_4dates_pairs(
        self,
        pairs: &[f64],
        index: &[u16],
        trig: &[FourDateTrig],
    ) -> [f64; 4] {
        assert_eq!(
            pairs.len(),
            index.len() * 2,
            "pairs must hold one (sin, cos) pair per term"
        );
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some(result) = x86::sum_terms_4dates_pairs(self.strategy, pairs, index, trig) {
                return result;
            }
        }
        let _ = self;
        portable::sum_terms_4dates_pairs(pairs, index, trig)
    }

    /// Checks every `u16` index against `table_len` once and returns a token
    /// for the prevalidated single-date term-sum methods.
    ///
    /// Returns `None` if any index is not below `table_len`. A `table_len` of
    /// `65_536` or more accepts every `u16`; the token records the capped
    /// required table length (`min(table_len, 65_536)`), which the term-sum
    /// methods check against the actual trig table length. An empty index
    /// plane always succeeds and requires zero trig rows.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::KernelSet;
    ///
    /// let indices = [0_u16, 2, 1];
    /// assert!(KernelSet::validate_term_indices(&indices, 3).is_some());
    /// assert!(KernelSet::validate_term_indices(&indices, 2).is_none());
    /// ```
    #[must_use]
    pub fn validate_term_indices<'a>(
        index: &'a [u16],
        table_len: usize,
    ) -> Option<ValidatedTermIndices<'a>> {
        if index.is_empty() {
            return Some(ValidatedTermIndices {
                index,
                table_len: 0,
            });
        }
        const U16_LIMIT: usize = 1 << 16;
        let capped = table_len.min(U16_LIMIT);
        if capped == U16_LIMIT || index.iter().all(|&value| usize::from(value) < capped) {
            Some(ValidatedTermIndices {
                index,
                table_len: capped,
            })
        } else {
            None
        }
    }

    /// Sums a shared linear term bank at one date from separate `S`/`C`
    /// planes using `u16` argument indices.
    ///
    /// The bank is `Σ_i S_i·sin_i + C_i·cos_i`, where `trig[arg]` is
    /// `[sin(arg), cos(arg)]` and `index[i]` selects the argument of term `i`.
    /// The three term planes must have equal length.
    ///
    /// The result uses the four-lane term grouping of a shared single-date
    /// pass: terms `i % 4 == k` accumulate into lane `k` in term order and the
    /// lanes fold as `(lane0 + lane1) + (lane2 + lane3)`. The SIMD kernels use
    /// plain multiply/add (never fused into the accumulator), so every
    /// strategy returns the same bits as a scalar `f64` loop with that
    /// grouping.
    ///
    /// # Panics
    ///
    /// Panics if the three term planes have different lengths or if an index
    /// in `index` does not address `trig`.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{KernelSet, Strategy};
    ///
    /// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    /// let phases = [0.0_f64, 0.25];
    /// let trig: Vec<[f64; 2]> = phases.iter().map(|&x| [x.sin(), x.cos()]).collect();
    /// let sum = kernel.sum_terms_1date_u16(&[2.0], &[1.0], &[0_u16], &trig);
    /// assert!((sum - 1.0).abs() < 1e-15);
    /// ```
    #[inline]
    #[must_use]
    pub fn sum_terms_1date_u16(
        self,
        sine: &[f64],
        cosine: &[f64],
        index: &[u16],
        trig: &[[f64; 2]],
    ) -> f64 {
        assert_eq!(
            sine.len(),
            cosine.len(),
            "sine and cosine planes must have the same length"
        );
        assert_eq!(
            sine.len(),
            index.len(),
            "index plane must have the same length as the amplitudes"
        );
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some(result) = x86::sum_terms_1date_u16(self.strategy, sine, cosine, index, trig)
            {
                return result;
            }
        }
        let _ = self;
        portable::sum_terms_1date_u16(sine, cosine, index, trig)
    }

    /// Sums a shared linear term bank at one date from interleaved `[S, C]`
    /// pairs using `u16` argument indices.
    ///
    /// `pairs` holds `[S_0, C_0, S_1, C_1, ...]`: `pairs.len()` must be twice
    /// the term count, and term `i` uses `pairs[2*i]` as the sine amplitude
    /// and `pairs[2*i + 1]` as the cosine amplitude. The semantics and
    /// accumulation order match [`KernelSet::sum_terms_1date_u16`] exactly, so
    /// the result is bit-identical to it for the corresponding separate
    /// `sine`/`cosine` planes.
    ///
    /// # Panics
    ///
    /// Panics if `pairs.len() != index.len() * 2`, or if an index in `index`
    /// does not address `trig`.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{KernelSet, Strategy};
    ///
    /// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    /// let trig = [[0.0_f64.sin(), 0.0_f64.cos()]];
    /// let sum = kernel.sum_terms_1date_pairs(&[2.0, 1.0], &[0_u16], &trig);
    /// assert_eq!(sum, 1.0);
    /// ```
    #[inline]
    #[must_use]
    pub fn sum_terms_1date_pairs(self, pairs: &[f64], index: &[u16], trig: &[[f64; 2]]) -> f64 {
        assert_eq!(
            pairs.len(),
            index.len() * 2,
            "pairs must hold one (sin, cos) pair per term"
        );
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some(result) = x86::sum_terms_1date_pairs(self.strategy, pairs, index, trig) {
                return result;
            }
        }
        let _ = self;
        portable::sum_terms_1date_pairs(pairs, index, trig)
    }

    /// Sums a shared sine-only term bank (`ZERO_C`) at one date using `u16`
    /// argument indices.
    ///
    /// The bank is `Σ_i S_i·sin_i` with `index[i]` selecting `trig[arg][0]` and
    /// the same four-lane term grouping and fold order as
    /// [`KernelSet::sum_terms_1date_u16`].
    ///
    /// # Panics
    ///
    /// Panics if `sine` and `index` have different lengths, or if an index in
    /// `index` does not address `trig`.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{KernelSet, Strategy};
    ///
    /// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    /// let trig = [[0.5_f64.sin(), 0.5_f64.cos()]];
    /// let sum = kernel.sum_terms_1date_sine(&[2.0], &[0_u16], &trig);
    /// assert_eq!(sum, 2.0 * 0.5_f64.sin());
    /// ```
    #[inline]
    #[must_use]
    pub fn sum_terms_1date_sine(self, sine: &[f64], index: &[u16], trig: &[[f64; 2]]) -> f64 {
        assert_eq!(
            sine.len(),
            index.len(),
            "index plane must have the same length as the sine plane"
        );
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some(result) = x86::sum_terms_1date_sine(self.strategy, sine, index, trig) {
                return result;
            }
        }
        let _ = self;
        portable::sum_terms_1date_sine(sine, index, trig)
    }

    /// Sums a shared cosine-only term bank (`ZERO_S`) at one date using `u16`
    /// argument indices.
    ///
    /// The bank is `Σ_i C_i·cos_i` with `index[i]` selecting `trig[arg][1]` and
    /// the same four-lane term grouping and fold order as
    /// [`KernelSet::sum_terms_1date_u16`].
    ///
    /// # Panics
    ///
    /// Panics if `cosine` and `index` have different lengths, or if an index in
    /// `index` does not address `trig`.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{KernelSet, Strategy};
    ///
    /// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    /// let trig = [[0.0_f64.sin(), 0.0_f64.cos()]];
    /// let sum = kernel.sum_terms_1date_cosine(&[2.0], &[0_u16], &trig);
    /// assert_eq!(sum, 2.0);
    /// ```
    #[inline]
    #[must_use]
    pub fn sum_terms_1date_cosine(self, cosine: &[f64], index: &[u16], trig: &[[f64; 2]]) -> f64 {
        assert_eq!(
            cosine.len(),
            index.len(),
            "index plane must have the same length as the cosine plane"
        );
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some(result) = x86::sum_terms_1date_cosine(self.strategy, cosine, index, trig) {
                return result;
            }
        }
        let _ = self;
        portable::sum_terms_1date_cosine(cosine, index, trig)
    }

    /// Sums a shared linear term bank at one date from separate `S`/`C`
    /// planes using prevalidated `u16` argument indices.
    ///
    /// Same arithmetic and four-lane grouping as
    /// [`KernelSet::sum_terms_1date_u16`], but the index plane is not scanned
    /// for out-of-range values again: [`ValidatedTermIndices`] was produced by
    /// [`KernelSet::validate_term_indices`], which already proved every index
    /// is below the token's table length. The call still verifies the plane
    /// lengths and that `trig` holds at least
    /// [`ValidatedTermIndices::table_len`] rows.
    ///
    /// # Panics
    ///
    /// Panics if `sine.len()`, `cosine.len()` and `indices.len()` differ, or
    /// if `trig.len() < indices.table_len()`.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{KernelSet, Strategy};
    ///
    /// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    /// let indices = KernelSet::validate_term_indices(&[0_u16], 1).expect("in range");
    /// let trig = [[0.0_f64.sin(), 0.0_f64.cos()]];
    /// let sum = kernel.sum_terms_1date_u16_prevalidated(&[2.0], &[1.0], &indices, &trig);
    /// assert_eq!(sum, 1.0);
    /// ```
    #[inline]
    #[must_use]
    pub fn sum_terms_1date_u16_prevalidated(
        self,
        sine: &[f64],
        cosine: &[f64],
        indices: &ValidatedTermIndices<'_>,
        trig: &[[f64; 2]],
    ) -> f64 {
        assert_eq!(
            sine.len(),
            cosine.len(),
            "sine and cosine planes must have the same length"
        );
        assert_eq!(
            sine.len(),
            indices.len(),
            "index plane must have the same length as the amplitudes"
        );
        assert!(
            trig.len() >= indices.table_len(),
            "trig table is shorter than the validated argument table"
        );
        let index = indices.as_slice();
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some(result) =
                x86::sum_terms_1date_u16_prevalidated(self.strategy, sine, cosine, index, trig)
            {
                return result;
            }
        }
        let _ = self;
        portable::sum_terms_1date_u16(sine, cosine, index, trig)
    }

    /// Sums a shared linear term bank at one date from interleaved `[S, C]`
    /// pairs using prevalidated `u16` argument indices.
    ///
    /// Same arithmetic and four-lane grouping as
    /// [`KernelSet::sum_terms_1date_pairs`]; see
    /// [`KernelSet::sum_terms_1date_u16_prevalidated`] for the validation
    /// contract.
    ///
    /// # Panics
    ///
    /// Panics if `pairs.len() != indices.len() * 2`, or if
    /// `trig.len() < indices.table_len()`.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{KernelSet, Strategy};
    ///
    /// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    /// let indices = KernelSet::validate_term_indices(&[0_u16], 1).expect("in range");
    /// let trig = [[0.0_f64.sin(), 0.0_f64.cos()]];
    /// let sum = kernel.sum_terms_1date_pairs_prevalidated(&[2.0, 1.0], &indices, &trig);
    /// assert_eq!(sum, 1.0);
    /// ```
    #[inline]
    #[must_use]
    pub fn sum_terms_1date_pairs_prevalidated(
        self,
        pairs: &[f64],
        indices: &ValidatedTermIndices<'_>,
        trig: &[[f64; 2]],
    ) -> f64 {
        assert_eq!(
            pairs.len(),
            indices.len() * 2,
            "pairs must hold one (sin, cos) pair per term"
        );
        assert!(
            trig.len() >= indices.table_len(),
            "trig table is shorter than the validated argument table"
        );
        let index = indices.as_slice();
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some(result) =
                x86::sum_terms_1date_pairs_prevalidated(self.strategy, pairs, index, trig)
            {
                return result;
            }
        }
        let _ = self;
        portable::sum_terms_1date_pairs(pairs, index, trig)
    }

    /// Sums a shared sine-only term bank (`ZERO_C`) at one date using
    /// prevalidated `u16` argument indices.
    ///
    /// Same arithmetic and four-lane grouping as
    /// [`KernelSet::sum_terms_1date_sine`]; see
    /// [`KernelSet::sum_terms_1date_u16_prevalidated`] for the validation
    /// contract.
    ///
    /// # Panics
    ///
    /// Panics if `sine.len() != indices.len()`, or if
    /// `trig.len() < indices.table_len()`.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{KernelSet, Strategy};
    ///
    /// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    /// let indices = KernelSet::validate_term_indices(&[0_u16], 1).expect("in range");
    /// let trig = [[0.5_f64.sin(), 0.5_f64.cos()]];
    /// let sum = kernel.sum_terms_1date_sine_prevalidated(&[2.0], &indices, &trig);
    /// assert_eq!(sum, 2.0 * 0.5_f64.sin());
    /// ```
    #[inline]
    #[must_use]
    pub fn sum_terms_1date_sine_prevalidated(
        self,
        sine: &[f64],
        indices: &ValidatedTermIndices<'_>,
        trig: &[[f64; 2]],
    ) -> f64 {
        assert_eq!(
            sine.len(),
            indices.len(),
            "index plane must have the same length as the sine plane"
        );
        assert!(
            trig.len() >= indices.table_len(),
            "trig table is shorter than the validated argument table"
        );
        let index = indices.as_slice();
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some(result) =
                x86::sum_terms_1date_sine_prevalidated(self.strategy, sine, index, trig)
            {
                return result;
            }
        }
        let _ = self;
        portable::sum_terms_1date_sine(sine, index, trig)
    }

    /// Sums a shared cosine-only term bank (`ZERO_S`) at one date using
    /// prevalidated `u16` argument indices.
    ///
    /// Same arithmetic and four-lane grouping as
    /// [`KernelSet::sum_terms_1date_cosine`]; see
    /// [`KernelSet::sum_terms_1date_u16_prevalidated`] for the validation
    /// contract.
    ///
    /// # Panics
    ///
    /// Panics if `cosine.len() != indices.len()`, or if
    /// `trig.len() < indices.table_len()`.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_series::{KernelSet, Strategy};
    ///
    /// let kernel = KernelSet::of(Strategy::Scalar).expect("scalar");
    /// let indices = KernelSet::validate_term_indices(&[0_u16], 1).expect("in range");
    /// let trig = [[0.0_f64.sin(), 0.0_f64.cos()]];
    /// let sum = kernel.sum_terms_1date_cosine_prevalidated(&[2.0], &indices, &trig);
    /// assert_eq!(sum, 2.0);
    /// ```
    #[inline]
    #[must_use]
    pub fn sum_terms_1date_cosine_prevalidated(
        self,
        cosine: &[f64],
        indices: &ValidatedTermIndices<'_>,
        trig: &[[f64; 2]],
    ) -> f64 {
        assert_eq!(
            cosine.len(),
            indices.len(),
            "index plane must have the same length as the cosine plane"
        );
        assert!(
            trig.len() >= indices.table_len(),
            "trig table is shorter than the validated argument table"
        );
        let index = indices.as_slice();
        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        {
            if let Some(result) =
                x86::sum_terms_1date_cosine_prevalidated(self.strategy, cosine, index, trig)
            {
                return result;
            }
        }
        let _ = self;
        portable::sum_terms_1date_cosine(cosine, index, trig)
    }
}

impl Default for KernelSet {
    /// The best kernel this CPU supports with no argument-range restriction.
    fn default() -> Self {
        Self::select(0.0)
    }
}

/// Sine and cosine of `x`, accurate to 1 ULP for `|x| <= LIMIT`.
///
/// `x` is in radians. Portable and branch-free; does not consult any dispatch
/// table, feature flag or CPU capability. Use [`KernelSet`] to get the vector
/// version. The result is `(sin x, cos x)`.
///
/// # Example
///
/// ```
/// use octant_series::sin_cos;
///
/// let (sin, cos) = sin_cos(core::f64::consts::FRAC_PI_2);
/// assert!((sin - 1.0).abs() < 1e-15);
/// assert!(cos.abs() < 1e-15);
/// ```
#[inline]
#[must_use]
pub fn sin_cos(x: f64) -> (f64, f64) {
    portable::sin_cos(x)
}

/// Sine and cosine of two arguments, portable.
///
/// Equivalent to two [`sin_cos`] calls; arguments are in radians and the
/// returned arrays follow input order.
#[inline]
#[must_use]
pub fn sin_cos2(x: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    portable::sin_cos2(x)
}

/// Sine and cosine of four arguments, portable.
///
/// Equivalent to four [`sin_cos`] calls; arguments are in radians and the
/// returned arrays follow input order.
#[inline]
#[must_use]
pub fn sin_cos4(x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    portable::sin_cos4(x)
}

/// Sine and cosine of `x` from the platform (or `libm`), for any finite `x`.
///
/// `x` is in radians. This is the fallback a theory uses for arguments beyond
/// [`LIMIT`] and the numerical oracle of the tests. With `std` it calls the
/// platform `f64::sin_cos`; with `std` disabled and `libm` enabled it calls
/// `libm::sincos`. Without either it uses the portable kernel and is accurate
/// only up to [`LIMIT`]. Non-finite inputs propagate `NaN` according to the
/// underlying platform/libm implementation.
///
/// # Example
///
/// ```
/// use octant_series::reference_sin_cos;
///
/// let (sin, cos) = reference_sin_cos(1e12);
/// assert!(sin.abs() <= 1.0);
/// assert!(cos.abs() <= 1.0);
/// ```
#[inline]
#[must_use]
pub fn reference_sin_cos(x: f64) -> (f64, f64) {
    reference::sin_cos(x)
}

#[cfg(test)]
mod tests;
