//! Schema-7 JPL DE ephemeris reader and evaluator.

use octant_core::{AU_KM, Cartesian, JD_J2000, JulianDate, State, Tdb};
use octant_data::ids::{BankMode, CoordinateSystem, SeriesKind, TimeScale, TimeUnit, Units};
use octant_data::{
    ChebyshevBank, ChebyshevRecord, Container, DataError, DataStore, F64Array, Section, Verify,
};

use crate::body::Body;
use crate::error::EvalError;

/// `theory_id` of schema-7 JPL DE containers.
pub const THEORY_ID: u16 = 12;
/// `term_schema` of Chebyshev banks.
pub const TERM_SCHEMA: u16 = 7;
/// Container format version accepted by this crate.
pub const FORMAT_VERSION: u16 = 3;
/// Default file name inside `OCTANT_DATA_DIR`.
pub const FILE_NAME: &str = "jpl_de.octant";
/// Environment variable selecting an explicit container inside
/// `OCTANT_DATA_DIR`.
pub const FILE_ENV: &str = "OCTANT_JPL_FILE";
/// Reference frame of all states: ICRF/J2000 mean equator and equinox.
pub const FRAME: octant_core::Frame = octant_core::Frame::IcrfEquatorialJ2000;

const SECONDS_PER_DAY: f64 = 86_400.0;

fn jd_to_et(jd: f64) -> f64 {
    (jd - JD_J2000) * SECONDS_PER_DAY
}

fn et_to_jd(seconds: f64) -> f64 {
    JD_J2000 + seconds / SECONDS_PER_DAY
}

/// Maps a NAIF target identifier to the canonical Octant body identifier.
fn body_id_for_target(target: i32) -> Option<u16> {
    match target {
        1 | 199 => Some(1),
        2 | 299 => Some(2),
        399 => Some(3),
        4 | 499 => Some(4),
        5 | 599 => Some(5),
        6 | 699 => Some(6),
        7 | 799 => Some(7),
        8 | 899 => Some(8),
        3 => Some(9),
        10 => Some(10),
        9 | 999 => Some(11),
        301 => Some(12),
        _ => None,
    }
}

/// A validated, borrowed JPL DE container.
///
/// `Ephemeris` borrows the container bytes (a byte slice, a store or a memory
/// map) and evaluates Chebyshev polynomials zero-copy without allocating.
/// Construction checks that the container is `format_version = 3`,
/// `theory_id = 12`, `term_schema = 7`, frame `5` (ICRF/J2000 equatorial),
/// XYZ, `units = 3` (km), `time_scale = 1` (TDB), kind `4` (Chebyshev), bank
/// mode `4`, time unit `3` (TDB seconds past J2000), that every section's
/// `body_id` agrees with its bank's NAIF target/center and that no
/// `(target, center)` pair is stored twice.
#[derive(Clone, Copy, Debug)]
pub struct Ephemeris<'a> {
    container: Container<'a>,
}

/// Coverage and identity of one Chebyshev bank (one `(target, center)` pair).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentInfo {
    /// Canonical Octant body identifier from the section record.
    pub body_id: u16,
    /// Section series identifier.
    pub series_id: u16,
    /// NAIF target identifier.
    pub target: i32,
    /// NAIF centre identifier.
    pub center: i32,
    /// Number of Chebyshev records in the bank.
    pub records: usize,
    /// First covered Julian date (TDB).
    pub start_jd: f64,
    /// Last covered Julian date (TDB).
    pub end_jd: f64,
}

/// Iterator over the schema-7 banks of an [`Ephemeris`].
#[derive(Clone, Copy, Debug)]
pub struct Segments<'a> {
    sections: octant_data::Sections<'a>,
}

