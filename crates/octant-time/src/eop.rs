//! Earth orientation parameters and UT1 interpolation.
//!
//! The table stores `UT1 - UTC` samples at 0h UTC together with polar motion
//! and optional CIP offsets. Interpolation is always performed on
//! `UT1 - TAI`, never on `UT1 - UTC`, so a leap second produces no
//! discontinuity in UT1.

use crate::DAS2R;
use crate::calendar::{MAX_DAY, MIN_DAY};
use crate::epoch::{Epoch, MJD_DAY_ZERO, SECONDS_PER_DAY, normalize_uniform};
use crate::error::TimeError;
use crate::leap::LeapTable;
use crate::scale::{Tai, Ut1, Utc};

/// Conservative upper bound for `|UT1 - UTC|` at a 0h UTC sample, seconds.
const MAX_ABS_UT1_MINUS_UTC: f64 = 2.0;
/// Conservative upper bound for `|xp|, |yp|`: 1 arcsecond in radians.
const MAX_ABS_POLAR_MOTION_RAD: f64 = DAS2R;
/// Conservative upper bound for `|dX|, |dY|`: 100 mas (0.1 arcsecond).
const MAX_ABS_CIP_OFFSET_RAD: f64 = 0.1 * DAS2R;
/// Conservative bound for a public [`Eop`] constructed by a caller, seconds.
const MAX_ABS_UT1_MINUS_TAI: f64 = 1_000.0;

/// Orientation of the celestial intermediate pole and Earth rotation.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct EarthOrientation {
    /// Polar motion coordinate `x_p` in radians.
    pub xp: f64,
    /// Polar motion coordinate `y_p` in radians.
    pub yp: f64,
    /// CIP correction `dX` in radians (zero when the EOP table has none).
    pub dx: f64,
    /// CIP correction `dY` in radians (zero when the EOP table has none).
    pub dy: f64,
}

impl EarthOrientation {
    fn is_finite(self) -> bool {
        self.xp.is_finite() && self.yp.is_finite() && self.dx.is_finite() && self.dy.is_finite()
    }

    fn is_physical(self) -> bool {
        self.xp.abs() <= MAX_ABS_POLAR_MOTION_RAD
            && self.yp.abs() <= MAX_ABS_POLAR_MOTION_RAD
            && self.dx.abs() <= MAX_ABS_CIP_OFFSET_RAD
            && self.dy.abs() <= MAX_ABS_CIP_OFFSET_RAD
    }
}

/// Interpolated Earth orientation at a TAI epoch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eop {
    ut1_minus_tai: f64,
    orientation: EarthOrientation,
}

impl Eop {
    /// Constructs a validated Earth-orientation value.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::NonFinite`] if any field is `NaN`/infinite and
    /// [`TimeError::OutOfRange`] if `ut1_minus_tai` or the orientation falls
    /// outside conservative physical bounds (`|UT1 - TAI| <= 1000 s`,
    /// `|xp|, |yp| <= 1"`, `|dx|, |dy| <= 100 mas`).
    pub fn new(ut1_minus_tai: f64, orientation: EarthOrientation) -> Result<Self, TimeError> {
        if !ut1_minus_tai.is_finite() || !orientation.is_finite() {
            return Err(TimeError::NonFinite);
        }
        if ut1_minus_tai.abs() > MAX_ABS_UT1_MINUS_TAI || !orientation.is_physical() {
            return Err(TimeError::OutOfRange);
        }
        Ok(Self {
            ut1_minus_tai,
            orientation,
        })
    }

    /// `UT1 - TAI` in seconds at the requested epoch.
    #[must_use]
    pub fn ut1_minus_tai(self) -> f64 {
        self.ut1_minus_tai
    }

    /// Polar motion and CIP offsets at the requested epoch.
    #[must_use]
    pub fn orientation(self) -> EarthOrientation {
        self.orientation
    }

