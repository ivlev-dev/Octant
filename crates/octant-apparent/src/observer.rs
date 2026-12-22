//! Ground-based observer state.

use octant_frames::{GeodeticWgs84, ObserverGcrs, PnModel, observer_gcrs};
use octant_time::__math::{fmod, sqrt};
use octant_time::{
    D2PI, EarthOrientation, EopTable, Epoch, LeapTable, Tai, Tdb, TimeError, Tt, Ut1, Utc,
};

use crate::error::ObserverError;
use crate::state::{AU_M, BarycentricState, C_AU_PER_DAY, EarthSunState, SECONDS_PER_DAY};

/// Two-pi in radians.
const TAU: f64 = D2PI;

/// Largest accepted absolute geodetic latitude, radians.
const MAX_ABS_LAT_RAD: f64 = core::f64::consts::FRAC_PI_2;

/// Largest accepted absolute geodetic height, metres (matching
/// `octant-frames::geodetic_to_itrs`).
const MAX_ABS_HEIGHT_M: f64 = 1.0e9;

/// A ground-based observer on the WGS84 ellipsoid.
///
/// Longitude is east-positive and normalized into `[0, 2π)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    /// Validated WGS84 geodetic coordinates.
    pub geodetic: GeodeticWgs84,
}

impl Site {
    /// Creates a validated site from longitude, latitude and height.
    ///
    /// # Errors
    ///
    /// Returns [`ObserverError::InvalidSite`] for non-finite values,
    /// `|lat| > π/2`, or `|height| > 1e9 m`.
    pub fn new(lon_rad: f64, lat_rad: f64, height_m: f64) -> Result<Self, ObserverError> {
        Self::from_geodetic(GeodeticWgs84 {
            lon_rad,
            lat_rad,
            height_m,
        })
    }

    /// Creates a validated site from a WGS84 geodetic triple.
    ///
    /// Longitude is reduced modulo `2π` with the deterministic `fmod`.
    ///
    /// # Errors
    ///
    /// Returns [`ObserverError::InvalidSite`] for non-finite values,
    /// `|lat| > π/2`, or `|height| > 1e9 m`.
    pub fn from_geodetic(g: GeodeticWgs84) -> Result<Self, ObserverError> {
        if !(g.lon_rad.is_finite() && g.lat_rad.is_finite() && g.height_m.is_finite())
            || g.lat_rad.abs() > MAX_ABS_LAT_RAD
            || g.height_m.abs() > MAX_ABS_HEIGHT_M
        {
            return Err(ObserverError::InvalidSite);
        }
        let mut lon = fmod(g.lon_rad, TAU);
        if lon < 0.0 {
            lon += TAU;
        }
        if lon == 0.0 {
            lon = 0.0;
        }
        if !lon.is_finite() {
            return Err(ObserverError::InvalidSite);
        }
        Ok(Self {
            geodetic: GeodeticWgs84 {
                lon_rad: lon,
                lat_rad: g.lat_rad,
                height_m: g.height_m,
            },
        })
    }
}

/// Complete state of a ground-based observer at the observation epoch.
///
/// All fields are private and constructed together by
/// [`ObserverState::from_tai`] or [`ObserverState::from_utc`], so time
/// scales, Earth orientation and the topocentric barycentric state cannot
/// become inconsistent.
///
/// # MVP limits
///
/// `TDB - TT` uses the geocentric model from `octant-time`; the topocentric
/// Moyer/Murray term is not implemented (sub-microarcsecond effect for
/// direction work, documented in `docs/design/apparent-observer.md` §4.5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObserverState {
    tdb: Epoch<Tdb>,
    tt: Epoch<Tt>,
    tai: Epoch<Tai>,
    ut1: Epoch<Ut1>,
    site: Site,
    orientation: EarthOrientation,
    model: PnModel,
    earth: BarycentricState,
    sun: BarycentricState,
    geocentric: ObserverGcrs,
    observer_barycentric: BarycentricState,
    sun_to_observer_unit: [f64; 3],
    sun_distance_au: f64,
    velocity_over_c: [f64; 3],
    bm1: f64,
}