impl<'a> Iterator for Segments<'a> {
    type Item = SegmentInfo;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let section = self.sections.next()?;
            if section.term_schema != TERM_SCHEMA {
                continue;
            }
            let bank = section.chebyshev_bank().ok()?;
            let first = bank.record(0)?;
            let last = bank.record(bank.len().checked_sub(1)?)?;
            return Some(SegmentInfo {
                body_id: section.body_id,
                series_id: section.series_id,
                target: bank.target(),
                center: bank.center(),
                records: bank.len(),
                start_jd: et_to_jd(first.start_seconds()),
                end_jd: et_to_jd(last.end_seconds()),
            });
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct RawState {
    position: [f64; 3],
    velocity: [f64; 3],
}

impl RawState {
    const ZERO: Self = Self {
        position: [0.0; 3],
        velocity: [0.0; 3],
    };

    fn add(self, other: Self) -> Self {
        Self {
            position: [
                self.position[0] + other.position[0],
                self.position[1] + other.position[1],
                self.position[2] + other.position[2],
            ],
            velocity: [
                self.velocity[0] + other.velocity[0],
                self.velocity[1] + other.velocity[1],
                self.velocity[2] + other.velocity[2],
            ],
        }
    }

    fn sub(self, other: Self) -> Self {
        Self {
            position: [
                self.position[0] - other.position[0],
                self.position[1] - other.position[1],
                self.position[2] - other.position[2],
            ],
            velocity: [
                self.velocity[0] - other.velocity[0],
                self.velocity[1] - other.velocity[1],
                self.velocity[2] - other.velocity[2],
            ],
        }
    }

    fn to_au(self) -> State<Cartesian> {
        let position = 1.0 / AU_KM;
        let velocity = SECONDS_PER_DAY / AU_KM;
        State::new(
            Cartesian::new(
                self.position[0] * position,
                self.position[1] * position,
                self.position[2] * position,
            ),
            Cartesian::new(
                self.velocity[0] * velocity,
                self.velocity[1] * velocity,
                self.velocity[2] * velocity,
            ),
        )
    }

