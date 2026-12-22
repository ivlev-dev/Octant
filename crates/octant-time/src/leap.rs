//! UTC leap-second tables and TAI/UTC conversions.

use crate::calendar::{MAX_DAY, MIN_DAY};
use crate::epoch::{Epoch, MJD_DAY_ZERO, SECONDS_PER_DAY};
use crate::error::TimeError;
use crate::scale::{Tai, Utc};

/// Conservative bound for `|TAI - UTC|` at a reference epoch, seconds.
const MAX_ABS_LEAP_OFFSET_SECONDS: f64 = 100.0;
/// Conservative bound for the drift rate, seconds per day. This keeps the
/// denominator `1 + rate / 86400` safely bounded away from zero.
const MAX_ABS_LEAP_RATE_PER_DAY: f64 = 1.0;
/// Runtime bound for any computed `TAI - UTC`, seconds.
const MAX_ABS_TAI_MINUS_UTC: f64 = 1_000.0;
/// Table dates must lie inside the supported `Epoch` day range.
const MIN_TABLE_MJD: i64 = MJD_DAY_ZERO + MIN_DAY;
const MAX_TABLE_MJD: i64 = MJD_DAY_ZERO + MAX_DAY;

/// One leap-second table entry.
///
/// For entries from 1972-01-01 onward, `ref_mjd == mjd`, `rate_per_day == 0`
/// and `offset_at_ref` is the constant `TAI - UTC` in seconds. The 14
/// pre-1972 drift entries use `TAI - UTC = offset_at_ref + (mjd_query -
/// ref_mjd) * rate_per_day`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeapEntry {
    /// UTC day (MJD at 0h) on which the entry takes effect.
    pub mjd: i64,
    /// Reference MJD for `offset_at_ref` (equals `mjd` from 1972 onward).
    pub ref_mjd: i64,
    /// `TAI - UTC` at `ref_mjd`, in seconds (ERFA `delat`).
    pub offset_at_ref: f64,
    /// Drift rate in seconds per day (zero from 1972-01-01).
    pub rate_per_day: f64,
}

/// A validated, sorted table of leap-second entries.
///
/// The built-in [`LeapTable::iers`] table contains the 42 entries of ERFA
/// v2.0.1 `dat.c` (14 drift entries from 1960 to 1968 and 28 step entries
/// from 1972 to 2017). Callers may build a custom [`LeapTable`] with
/// [`LeapTable::new`] for future leap seconds; the library does not
/// extrapolate unannounced future leaps.
///
/// # Example
///
/// ```
/// use octant_time::{Epoch, LeapTable, Utc};
///
/// let leap = LeapTable::iers();
/// let leap_day = Epoch::<Utc>::parse_utc_iso8601("2016-12-31T23:59:60.5Z", &leap)
///     .expect("confirmed leap second");
/// let tai = leap_day.to_tai(&leap).expect("TAI");
/// assert_eq!(tai.day(), 6210);
/// assert!((tai.seconds_of_day() - 36.5).abs() < 1e-9);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct LeapTable<'a> {
    entries: &'a [LeapEntry],
    id: &'a str,
}

const fn convert_leap_entries(src: &[crate::tables::LeapEntry; 42]) -> [LeapEntry; 42] {
    let mut out = [LeapEntry {
        mjd: 0,
        ref_mjd: 0,
        offset_at_ref: 0.0,
        rate_per_day: 0.0,
    }; 42];
    let mut i = 0;
    while i < 42 {
        out[i] = LeapEntry {
            mjd: src[i].mjd,
            ref_mjd: src[i].ref_mjd,
            offset_at_ref: src[i].offset_at_ref,
            rate_per_day: src[i].rate_per_day,
        };
        i += 1;
    }
    out
}

static IERS_ENTRIES: [LeapEntry; 42] = convert_leap_entries(&crate::tables::IERS_LEAP_ENTRIES);

impl LeapTable<'static> {
    /// Returns the built-in IERS/ERFA leap-second table.
    ///
    /// It covers UTC from 1960-01-01 through 2017-01-01, with the last
    /// offset (`37 s`) held constant after the final entry.
    #[must_use]
    pub const fn iers() -> Self {
        Self {
            entries: &IERS_ENTRIES,
            id: "IERS-Bulletin-C-2017",
        }
    }
}

