//! Star catalog positions, proper motions and epochs.
//!
//! The crate contains only the catalog data type [`Star`] and the epoch
//! helper [`CatalogEpoch`]. Catalog file parsing, container layouts and
//! resolvers are deliberately outside the MVP; see
//! `docs/design/apparent-observer.md` §6.

use octant_time::__math::fmod;
use octant_time::{Epoch, Tdb};

use crate::error::StarError;

/// Days per Julian year.
pub const DAYS_PER_JULIAN_YEAR: f64 = 365.25;

/// Julian year of J2000.0.
pub const J2000_JULIAN_YEAR: f64 = 2000.0;

/// Two-pi in radians.
const TAU: f64 = core::f64::consts::TAU;

/// Maximum accepted absolute declination, in radians.
const MAX_ABS_DEC_RAD: f64 = core::f64::consts::FRAC_PI_2;

/// Conservative bound for each proper-motion component, radians per year.
const MAX_ABS_PM_RAD_PER_YEAR: f64 = 1.0e-3;

/// Conservative bound for parallax, arcseconds.
const MAX_ABS_PARALLAX_ARCSEC: f64 = 1.0e4;

/// Conservative bound for radial velocity, kilometres per second.
const MAX_ABS_RV_KM_PER_S: f64 = 1.0e5;

/// Common catalog epochs expressed as Julian years in TDB.
///
/// The wrapper stores a Julian year (`J2000 = 2000.0`, one year = 365.25
/// days) and converts explicitly to and from a two-part [`Epoch<Tdb>`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatalogEpoch {
    julian_year: f64,
}

impl CatalogEpoch {
    /// Hipparcos-2 reference epoch, J1991.25.
    pub const J1991_25: Self = Self {
        julian_year: 1991.25,
    };

    /// J2000.0.
    pub const J2000: Self = Self {
        julian_year: 2000.0,
    };

    /// Gaia DR2/DR3 reference epoch, J2016.0.
    pub const J2016: Self = Self {
        julian_year: 2016.0,
    };

    /// Creates a catalog epoch from a finite Julian year in TDB.
    ///
    /// # Errors
    ///
    /// Returns [`StarError::NonFinite`] for `NaN`/infinities and
    /// [`StarError::OutOfRange`] when the corresponding TDB epoch lies
    /// outside the range supported by `octant-time`.
    pub fn from_julian_year(year: f64) -> Result<Self, StarError> {
        let epoch = epoch_from_julian_year(year)?;
        let _ = epoch;
        Ok(Self { julian_year: year })
    }

    /// Returns the stored Julian year.
    #[must_use]
    pub const fn julian_year(self) -> f64 {
        self.julian_year
    }

    /// Converts this catalog epoch to a two-part TDB epoch.
    ///
    /// # Errors
    ///
    /// Returns [`StarError::OutOfRange`] if the epoch does not fit the
    /// supported range (normally impossible for a value built by
    /// [`CatalogEpoch::from_julian_year`]).
    pub fn to_epoch_tdb(self) -> Result<Epoch<Tdb>, StarError> {
        epoch_from_julian_year(self.julian_year)
    }

    /// Converts a TDB epoch to its Julian year.
    ///
    /// # Errors
    ///
    /// Returns [`StarError::OutOfRange`] if the epoch days cannot be
    /// represented as a finite Julian year.
    pub fn from_epoch_tdb(epoch: Epoch<Tdb>) -> Result<Self, StarError> {
        let year = julian_year_from_epoch(epoch)?;
        if !year.is_finite() {
            return Err(StarError::NonFinite);
        }
        Ok(Self { julian_year: year })
    }
}

/// Converts a Julian year in TDB to a two-part epoch.
///
/// J2000.0 is JD 2451545.0 TDB and a Julian year is 365.25 days.
///
/// # Errors
///
/// Returns [`StarError::NonFinite`] for non-finite input and
/// [`StarError::OutOfRange`] if the resulting epoch is outside the supported
/// calendar range.
pub fn epoch_from_julian_year(year: f64) -> Result<Epoch<Tdb>, StarError> {
    if !year.is_finite() {
        return Err(StarError::NonFinite);
    }
    let offset_days = (year - J2000_JULIAN_YEAR) * DAYS_PER_JULIAN_YEAR;
    if !offset_days.is_finite() {
        return Err(StarError::OutOfRange);
    }
    Epoch::<Tdb>::from_jd_parts(2_451_545.0, offset_days).map_err(|_| StarError::OutOfRange)
}