    fn to_km(self) -> State<Cartesian> {
        State::new(
            Cartesian::new(self.position[0], self.position[1], self.position[2]),
            Cartesian::new(self.velocity[0], self.velocity[1], self.velocity[2]),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Barycentric,
    Heliocentric,
    Geocentric,
}

fn eval_coefficients<F: Fn(usize) -> f64>(
    coefficient: F,
    count: usize,
    x: f64,
    derivative: bool,
) -> f64 {
    if count == 0 {
        return 0.0;
    }
    if derivative {
        // Σ_{k=1}^{n} k c_k U_{k-1}(x) via Clenshaw on U.
        let mut b1 = 0.0;
        let mut b2 = 0.0;
        for k in (1..count).rev() {
            let b0 = 2.0 * x * b1 - b2 + (k as f64) * coefficient(k);
            b2 = b1;
            b1 = b0;
        }
        b1
    } else {
        // Σ_{k=0}^{n} c_k T_k(x) via Clenshaw on T.
        let mut b1 = 0.0;
        let mut b2 = 0.0;
        for k in (1..count).rev() {
            let b0 = 2.0 * x * b1 - b2 + coefficient(k);
            b2 = b1;
            b1 = b0;
        }
        x * b1 - b2 + coefficient(0)
    }
}

fn eval_component(
    plane: F64Array<'_>,
    component: usize,
    count: usize,
    x: f64,
    derivative: bool,
) -> f64 {
    let Some(start_index) = component.checked_mul(count) else {
        return f64::NAN;
    };
    if let Some(values) = plane.as_slice() {
        if let Some(coeffs) = values.get(start_index..start_index + count) {
            return eval_coefficients(|k| coeffs[k], count, x, derivative);
        }
    }
    eval_coefficients(
        |k| plane.get(start_index + k).unwrap_or(0.0),
        count,
        x,
        derivative,
    )
}

fn eval_record(record: &ChebyshevRecord<'_>, et_seconds: f64) -> RawState {
    let x = (et_seconds - record.midpoint()) / record.radius();
    let position_plane = record.position();
    let position_count = record.position_coefficients();
    let mut position = [0.0; 3];
    for (component, value) in position.iter_mut().enumerate() {
        *value = eval_component(position_plane, component, position_count, x, false);
    }
    let mut velocity = [0.0; 3];
    if let Some(velocity_plane) = record.velocity() {
        let velocity_count = record.velocity_coefficients();
        for (component, value) in velocity.iter_mut().enumerate() {
            *value = eval_component(velocity_plane, component, velocity_count, x, false);
        }
    } else {
        for (component, value) in velocity.iter_mut().enumerate() {
            *value = eval_component(position_plane, component, position_count, x, true)
                / record.radius();
        }
    }
    RawState { position, velocity }
}

impl<'a> Ephemeris<'a> {
    /// Parses and validates a container, verifying the payload SHA-256.
    ///
    /// # Errors
    ///
    /// Returns [`DataError`] for container corruption, a checksum mismatch, or
    /// a theory/schema/frame/units mismatch.
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, DataError> {
        Self::build(Container::parse(bytes, Verify::Payload)?)
    }

    /// Parses and validates a container with an explicit [`Verify`] mode.
    ///
    /// [`Verify::HeaderOnly`] skips only the payload SHA-256; all structural
    /// and theory checks still run.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::from_bytes`].
    pub fn from_bytes_with_verify(bytes: &'a [u8], verify: Verify) -> Result<Self, DataError> {
        Self::build(Container::parse(bytes, verify)?)
    }

    /// Parses and validates a container from any [`DataStore`], verifying the
    /// payload SHA-256.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::from_bytes`].
    pub fn from_store<S>(store: &'a S) -> Result<Self, DataError>
    where
        S: DataStore + ?Sized,
    {
        Self::from_bytes(store.as_bytes())
    }

    /// Parses a container whose payload checksum was already verified by the
    /// file loader. All structural and theory checks still run.
    #[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
    pub(crate) fn from_verified_bytes(bytes: &'a [u8]) -> Result<Self, DataError> {
        Self::build(Container::parse(bytes, Verify::HeaderOnly)?)
    }

    fn build(container: Container<'a>) -> Result<Self, DataError> {
        let header = container.header();
        if header.format_version != FORMAT_VERSION {
            return Err(DataError::UnsupportedVersion {
                found: header.format_version,
                supported: FORMAT_VERSION,
            });
        }
        if header.theory_id != THEORY_ID {
            return Err(DataError::MissingTheory {
                expected: THEORY_ID,
                found: header.theory_id,
            });
        }
        for section in container.sections() {
            validate_section(&section)?;
            let bank = section.chebyshev_bank()?;
            for earlier in container.sections() {
                if earlier.key() >= section.key() {
                    break;
                }
                if earlier.term_schema != TERM_SCHEMA {
                    continue;
                }
                let earlier_bank = earlier.chebyshev_bank()?;
                if earlier_bank.target() == bank.target() && earlier_bank.center() == bank.center()
                {
                    return Err(DataError::CorruptSection);
                }
            }
        }
        Ok(Self { container })
    }

    /// Returns the validated generic container view.
    #[must_use]
    pub const fn container(&self) -> &Container<'a> {
        &self.container
    }

    /// Returns the Chebyshev bank for one `(target, center)` pair, if present.
    #[must_use]
    pub fn bank(&self, target: i32, center: i32) -> Option<ChebyshevBank<'a>> {
        for section in self.container.sections() {
            if section.term_schema != TERM_SCHEMA {
                continue;
            }
            let Ok(bank) = section.chebyshev_bank() else {
                continue;
            };
            if bank.target() == target && bank.center() == center {
                return Some(bank);
            }
        }
        None
    }

    /// Iterates over all Chebyshev banks in section order.
    #[must_use]
    pub fn segments(&self) -> Segments<'a> {
        Segments {
            sections: self.container.sections(),
        }
    }