impl<'a> LeapTable<'a> {
    /// Validates and wraps a caller-provided leap-second table.
    ///
    /// Entries must be non-empty with a non-empty `id`, dates inside the
    /// supported epoch range and strictly increasing stride (`mjd`), finite
    /// offsets with `|TAI - UTC| <= 100 s`, and finite drift rates with
    /// `|rate_per_day| <= 1 s/day`. Consecutive constant-offset entries must
    /// differ by exactly `+1 s`; negative leap seconds are not supported and
    /// are rejected explicitly.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::InvalidTable`] when any of these conditions is
    /// violated.
    pub fn new(entries: &'a [LeapEntry], id: &'a str) -> Result<Self, TimeError> {
        if entries.is_empty() || id.is_empty() {
            return Err(TimeError::InvalidTable);
        }
        let mut previous: Option<LeapEntry> = None;
        for entry in entries {
            if !(MIN_TABLE_MJD..=MAX_TABLE_MJD).contains(&entry.mjd)
                || !(MIN_TABLE_MJD..=MAX_TABLE_MJD).contains(&entry.ref_mjd)
                || !entry.offset_at_ref.is_finite()
                || !entry.rate_per_day.is_finite()
                || entry.offset_at_ref.abs() > MAX_ABS_LEAP_OFFSET_SECONDS
                || entry.rate_per_day.abs() > MAX_ABS_LEAP_RATE_PER_DAY
            {
                return Err(TimeError::InvalidTable);
            }
            if let Some(prev) = previous {
                if entry.mjd <= prev.mjd {
                    return Err(TimeError::InvalidTable);
                }
                if entry.rate_per_day == 0.0
                    && prev.rate_per_day == 0.0
                    && entry.offset_at_ref - prev.offset_at_ref != 1.0
                {
                    return Err(TimeError::InvalidTable);
                }
            }
            previous = Some(*entry);
        }
        Ok(Self { entries, id })
    }