    /// Forms the UT1 epoch corresponding to `tai`: `UT1 = TAI + ut1_minus_tai`.
    ///
    /// This is a single addition of seconds and does not involve a leap
    /// table. Values produced by [`EopTable::at`] are finite and bounded, so
    /// the result is always finite.
    #[must_use]
    pub fn ut1_at(self, tai: Epoch<Tai>) -> Epoch<Ut1> {
        Epoch::<Ut1>::normalize_unchecked(tai.day(), tai.seconds_of_day() + self.ut1_minus_tai)
    }
}

/// One Earth-orientation sample at 0h UTC.
///
/// Values are validated by [`EopTable::new`]: `ut1_minus_utc` is in seconds
/// and `xp`/`yp`/`dx`/`dy` are in radians, all within the conservative
/// bounds documented on [`Eop::new`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EopSample {
    /// UTC civil day (MJD at 0h) to which this sample applies.
    pub mjd_utc: i64,
    /// IERS `UT1 - UTC` at 0h UTC in seconds.
    ///
    /// Must lie within `|UT1 - UTC| <= 2 s`. On a UTC leap day this value
    /// steps by +1 s because `TAI - UTC` increases by 1 s while
    /// `UT1 - TAI` remains continuous.
    pub ut1_minus_utc: f64,
    /// Polar motion `x_p` in radians (IERS arcseconds times `DAS2R`), at most
    /// 1 arcsecond in magnitude.
    pub xp: f64,
    /// Polar motion `y_p` in radians, at most 1 arcsecond in magnitude.
    pub yp: f64,
    /// CIP correction `dX` in radians (zero if absent), at most 100 mas in
    /// magnitude.
    pub dx: f64,
    /// CIP correction `dY` in radians (zero if absent), at most 100 mas in
    /// magnitude.
    pub dy: f64,
}

/// Validated, sorted Earth-orientation sample table.
///
/// The table borrows the caller's samples; the library never allocates or
/// performs I/O. Every interpolation is performed in TAI on `UT1 - TAI`
/// (see the design note in the module documentation).
#[derive(Clone, Copy, Debug)]
pub struct EopTable<'a> {
    samples: &'a [EopSample],
    id: &'a str,
}

/// A sample converted to TAI and `UT1 - TAI`.
#[derive(Clone, Copy)]
struct TaiSample {
    tai: Epoch<Tai>,
    ut1: Epoch<Ut1>,
    ut1_minus_tai: f64,
    orientation: EarthOrientation,
}

impl TaiSample {
    fn new(sample: EopSample, leap: &LeapTable<'_>) -> Result<Self, TimeError> {
        let utc_day = sample
            .mjd_utc
            .checked_sub(MJD_DAY_ZERO)
            .ok_or(TimeError::OutOfRange)?;
        let delta = leap.tai_minus_utc(utc_day, 0.0)?;
        let tai = Epoch::<Tai>::new(utc_day, delta)?;
        let ut1_minus_tai = sample.ut1_minus_utc - delta;
        if !ut1_minus_tai.is_finite() {
            return Err(TimeError::InvalidTable);
        }
        let ut1 = Epoch::<Ut1>::new(tai.day(), tai.seconds_of_day() + ut1_minus_tai)?;
        Ok(Self {
            tai,
            ut1,
            ut1_minus_tai,
            orientation: EarthOrientation {
                xp: sample.xp,
                yp: sample.yp,
                dx: sample.dx,
                dy: sample.dy,
            },
        })
    }

    fn eop(self) -> Result<Eop, TimeError> {
        Eop::new(self.ut1_minus_tai, self.orientation).map_err(|_| TimeError::InvalidTable)
    }
}

/// Returns whether a sample's values are finite, physically plausible and
/// addressable within the supported epoch range.
fn sample_is_valid(sample: &EopSample) -> bool {
    let Some(day) = sample.mjd_utc.checked_sub(MJD_DAY_ZERO) else {
        return false;
    };
    let orientation = EarthOrientation {
        xp: sample.xp,
        yp: sample.yp,
        dx: sample.dx,
        dy: sample.dy,
    };
    (MIN_DAY..=MAX_DAY).contains(&day)
        && sample.ut1_minus_utc.is_finite()
        && sample.ut1_minus_utc.abs() <= MAX_ABS_UT1_MINUS_UTC
        && orientation.is_finite()
        && orientation.is_physical()
}