    /// Number of Chebyshev banks (distinct `(target, center)` pairs).
    #[must_use]
    pub fn segment_count(&self) -> usize {
        self.segments().count()
    }

    /// Returns the overall coverage hull of all banks as `(start_jd, end_jd)`.
    ///
    /// The interval spans the earliest bank start and the latest bank end, so
    /// it can include gaps between banks; use [`Ephemeris::coverage`] for one
    /// derived body.
    #[must_use]
    pub fn validity(&self) -> Option<(f64, f64)> {
        let mut hull: Option<(f64, f64)> = None;
        for segment in self.segments() {
            hull = Some(match hull {
                None => (segment.start_jd, segment.end_jd),
                Some((start, end)) => (start.min(segment.start_jd), end.max(segment.end_jd)),
            });
        }
        hull
    }

    /// Returns the coverage of the barycentric (SSB-relative) state of `body`.
    ///
    /// For derived bodies this is the intersection of every required segment
    /// (for example EMB + Earth for `Earth`, or barycentre + optional planet
    /// segment for Mercury). Returns `None` when a required segment is absent.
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
            Body::Earth => self.intersect_coverage((3, 0), (399, 3)),
            Body::Moon => self.intersect_coverage((3, 0), (301, 3)),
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

    fn segment_coverage(&self, target: i32, center: i32) -> Option<(f64, f64)> {
        let bank = self.bank(target, center)?;
        let first = bank.record(0)?;
        let last = bank.record(bank.len().checked_sub(1)?)?;
        Some((
            et_to_jd(first.start_seconds()),
            et_to_jd(last.end_seconds()),
        ))
    }

    fn intersect_coverage(&self, left: (i32, i32), right: (i32, i32)) -> Option<(f64, f64)> {
        let (left_start, left_end) = self.segment_coverage(left.0, left.1)?;
        let (right_start, right_end) = self.segment_coverage(right.0, right.1)?;
        let start = left_start.max(right_start);
        let end = left_end.min(right_end);
        (start <= end).then_some((start, end))
    }

    fn planet_coverage(
        &self,
        planet: i32,
        planet_center: i32,
        barycenter: i32,
    ) -> Option<(f64, f64)> {
        if self.bank(planet, planet_center).is_some() {
            self.intersect_coverage((barycenter, 0), (planet, planet_center))
        } else {
            self.segment_coverage(barycenter, 0)
        }
    }

    fn check_segment_et(
        &self,
        target: i32,
        center: i32,
        et_seconds: f64,
        report_body: u16,
    ) -> Result<(), EvalError> {
        let Some(bank) = self.bank(target, center) else {
            return Err(EvalError::MissingSegment {
                target,
                center,
                body_id: report_body,
            });
        };
        if bank.find(et_seconds).is_none() {
            let start_jd = bank
                .record(0)
                .map(|record| et_to_jd(record.start_seconds()))
                .unwrap_or(f64::NAN);
            let end_jd = bank
                .record(bank.len().saturating_sub(1))
                .map(|record| et_to_jd(record.end_seconds()))
                .unwrap_or(f64::NAN);
            return Err(EvalError::OutOfRange {
                body_id: report_body,
                start_jd,
                end_jd,
                jd: et_to_jd(et_seconds),
            });
        }
        Ok(())
    }

