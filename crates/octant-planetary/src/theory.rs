//! Theory identifiers, mass sets, validity windows and frame constants.
//!
//! The values transcribe the official IMCCE reference Fortran (`VSOP2013.f`,
//! `VSOP2010.f`, `TOP2013.f`, `TOP2010.f`). They are not read from the
//! container: the section table carries the `arg_set`/`param_set` identifiers
//! and the validity window, and this module is the cross-check.

/// Supported analytical theories.
///
/// The enum is `#[non_exhaustive]`: a future release may add another IMCCE
/// analytical theory without a breaking change. Match with a wildcard arm.
///
/// # Examples
///
/// ```
/// use octant_planetary::Theory;
///
/// assert_eq!(Theory::Vsop2013.id(), 7);
/// assert_eq!(Theory::Vsop2013.name(), "vsop2013");
/// assert_eq!(Theory::Vsop2013.file_name(), "vsop2013.octant");
/// assert_eq!(Theory::from_id(7), Some(Theory::Vsop2013));
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Theory {
    /// VSOP2013, fitted to INPOP10a.
    Vsop2013,
    /// VSOP2010, fitted to DE405.
    Vsop2010,
    /// TOP2013, fitted to INPOP10a.
    Top2013,
    /// TOP2010, fitted to DE405.
    Top2010,
}

impl Theory {
    /// All theories, in container-id order.
    pub const ALL: [Self; 4] = [Self::Vsop2010, Self::Vsop2013, Self::Top2010, Self::Top2013];

    /// Resolves the container `theory_id`.
    #[must_use]
    pub const fn from_id(id: u16) -> Option<Self> {
        match id {
            6 => Some(Self::Vsop2010),
            7 => Some(Self::Vsop2013),
            8 => Some(Self::Top2010),
            9 => Some(Self::Top2013),
            _ => None,
        }
    }

    /// Container `theory_id`.
    #[must_use]
    pub const fn id(self) -> u16 {
        match self {
            Self::Vsop2010 => 6,
            Self::Vsop2013 => 7,
            Self::Top2010 => 8,
            Self::Top2013 => 9,
        }
    }

    /// Stable lowercase name (`vsop2013`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Vsop2013 => "vsop2013",
            Self::Vsop2010 => "vsop2010",
            Self::Top2013 => "top2013",
            Self::Top2010 => "top2010",
        }
    }

    /// Bundled container file name (`vsop2013.octant`).
    #[must_use]
    pub const fn file_name(self) -> &'static str {
        match self {
            Self::Vsop2013 => "vsop2013.octant",
            Self::Vsop2010 => "vsop2010.octant",
            Self::Top2013 => "top2013.octant",
            Self::Top2010 => "top2010.octant",
        }
    }

    /// True for the TOP family, which holds only Jupiter..Pluto.
    #[must_use]
    pub const fn is_top(self) -> bool {
        matches!(self, Self::Top2013 | Self::Top2010)
    }

    /// Bodies of the theory, in canonical order.
    #[must_use]
    pub const fn bodies(self) -> &'static [Body] {
        match self {
            Self::Vsop2013 | Self::Vsop2010 => &VSOP_BODIES,
            Self::Top2013 | Self::Top2010 => &TOP_BODIES,
        }
    }

    /// Planetary GM set for Mercury..Pluto (au^3/day^2).
    #[must_use]
    pub const fn gm(self) -> &'static [f64; 9] {
        match self {
            Self::Vsop2013 | Self::Top2013 => &INPOP10A_GM,
            Self::Vsop2010 | Self::Top2010 => &DE405_GM,
        }
    }

    /// Solar GM (au^3/day^2).
    #[must_use]
    pub const fn gm_sun(self) -> f64 {
        match self {
            Self::Vsop2013 | Self::Top2013 => INPOP10A_GM_SUN,
            Self::Vsop2010 | Self::Top2010 => DE405_GM_SUN,
        }
    }

    /// Obliquity of the ecliptic of the reference ICRF rotation (degrees).
    #[must_use]
    pub const fn obliquity_deg(self) -> f64 {
        match self {
            // `VSOP2010.f` uses the 2013 value even though its README does not.
            Self::Vsop2013 | Self::Vsop2010 | Self::Top2013 => {
                23.0 + 26.0 / 60.0 + 21.411_36 / 3600.0
            }
            Self::Top2010 => 23.0 + 26.0 / 60.0 + 21.409_60 / 3600.0,
        }
    }

    /// Pole offset of the reference ICRF rotation (arcseconds).
    #[must_use]
    pub const fn pole_offset_arcsec(self) -> f64 {
        match self {
            Self::Vsop2013 | Self::Vsop2010 | Self::Top2013 => -0.051_88,
            Self::Top2010 => -0.050_28,
        }
    }

    /// Documented validity of one body, in **calendar years**.
    ///
    /// The IMCCE README tables are labelled by calendar year:
    /// `TIME INTERVAL [-4000; +8000]` for VSOP2013/TOP2013 and
    /// `[-3000; +3000]` for VSOP2010/TOP2010. Pluto is published only for
    /// 1500..3000 (`VSOP2013/ephemerides/README.pdf`, "Remark for Pluto"), and
    /// that narrower window is used for both vintages.
    ///
    /// The container stores the same interval as Julian dates; this table is a
    /// cross-check, not the source of truth. At load time
    /// [`Planetary::from_bytes`](crate::Planetary::from_bytes) rejects a stored
    /// window more than 400 days away from [`Theory::validity_jd`] with
    /// [`DataError::TheoryWindowMismatch`](octant_data::DataError::TheoryWindowMismatch).
    #[must_use]
    pub const fn validity_year(self, body: Body) -> (f64, f64) {
        if matches!(body, Body::Pluto) {
            return (1500.0, 3000.0);
        }
        if matches!(self, Self::Vsop2013 | Self::Top2013) {
            (-4000.0, 8000.0)
        } else {
            (-3000.0, 3000.0)
        }
    }

    /// Documented validity of one body as a JD (TDB) window.
    #[must_use]
    pub fn validity_jd(self, body: Body) -> (f64, f64) {
        let (start, end) = self.validity_year(body);
        (calendar_year_to_jd(start), calendar_year_to_jd(end))
    }
}

