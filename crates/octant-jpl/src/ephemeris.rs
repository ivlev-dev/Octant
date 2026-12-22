//! JPL DE facade over `octant-spk`.

use octant_core::{Cartesian, JulianDate, State, Tdb};
use octant_data::{Container, DataError, DataStore, Verify};

use octant_spk::{
    Center, Ephemeris as SpkEphemeris, Query, QueryEt, SegmentInfo, Segments, Target,
};

use crate::body::Body;
use crate::error::EvalError;

/// `theory_id` of JPL DE containers.
pub const THEORY_ID: u16 = 12;
/// `term_schema` of universal v6 containers.
pub const TERM_SCHEMA: u16 = octant_data::TERM_SCHEMA_V6;
/// Container format version accepted by this crate.
pub const FORMAT_VERSION: u16 = octant_data::FORMAT_VERSION_V6;
/// Default file name inside `OCTANT_DATA_DIR`.
pub const FILE_NAME: &str = "jpl_de.octant";
/// Environment variable selecting an explicit container inside
/// `OCTANT_DATA_DIR`.
pub const FILE_ENV: &str = "OCTANT_JPL_FILE";
/// Reference frame of all states: ICRF/J2000 mean equator and equinox.
pub const FRAME: octant_core::Frame = octant_core::Frame::IcrfEquatorialJ2000;

/// A validated, borrowed JPL DE container (numeric v6 through `octant-spk`).
#[derive(Debug)]
pub struct Ephemeris<'a> {
    inner: SpkEphemeris<'a>,
    planet_centred: u16,
}

impl<'a> Ephemeris<'a> {
    /// Parses and validates a container, verifying the payload SHA-256.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError`] for container/frame/checksum errors.
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, EvalError> {
        Ok(Self::from_spk_inner(SpkEphemeris::from_bytes(bytes)?))
    }

    /// Parses and validates a container with an explicit [`Verify`] mode.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::from_bytes`].
    pub fn from_bytes_with_verify(bytes: &'a [u8], verify: Verify) -> Result<Self, EvalError> {
        Ok(Self::from_spk_inner(SpkEphemeris::from_bytes_with_verify(
            bytes, verify,
        )?))
    }

    /// Parses a container from any [`DataStore`], verifying the payload.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::from_bytes`].
    pub fn from_store<S>(store: &'a S) -> Result<Self, EvalError>
    where
        S: DataStore + ?Sized,
    {
        Ok(Self::from_spk_inner(SpkEphemeris::from_store(store)?))
    }

    /// Parses a container from a [`DataStore`] with an explicit mode.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::from_bytes`].
    pub fn from_store_with_verify<S>(store: &'a S, verify: Verify) -> Result<Self, EvalError>
    where
        S: DataStore + ?Sized,
    {
        Ok(Self::from_spk_inner(SpkEphemeris::from_store_with_verify(
            store, verify,
        )?))
    }

    #[cfg(feature = "std")]
    pub(crate) fn from_spk(inner: SpkEphemeris<'a>) -> Self {
        Self::from_spk_inner(inner)
    }

    fn from_spk_inner(inner: SpkEphemeris<'a>) -> Self {
        let mut planet_centred = 0_u16;
        for segment in inner.segments() {
            let bit = match (segment.target, segment.center) {
                (199, 1) => 1,
                (299, 2) => 2,
                (499, 4) => 4,
                (599, 5) => 8,
                (699, 6) => 16,
                (799, 7) => 32,
                (899, 8) => 64,
                (999, 9) => 128,
                _ => 0,
            };
            planet_centred |= bit;
        }
        Self {
            inner,
            planet_centred,
        }
    }

    fn has_planet_centred(&self, bit: u16) -> bool {
        self.planet_centred & bit != 0
    }

    /// Returns the generic validated container view.
    #[must_use]
    pub const fn container(&self) -> &Container<'a> {
        self.inner.container()
    }

    /// Returns the underlying generic SPK reader.
    #[must_use]
    pub const fn spk(&self) -> &SpkEphemeris<'a> {
        &self.inner
    }