    fn check_barycentric_et(
        &self,
        body: Body,
        et_seconds: f64,
        report_body: u16,
    ) -> Result<(), EvalError> {
        match body {
            Body::Sun => self.check_segment_et(10, 0, et_seconds, report_body),
            Body::Emb => self.check_segment_et(3, 0, et_seconds, report_body),
            Body::MercuryBarycenter => self.check_segment_et(1, 0, et_seconds, report_body),
            Body::VenusBarycenter => self.check_segment_et(2, 0, et_seconds, report_body),
            Body::MarsBarycenter => self.check_segment_et(4, 0, et_seconds, report_body),
            Body::JupiterBarycenter => self.check_segment_et(5, 0, et_seconds, report_body),
            Body::SaturnBarycenter => self.check_segment_et(6, 0, et_seconds, report_body),
            Body::UranusBarycenter => self.check_segment_et(7, 0, et_seconds, report_body),
            Body::NeptuneBarycenter => self.check_segment_et(8, 0, et_seconds, report_body),
            Body::PlutoBarycenter => self.check_segment_et(9, 0, et_seconds, report_body),
            Body::Earth => {
                self.check_segment_et(3, 0, et_seconds, report_body)?;
                self.check_segment_et(399, 3, et_seconds, report_body)
            }
            Body::Moon => {
                self.check_segment_et(3, 0, et_seconds, report_body)?;
                self.check_segment_et(301, 3, et_seconds, report_body)
            }
            Body::Mercury => self.check_planet_et(199, 1, 1, et_seconds, report_body),
            Body::Venus => self.check_planet_et(299, 2, 2, et_seconds, report_body),
            Body::Mars => self.check_planet_et(499, 4, 4, et_seconds, report_body),
            Body::Jupiter => self.check_planet_et(599, 5, 5, et_seconds, report_body),
            Body::Saturn => self.check_planet_et(699, 6, 6, et_seconds, report_body),
            Body::Uranus => self.check_planet_et(799, 7, 7, et_seconds, report_body),
            Body::Neptune => self.check_planet_et(899, 8, 8, et_seconds, report_body),
            Body::Pluto => self.check_planet_et(999, 9, 9, et_seconds, report_body),
        }
    }

    fn check_planet_et(
        &self,
        planet: i32,
        planet_center: i32,
        barycenter: i32,
        et_seconds: f64,
        report_body: u16,
    ) -> Result<(), EvalError> {
        self.check_segment_et(barycenter, 0, et_seconds, report_body)?;
        if self.bank(planet, planet_center).is_some() {
            self.check_segment_et(planet, planet_center, et_seconds, report_body)?;
        }
        Ok(())
    }

    fn check_scope_et(
        &self,
        body: Body,
        scope: Scope,
        et_seconds: f64,
        report_body: u16,
    ) -> Result<(), EvalError> {
        if !et_seconds.is_finite() {
            return Err(EvalError::NonFiniteTime);
        }
        self.check_barycentric_et(body, et_seconds, report_body)?;
        match scope {
            Scope::Barycentric => Ok(()),
            Scope::Heliocentric if body == Body::Sun => Ok(()),
            Scope::Heliocentric => self.check_barycentric_et(Body::Sun, et_seconds, report_body),
            Scope::Geocentric if body == Body::Earth => Ok(()),
            Scope::Geocentric => self.check_barycentric_et(Body::Earth, et_seconds, report_body),
        }
    }

    fn eval_segment_et(
        &self,
        target: i32,
        center: i32,
        et_seconds: f64,
        report_body: u16,
    ) -> Result<RawState, EvalError> {
        let Some(bank) = self.bank(target, center) else {
            return Err(EvalError::MissingSegment {
                target,
                center,
                body_id: report_body,
            });
        };
        let Some(record) = bank.find(et_seconds) else {
            let start_jd = bank
                .record(0)
                .map(|record| et_to_jd(record.start_seconds()))
                .unwrap_or(f64::NAN);
            let end_jd = bank
                .record(bank.len().saturating_sub(1))
                .map(|record| et_to_jd(record.end_seconds()))
                .unwrap_or(f64::NAN);
            return Err(EvalError::OutOfRange {
                body_id: report_body,
                start_jd,
                end_jd,
                jd: et_to_jd(et_seconds),
            });
        };
        Ok(eval_record(&record, et_seconds))
    }