impl ObserverState {
    /// Builds the observer state from a TAI epoch and explicit tables.
    ///
    /// `earth_sun_at(tdb)` is an ephemeris adapter returning barycentric
    /// states of the Earth and Sun in AU and AU/day. Any error from it is
    /// reported as [`ObserverError::Ephemeris`].
    ///
    /// # Errors
    ///
    /// Returns [`ObserverError::MissingEop`] when the EOP table does not
    /// cover the epoch, [`ObserverError::Time`] for other time errors,
    /// [`ObserverError::Frame`] for frame transformations,
    /// [`ObserverError::Ephemeris`] for adapter failures, and
    /// [`ObserverError::InvalidState`]/[`ObserverError::NonFinite`] when
    /// derived vectors are non-finite or `|v| >= c`.
    pub fn from_tai<F>(
        site: Site,
        tai: Epoch<Tai>,
        leap: &LeapTable<'_>,
        eop: &EopTable<'_>,
        model: PnModel,
        mut earth_sun_at: F,
    ) -> Result<Self, ObserverError>
    where
        F: FnMut(Epoch<Tdb>) -> Result<EarthSunState, ObserverError>,
    {
        let tt = tai.to_tt();
        let tdb = tt.to_tdb();

        let eop_at = eop.at(tai, leap).map_err(|error| match error {
            TimeError::MissingEop => ObserverError::MissingEop,
            other => ObserverError::Time(other),
        })?;
        let ut1 = eop_at.ut1_at(tai);
        let orientation = eop_at.orientation();

        let geocentric = observer_gcrs(site.geodetic, tt, ut1, orientation, model)
            .map_err(ObserverError::Frame)?;

        let mut rel_pos_au = [0.0; 3];
        let mut rel_vel_au_day = [0.0; 3];
        let vel_factor = SECONDS_PER_DAY / AU_M;
        for i in 0..3 {
            rel_pos_au[i] = geocentric.position_m[i] / AU_M;
            rel_vel_au_day[i] = geocentric.velocity_m_per_s[i] * vel_factor;
            if !rel_pos_au[i].is_finite() || !rel_vel_au_day[i].is_finite() {
                return Err(ObserverError::NonFinite);
            }
        }

        let earth_sun = earth_sun_at(tdb).map_err(|_| ObserverError::Ephemeris)?;
        if !valid_state(&earth_sun.earth) || !valid_state(&earth_sun.sun) {
            return Err(ObserverError::InvalidState);
        }

        let mut observer_pos = [0.0; 3];
        let mut observer_vel = [0.0; 3];
        for i in 0..3 {
            observer_pos[i] = earth_sun.earth.position_au[i] + rel_pos_au[i];
            observer_vel[i] = earth_sun.earth.velocity_au_per_day[i] + rel_vel_au_day[i];
            if !observer_pos[i].is_finite() || !observer_vel[i].is_finite() {
                return Err(ObserverError::NonFinite);
            }
        }
        let observer_barycentric = BarycentricState::new(observer_pos, observer_vel)
            .map_err(|_| ObserverError::InvalidState)?;

        let mut sun_vec = [0.0; 3];
        let mut d2 = 0.0;
        for i in 0..3 {
            sun_vec[i] = observer_pos[i] - earth_sun.sun.position_au[i];
            d2 += sun_vec[i] * sun_vec[i];
        }
        let em = sqrt(d2);
        if !em.is_finite() {
            return Err(ObserverError::NonFinite);
        }
        if em <= 0.0 {
            return Err(ObserverError::InvalidState);
        }
        let mut sun_to_observer_unit = [0.0; 3];
        for i in 0..3 {
            sun_to_observer_unit[i] = sun_vec[i] / em;
            if !sun_to_observer_unit[i].is_finite() {
                return Err(ObserverError::NonFinite);
            }
        }

        let mut velocity_over_c = [0.0; 3];
        let mut v2 = 0.0;
        for i in 0..3 {
            velocity_over_c[i] = observer_vel[i] / C_AU_PER_DAY;
            if !velocity_over_c[i].is_finite() {
                return Err(ObserverError::NonFinite);
            }
            v2 += velocity_over_c[i] * velocity_over_c[i];
        }
        if !v2.is_finite() || v2 >= 1.0 {
            return Err(ObserverError::InvalidState);
        }
        let bm1 = sqrt(1.0 - v2);
        if !bm1.is_finite() || bm1 <= 0.0 {
            return Err(ObserverError::InvalidState);
        }

        Ok(Self {
            tdb,
            tt,
            tai,
            ut1,
            site,
            orientation,
            model,
            earth: earth_sun.earth,
            sun: earth_sun.sun,
            geocentric,
            observer_barycentric,
            sun_to_observer_unit,
            sun_distance_au: em,
            velocity_over_c,
            bm1,
        })
    }

