//! Two-part epochs and durations.

use core::cmp::Ordering;
use core::fmt;
use core::marker::PhantomData;

use crate::calendar::{MAX_DAY, MIN_DAY};
use crate::error::TimeError;
use crate::math::floor;
use crate::scale::{TimeScale, UniformScale};

/// Seconds in a nominal day on a uniform scale.
pub(crate) const SECONDS_PER_DAY: f64 = 86_400.0;

/// Julian date at `day = 0`, `sec = 0` (2000-01-01 00:00, MJD 51544).
pub(crate) const JD_DAY_ZERO: f64 = 2_451_544.5;

/// MJD of `day = 0` (2000-01-01 00:00).
pub(crate) const MJD_DAY_ZERO: i64 = 51_544;

/// Largest absolute integer second count stored in a [`TimeDelta`].
///
/// The symmetric limit keeps [`TimeDelta::neg`] total without overflow while
/// remaining far larger than the span of the supported epoch range.
const MAX_DELTA_SECONDS: i64 = i64::MAX / 4;

/// A signed duration stored as integer seconds plus a fraction in `[0, 1)`.
///
/// The canonical representation is `value = sec + frac` with
/// `0 <= frac < 1`; for example `-0.25 s` is stored as `sec = -1, frac = 0.75`.
/// Keeping whole seconds separate preserves precision when large durations are
/// combined with epochs.
///
/// # Example
///
/// ```
/// use octant_time::TimeDelta;
///
/// let delta = TimeDelta::from_seconds(1.5).expect("finite");
/// assert_eq!(delta.to_seconds(), 1.5);
/// let neg = TimeDelta::from_seconds(-0.25).expect("finite");
/// assert_eq!(neg.to_seconds(), -0.25);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeDelta {
    sec: i64,
    frac: f64,
}

impl TimeDelta {
    /// Zero duration.
    pub const ZERO: Self = Self { sec: 0, frac: 0.0 };

    /// Constructs a duration from fractional seconds.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::NonFinite`] for `NaN`/infinities and
    /// [`TimeError::OutOfRange`] when the magnitude exceeds the supported
    /// integer-second span.
    pub fn from_seconds(seconds: f64) -> Result<Self, TimeError> {
        if !seconds.is_finite() {
            return Err(TimeError::NonFinite);
        }
        if seconds == 0.0 {
            return Ok(Self::ZERO);
        }
        if seconds.abs() >= MAX_DELTA_SECONDS as f64 {
            return Err(TimeError::OutOfRange);
        }
        let floor_f = floor(seconds);
        let sec = floor_f as i64;
        let mut frac = seconds - floor_f;
        if frac >= 1.0 {
            let sec = sec.checked_add(1).ok_or(TimeError::OutOfRange)?;
            frac -= 1.0;
            return Ok(Self {
                sec,
                frac: if frac == 0.0 { 0.0 } else { frac },
            });
        }
        Ok(Self {
            sec,
            frac: if frac == 0.0 { 0.0 } else { frac },
        })
    }

    /// Returns the duration in seconds.
    #[must_use]
    pub fn to_seconds(self) -> f64 {
        self.sec as f64 + self.frac
    }

    /// Checked addition of two durations.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::OutOfRange`] on overflow of the supported span.
    pub fn checked_add(self, other: Self) -> Result<Self, TimeError> {
        let mut frac = self.frac + other.frac;
        let mut carry = 0_i64;
        if frac >= 1.0 {
            frac -= 1.0;
            carry = 1;
        }
        let sec = self
            .sec
            .checked_add(other.sec)
            .and_then(|value| value.checked_add(carry))
            .ok_or(TimeError::OutOfRange)?;
        if !(-MAX_DELTA_SECONDS..=MAX_DELTA_SECONDS).contains(&sec) {
            return Err(TimeError::OutOfRange);
        }
        Ok(Self {
            sec,
            frac: if frac == 0.0 { 0.0 } else { frac },
        })
    }

    /// Checked subtraction of two durations.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::OutOfRange`] on overflow of the supported span.
    pub fn checked_sub(self, other: Self) -> Result<Self, TimeError> {
        self.checked_add(other.neg())
    }

    /// Returns the negated duration.
    #[must_use]
    #[allow(clippy::should_implement_trait)] // specified inherent API; Neg is also implemented
    pub fn neg(self) -> Self {
        self.negated()
    }

    fn negated(self) -> Self {
        if self.frac == 0.0 {
            Self {
                sec: -self.sec,
                frac: 0.0,
            }
        } else {
            Self {
                sec: -self.sec - 1,
                frac: 1.0 - self.frac,
            }
        }
    }
}