    fn eval_planet_et(
        &self,
        planet: i32,
        planet_center: i32,
        barycenter: i32,
        et_seconds: f64,
        report_body: u16,
    ) -> Result<RawState, EvalError> {
        let bary = self.eval_segment_et(barycenter, 0, et_seconds, report_body)?;
        if self.bank(planet, planet_center).is_some() {
            let offset = self.eval_segment_et(planet, planet_center, et_seconds, report_body)?;
            Ok(bary.add(offset))
        } else {
            Ok(bary)
        }
    }

    fn barycentric_raw_et(
        &self,
        body: Body,
        et_seconds: f64,
        report_body: u16,
    ) -> Result<RawState, EvalError> {
        match body {
            Body::Sun => self.eval_segment_et(10, 0, et_seconds, report_body),
            Body::Emb => self.eval_segment_et(3, 0, et_seconds, report_body),
            Body::MercuryBarycenter => self.eval_segment_et(1, 0, et_seconds, report_body),
            Body::VenusBarycenter => self.eval_segment_et(2, 0, et_seconds, report_body),
            Body::MarsBarycenter => self.eval_segment_et(4, 0, et_seconds, report_body),
            Body::JupiterBarycenter => self.eval_segment_et(5, 0, et_seconds, report_body),
            Body::SaturnBarycenter => self.eval_segment_et(6, 0, et_seconds, report_body),
            Body::UranusBarycenter => self.eval_segment_et(7, 0, et_seconds, report_body),
            Body::NeptuneBarycenter => self.eval_segment_et(8, 0, et_seconds, report_body),
            Body::PlutoBarycenter => self.eval_segment_et(9, 0, et_seconds, report_body),
            Body::Earth => {
                let emb = self.eval_segment_et(3, 0, et_seconds, report_body)?;
                let offset = self.eval_segment_et(399, 3, et_seconds, report_body)?;
                Ok(emb.add(offset))
            }
            Body::Moon => {
                let emb = self.eval_segment_et(3, 0, et_seconds, report_body)?;
                let offset = self.eval_segment_et(301, 3, et_seconds, report_body)?;
                Ok(emb.add(offset))
            }
            Body::Mercury => self.eval_planet_et(199, 1, 1, et_seconds, report_body),
            Body::Venus => self.eval_planet_et(299, 2, 2, et_seconds, report_body),
            Body::Mars => self.eval_planet_et(499, 4, 4, et_seconds, report_body),
            Body::Jupiter => self.eval_planet_et(599, 5, 5, et_seconds, report_body),
            Body::Saturn => self.eval_planet_et(699, 6, 6, et_seconds, report_body),
            Body::Uranus => self.eval_planet_et(799, 7, 7, et_seconds, report_body),
            Body::Neptune => self.eval_planet_et(899, 8, 8, et_seconds, report_body),
            Body::Pluto => self.eval_planet_et(999, 9, 9, et_seconds, report_body),
        }
    }

    fn raw_scope_et(
        &self,
        body: Body,
        scope: Scope,
        et_seconds: f64,
        report_body: u16,
    ) -> Result<RawState, EvalError> {
        let primary = self.barycentric_raw_et(body, et_seconds, report_body)?;
        match scope {
            Scope::Barycentric => Ok(primary),
            Scope::Heliocentric if body == Body::Sun => Ok(RawState::ZERO),
            Scope::Heliocentric => {
                let sun = self.barycentric_raw_et(Body::Sun, et_seconds, report_body)?;
                Ok(primary.sub(sun))
            }
            Scope::Geocentric if body == Body::Earth => Ok(RawState::ZERO),
            Scope::Geocentric => {
                let earth = self.barycentric_raw_et(Body::Earth, et_seconds, report_body)?;
                Ok(primary.sub(earth))
            }
        }
    }

    fn state_et_internal(
        &self,
        body: Body,
        et_seconds: f64,
        scope: Scope,
        km: bool,
    ) -> Result<State<Cartesian>, EvalError> {
        if !et_seconds.is_finite() {
            return Err(EvalError::NonFiniteTime);
        }
        let raw = self.raw_scope_et(body, scope, et_seconds, body.id())?;
        Ok(if km { raw.to_km() } else { raw.to_au() })
    }