    /// Identifier/version string of the table.
    #[must_use]
    pub fn id(&self) -> &'a str {
        self.id
    }

    /// Last index whose `mjd` is at most `mjd_day`.
    fn entry_index_for_mjd(&self, mjd_day: i64) -> Option<usize> {
        let first = self.entries.first()?;
        if mjd_day < first.mjd {
            return None;
        }
        let mut low = 0_usize;
        let mut high = self.entries.len();
        while low < high {
            let mid = low + (high - low) / 2;
            let entry = self.entries.get(mid)?;
            if entry.mjd <= mjd_day {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        low.checked_sub(1)
    }

    /// Returns whether `utc_day` (an `Epoch<Utc>` day) is a confirmed leap
    /// day, i.e. the following UTC day starts with a +1 s step in `TAI-UTC`.
    #[must_use]
    pub fn is_leap_day(&self, utc_day: i64) -> bool {
        let Some(mjd_day) = 51_544_i64.checked_add(utc_day) else {
            return false;
        };
        let Some(next_mjd) = mjd_day.checked_add(1) else {
            return false;
        };
        let Ok(index) = self.entries.binary_search_by_key(&next_mjd, |e| e.mjd) else {
            return false;
        };
        if index == 0 {
            return false;
        }
        let Some(current) = self.entries.get(index) else {
            return false;
        };
        let Some(previous) = index.checked_sub(1).and_then(|i| self.entries.get(i)) else {
            return false;
        };
        if current.rate_per_day != 0.0 || previous.rate_per_day != 0.0 {
            return false;
        }
        current.offset_at_ref - previous.offset_at_ref == 1.0
    }

    /// Length of `utc_day` in seconds: 86 401 on a confirmed leap day and
    /// 86 400 otherwise (including uncovered days).
    #[must_use]
    pub fn day_length(&self, utc_day: i64) -> f64 {
        if self.is_leap_day(utc_day) {
            86_401.0
        } else {
            SECONDS_PER_DAY
        }
    }

    /// Drift rate of `TAI - UTC` for `utc_day`, in seconds per day.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::LeapSecondUnknown`] for days before the first
    /// table entry (before 1960-01-01).
    pub fn rate_per_day(&self, utc_day: i64) -> Result<f64, TimeError> {
        let mjd_day = 51_544_i64
            .checked_add(utc_day)
            .ok_or(TimeError::OutOfRange)?;
        let index = self
            .entry_index_for_mjd(mjd_day)
            .ok_or(TimeError::LeapSecondUnknown)?;
        Ok(self.entries[index].rate_per_day)
    }

    /// Computes `TAI - UTC` in seconds for `utc_day` and `sec` (nominal UTC
    /// seconds after 0h).
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::NonFinite`] for non-finite `sec` and
    /// [`TimeError::LeapSecondUnknown`] before the first table entry.
    pub fn tai_minus_utc(&self, utc_day: i64, sec: f64) -> Result<f64, TimeError> {
        if !sec.is_finite() {
            return Err(TimeError::NonFinite);
        }
        let mjd_day = 51_544_i64
            .checked_add(utc_day)
            .ok_or(TimeError::OutOfRange)?;
        let index = self
            .entry_index_for_mjd(mjd_day)
            .ok_or(TimeError::LeapSecondUnknown)?;
        let entry = self.entries.get(index).ok_or(TimeError::InvalidTable)?;
        let day_diff = mjd_day
            .checked_sub(entry.ref_mjd)
            .ok_or(TimeError::OutOfRange)? as f64;
        let sec_fraction = sec / SECONDS_PER_DAY;
        if !day_diff.is_finite() || !sec_fraction.is_finite() {
            return Err(TimeError::OutOfRange);
        }
        let value =
            entry.offset_at_ref + day_diff * entry.rate_per_day + sec_fraction * entry.rate_per_day;
        if !value.is_finite() || value.abs() > MAX_ABS_TAI_MINUS_UTC {
            return Err(TimeError::OutOfRange);
        }
        Ok(value)
    }

    /// Validates and normalizes a UTC `(day, sec)` pair.
    pub(crate) fn normalize_utc(self, day: i64, sec: f64) -> Result<Epoch<Utc>, TimeError> {
        if !sec.is_finite() {
            return Err(TimeError::NonFinite);
        }
        let mjd_day = 51_544_i64.checked_add(day).ok_or(TimeError::OutOfRange)?;
        let first_entry = self.entries.first().ok_or(TimeError::InvalidTable)?;
        let last_entry = self.entries.last().ok_or(TimeError::InvalidTable)?;
        if mjd_day < first_entry.mjd {
            return Err(TimeError::LeapSecondUnknown);
        }
        if !(MIN_DAY..=MAX_DAY).contains(&day) {
            return Err(TimeError::OutOfRange);
        }
        if sec < 0.0 {
            return Err(TimeError::OutOfRange);
        }
        if sec < 86_400.0 {
            return Ok(Epoch::from_normalized(
                day,
                if sec == 0.0 { 0.0 } else { sec },
            ));
        }
        if self.is_leap_day(day) {
            if sec < 86_401.0 {
                return Ok(Epoch::from_normalized(day, sec));
            }
            if sec == 86_401.0 {
                let next_day = day.checked_add(1).ok_or(TimeError::OutOfRange)?;
                if !(MIN_DAY..=MAX_DAY).contains(&next_day) {
                    return Err(TimeError::OutOfRange);
                }
                return Ok(Epoch::from_normalized(next_day, 0.0));
            }
            return Err(TimeError::OutOfRange);
        }
        if mjd_day < last_entry.mjd {
            Err(TimeError::NotLeapSecond)
        } else {
            Err(TimeError::LeapSecondUnknown)
        }
    }
}

impl Epoch<Utc> {
    /// Converts UTC to TAI using the supplied leap-second table.
    ///
    /// The 1960–1971 drift entries use the ERFA formula
    /// `TAI = delta0 + sec * (1 + rate / 86400)`.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::LeapSecondUnknown`] before 1960 or when the UTC
    /// day is not covered, and arithmetic range errors.
    pub fn to_tai(self, leap: &LeapTable<'_>) -> Result<Epoch<Tai>, TimeError> {
        let day = self.day();
        let sec = self.seconds_of_day();
        let delta0 = leap.tai_minus_utc(day, 0.0)?;
        let rate = leap.rate_per_day(day)?;
        let denominator = 1.0 + rate / SECONDS_PER_DAY;
        if !denominator.is_finite() || denominator <= 0.5 {
            return Err(TimeError::InvalidTable);
        }
        let tai_seconds = delta0 + sec * denominator;
        if !tai_seconds.is_finite() {
            return Err(TimeError::OutOfRange);
        }
        Epoch::<Tai>::new(day, tai_seconds)
    }

    /// Adds a physical SI duration to a UTC epoch.
    ///
    /// Conversion goes through TAI, so adding one second to
    /// `2016-12-31T23:59:59` yields `2016-12-31T23:59:60`.
    ///
    /// # Errors
    ///
    /// Propagates leap-table, range and duration errors.
    pub fn checked_add_utc(
        self,
        dt: crate::TimeDelta,
        leap: &LeapTable<'_>,
    ) -> Result<Self, TimeError> {
        let tai = self.to_tai(leap)?.checked_add(dt)?;
        tai.to_utc(leap)
    }

    /// Subtracts a physical SI duration from a UTC epoch.
    ///
    /// # Errors
    ///
    /// Propagates leap-table, range and duration errors.
    pub fn checked_sub_utc(
        self,
        dt: crate::TimeDelta,
        leap: &LeapTable<'_>,
    ) -> Result<Self, TimeError> {
        let tai = self.to_tai(leap)?.checked_sub(dt)?;
        tai.to_utc(leap)
    }

    /// Returns `self - earlier` in physical SI seconds.
    ///
    /// # Errors
    ///
    /// Propagates leap-table and range errors.
    pub fn difference_utc(
        self,
        earlier: Self,
        leap: &LeapTable<'_>,
    ) -> Result<crate::TimeDelta, TimeError> {
        self.to_tai(leap)?.difference(earlier.to_tai(leap)?)
    }
}