/// Converts a calendar year (astronomical numbering) to a Julian date.
///
/// J2000.0 is the calendar year 2000, hence the `- 2000` term. This is the
/// conversion used by [`Theory::validity_year`]/[`Theory::validity_jd`] and
/// matches the calendar-year windows printed in the IMCCE README tables; it is
/// a linear approximation (365.25 days/year), not a full Gregorian calendar
/// conversion.
///
/// # Examples
///
/// ```
/// use octant_planetary::calendar_year_to_jd;
///
/// assert!((calendar_year_to_jd(2000.0) - 2_451_545.0).abs() < 1e-9);
/// // VSOP2013/TOP2013 planets: -4000..+8000 calendar years.
/// assert!((calendar_year_to_jd(-4000.0) - 260_045.0).abs() < 1e-6);
/// ```
#[must_use]
pub fn calendar_year_to_jd(year: f64) -> f64 {
    2_451_545.0 + (year - 2_000.0) * 365.25
}

/// Planetary bodies.
///
/// The enum is `#[non_exhaustive]`: future theories may add bodies without a
/// breaking change. Match with a wildcard arm.
///
/// # Examples
///
/// ```
/// use octant_planetary::Body;
///
/// assert_eq!(Body::Mars.id(), 4);
/// assert_eq!(Body::Mars.planet(), 4);
/// assert_eq!(Body::Emb.name(), "EMB");
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Body {
    /// Mercury.
    Mercury,
    /// Venus.
    Venus,
    /// Earth–Moon barycentre.
    Emb,
    /// Mars.
    Mars,
    /// Jupiter.
    Jupiter,
    /// Saturn.
    Saturn,
    /// Uranus.
    Uranus,
    /// Neptune.
    Neptune,
    /// Pluto.
    Pluto,
}

impl Body {
    /// All bodies, in canonical order.
    pub const ALL: [Self; 9] = [
        Self::Mercury,
        Self::Venus,
        Self::Emb,
        Self::Mars,
        Self::Jupiter,
        Self::Saturn,
        Self::Uranus,
        Self::Neptune,
        Self::Pluto,
    ];

    /// Global container body identifier.
    #[must_use]
    pub const fn id(self) -> u16 {
        match self {
            Self::Mercury => 1,
            Self::Venus => 2,
            Self::Emb => 9,
            Self::Mars => 4,
            Self::Jupiter => 5,
            Self::Saturn => 6,
            Self::Uranus => 7,
            Self::Neptune => 8,
            Self::Pluto => 11,
        }
    }

    /// Official planet index used by the series (1..=9).
    #[must_use]
    pub const fn planet(self) -> u16 {
        match self {
            Self::Mercury => 1,
            Self::Venus => 2,
            Self::Emb => 3,
            Self::Mars => 4,
            Self::Jupiter => 5,
            Self::Saturn => 6,
            Self::Uranus => 7,
            Self::Neptune => 8,
            Self::Pluto => 9,
        }
    }