    fn state_jd_internal(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
        scope: Scope,
        km: bool,
    ) -> Result<State<Cartesian>, EvalError> {
        let jd = time.to_jd();
        if !jd.is_finite() {
            return Err(EvalError::NonFiniteTime);
        }
        self.state_et_internal(body, jd_to_et(jd), scope, km)
    }

    fn batch_internal(
        &self,
        body: Body,
        scope: Scope,
        dates: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        if out.len() != dates.len() {
            return Err(EvalError::LengthMismatch {
                expected: dates.len(),
                found: out.len(),
            });
        }
        let report_body = body.id();
        for date in dates {
            let jd = date.to_jd();
            if !jd.is_finite() {
                return Err(EvalError::NonFiniteTime);
            }
            self.check_scope_et(body, scope, jd_to_et(jd), report_body)?;
        }
        for (slot, date) in out.iter_mut().zip(dates) {
            let raw = self.raw_scope_et(body, scope, jd_to_et(date.to_jd()), report_body)?;
            *slot = raw.to_au();
        }
        Ok(())
    }

    /// Evaluates the **barycentric (SSB-relative)** geometric state of `body`
    /// at `time` in the ICRF/J2000 equatorial frame.
    ///
    /// Positions are in astronomical units and velocities in au/day
    /// (1 au = 149 597 870.7 km, 1 day = 86 400 s). No light-time, aberration
    /// or nutation is applied.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::OutOfRange`] outside the segment coverage,
    /// [`EvalError::MissingSegment`] when a required segment is absent, or
    /// [`EvalError::NonFiniteTime`] for a non-finite date.
    pub fn state(&self, body: Body, time: JulianDate<Tdb>) -> Result<State<Cartesian>, EvalError> {
        self.state_jd_internal(body, time, Scope::Barycentric, false)
    }

    /// Like [`Ephemeris::state`] but takes TDB seconds past J2000.0 directly.
    ///
    /// This avoids the rounding of `(JD - 2451545) * 86400` (~30 µs at modern
    /// epochs) and is the entry point for full SPICE-like precision.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state`]; a non-finite epoch yields
    /// [`EvalError::NonFiniteTime`].
    pub fn state_et(&self, body: Body, et_seconds: f64) -> Result<State<Cartesian>, EvalError> {
        self.state_et_internal(body, et_seconds, Scope::Barycentric, false)
    }

    /// Like [`Ephemeris::state`] but returns km and km/s.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state`].
    pub fn state_km(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_jd_internal(body, time, Scope::Barycentric, true)
    }

    /// Like [`Ephemeris::state_et`] but returns km and km/s.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_et`].
    pub fn state_km_et(&self, body: Body, et_seconds: f64) -> Result<State<Cartesian>, EvalError> {
        self.state_et_internal(body, et_seconds, Scope::Barycentric, true)
    }

    /// Evaluates the **heliocentric** geometric state `body - Sun` in
    /// ICRF/J2000 equatorial, au and au/day.
    ///
    /// For `Body::Sun` the result is identically zero.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state`]; also requires the Sun segment.
    pub fn state_helio(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_jd_internal(body, time, Scope::Heliocentric, false)
    }

    /// Like [`Ephemeris::state_helio`] but takes TDB seconds past J2000.0.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_helio`] and [`Ephemeris::state_et`].
    pub fn state_helio_et(
        &self,
        body: Body,
        et_seconds: f64,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_et_internal(body, et_seconds, Scope::Heliocentric, false)
    }

    /// Like [`Ephemeris::state_helio`] but returns km and km/s.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_helio`].
    pub fn state_helio_km(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_jd_internal(body, time, Scope::Heliocentric, true)
    }