impl Epoch<Tai> {
    /// Converts TAI to UTC using the supplied leap-second table.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::LeapSecondUnknown`] when the corresponding UTC
    /// day is not covered by the table and [`TimeError::OutOfRange`] for
    /// unsupported ranges.
    pub fn to_utc(self, leap: &LeapTable<'_>) -> Result<Epoch<Utc>, TimeError> {
        let tai_day = self.day();
        let tai_sec = self.seconds_of_day();
        let mut utc_day = tai_day;
        for _ in 0..8 {
            let delta0 = leap.tai_minus_utc(utc_day, 0.0)?;
            let rate = leap.rate_per_day(utc_day)?;
            let denominator = 1.0 + rate / SECONDS_PER_DAY;
            if !denominator.is_finite() || denominator <= 0.5 {
                return Err(TimeError::InvalidTable);
            }
            let day_diff = tai_day.checked_sub(utc_day).ok_or(TimeError::OutOfRange)?;
            let rel_tai = day_diff as f64 * SECONDS_PER_DAY + tai_sec;
            if !rel_tai.is_finite() {
                return Err(TimeError::OutOfRange);
            }
            let u = (rel_tai - delta0) / denominator;
            if !u.is_finite() {
                return Err(TimeError::OutOfRange);
            }
            let day_len = leap.day_length(utc_day);
            if u < 0.0 {
                utc_day = utc_day.checked_sub(1).ok_or(TimeError::OutOfRange)?;
                continue;
            }
            if u >= day_len {
                utc_day = utc_day.checked_add(1).ok_or(TimeError::OutOfRange)?;
                continue;
            }
            if !(MIN_DAY..=MAX_DAY).contains(&utc_day) {
                return Err(TimeError::OutOfRange);
            }
            return Ok(Epoch::from_normalized(
                utc_day,
                if u == 0.0 { 0.0 } else { u },
            ));
        }
        Err(TimeError::OutOfRange)
    }
}

#[cfg(test)]
mod tests {
    use super::{LeapEntry, LeapTable, MAX_ABS_LEAP_OFFSET_SECONDS};

    #[test]
    fn builtin_iers_table_passes_validation() {
        assert_eq!(super::IERS_ENTRIES.len(), 42);
        let table = LeapTable::new(&super::IERS_ENTRIES, "IERS-Bulletin-C-2017")
            .expect("built-in IERS table must satisfy validation");
        assert_eq!(table.id(), "IERS-Bulletin-C-2017");
    }

    #[test]
    fn absurd_entries_are_rejected() {
        let valid = LeapEntry {
            mjd: 57_754,
            ref_mjd: 57_754,
            offset_at_ref: 37.0,
            rate_per_day: 0.0,
        };
        let mut bad = valid;
        bad.rate_per_day = -86_400.0;
        assert!(LeapTable::new(&[bad], "rate").is_err());
        let mut bad = valid;
        bad.offset_at_ref = 1.0e308;
        assert!(LeapTable::new(&[bad], "offset").is_err());
        let mut bad = valid;
        bad.rate_per_day = f64::INFINITY;
        assert!(LeapTable::new(&[bad], "inf").is_err());
        let mut bad = valid;
        bad.offset_at_ref = MAX_ABS_LEAP_OFFSET_SECONDS + 1.0;
        assert!(LeapTable::new(&[bad], "bound").is_err());
        // Negative leap second is unsupported and rejected explicitly.
        let next = LeapEntry {
            mjd: 58_849,
            ref_mjd: 58_849,
            offset_at_ref: 36.0,
            rate_per_day: 0.0,
        };
        assert!(LeapTable::new(&[valid, next], "negative").is_err());
    }
}