    /// Builds the observer state from a UTC epoch.
    ///
    /// UTC is converted to TAI with `leap` and then passed to
    /// [`ObserverState::from_tai`]; EOP is still mandatory.
    ///
    /// # Errors
    ///
    /// Propagates [`ObserverError`] from the UTC conversion and
    /// [`ObserverState::from_tai`].
    pub fn from_utc<F>(
        site: Site,
        utc: Epoch<Utc>,
        leap: &LeapTable<'_>,
        eop: &EopTable<'_>,
        model: PnModel,
        earth_sun_at: F,
    ) -> Result<Self, ObserverError>
    where
        F: FnMut(Epoch<Tdb>) -> Result<EarthSunState, ObserverError>,
    {
        let tai = utc.to_tai(leap).map_err(ObserverError::Time)?;
        Self::from_tai(site, tai, leap, eop, model, earth_sun_at)
    }

    /// TDB epoch.
    #[must_use]
    pub const fn tdb(&self) -> Epoch<Tdb> {
        self.tdb
    }

    /// TT epoch.
    #[must_use]
    pub const fn tt(&self) -> Epoch<Tt> {
        self.tt
    }

    /// TAI epoch.
    #[must_use]
    pub const fn tai(&self) -> Epoch<Tai> {
        self.tai
    }

    /// UT1 epoch from the EOP table.
    #[must_use]
    pub const fn ut1(&self) -> Epoch<Ut1> {
        self.ut1
    }

    /// Observer's geodetic site.
    #[must_use]
    pub const fn site(&self) -> Site {
        self.site
    }

    /// Earth orientation parameters at the observation epoch.
    #[must_use]
    pub const fn orientation(&self) -> EarthOrientation {
        self.orientation
    }

    /// Precession-nutation model used for frame rotations.
    #[must_use]
    pub const fn model(&self) -> PnModel {
        self.model
    }

    /// SSB → geocentre barycentric state at the observation epoch.
    #[must_use]
    pub const fn earth(&self) -> BarycentricState {
        self.earth
    }

    /// SSB → Sun barycentric state at the observation epoch.
    #[must_use]
    pub const fn sun(&self) -> BarycentricState {
        self.sun
    }

    /// Geocentric GCRS position and velocity of the observer.
    #[must_use]
    pub const fn geocentric(&self) -> ObserverGcrs {
        self.geocentric
    }

    /// SSB → observer barycentric state.
    #[must_use]
    pub const fn observer_barycentric(&self) -> BarycentricState {
        self.observer_barycentric
    }

    /// Unit vector from the Sun to the observer.
    #[must_use]
    pub const fn sun_to_observer_unit(&self) -> [f64; 3] {
        self.sun_to_observer_unit
    }

    /// Sun–observer distance in AU.
    #[must_use]
    pub const fn sun_distance_au(&self) -> f64 {
        self.sun_distance_au
    }

    /// Observer barycentric velocity divided by the speed of light.
    #[must_use]
    pub const fn velocity_over_c(&self) -> [f64; 3] {
        self.velocity_over_c
    }

    /// `sqrt(1 - |v|^2)` for the observer's barycentric velocity.
    #[must_use]
    pub const fn bm1(&self) -> f64 {
        self.bm1
    }
}

fn valid_state(state: &BarycentricState) -> bool {
    state
        .position_au
        .iter()
        .chain(state.velocity_au_per_day.iter())
        .all(|value| value.is_finite())
}