    /// Resolves a global body identifier.
    #[must_use]
    pub const fn from_id(id: u16) -> Option<Self> {
        match id {
            1 => Some(Self::Mercury),
            2 => Some(Self::Venus),
            4 => Some(Self::Mars),
            5 => Some(Self::Jupiter),
            6 => Some(Self::Saturn),
            7 => Some(Self::Uranus),
            8 => Some(Self::Neptune),
            9 => Some(Self::Emb),
            11 => Some(Self::Pluto),
            _ => None,
        }
    }

    /// Stable name (`Mercury`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Mercury => "Mercury",
            Self::Venus => "Venus",
            Self::Emb => "EMB",
            Self::Mars => "Mars",
            Self::Jupiter => "Jupiter",
            Self::Saturn => "Saturn",
            Self::Uranus => "Uranus",
            Self::Neptune => "Neptune",
            Self::Pluto => "Pluto",
        }
    }

    /// `sqrt(GM_body + GM_sun)` for a theory (au^1.5/day).
    #[must_use]
    pub fn rgm(self, theory: Theory) -> f64 {
        let index = usize::from(self.planet()) - 1;
        crate::math::sqrt(theory.gm()[index] + theory.gm_sun())
    }
}

/// Bodies present in the VSOP containers.
const VSOP_BODIES: [Body; 9] = Body::ALL;
/// Bodies present in the TOP containers.
const TOP_BODIES: [Body; 5] = [
    Body::Jupiter,
    Body::Saturn,
    Body::Uranus,
    Body::Neptune,
    Body::Pluto,
];

/// INPOP10a masses (`VSOP2013.f`, `TOP2013.f`).
const INPOP10A_GM: [f64; 9] = [
    4.912_547_451_450_812e-11,
    7.243_452_486_162_703e-10,
    8.997_011_603_631_609e-10,
    9.549_535_105_779_258e-11,
    2.825_345_842_083_778e-7,
    8.459_715_185_680_659e-8,
    1.292_024_916_781_969_4e-8,
    1.524_358_900_784_276_3e-8,
    2.188_699_765_425_969_7e-12,
];
const INPOP10A_GM_SUN: f64 = 2.959_122_083_684_144e-4;

/// DE405 masses (`VSOP2010.f`, `TOP2010.f`).
const DE405_GM: [f64; 9] = [
    4.912_547_451_450_812e-11,
    7.243_452_486_162_703e-10,
    8.997_011_346_712_499e-10,
    9.549_535_105_779_258e-11,
    2.825_345_909_524_226e-7,
    8.459_715_185_680_659e-8,
    1.292_024_916_781_969e-8,
    1.524_358_900_784_276e-8,
    2.188_699_765_425_97e-12,
];
const DE405_GM_SUN: f64 = 2.959_122_082_855_911e-4;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        for theory in Theory::ALL {
            assert_eq!(Theory::from_id(theory.id()), Some(theory));
            assert!(theory.file_name().ends_with(".octant"));
        }
        for body in Body::ALL {
            assert_eq!(Body::from_id(body.id()), Some(body));
        }
    }

    #[test]
    fn validity_is_calendar_years() {
        assert!((calendar_year_to_jd(2000.0) - 2_451_545.0).abs() < 1e-9);
        // VSOP2013 planets: [-4000; +8000] -> JD 260045..4643045.
        let (start, end) = Theory::Vsop2013.validity_jd(Body::Mercury);
        assert!((start - 260_045.0).abs() < 1e-6);
        assert!((end - 4_643_045.0).abs() < 1e-6);
        // Pluto: [1500; 3000] -> JD 2268920..2816795.
        let (start, end) = Theory::Vsop2013.validity_jd(Body::Pluto);
        assert!((start - 2_268_920.0).abs() < 1e-6);
        assert!((end - 2_816_795.0).abs() < 1e-6);
        // VSOP2010 planets: [-3000; +3000] -> JD 625295..2816795.
        let (start, end) = Theory::Vsop2010.validity_jd(Body::Mercury);
        assert!((start - 625_295.0).abs() < 1e-6);
        assert!((end - 2_816_795.0).abs() < 1e-6);
    }

    #[test]
    fn bodies_per_family() {
        assert_eq!(Theory::Vsop2013.bodies().len(), 9);
        assert_eq!(Theory::Top2013.bodies().len(), 5);
        assert!(Theory::Top2013.bodies().contains(&Body::Pluto));
        assert!(!Theory::Top2013.bodies().contains(&Body::Mercury));
        assert_eq!(Body::Emb.id(), 9);
        assert_eq!(Body::Emb.planet(), 3);
    }

    #[test]
    fn rgm_is_finite_for_every_body() {
        for theory in Theory::ALL {
            for &body in theory.bodies() {
                let rgm = body.rgm(theory);
                assert!(
                    rgm.is_finite() && rgm > 0.0,
                    "{} {}",
                    theory.name(),
                    body.name()
                );
            }
        }
    }
}