/// Seconds from `earlier` to `later` on the same scale.
fn seconds_between<S: crate::scale::TimeScale>(later: Epoch<S>, earlier: Epoch<S>) -> f64 {
    let day_diff = later.day() as i128 - earlier.day() as i128;
    day_diff as f64 * SECONDS_PER_DAY + (later.seconds_of_day() - earlier.seconds_of_day())
}

impl<'a> EopTable<'a> {
    /// Validates and wraps an Earth-orientation table.
    ///
    /// Samples must have finite, physically plausible values:
    /// `|UT1 - UTC| <= 2 s`, `|xp|, |yp| <= 1"` (in radians), and
    /// `|dx|, |dy| <= 100 mas` (in radians). Dates must lie within the
    /// supported epoch range and be strictly increasing.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::InvalidTable`] if `samples` or `id` is empty,
    /// `mjd_utc` is not strictly increasing, or any value is non-finite or
    /// outside the physical bounds.
    pub fn new(samples: &'a [EopSample], id: &'a str) -> Result<Self, TimeError> {
        if samples.is_empty() || id.is_empty() {
            return Err(TimeError::InvalidTable);
        }
        let mut previous_mjd: Option<i64> = None;
        for sample in samples {
            if let Some(previous) = previous_mjd {
                if sample.mjd_utc <= previous {
                    return Err(TimeError::InvalidTable);
                }
            }
            if !sample_is_valid(sample) {
                return Err(TimeError::InvalidTable);
            }
            previous_mjd = Some(sample.mjd_utc);
        }
        Ok(Self { samples, id })
    }