impl core::ops::Neg for TimeDelta {
    type Output = Self;

    fn neg(self) -> Self::Output {
        self.negated()
    }
}

/// Two-part epoch in a time scale `S`.
///
/// `day = 0`, `sec = 0` is 2000-01-01 00:00:00 in the nominal calendar of
/// the scale (MJD 51544, JD 2451544.5). Seconds are always normalized into
/// `[0, 86400)` for uniform scales and into `[0, 86400)` or `[0, 86401)` on
/// a UTC leap day. The two-part representation avoids losing sub-day
/// precision when an offset from J2000 is many centuries.
///
/// Ordering and equality are only defined between epochs of the same scale
/// `S`; the type system prevents comparing different scales.
///
/// # Example
///
/// ```
/// use octant_time::{Epoch, Tai};
///
/// let epoch = Epoch::<Tai>::from_jd_parts(2_453_750.5, 0.892_482_639)
///     .expect("valid TAI epoch");
/// assert_eq!(epoch.day(), 2206);
/// assert_eq!(epoch.scale_name(), "TAI");
/// ```
pub struct Epoch<S: TimeScale> {
    day: i64,
    sec: f64,
    _scale: PhantomData<fn() -> S>,
}

impl<S: TimeScale> Clone for Epoch<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: TimeScale> Copy for Epoch<S> {}

impl<S: TimeScale> fmt::Debug for Epoch<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Epoch")
            .field("day", &self.day)
            .field("sec", &self.sec)
            .field("scale", &S::NAME)
            .finish()
    }
}

impl<S: TimeScale> PartialEq for Epoch<S> {
    fn eq(&self, other: &Self) -> bool {
        self.day == other.day && self.sec == other.sec
    }
}

impl<S: TimeScale> PartialOrd for Epoch<S> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        match self.day.cmp(&other.day) {
            Ordering::Equal => self.sec.partial_cmp(&other.sec),
            ordering => Some(ordering),
        }
    }
}

impl<S: TimeScale> Epoch<S> {
    /// The J2000.0 nominal epoch (`day = 0`, `sec = 43200`).
    ///
    /// This is noon on 2000-01-01 in the nominal calendar of `S`. For UTC it
    /// is a civil label rather than a physical TAI noon.
    pub const J2000: Self = Self {
        day: 0,
        sec: 43_200.0,
        _scale: PhantomData,
    };

    /// Whole days since MJD 51544 (2000-01-01 00:00).
    #[must_use]
    pub const fn day(self) -> i64 {
        self.day
    }

    /// Seconds elapsed since the start of the nominal day.
    #[must_use]
    pub const fn seconds_of_day(self) -> f64 {
        self.sec
    }

    /// Stable upper-case name of the scale.
    #[must_use]
    pub const fn scale_name(self) -> &'static str {
        S::NAME
    }

    /// Builds an epoch from parts that are already normalized.
    pub(crate) const fn from_normalized(day: i64, sec: f64) -> Self {
        Self {
            day,
            sec,
            _scale: PhantomData,
        }
    }

    /// Adds a signed number of seconds and normalizes without range checks.
    pub(crate) fn normalize_unchecked(day: i64, sec: f64) -> Self {
        let (day, sec) = normalize_parts_unchecked(day, sec);
        Self::from_normalized(day, sec)
    }
}

/// Normalizes `(day, sec)` for a 86 400-second day without range checks.
///
/// Internal callers pass small offsets from valid epochs, but the routine
/// itself is total and loop-free for every finite `sec`: extreme magnitudes
/// saturate the day instead of looping or overflowing. Normalized seconds
/// are always finite and in `[0, 86400)`.
pub(crate) fn normalize_parts_unchecked(day: i64, sec: f64) -> (i64, f64) {
    if !sec.is_finite() {
        return (day, sec);
    }
    if sec == 0.0 {
        return (day, 0.0);
    }
    let carry_f = floor(sec / SECONDS_PER_DAY);
    if !carry_f.is_finite() {
        return (
            day.saturating_add(if sec.is_sign_negative() {
                i64::MIN
            } else {
                i64::MAX
            }),
            0.0,
        );
    }
    let carry = carry_f as i64;
    let mut s = sec - carry_f * SECONDS_PER_DAY;
    // For huge quotients the product rounds and `s` may lose the
    // remainder; fall back to zero residual rather than looping.
    if !s.is_finite() || s < -SECONDS_PER_DAY || s >= 2.0 * SECONDS_PER_DAY {
        return (day.saturating_add(carry), 0.0);
    }
    if s < 0.0 {
        s += SECONDS_PER_DAY;
        let carry = carry.saturating_sub(1);
        return finish_unchecked(day, carry, s);
    }
    if s >= SECONDS_PER_DAY {
        s -= SECONDS_PER_DAY;
        let carry = carry.saturating_add(1);
        return finish_unchecked(day, carry, s);
    }
    finish_unchecked(day, carry, s)
}