fn julian_year_from_epoch(epoch: Epoch<Tdb>) -> Result<f64, StarError> {
    let j2000 = Epoch::<Tdb>::J2000;
    let day_diff = epoch
        .day()
        .checked_sub(j2000.day())
        .ok_or(StarError::OutOfRange)? as f64;
    let days = day_diff + (epoch.seconds_of_day() - j2000.seconds_of_day()) / 86_400.0;
    if !days.is_finite() {
        return Err(StarError::NonFinite);
    }
    Ok(J2000_JULIAN_YEAR + days / DAYS_PER_JULIAN_YEAR)
}

/// A star in the ICRS/BCRS at catalog epoch `ref_epoch` (TDB).
///
/// All angles are radians; proper motions are radians per Julian year; the
/// RA proper motion is the true-angle component
/// `μ_α* = cos(dec) · dα/dt`, not the coordinate rate `dα/dt`; parallax is
/// in arcseconds and radial velocity in kilometres per second (positive
/// receding). The fields are private so every constructed value satisfies
/// the documented domain.
///
/// # Example
///
/// ```
/// use octant_stars::Star;
///
/// let star = Star::from_julian_year_tdb(
///     1.234, 0.789, 1.0e-5, -2.0e-5, 0.01, 10.0, 2000.0,
/// )
/// .expect("valid star");
/// assert!((star.ra_rad() - 1.234).abs() == 0.0);
/// assert_eq!(star.reference_epoch().scale_name(), "TDB");
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Star {
    ra_rad: f64,
    dec_rad: f64,
    pm_ra_cosdec_rad_per_year: f64,
    pm_dec_rad_per_year: f64,
    parallax_arcsec: f64,
    radial_velocity_km_per_s: f64,
    ref_epoch: Epoch<Tdb>,
}