    /// Identifier/version string of the table.
    #[must_use]
    pub fn id(&self) -> &'a str {
        self.id
    }

    /// Returns the interpolated Earth orientation at `tai`.
    ///
    /// There is no extrapolation: requests before the first or after the
    /// last sample epoch return [`TimeError::MissingEop`].
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::MissingEop`] outside the covered TAI interval,
    /// [`TimeError::InvalidTable`] if sample epochs are not monotonic in TAI
    /// or an interpolation result is not finite, and leap-table errors if
    /// the underlying UTC date is not covered.
    pub fn at(&self, tai: Epoch<Tai>, leap: &LeapTable<'_>) -> Result<Eop, TimeError> {
        let first_sample = *self.samples.first().ok_or(TimeError::InvalidTable)?;
        let last_sample = *self.samples.last().ok_or(TimeError::InvalidTable)?;
        let first = TaiSample::new(first_sample, leap)?;
        let last = TaiSample::new(last_sample, leap)?;
        if tai < first.tai || tai > last.tai {
            return Err(TimeError::MissingEop);
        }
        if tai == first.tai {
            return first.eop();
        }
        if tai == last.tai {
            return last.eop();
        }

        let mut previous = first;
        for &sample in self.samples.iter().skip(1) {
            let current = TaiSample::new(sample, leap)?;
            if tai == current.tai {
                return current.eop();
            }
            if tai < current.tai {
                let span = seconds_between(current.tai, previous.tai);
                if !span.is_finite() || span <= 0.0 {
                    return Err(TimeError::InvalidTable);
                }
                let offset = seconds_between(tai, previous.tai);
                if !offset.is_finite() {
                    return Err(TimeError::InvalidTable);
                }
                let fraction = offset / span;
                if !fraction.is_finite() {
                    return Err(TimeError::InvalidTable);
                }
                let eop = Eop::new(
                    previous.ut1_minus_tai
                        + fraction * (current.ut1_minus_tai - previous.ut1_minus_tai),
                    EarthOrientation {
                        xp: previous.orientation.xp
                            + fraction * (current.orientation.xp - previous.orientation.xp),
                        yp: previous.orientation.yp
                            + fraction * (current.orientation.yp - previous.orientation.yp),
                        dx: previous.orientation.dx
                            + fraction * (current.orientation.dx - previous.orientation.dx),
                        dy: previous.orientation.dy
                            + fraction * (current.orientation.dy - previous.orientation.dy),
                    },
                );
                return eop.map_err(|_| TimeError::InvalidTable);
            }
            previous = current;
        }
        Err(TimeError::MissingEop)
    }

    /// Converts a TAI epoch to UT1 by adding the interpolated
    /// `UT1 - TAI`.
    ///
    /// # Errors
    ///
    /// Propagates [`EopTable::at`] errors.
    pub fn tai_to_ut1(
        &self,
        tai: Epoch<Tai>,
        leap: &LeapTable<'_>,
    ) -> Result<Epoch<Ut1>, TimeError> {
        Ok(self.at(tai, leap)?.ut1_at(tai))
    }

    /// Converts a UT1 epoch to TAI by inverting the piecewise-linear
    /// interpolation of `UT1 - TAI`.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::MissingEop`] outside the UT1 interval spanned by
    /// the table, [`TimeError::InvalidTable`] if the mapping is not strictly
    /// increasing or an interpolation result is not finite, and leap-table
    /// errors for uncovered UTC sample dates.
    pub fn ut1_to_tai(
        &self,
        ut1: Epoch<Ut1>,
        leap: &LeapTable<'_>,
    ) -> Result<Epoch<Tai>, TimeError> {
        let first_sample = *self.samples.first().ok_or(TimeError::InvalidTable)?;
        let last_sample = *self.samples.last().ok_or(TimeError::InvalidTable)?;
        let first = TaiSample::new(first_sample, leap)?;
        let last = TaiSample::new(last_sample, leap)?;
        if ut1 < first.ut1 || ut1 > last.ut1 {
            return Err(TimeError::MissingEop);
        }
        if ut1 == first.ut1 {
            return Ok(first.tai);
        }
        if ut1 == last.ut1 {
            return Ok(last.tai);
        }

        let mut previous = first;
        for &sample in self.samples.iter().skip(1) {
            let current = TaiSample::new(sample, leap)?;
            let tai_span = seconds_between(current.tai, previous.tai);
            let ut1_span = seconds_between(current.ut1, previous.ut1);
            if !tai_span.is_finite() || tai_span <= 0.0 || !ut1_span.is_finite() || ut1_span <= 0.0
            {
                return Err(TimeError::InvalidTable);
            }
            if ut1 == current.ut1 {
                return Ok(current.tai);
            }
            if ut1 < current.ut1 {
                let offset = seconds_between(ut1, previous.ut1);
                if !offset.is_finite() {
                    return Err(TimeError::InvalidTable);
                }
                let fraction = offset / ut1_span;
                if !fraction.is_finite() {
                    return Err(TimeError::InvalidTable);
                }
                let tai_offset = fraction * tai_span;
                if !tai_offset.is_finite() {
                    return Err(TimeError::InvalidTable);
                }
                let (day, sec) = normalize_uniform(
                    previous.tai.day(),
                    previous.tai.seconds_of_day() + tai_offset,
                )?;
                return Ok(Epoch::from_normalized(day, sec));
            }
            previous = current;
        }
        Err(TimeError::MissingEop)
    }
}

impl Epoch<Ut1> {
    /// Converts UT1 to TAI through the supplied EOP table.
    ///
    /// # Errors
    ///
    /// Propagates EOP and leap-table errors.
    pub fn to_tai(self, eop: &EopTable<'_>, leap: &LeapTable<'_>) -> Result<Epoch<Tai>, TimeError> {
        eop.ut1_to_tai(self, leap)
    }

    /// Converts UT1 to UTC via TAI: `UT1 -> TAI -> UTC`.
    ///
    /// # Errors
    ///
    /// Propagates EOP and leap-table errors.
    pub fn to_utc(self, leap: &LeapTable<'_>, eop: &EopTable<'_>) -> Result<Epoch<Utc>, TimeError> {
        self.to_tai(eop, leap)?.to_utc(leap)
    }
}

impl Epoch<Utc> {
    /// Converts UTC to UT1 via TAI: `UTC -> TAI -> UT1`.
    ///
    /// # Errors
    ///
    /// Propagates leap-table and EOP errors.
    pub fn to_ut1(self, leap: &LeapTable<'_>, eop: &EopTable<'_>) -> Result<Epoch<Ut1>, TimeError> {
        eop.tai_to_ut1(self.to_tai(leap)?, leap)
    }
}