fn finish_unchecked(day: i64, carry: i64, mut s: f64) -> (i64, f64) {
    if !(0.0..SECONDS_PER_DAY).contains(&s) {
        s = 0.0;
    }
    if s == 0.0 {
        s = 0.0;
    }
    (day.saturating_add(carry), s)
}

/// Normalizes `(day, sec)` for a uniform scale and checks the supported range.
pub(crate) fn normalize_uniform(day: i64, sec: f64) -> Result<(i64, f64), TimeError> {
    if !sec.is_finite() {
        return Err(TimeError::NonFinite);
    }
    let carry_f = floor(sec / SECONDS_PER_DAY);
    if !carry_f.is_finite() || carry_f.abs() > 1.0e12 {
        return Err(TimeError::OutOfRange);
    }
    let mut carry = carry_f as i64;
    let mut s = sec - carry_f * SECONDS_PER_DAY;
    if !s.is_finite() {
        return Err(TimeError::NonFinite);
    }
    // Bounded residual correction: at most one day step is needed for
    // inputs inside the supported exponent range.
    if s < 0.0 {
        s += SECONDS_PER_DAY;
        carry = carry.checked_sub(1).ok_or(TimeError::OutOfRange)?;
    } else if s >= SECONDS_PER_DAY {
        s -= SECONDS_PER_DAY;
        carry = carry.checked_add(1).ok_or(TimeError::OutOfRange)?;
    }
    if !(0.0..SECONDS_PER_DAY).contains(&s) {
        return Err(TimeError::OutOfRange);
    }
    if s == 0.0 {
        s = 0.0;
    }
    let normalized_day = day.checked_add(carry).ok_or(TimeError::OutOfRange)?;
    if !(MIN_DAY..=MAX_DAY).contains(&normalized_day) {
        return Err(TimeError::OutOfRange);
    }
    Ok((normalized_day, s))
}

/// Splits two-part JD arguments without losing seconds present in either part.
pub(crate) fn split_jd_parts(d1: f64, d2: f64) -> Result<(i64, f64), TimeError> {
    if !d1.is_finite() || !d2.is_finite() {
        return Err(TimeError::NonFinite);
    }
    let a = d1 - JD_DAY_ZERO;
    if !a.is_finite() || a.abs() > 1.0e15 || d2.abs() > 1.0e15 {
        return Err(TimeError::OutOfRange);
    }
    let a_floor = floor(a);
    let b_floor = floor(d2);
    let a_int = a_floor as i64;
    let b_int = b_floor as i64;
    let mut frac = (a - a_floor) + (d2 - b_floor);
    let carry = floor(frac) as i64;
    frac -= carry as f64;
    let mut day128 = a_int as i128 + b_int as i128 + carry as i128;
    if day128 < MIN_DAY as i128 - 1 || day128 > MAX_DAY as i128 + 1 {
        return Err(TimeError::OutOfRange);
    }
    let mut sec = frac * SECONDS_PER_DAY;
    if sec >= SECONDS_PER_DAY {
        sec -= SECONDS_PER_DAY;
        day128 += 1;
    }
    if sec < 0.0 {
        sec += SECONDS_PER_DAY;
        day128 -= 1;
    }
    let day = day128 as i64;
    normalize_uniform(day, sec)
}

/// Converts seconds from `day = 0, sec = 0` into normalized epoch parts.
fn parts_from_seconds_since_origin(seconds: f64) -> Result<(i64, f64), TimeError> {
    if !seconds.is_finite() {
        return Err(TimeError::NonFinite);
    }
    let day_f = floor(seconds / SECONDS_PER_DAY);
    if !day_f.is_finite() || day_f.abs() > 1.0e12 {
        return Err(TimeError::OutOfRange);
    }
    let day = day_f as i64;
    let sec = seconds - day_f * SECONDS_PER_DAY;
    normalize_uniform(day, sec)
}

impl<S: UniformScale> Epoch<S> {
    /// Normalizes `(day, sec)` over a 86 400-second day and validates range.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::NonFinite`] for non-finite seconds,
    /// [`TimeError::OutOfRange`] for days outside `MIN_DAY..=MAX_DAY` or
    /// overflow.
    pub fn new(day: i64, sec: f64) -> Result<Self, TimeError> {
        let (day, sec) = normalize_uniform(day, sec)?;
        Ok(Self::from_normalized(day, sec))
    }