    /// Evaluates the **geocentric** geometric state `body - Earth` in
    /// ICRF/J2000 equatorial, au and au/day.
    ///
    /// For `Body::Earth` the result is identically zero; for `Body::Moon` it
    /// is the geocentric lunar state.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state`]; also requires the Earth segments (`399`
    /// relative to `3` and the EMB `3` relative to SSB).
    pub fn state_geo(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_jd_internal(body, time, Scope::Geocentric, false)
    }

    /// Like [`Ephemeris::state_geo`] but takes TDB seconds past J2000.0.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_geo`] and [`Ephemeris::state_et`].
    pub fn state_geo_et(&self, body: Body, et_seconds: f64) -> Result<State<Cartesian>, EvalError> {
        self.state_et_internal(body, et_seconds, Scope::Geocentric, false)
    }

    /// Like [`Ephemeris::state_geo`] but returns km and km/s.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_geo`].
    pub fn state_geo_km(
        &self,
        body: Body,
        time: JulianDate<Tdb>,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_jd_internal(body, time, Scope::Geocentric, true)
    }

    /// Evaluates the barycentric state for each date in `dates`, writing
    /// au and au/day into `out` (zero-copy, no allocation).
    ///
    /// Length, body support and every date are validated before the first
    /// output slot is written.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::LengthMismatch`] for a wrong output length, or any
    /// error of [`Ephemeris::state`] for an invalid body/date.
    pub fn state_batch(
        &self,
        body: Body,
        dates: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.batch_internal(body, Scope::Barycentric, dates, out)
    }

    /// Alias of [`Ephemeris::state_batch`]: evaluates the barycentric state for
    /// each date into a caller-provided slice.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_batch`].
    pub fn states_into(
        &self,
        body: Body,
        dates: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.state_batch(body, dates, out)
    }

    /// Evaluates the heliocentric state for each date into `out` (au, au/day).
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_batch`] and [`Ephemeris::state_helio`].
    pub fn state_helio_batch(
        &self,
        body: Body,
        dates: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.batch_internal(body, Scope::Heliocentric, dates, out)
    }

    /// Evaluates the geocentric state for each date into `out` (au, au/day).
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_batch`] and [`Ephemeris::state_geo`].
    pub fn state_geo_batch(
        &self,
        body: Body,
        dates: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.batch_internal(body, Scope::Geocentric, dates, out)
    }
}

fn validate_section(section: &Section<'_>) -> Result<(), DataError> {
    if section.term_schema != TERM_SCHEMA {
        return Err(DataError::UnsupportedTermSchema {
            found: section.term_schema,
        });
    }
    if section.frame != FRAME.id() {
        return Err(DataError::UnsupportedFrame {
            found: section.frame,
        });
    }
    if section.coordinate_system != CoordinateSystem::Xyz.id() {
        return Err(DataError::UnsupportedCoordinateSystem {
            found: section.coordinate_system,
        });
    }
    if section.units != Units::KmRad.id() {
        return Err(DataError::UnsupportedUnits {
            found: section.units,
        });
    }
    if section.time_scale != TimeScale::Tdb.id() {
        return Err(DataError::UnsupportedTimeScale {
            found: section.time_scale,
        });
    }
    if section.kind != SeriesKind::Chebyshev.id() {
        return Err(DataError::UnsupportedSeriesKind {
            found: section.kind,
        });
    }
    if section.bank_mode() != Some(BankMode::Chebyshev) {
        return Err(DataError::BadBankMode {
            found: section.bank_mode_id(),
        });
    }
    if section.time_unit() != Some(TimeUnit::TdbSecond) {
        return Err(DataError::BadTimeUnit {
            found: section.time_unit_id(),
        });
    }
    let bank = section.chebyshev_bank()?;
    let Some(expected_body) = body_id_for_target(bank.target()) else {
        return Err(DataError::UnsupportedBody {
            found: section.body_id,
        });
    };
    if section.body_id != expected_body {
        return Err(DataError::UnsupportedBody {
            found: section.body_id,
        });
    }
    Ok(())
}