    /// Returns whether the payload SHA-256 has been verified for this handle.
    #[must_use]
    pub fn payload_verified(&self) -> bool {
        self.inner.payload_verified()
    }

    /// Verifies the payload SHA-256 and caches the result on success.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::ChecksumMismatch`] on a mismatch.
    pub fn verify_payload(&self) -> Result<(), DataError> {
        self.inner.verify_payload()
    }

    /// Iterates over numerical banks.
    #[must_use]
    pub fn segments(&self) -> Segments<'a> {
        self.inner.segments()
    }

    /// Number of numerical banks.
    #[must_use]
    pub fn segment_count(&self) -> usize {
        self.inner.segment_count()
    }

    /// Returns the overall coverage hull of all banks.
    #[must_use]
    pub fn validity(&self) -> Option<(f64, f64)> {
        self.inner.validity()
    }

    fn has_segment(&self, target: i32, center: i32) -> bool {
        self.inner
            .segments()
            .any(|segment: SegmentInfo| segment.target == target && segment.center == center)
    }

    fn resolve_target(&self, body: Body) -> Target {
        match body {
            Body::Mercury => {
                if self.has_planet_centred(1) {
                    Target(199)
                } else {
                    Target(1)
                }
            }
            Body::Venus => {
                if self.has_planet_centred(2) {
                    Target(299)
                } else {
                    Target(2)
                }
            }
            Body::Earth => Target(399),
            Body::Moon => Target(301),
            Body::Mars => {
                if self.has_planet_centred(4) {
                    Target(499)
                } else {
                    Target(4)
                }
            }
            Body::Jupiter => {
                if self.has_planet_centred(8) {
                    Target(599)
                } else {
                    Target(5)
                }
            }
            Body::Saturn => {
                if self.has_planet_centred(16) {
                    Target(699)
                } else {
                    Target(6)
                }
            }
            Body::Uranus => {
                if self.has_planet_centred(32) {
                    Target(799)
                } else {
                    Target(7)
                }
            }
            Body::Neptune => {
                if self.has_planet_centred(64) {
                    Target(899)
                } else {
                    Target(8)
                }
            }
            Body::Pluto => {
                if self.has_planet_centred(128) {
                    Target(999)
                } else {
                    Target(9)
                }
            }
            Body::Sun => Target(10),
            Body::Emb => Target(3),
            Body::MercuryBarycenter => Target(1),
            Body::VenusBarycenter => Target(2),
            Body::MarsBarycenter => Target(4),
            Body::JupiterBarycenter => Target(5),
            Body::SaturnBarycenter => Target(6),
            Body::UranusBarycenter => Target(7),
            Body::NeptuneBarycenter => Target(8),
            Body::PlutoBarycenter => Target(9),
        }
    }

    fn segment_coverage(&self, target: i32, center: i32) -> Option<(f64, f64)> {
        self.inner.coverage(Target(target), Center(center))
    }

    fn intersect_pair(&self, left: (i32, i32), right: (i32, i32)) -> Option<(f64, f64)> {
        let (ls, le) = self.segment_coverage(left.0, left.1)?;
        let (rs, re) = self.segment_coverage(right.0, right.1)?;
        let start = ls.max(rs);
        let end = le.min(re);
        (start <= end).then_some((start, end))
    }

    fn planet_coverage(
        &self,
        planet: i32,
        planet_center: i32,
        barycenter: i32,
    ) -> Option<(f64, f64)> {
        if self.has_segment(planet, planet_center) {
            self.intersect_pair((barycenter, 0), (planet, planet_center))
        } else {
            self.segment_coverage(barycenter, 0)
        }
    }

    /// Returns the coverage of the barycentric (SSB-relative) state of `body`.
    #[must_use]
    pub fn coverage(&self, body: Body) -> Option<(f64, f64)> {
        match body {
            Body::Sun => self.segment_coverage(10, 0),
            Body::Emb => self.segment_coverage(3, 0),
            Body::MercuryBarycenter => self.segment_coverage(1, 0),
            Body::VenusBarycenter => self.segment_coverage(2, 0),
            Body::MarsBarycenter => self.segment_coverage(4, 0),
            Body::JupiterBarycenter => self.segment_coverage(5, 0),
            Body::SaturnBarycenter => self.segment_coverage(6, 0),
            Body::UranusBarycenter => self.segment_coverage(7, 0),
            Body::NeptuneBarycenter => self.segment_coverage(8, 0),
            Body::PlutoBarycenter => self.segment_coverage(9, 0),
            Body::Earth => self.intersect_pair((3, 0), (399, 3)),
            Body::Moon => self.intersect_pair((3, 0), (301, 3)),
            Body::Mercury => self.planet_coverage(199, 1, 1),
            Body::Venus => self.planet_coverage(299, 2, 2),
            Body::Mars => self.planet_coverage(499, 4, 4),
            Body::Jupiter => self.planet_coverage(599, 5, 5),
            Body::Saturn => self.planet_coverage(699, 6, 6),
            Body::Uranus => self.planet_coverage(799, 7, 7),
            Body::Neptune => self.planet_coverage(899, 8, 8),
            Body::Pluto => self.planet_coverage(999, 9, 9),
        }
    }

    fn state_scope_et(
        &self,
        body: Body,
        center: Target,
        et: f64,
        km: bool,
    ) -> Result<State<Cartesian>, EvalError> {
        let target = self.resolve_target(body);
        let zero_self = (body == Body::Sun && center == Target(10))
            || (body == Body::Earth && center == Target(399));
        let result = if zero_self {
            Ok(State::new(
                Cartesian::new(0.0, 0.0, 0.0),
                Cartesian::new(0.0, 0.0, 0.0),
            ))
        } else if km {
            self.inner.state_km_et(target, Center(center.0), et)
        } else {
            self.inner.state_au_et(target, Center(center.0), et)
        };
        result.map_err(|error| EvalError::from_spk(error, body.id()))
    }

    fn state_scope(
        &self,
        body: Body,
        center: Target,
        time: JulianDate<Tdb>,
        km: bool,
    ) -> Result<State<Cartesian>, EvalError> {
        let target = self.resolve_target(body);
        let zero_self = (body == Body::Sun && center == Target(10))
            || (body == Body::Earth && center == Target(399));
        let result = if zero_self {
            Ok(State::new(
                Cartesian::new(0.0, 0.0, 0.0),
                Cartesian::new(0.0, 0.0, 0.0),
            ))
        } else if km {
            self.inner.state_km(target, Center(center.0), time)
        } else {
            self.inner.state_au(target, Center(center.0), time)
        };
        result.map_err(|error| EvalError::from_spk(error, body.id()))
    }

    fn batch_scope(
        &self,
        body: Body,
        center: Target,
        dates: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
        km: bool,
    ) -> Result<(), EvalError> {
        if out.len() != dates.len() {
            return Err(EvalError::LengthMismatch {
                expected: dates.len(),
                found: out.len(),
            });
        }
        let target = self.resolve_target(body);
        let zero_self = (body == Body::Sun && center == Target(10))
            || (body == Body::Earth && center == Target(399));
        let result = if zero_self {
            if dates.iter().any(|date| !date.to_jd().is_finite()) {
                Err(octant_spk::EvalError::NonFiniteTime)
            } else {
                for slot in out.iter_mut() {
                    *slot =
                        State::new(Cartesian::new(0.0, 0.0, 0.0), Cartesian::new(0.0, 0.0, 0.0));
                }
                Ok(())
            }
        } else if km {
            self.inner
                .state_km_batch(target, Center(center.0), dates, out)
        } else {
            self.inner.state_batch(target, Center(center.0), dates, out)
        };
        result.map_err(|error| EvalError::from_spk(error, body.id()))
    }

    /// Evaluates the barycentric (SSB-relative) geometric state of `body` in
    /// AU and AU/day in the ICRF/J2000 equatorial frame.
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn state(&self, body: Body, time: JulianDate<Tdb>) -> Result<State<Cartesian>, EvalError> {
        self.state_scope(body, Target(0), time, false)
    }

    /// Like [`Ephemeris::state`] with TDB seconds past J2000 directly.
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn state_et(&self, body: Body, et_seconds: f64) -> Result<State<Cartesian>, EvalError> {
        self.state_scope_et(body, Target(0), et_seconds, false)
    }

    /// Like [`Ephemeris::state`] but returns km and km/s.
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn state_km(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_scope(body, Target(0), time, true)
    }

    /// Like [`Ephemeris::state_et`] but returns km and km/s.
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn state_km_et(&self, body: Body, et_seconds: f64) -> Result<State<Cartesian>, EvalError> {
        self.state_scope_et(body, Target(0), et_seconds, true)
    }

    /// Evaluates the heliocentric state `body - Sun` in AU and AU/day.
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn state_helio(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_scope(body, Target(10), time, false)
    }

    /// Like [`Ephemeris::state_helio`] with `et`.
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn state_helio_et(
        &self,
        body: Body,
        et_seconds: f64,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_scope_et(body, Target(10), et_seconds, false)
    }

    /// Like [`Ephemeris::state_helio`] but returns km and km/s.
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn state_helio_km(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_scope(body, Target(10), time, true)
    }

    /// Like [`Ephemeris::state_helio_et`] but returns km and km/s.
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn state_helio_km_et(
        &self,
        body: Body,
        et_seconds: f64,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_scope_et(body, Target(10), et_seconds, true)
    }

    /// Evaluates the geocentric state `body - Earth` in AU and AU/day.
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn state_geo(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_scope(body, Target(399), time, false)
    }

    /// Like [`Ephemeris::state_geo`] with `et`.
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn state_geo_et(&self, body: Body, et_seconds: f64) -> Result<State<Cartesian>, EvalError> {
        self.state_scope_et(body, Target(399), et_seconds, false)
    }

    /// Like [`Ephemeris::state_geo`] but returns km and km/s.
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn state_geo_km(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_scope(body, Target(399), time, true)
    }

    /// Like [`Ephemeris::state_geo_et`] but returns km and km/s.
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn state_geo_km_et(
        &self,
        body: Body,
        et_seconds: f64,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_scope_et(body, Target(399), et_seconds, true)
    }

    /// Evaluates the barycentric state (AU, AU/day) for each date into `out`.
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn state_batch(
        &self,
        body: Body,
        dates: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.batch_scope(body, Target(0), dates, out, false)
    }

    /// Alias of [`Ephemeris::state_batch`].
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn states_into(
        &self,
        body: Body,
        dates: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.state_batch(body, dates, out)
    }

    /// Evaluates the heliocentric state for each date into `out` (AU, AU/day).
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn state_helio_batch(
        &self,
        body: Body,
        dates: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.batch_scope(body, Target(10), dates, out, false)
    }

    /// Evaluates the geocentric state for each date into `out` (AU, AU/day).
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn state_geo_batch(
        &self,
        body: Body,
        dates: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.batch_scope(body, Target(399), dates, out, false)
    }

    /// Evaluates many `Query` values (AU, AU/day) via the generic reader.
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn states_many(
        &self,
        queries: &[Query],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.inner
            .states_many(queries, out)
            .map_err(|error| EvalError::from_spk(error, 0))
    }

    /// Evaluates many `QueryEt` values (AU, AU/day) via the generic reader.
    ///
    /// # Errors
    ///
    /// See [`EvalError`].
    pub fn states_many_et(
        &self,
        queries: &[QueryEt],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.inner
            .states_many_et(queries, out)
            .map_err(|error| EvalError::from_spk(error, 0))
    }
}