    /// Alias for [`Epoch::new`]: normalizes the supplied parts.
    ///
    /// # Errors
    ///
    /// See [`Epoch::new`].
    pub fn from_parts(day: i64, sec: f64) -> Result<Self, TimeError> {
        Self::new(day, sec)
    }

    /// Constructs an epoch from seconds elapsed since J2000.0.
    ///
    /// J2000.0 is `day = 0`, `sec = 43200` (2000-01-01 12:00 in the nominal
    /// calendar of the scale). Thus `from_j2000_seconds(0.0)` equals
    /// `Epoch::<S>::J2000`.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::NonFinite`] or [`TimeError::OutOfRange`].
    pub fn from_j2000_seconds(seconds: f64) -> Result<Self, TimeError> {
        if !seconds.is_finite() {
            return Err(TimeError::NonFinite);
        }
        let shifted = seconds + 43_200.0;
        if !shifted.is_finite() {
            return Err(TimeError::OutOfRange);
        }
        let (day, sec) = parts_from_seconds_since_origin(shifted)?;
        Ok(Self::from_normalized(day, sec))
    }

    /// Constructs an epoch from a Modified Julian Date with fractional day.
    ///
    /// `mjd` is the standard MJD (`0` = 1858-11-17 00:00); `day = 0`
    /// corresponds to `mjd = 51544.0`.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::NonFinite`] or [`TimeError::OutOfRange`].
    pub fn from_mjd(mjd: f64) -> Result<Self, TimeError> {
        if !mjd.is_finite() {
            return Err(TimeError::NonFinite);
        }
        if mjd.abs() > 1.0e12 {
            return Err(TimeError::OutOfRange);
        }
        let mjd_floor = floor(mjd);
        let frac = mjd - mjd_floor;
        let mjd_day = mjd_floor as i64;
        let day = mjd_day
            .checked_sub(MJD_DAY_ZERO)
            .ok_or(TimeError::OutOfRange)?;
        Self::new(day, frac * SECONDS_PER_DAY)
    }

    /// Two-part Julian Date `(d1, d2)`: `d1 = 2451544.5 + day`,
    /// `d2 = sec / 86400`.
    #[must_use]
    pub fn jd_parts(self) -> (f64, f64) {
        (JD_DAY_ZERO + self.day as f64, self.sec / SECONDS_PER_DAY)
    }

    /// Constructs an epoch from an arbitrary two-part Julian Date.
    ///
    /// Fractions of both parts are separated before the integer day
    /// addition, so seconds carried in either part are preserved.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::NonFinite`] for non-finite inputs and
    /// [`TimeError::OutOfRange`] for dates outside the supported range.
    pub fn from_jd_parts(d1: f64, d2: f64) -> Result<Self, TimeError> {
        let (day, sec) = split_jd_parts(d1, d2)?;
        Ok(Self::from_normalized(day, sec))
    }

    /// Single-`f64` Julian Date (convenience only; loses precision).
    #[must_use]
    pub fn to_jd_f64(self) -> f64 {
        JD_DAY_ZERO + self.day as f64 + self.sec / SECONDS_PER_DAY
    }

    /// Julian centuries of TT-like time elapsed since J2000.0.
    ///
    /// Computed as `(day + (sec - 43200) / 86400) / 36525` to avoid
    /// cancelling a large single-`f64` Julian Date.
    #[must_use]
    pub fn julian_centuries(self) -> f64 {
        (self.day as f64 + (self.sec - 43_200.0) / SECONDS_PER_DAY) / 36_525.0
    }

    /// Julian millennia elapsed since J2000.0.
    ///
    /// Computed as `(day + (sec - 43200) / 86400) / 365250`.
    #[must_use]
    pub fn julian_millennia(self) -> f64 {
        (self.day as f64 + (self.sec - 43_200.0) / SECONDS_PER_DAY) / 365_250.0
    }

    /// Adds a duration in SI seconds.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::OutOfRange`] when the result leaves the
    /// supported epoch range.
    pub fn checked_add(self, dt: TimeDelta) -> Result<Self, TimeError> {
        let day_delta = dt.sec.div_euclid(86_400);
        let rem_seconds = dt.sec.rem_euclid(86_400) as f64 + dt.frac;
        let day = self
            .day
            .checked_add(day_delta)
            .ok_or(TimeError::OutOfRange)?;
        let (day, sec) = normalize_uniform(day, self.sec + rem_seconds)?;
        Ok(Self::from_normalized(day, sec))
    }

