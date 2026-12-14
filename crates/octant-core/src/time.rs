//! Julian dates and time scales.

use core::marker::PhantomData;

use crate::TimeError;

/// Julian date of the J2000.0 epoch (2000 January 1, 12:00 TT).
///
/// The value is `2_451_545.0` Julian days.
pub const JD_J2000: f64 = 2_451_545.0;

/// Number of days in one Julian millennium.
///
/// VSOP87 uses this value to convert a Julian date difference into the
/// time variable `T = (JD - JD_J2000) / 365250`.
pub const DAYS_PER_JULIAN_MILLENNIUM: f64 = 365_250.0;

/// Number of days in one Julian century.
const DAYS_PER_JULIAN_CENTURY: f64 = 36_525.0;

mod sealed {
    pub trait Sealed {}
}

/// A time scale marker for [`JulianDate`].
///
/// The trait is sealed: downstream crates can use the provided scales but
/// cannot add implicit conversions between them. [`Tdb`] is currently the only
/// implementor.
pub trait Scale: sealed::Sealed + Copy + 'static {}

/// Barycentric dynamical time (TDB).
///
/// VSOP87 time arguments are expressed in TDB. TDB differs from TT by periodic
/// terms with an amplitude of about 1.7 ms, which are negligible at VSOP87
/// accuracy. TT and UTC differ by a time-varying number of leap seconds, so
/// callers starting from UTC must convert explicitly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Tdb;

impl sealed::Sealed for Tdb {}
impl Scale for Tdb {}

/// A Julian date tagged with a time scale.
///
/// The inner value is private so that a date can only be produced through a
/// checked constructor ([`JulianDate::from_jd`]) or the explicit unchecked
/// constructor ([`JulianDate::from_jd_unchecked`]). A value created through
/// [`JulianDate::from_jd`] is always finite; `from_jd_unchecked` can hold
/// `NaN` or infinity.
///
/// The representation is a plain `f64`; the scale marker is a zero-sized type,
/// so `JulianDate<Tdb>` is the same size as `f64`.
///
/// # Example
///
/// ```
/// use octant_core::{JulianDate, Tdb, JD_J2000};
///
/// let j2000 = JulianDate::<Tdb>::from_jd(JD_J2000).expect("finite JD");
/// assert_eq!(j2000, JulianDate::<Tdb>::J2000);
/// assert_eq!(j2000.julian_centuries(), 0.0);
/// assert_eq!(j2000.julian_millennia(), 0.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct JulianDate<S: Scale> {
    jd: f64,
    _scale: PhantomData<fn() -> S>,
}

impl<S: Scale> JulianDate<S> {
    /// Constructs a date without checking that `jd` is finite.
    ///
    /// This constructor exists for `const` contexts and for values that are
    /// known to be finite by construction. Prefer [`JulianDate::from_jd`]
    /// whenever the value comes from an untrusted source.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_core::{JulianDate, Tdb, JD_J2000};
    ///
    /// const J2000: JulianDate<Tdb> = JulianDate::from_jd_unchecked(JD_J2000);
    /// assert_eq!(J2000.to_jd(), JD_J2000);
    /// ```
    #[must_use]
    pub const fn from_jd_unchecked(jd: f64) -> Self {
        Self {
            jd,
            _scale: PhantomData,
        }
    }

    /// Constructs a date after checking that `jd` is finite.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::NonFinite`] for `NaN` and infinities.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_core::{JulianDate, Tdb, TimeError};
    ///
    /// assert!(JulianDate::<Tdb>::from_jd(2_451_545.0).is_ok());
    /// assert_eq!(JulianDate::<Tdb>::from_jd(f64::INFINITY), Err(TimeError::NonFinite));
    /// ```
    pub fn from_jd(jd: f64) -> Result<Self, TimeError> {
        if jd.is_finite() {
            Ok(Self::from_jd_unchecked(jd))
        } else {
            Err(TimeError::NonFinite)
        }
    }

    /// Returns the Julian date in days.
    #[must_use]
    pub const fn to_jd(self) -> f64 {
        self.jd
    }

    /// Returns the number of Julian centuries since J2000.0.
    ///
    /// The result is `(JD - JD_J2000) / 36_525`, used by lunar theories
    /// (ELP2000-82B and ELP/MPP02).
    #[must_use]
    pub fn julian_centuries(self) -> f64 {
        (self.jd - JD_J2000) / DAYS_PER_JULIAN_CENTURY
    }

    /// Returns the number of Julian millennia since J2000.0.
    ///
    /// This is the time variable used by VSOP87:
    /// `T = (JD - JD_J2000) / 365_250`.
    #[must_use]
    pub fn julian_millennia(self) -> f64 {
        (self.jd - JD_J2000) / DAYS_PER_JULIAN_MILLENNIUM
    }
}

impl JulianDate<Tdb> {
    /// The J2000.0 epoch in TDB.
    pub const J2000: Self = Self::from_jd_unchecked(JD_J2000);
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    #[test]
    fn checked_constructor_rejects_non_finite() {
        assert_eq!(
            JulianDate::<Tdb>::from_jd(f64::NAN),
            Err(TimeError::NonFinite)
        );
        assert_eq!(
            JulianDate::<Tdb>::from_jd(f64::INFINITY),
            Err(TimeError::NonFinite)
        );
        assert!(JulianDate::<Tdb>::from_jd(0.0).is_ok());
    }

    #[test]
    fn j2000_epoch_has_zero_millennia() {
        assert_eq!(JulianDate::<Tdb>::J2000.to_jd(), JD_J2000);
        assert_eq!(JulianDate::<Tdb>::J2000.julian_millennia(), 0.0);
        assert_eq!(JulianDate::<Tdb>::J2000.julian_centuries(), 0.0);
    }

    #[test]
    fn millennia_conversion() {
        let jd = JulianDate::<Tdb>::from_jd(JD_J2000 + DAYS_PER_JULIAN_MILLENNIUM).expect("finite");
        assert_eq!(jd.julian_millennia(), 1.0);
    }

    #[test]
    fn scales_are_zero_cost_and_copy() {
        let a = JulianDate::<Tdb>::J2000;
        let b = a;
        assert_eq!(a, b);
        assert_eq!(size_of::<JulianDate<Tdb>>(), size_of::<f64>());
    }
}
