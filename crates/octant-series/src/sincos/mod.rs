//! Sine/cosine kernels, coefficients and run-time dispatch.
//!
//! See the [crate documentation](crate) for the accuracy contract and the
//! `unsafe` boundary.

pub mod bank;
mod coeffs;
mod portable;
mod reference;
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
mod x86;

/// Largest argument magnitude the polynomial kernels reduce accurately.
///
/// The reduction computes `k = rint(x * 2/pi)` and then subtracts `k * pi/2`
/// split into two (with FMA) or three (without) constants. Two constraints meet
/// here:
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
pub const LIMIT: f64 = 1e8;

/// Which `sin`/`cos` implementation to use.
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
    /// Every strategy, including [`Strategy::Auto`].
    pub const ALL: [Self; 5] = [
        Self::Auto,
        Self::Reference,
        Self::Scalar,
        Self::Sse41,
        Self::Avx2,
    ];

    /// The concrete kernels, from the most to the least portable.
    pub const KERNELS: [Self; 4] = [Self::Scalar, Self::Sse41, Self::Avx2, Self::Reference];

    /// Picks a kernel for a dataset whose largest argument is `max_argument`.
    ///
    /// A dataset that can produce arguments beyond [`LIMIT`] (or whose bound is
    /// not a number) gets [`Strategy::Reference`]. Otherwise the best kernel the
    /// CPU supports is returned, unless the crate is built with `force-scalar`.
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

/// A resolved `sin`/`cos` implementation.
///
/// Cheap to copy (three function pointers); hold one per dataset instead of
/// re-dispatching per call. `sin_cos` is always lane 0 of `sin_cos4` for the
/// kernels this crate builds, which is what lets a four-lane term loop and a
/// single-value call agree bit for bit.
#[derive(Clone, Copy, Debug)]
pub struct KernelSet {
    strategy: Strategy,
    one: fn(f64) -> (f64, f64),
    two: TwoFn,
    four: FourFn,
    batch: BatchFn,
}

impl KernelSet {
    /// Assembles a kernel set from its parts.
    pub(crate) const fn new(
        strategy: Strategy,
        one: fn(f64) -> (f64, f64),
        two: TwoFn,
        four: FourFn,
        batch: BatchFn,
    ) -> Self {
        Self {
            strategy,
            one,
            two,
            four,
            batch,
        }
    }

    /// Picks a kernel for a dataset whose largest argument is `max_argument`.
    ///
    /// See [`Strategy::select`]. When the strategy resolves to a kernel this CPU
    /// cannot run, this falls back to the portable one instead of failing.
    #[must_use]
    pub fn select(max_argument: f64) -> Self {
        let strategy = Strategy::select(max_argument);
        strategy.kernels().unwrap_or(portable::KERNELS)
    }

    /// Resolves an explicit strategy, or `None` when this CPU cannot run it.
    #[must_use]
    pub fn of(strategy: Strategy) -> Option<Self> {
        strategy.kernels()
    }

    /// The strategy this set was built for.
    #[must_use]
    pub const fn strategy(self) -> Strategy {
        self.strategy
    }

    /// Stable name of the strategy, see [`Strategy::name`].
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.strategy.name()
    }

    /// `(sin x, cos x)` of one argument.
    #[inline]
    #[must_use]
    pub fn sin_cos(self, x: f64) -> (f64, f64) {
        (self.one)(x)
    }

    /// `(sin x, cos x)` of two arguments.
    #[inline]
    #[must_use]
    pub fn sin_cos2(self, x: [f64; 2]) -> ([f64; 2], [f64; 2]) {
        (self.two)(x)
    }

    /// `(sin x, cos x)` of four arguments.
    #[inline]
    #[must_use]
    pub fn sin_cos4(self, x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
        (self.four)(x)
    }

    /// Evaluates a linear-phase bank: `sum A*trig(phi0 + phi1*t)` and its
    /// derivative with respect to `t`.
    ///
    /// This is the shape of the `term_schema` 5 banks (ELP2000's derived
    /// perturbations, ELP/MPP02, the planetary linear-phase cache): the phase is
    /// a first-order polynomial in `t`, so the whole series is one fused
    /// multiply-add away from its `sin`/`cos`. `cosine` selects `cos` (true) or
    /// `sin` (false) for the whole series.
    ///
    /// The three slices must have the same length; the tail is evaluated with
    /// the scalar kernel.
    ///
    /// # Panics
    ///
    /// Panics if the slice lengths differ.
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
    /// slices must have the same length.
    ///
    /// # Panics
    ///
    /// Panics if the slice lengths differ.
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
}

impl Default for KernelSet {
    /// The best kernel this CPU supports with no argument-range restriction.
    fn default() -> Self {
        Self::select(0.0)
    }
}

/// Sine and cosine of `x`, accurate to 1 ULP for `|x| <= LIMIT`.
///
/// Portable and branch-free; does not consult any dispatch table. Use
/// [`KernelSet`] to get the vector version.
#[inline]
#[must_use]
pub fn sin_cos(x: f64) -> (f64, f64) {
    portable::sin_cos(x)
}

/// Sine and cosine of two arguments, portable.
#[inline]
#[must_use]
pub fn sin_cos2(x: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    portable::sin_cos2(x)
}

/// Sine and cosine of four arguments, portable.
#[inline]
#[must_use]
pub fn sin_cos4(x: [f64; 4]) -> ([f64; 4], [f64; 4]) {
    portable::sin_cos4(x)
}

/// Sine and cosine of `x` from the platform (or `libm`), for any finite `x`.
///
/// This is the fallback a theory uses for arguments beyond [`LIMIT`] and the
/// numerical oracle of the tests. Without `std` or `libm` it uses the portable
/// kernel and is accurate only up to [`LIMIT`].
#[inline]
#[must_use]
pub fn reference_sin_cos(x: f64) -> (f64, f64) {
    reference::sin_cos(x)
}

#[cfg(test)]
mod tests;