impl Star {
    /// Constructs a validated star entry.
    ///
    /// Right ascension is normalized with `fmod` into `[0, 2π)`. All fields
    /// must be finite; `|dec| <= π/2`; conservative numerical safety bounds
    /// are `|pm| <= 1e-3 rad/yr`, `|parallax| <= 1e4 arcsec` and
    /// `|rv| <= 1e5 km/s`. Non-positive parallax is accepted because the
    /// propagation layer applies the documented parallax-override policy.
    ///
    /// # Errors
    ///
    /// Returns [`StarError::NonFinite`] for non-finite values,
    /// [`StarError::InvalidField`] when `|dec| > π/2`, and
    /// [`StarError::OutOfRange`] when a proper motion, parallax or radial
    /// velocity exceeds the conservative bounds.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        ra_rad: f64,
        dec_rad: f64,
        pm_ra_cosdec_rad_per_year: f64,
        pm_dec_rad_per_year: f64,
        parallax_arcsec: f64,
        radial_velocity_km_per_s: f64,
        ref_epoch: Epoch<Tdb>,
    ) -> Result<Self, StarError> {
        if !(ra_rad.is_finite()
            && dec_rad.is_finite()
            && pm_ra_cosdec_rad_per_year.is_finite()
            && pm_dec_rad_per_year.is_finite()
            && parallax_arcsec.is_finite()
            && radial_velocity_km_per_s.is_finite())
        {
            return Err(StarError::NonFinite);
        }
        if dec_rad.abs() > MAX_ABS_DEC_RAD {
            return Err(StarError::InvalidField);
        }
        if pm_ra_cosdec_rad_per_year.abs() > MAX_ABS_PM_RAD_PER_YEAR
            || pm_dec_rad_per_year.abs() > MAX_ABS_PM_RAD_PER_YEAR
            || parallax_arcsec.abs() > MAX_ABS_PARALLAX_ARCSEC
            || radial_velocity_km_per_s.abs() > MAX_ABS_RV_KM_PER_S
        {
            return Err(StarError::OutOfRange);
        }
        let ra = normalize_ra(ra_rad);
        if !ra.is_finite() {
            return Err(StarError::NonFinite);
        }
        Ok(Self {
            ra_rad: ra,
            dec_rad,
            pm_ra_cosdec_rad_per_year,
            pm_dec_rad_per_year,
            parallax_arcsec,
            radial_velocity_km_per_s,
            ref_epoch,
        })
    }

    /// Converts a Julian year in TDB (for example `1991.25`) to
    /// [`Epoch<Tdb>`].
    ///
    /// J2000 is JD 2451545.0 TDB and one year is 365.25 days.
    ///
    /// # Errors
    ///
    /// Returns [`StarError::NonFinite`] for non-finite input and
    /// [`StarError::OutOfRange`] if the epoch is outside the supported range.
    pub fn epoch_from_julian_year_tdb(year: f64) -> Result<Epoch<Tdb>, StarError> {
        epoch_from_julian_year(year)
    }

    /// Constructs a validated star from a Julian year in TDB.
    ///
    /// # Errors
    ///
    /// Propagates [`StarError`] from epoch conversion and [`Star::new`].
    #[allow(clippy::too_many_arguments)]
    pub fn from_julian_year_tdb(
        ra_rad: f64,
        dec_rad: f64,
        pm_ra_cosdec_rad_per_year: f64,
        pm_dec_rad_per_year: f64,
        parallax_arcsec: f64,
        radial_velocity_km_per_s: f64,
        year: f64,
    ) -> Result<Self, StarError> {
        let ref_epoch = Self::epoch_from_julian_year_tdb(year)?;
        Self::new(
            ra_rad,
            dec_rad,
            pm_ra_cosdec_rad_per_year,
            pm_dec_rad_per_year,
            parallax_arcsec,
            radial_velocity_km_per_s,
            ref_epoch,
        )
    }

    /// Right ascension in radians, normalized to `[0, 2π)`.
    #[must_use]
    pub const fn ra_rad(&self) -> f64 {
        self.ra_rad
    }

    /// Declination in radians.
    #[must_use]
    pub const fn dec_rad(&self) -> f64 {
        self.dec_rad
    }

    /// True-angle RA proper motion `μ_α* = cos(dec) · dα/dt`, radians per
    /// Julian year.
    #[must_use]
    pub const fn pm_ra_cosdec_rad_per_year(&self) -> f64 {
        self.pm_ra_cosdec_rad_per_year
    }

    /// Declination proper motion, radians per Julian year.
    #[must_use]
    pub const fn pm_dec_rad_per_year(&self) -> f64 {
        self.pm_dec_rad_per_year
    }

    /// Annual parallax in arcseconds.
    #[must_use]
    pub const fn parallax_arcsec(&self) -> f64 {
        self.parallax_arcsec
    }

    /// Radial velocity in kilometres per second, positive receding.
    #[must_use]
    pub const fn radial_velocity_km_per_s(&self) -> f64 {
        self.radial_velocity_km_per_s
    }

    /// Catalog reference epoch in TDB.
    #[must_use]
    pub const fn reference_epoch(&self) -> Epoch<Tdb> {
        self.ref_epoch
    }

    /// Returns the catalog reference epoch as a Julian year.
    #[must_use]
    pub fn reference_julian_year(&self) -> f64 {
        let days =
            self.ref_epoch.day() as f64 + (self.ref_epoch.seconds_of_day() - 43_200.0) / 86_400.0;
        J2000_JULIAN_YEAR + days / DAYS_PER_JULIAN_YEAR
    }
}

fn normalize_ra(ra: f64) -> f64 {
    let mut value = fmod(ra, TAU);
    if value < 0.0 {
        value += TAU;
    }
    if value == 0.0 { 0.0 } else { value }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use octant_time::Tdb;

    #[test]
    fn normalizes_ra_and_epoch() {
        let epoch = Star::epoch_from_julian_year_tdb(2000.0).expect("J2000");
        assert_eq!(epoch, Epoch::<Tdb>::J2000);
        assert_eq!(
            CatalogEpoch::J2000.to_epoch_tdb().expect("valid"),
            Epoch::<Tdb>::J2000
        );
        let star = Star::new(
            -core::f64::consts::FRAC_PI_2,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            epoch,
        )
        .expect("valid");
        assert!((star.ra_rad() - 1.5 * core::f64::consts::PI).abs() < 1e-15);
        let catalog_epoch = CatalogEpoch::from_epoch_tdb(epoch).expect("year");
        assert!((catalog_epoch.julian_year() - 2000.0).abs() < 1e-12);
    }

    #[test]
    fn rejects_bad_fields() {
        let epoch = Epoch::<Tdb>::J2000;
        assert_eq!(
            Star::new(f64::NAN, 0.0, 0.0, 0.0, 0.0, 0.0, epoch),
            Err(StarError::NonFinite)
        );
        assert_eq!(
            Star::new(0.0, 2.0, 0.0, 0.0, 0.0, 0.0, epoch),
            Err(StarError::InvalidField)
        );
        assert_eq!(
            Star::new(0.0, 0.0, 1.0, 0.0, 0.0, 0.0, epoch),
            Err(StarError::OutOfRange)
        );
    }
}