    /// Subtracts a duration in SI seconds.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::OutOfRange`] when the result leaves the
    /// supported epoch range.
    pub fn checked_sub(self, dt: TimeDelta) -> Result<Self, TimeError> {
        self.checked_add(dt.neg())
    }

    /// Returns `self - earlier` as a duration.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::OutOfRange`] if the duration cannot be stored.
    pub fn difference(self, earlier: Self) -> Result<TimeDelta, TimeError> {
        let day_diff = self
            .day
            .checked_sub(earlier.day)
            .ok_or(TimeError::OutOfRange)?;
        let whole_days = day_diff.checked_mul(86_400).ok_or(TimeError::OutOfRange)?;
        let sec_diff = self.sec - earlier.sec;
        let floor_sec = floor(sec_diff);
        let frac = sec_diff - floor_sec;
        let sec = whole_days
            .checked_add(floor_sec as i64)
            .ok_or(TimeError::OutOfRange)?;
        if !(-MAX_DELTA_SECONDS..=MAX_DELTA_SECONDS).contains(&sec) {
            return Err(TimeError::OutOfRange);
        }
        Ok(TimeDelta {
            sec,
            frac: if frac == 0.0 { 0.0 } else { frac },
        })
    }
}

impl Epoch<crate::Utc> {
    /// Two-part Julian Date `(2451544.5 + day, sec / 86400)`.
    ///
    /// # Leap seconds
    ///
    /// The Julian Date uses a nominal 86 400-second day and therefore is not
    /// injective across a leap second: `2016-12-31T23:59:60.5` and
    /// `2017-01-01T00:00:00.5` produce identical `(d1, d2)` parts (the
    /// former's `sec = 86400.5` carries into the next day). As a result
    /// `Epoch::<Utc>::from_jd_parts` cannot reconstruct a leap-second epoch
    /// from `jd_parts`; use `Epoch::<Utc>::new` or
    /// `Epoch::<Utc>::from_civil` when the leap label matters.
    #[must_use]
    pub fn jd_parts(self) -> (f64, f64) {
        (JD_DAY_ZERO + self.day as f64, self.sec / SECONDS_PER_DAY)
    }

    /// Single-`f64` Julian Date (convenience only; loses precision).
    #[must_use]
    pub fn to_jd_f64(self) -> f64 {
        JD_DAY_ZERO + self.day as f64 + self.sec / SECONDS_PER_DAY
    }

    /// Julian centuries of the nominal UTC calendar.
    #[must_use]
    pub fn julian_centuries(self) -> f64 {
        (self.day as f64 + (self.sec - 43_200.0) / SECONDS_PER_DAY) / 36_525.0
    }

    /// Julian millennia of the nominal UTC calendar.
    #[must_use]
    pub fn julian_millennia(self) -> f64 {
        (self.day as f64 + (self.sec - 43_200.0) / SECONDS_PER_DAY) / 365_250.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchecked_normalization_is_total_for_extreme_finite_seconds() {
        for sec in [
            0.0,
            -0.0,
            -1.0,
            86_399.0,
            86_400.0,
            86_400.0 * 1.0e6,
            -86_400.0 * 1.0e6,
            1.0e30,
            -1.0e30,
            1.0e308,
            -1.0e308,
            f64::MAX,
            f64::MIN,
        ] {
            let (day, out_sec) = normalize_parts_unchecked(10, sec);
            assert!(out_sec.is_finite(), "sec {sec} -> {out_sec}");
            assert!(
                (0.0..SECONDS_PER_DAY).contains(&out_sec),
                "sec {sec} -> day {day} sec {out_sec}"
            );
        }
        // Non-finite inputs do not loop or panic either.
        let (day, sec) = normalize_parts_unchecked(5, f64::NAN);
        assert_eq!(day, 5);
        assert!(sec.is_nan());
        let (day, sec) = normalize_parts_unchecked(5, f64::INFINITY);
        assert_eq!(day, 5);
        assert!(sec.is_infinite());
    }

    #[test]
    fn unchecked_normalization_saturates_day_without_wrapping() {
        let (day, sec) = normalize_parts_unchecked(i64::MAX, 86_400.0);
        assert!(sec.is_finite() && (0.0..SECONDS_PER_DAY).contains(&sec));
        assert_eq!(day, i64::MAX);
        let (day, sec) = normalize_parts_unchecked(i64::MIN, -86_400.0);
        assert!(sec.is_finite() && (0.0..SECONDS_PER_DAY).contains(&sec));
        assert_eq!(day, i64::MIN);
    }
}
