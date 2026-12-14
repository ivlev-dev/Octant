//! Theory constants, body mapping and validity windows.
//!
//! Every constant is transcribed from the official reference Fortran
//! (`VSOP2013.f`, `VSOP2010.f`, `TOP2013.f`, `TOP2010.f`). A wrong digit in
//! `c0`/`c1` shifts the phase of every term and is caught immediately by
//! `planetary check`, which compares against the official `.ctl` values.

/// Global body identifiers (mirrors `octant-data`).
pub mod body_id {
    /// Mercury.
    pub const MERCURY: u16 = 1;
    /// Venus.
    pub const VENUS: u16 = 2;
    /// Mars.
    pub const MARS: u16 = 4;
    /// Jupiter.
    pub const JUPITER: u16 = 5;
    /// Saturn.
    pub const SATURN: u16 = 6;
    /// Uranus.
    pub const URANUS: u16 = 7;
    /// Neptune.
    pub const NEPTUNE: u16 = 8;
    /// Earth–Moon barycentre.
    pub const EMB: u16 = 9;
    /// Pluto.
    pub const PLUTO: u16 = 11;
}

/// Theory identifiers (mirrors `octant-data::ids::theory_id`).
pub mod theory_id {
    /// VSOP2010.
    pub const VSOP2010: u16 = 6;
    /// VSOP2013.
    pub const VSOP2013: u16 = 7;
    /// TOP2010.
    pub const TOP2010: u16 = 8;
    /// TOP2013.
    pub const TOP2013: u16 = 9;
}

/// `arg_set` identifiers.
pub mod arg_set {
    /// VSOP2013 argument set.
    pub const VSOP2013: u8 = 3;
    /// VSOP2010 argument set.
    pub const VSOP2010: u8 = 4;
    /// TOP2013 argument set.
    pub const TOP2013: u8 = 5;
    /// TOP2010 argument set.
    pub const TOP2010: u8 = 6;
}

/// `param_set` identifiers (planetary mass sets).
pub mod param_set {
    /// INPOP10a masses (VSOP2013, TOP2013).
    pub const INPOP10A: u8 = 5;
    /// DE405 masses (VSOP2010, TOP2010).
    pub const DE405: u8 = 6;
}

/// Fundamental argument identifiers (mirrors `octant-data::ids::argument_id`).
pub mod arg_id {
    /// Moon mean elongation `D`.
    pub const D: u8 = 0;
    /// Moon mean anomaly `l'`.
    pub const LP: u8 = 1;
    /// Moon mean anomaly `l`.
    pub const L: u8 = 2;
    /// Moon argument of latitude `F`.
    pub const F: u8 = 3;
    /// Mercury mean longitude.
    pub const MERCURY: u8 = 4;
    /// Venus mean longitude.
    pub const VENUS: u8 = 5;
    /// Earth–Moon barycentre mean longitude.
    pub const EMB: u8 = 6;
    /// Mars mean longitude.
    pub const MARS: u8 = 7;
    /// Jupiter mean longitude.
    pub const JUPITER: u8 = 8;
    /// Saturn mean longitude.
    pub const SATURN: u8 = 9;
    /// Uranus mean longitude.
    pub const URANUS: u8 = 10;
    /// Neptune mean longitude.
    pub const NEPTUNE: u8 = 11;
    /// `zeta` (ELP2000-82B lunar argument, unused by the planetary theories).
    pub const ZETA: u8 = 12;
    /// Vesta mean longitude.
    pub const VESTA: u8 = 13;
    /// Iris mean longitude.
    pub const IRIS: u8 = 14;
    /// Bamberga mean longitude.
    pub const BAMBERGA: u8 = 15;
    /// Ceres mean longitude.
    pub const CERES: u8 = 16;
    /// Pallas mean longitude.
    pub const PALLAS: u8 = 17;
    /// `mu = (n_Jupiter - n_Saturn) / 880`.
    pub const MU: u8 = 18;
}

/// Container constants for `term_schema = 5`.
pub mod container {
    /// `format_version` (v2: 112-byte sections).
    pub const FORMAT_VERSION: u16 = 2;
    /// Section record length.
    pub const SECTION_LEN: usize = 112;
    /// `term_schema` identifier.
    pub const TERM_SCHEMA: u16 = 5;
    /// `term_schema` identifier of the shared-argument layout.
    pub const TERM_SCHEMA_SHARED: u16 = 6;
    /// `coordinate_system` identifier (elliptic elements).
    pub const COORDINATE_SYSTEM: u8 = 3;
    /// `units` identifier (au, rad, dimensionless).
    pub const UNITS: u16 = 2;
    /// `time_scale` identifier (TDB).
    pub const TIME_SCALE: u8 = 1;
    /// `frame` identifier (heliocentric ecliptic J2000).
    pub const FRAME: u8 = 1;
    /// `kind` identifier (`S*sin(F) + C*cos(F)`).
    pub const KIND: u8 = 2;
    /// `series_id` for a single series per `(body, coordinate, alpha)`.
    pub const SERIES_ID: u16 = 0;
    /// `arg_max_power` (arguments are linear in time).
    pub const ARG_MAX_POWER: u8 = 1;
}

/// Description of one analytical planetary theory.
#[derive(Clone, Copy, Debug)]
pub struct Theory {
    /// Container `theory_id`.
    pub theory_id: u16,
    /// CLI name.
    pub name: &'static str,
    /// Human-readable label.
    pub label: &'static str,
    /// `arg_set` identifier.
    pub arg_set: u8,
    /// `param_set` identifier.
    pub param_set: u8,
    /// Number of arguments per term (17 for VSOP, 1 for TOP).
    pub arg_count: u8,
    /// `arg_ids`; only the first `arg_count` entries are used.
    pub arg_ids: [u8; 17],
    /// Constant part of each argument (rad).
    pub c0: [f64; 17],
    /// Linear part of each argument (rad per Julian millennium).
    pub c1: [f64; 17],
    /// Planetary GM set for Mercury..Pluto (au^3/day^2).
    pub gm: [f64; 9],
    /// Solar GM (au^3/day^2).
    pub gm_sun: f64,
    /// Obliquity used by the reference ICRF rotation (degrees).
    pub eps_deg: f64,
    /// Pole offset used by the reference ICRF rotation (arcseconds).
    pub phi_arcsec: f64,
    /// Bodies in the theory, as official planet indices.
    pub planets: &'static [u16],
    /// `(planet index, start year, end year)` validity rows.
    pub validity: &'static [(u16, f64, f64)],
    /// One file per planet (`(file name, planet index)`).
    pub files: &'static [(&'static str, u16)],
}

impl Theory {
    /// True for the TOP family (a single `mu` argument).
    #[must_use]
    pub const fn is_top(&self) -> bool {
        matches!(self.arg_set, arg_set::TOP2013 | arg_set::TOP2010)
    }

    /// `mu = (n_Jupiter - n_Saturn) / 880`, computed like the reference code.
    #[must_use]
    pub fn mu(&self) -> f64 {
        match self.arg_set {
            arg_set::TOP2013 => (TOP2013_FREQ_JUPITER - TOP2013_FREQ_SATURN) / 880.0,
            arg_set::TOP2010 => (TOP2010_FREQ_JUPITER - TOP2010_FREQ_SATURN) / 880.0,
            _ => 0.0,
        }
    }

    /// Validity window in JD (TDB) for one official planet index.
    #[must_use]
    pub fn validity(&self, planet: u16) -> (f64, f64) {
        let row = self
            .validity
            .iter()
            .find(|row| row.0 == planet)
            .copied()
            .unwrap_or((planet, -3_000.0, 3_000.0));
        (calendar_year_to_jd(row.1), calendar_year_to_jd(row.2))
    }

    /// GM of a planet (au^3/day^2) by official planet index.
    #[must_use]
    pub fn gm_of(&self, planet: u16) -> Option<f64> {
        match planet {
            1..=9 => Some(self.gm[usize::from(planet) - 1]),
            _ => None,
        }
    }

    /// Raw file that holds the given planet.
    #[must_use]
    pub fn file_for(&self, planet: u16) -> Option<&'static str> {
        self.files
            .iter()
            .find(|(_, index)| *index == planet)
            .map(|(name, _)| *name)
    }
}

/// Maps an official planet index to the global body id.
#[must_use]
pub const fn body_from_planet(planet: u16) -> u16 {
    match planet {
        1 => body_id::MERCURY,
        2 => body_id::VENUS,
        3 => body_id::EMB,
        4 => body_id::MARS,
        5 => body_id::JUPITER,
        6 => body_id::SATURN,
        7 => body_id::URANUS,
        8 => body_id::NEPTUNE,
        9 => body_id::PLUTO,
        _ => 0,
    }
}

/// Stable body name for reports.
#[must_use]
pub const fn body_name(body_id: u16) -> &'static str {
    match body_id {
        body_id::MERCURY => "Mercury",
        body_id::VENUS => "Venus",
        body_id::MARS => "Mars",
        body_id::JUPITER => "Jupiter",
        body_id::SATURN => "Saturn",
        body_id::URANUS => "Uranus",
        body_id::NEPTUNE => "Neptune",
        body_id::EMB => "EMB",
        body_id::PLUTO => "Pluto",
        _ => "?",
    }
}

/// Converts a **calendar year** (astronomical numbering) to a Julian date.
///
/// The IMCCE README tables are labelled by calendar year
/// (`TIME INTERVAL [-4000; +8000]`, Pluto `[1500; 3000]`), not by offsets from
/// J2000. J2000.0 is the calendar year 2000, hence the `- 2000` term; omitting
/// it shifts every window by 2000 years (the bug this function used to have).
#[must_use]
pub fn calendar_year_to_jd(year: f64) -> f64 {
    2_451_545.0 + (year - 2_000.0) * 365.25
}

const VSOP_ARG_IDS: [u8; 17] = [
    arg_id::MERCURY,
    arg_id::VENUS,
    arg_id::EMB,
    arg_id::MARS,
    arg_id::VESTA,
    arg_id::IRIS,
    arg_id::BAMBERGA,
    arg_id::CERES,
    arg_id::PALLAS,
    arg_id::JUPITER,
    arg_id::SATURN,
    arg_id::URANUS,
    arg_id::NEPTUNE,
    arg_id::MU,
    arg_id::D,
    arg_id::F,
    arg_id::L,
];

const TOP_ARG_IDS: [u8; 17] = {
    let mut ids = [0_u8; 17];
    ids[0] = arg_id::MU;
    ids
};

const EMPTY: [f64; 17] = [0.0; 17];

/// `VSOP2013.f` mean longitudes (rad).
const VSOP2013_C0: [f64; 17] = [
    4.402_608_631_669,
    3.176_134_461_576,
    1.753_470_369_433,
    6.203_500_014_141,
    4.091_360_003_05,
    1.713_740_719_173,
    5.598_641_292_287,
    2.805_136_360_408,
    2.326_989_734_62,
    0.599_546_107_035,
    0.874_018_510_107,
    5.481_225_395_663,
    5.311_897_933_164,
    0.0,
    5.198_466_400_63,
    1.627_905_136_02,
    2.355_555_638_75,
];

/// `VSOP2013.f` mean motions (rad per Julian millennium).
const VSOP2013_C1: [f64; 17] = [
    26_087.903_140_685_55,
    10_213.285_547_434_45,
    6_283.075_850_353_215,
    3_340.612_434_145_457,
    1_731.170_452_721_855,
    1_704.450_855_027_201,
    1_428.948_917_844_273,
    1_364.756_513_629_99,
    1_361.923_207_632_842,
    529.690_961_562_325,
    213.299_086_108_488,
    74.781_659_030_778,
    38.132_972_226_125,
    0.359_536_228_504_930_9,
    77_713.771_448_180_4,
    84_334.661_571_783_7,
    83_286.914_247_714_7,
];

/// `VSOP2010.f` mean longitudes (rad), 2015-12 revision.
const VSOP2010_C0: [f64; 17] = [
    4.402_608_634_958,
    3.176_134_454_599,
    1.753_470_407_365,
    6.203_499_866_531,
    4.091_362_210_69,
    1.713_743_790_353,
    5.598_651_923_117,
    2.805_135_511_956,
    2.326_992_146_758,
    0.599_546_097_92,
    0.874_018_344_97,
    5.481_224_786_038,
    5.311_894_573_453,
    0.0,
    5.198_466_400_63,
    1.627_905_136_02,
    2.355_555_638_75,
];

/// `VSOP2010.f` mean motions (rad per Julian millennium).
const VSOP2010_C1: [f64; 17] = [
    26_087.903_140_747_86,
    10_213.285_547_278_4,
    6_283.075_850_238_015,
    3_340.612_433_480_507,
    1_731.170_540_074_402,
    1_704.450_784_022_772,
    1_428.949_097_282_629,
    1_364.756_486_739_947,
    1_361.923_496_417_814,
    529.690_968_176_081,
    213.299_086_091_733,
    74.781_653_800_278,
    38.132_927_373_227,
    0.359_536_236_685_908,
    77_713.771_448_180_4,
    84_334.661_571_783_7,
    83_286.914_247_714_7,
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

/// `TOP2013.f` Jupiter and Saturn mean motions.
pub const TOP2013_FREQ_JUPITER: f64 = 529.690_962_278_588_1;
/// `TOP2013.f` Jupiter and Saturn mean motions.
pub const TOP2013_FREQ_SATURN: f64 = 213.299_081_194_248_9;
/// `TOP2010.f` Jupiter and Saturn mean motions.
pub const TOP2010_FREQ_JUPITER: f64 = 529.690_969_016_013_1;
/// `TOP2010.f` Jupiter and Saturn mean motions.
pub const TOP2010_FREQ_SATURN: f64 = 213.299_080_732_414_1;

/// Obliquity of the ecliptic used by the 2013 reference code.
pub const EPS_21_41136: f64 = 23.0 + 26.0 / 60.0 + 21.411_36 / 3_600.0;
/// Pole offset used with [`EPS_21_41136`].
pub const PHI_0_05188: f64 = -0.051_88;
/// Obliquity of the ecliptic used by `TOP2010.f`.
pub const EPS_21_40960: f64 = 23.0 + 26.0 / 60.0 + 21.409_6 / 3_600.0;
/// Pole offset used with [`EPS_21_40960`].
pub const PHI_0_05028: f64 = -0.050_28;

/// Declared long-range validity for the 2013 family, in **calendar years**.
///
/// Planets: `VSOP2013/solution/README.pdf`, table "TIME INTERVAL [-4000; +8000]".
/// Pluto: `VSOP2013/ephemerides/README.pdf` publishes its Chebyshev ephemerides
/// only for 1500..3000, so that narrower window is used here.
const VALIDITY_2013: &[(u16, f64, f64)] = &[
    (1, -4_000.0, 8_000.0),
    (2, -4_000.0, 8_000.0),
    (3, -4_000.0, 8_000.0),
    (4, -4_000.0, 8_000.0),
    (5, -4_000.0, 8_000.0),
    (6, -4_000.0, 8_000.0),
    (7, -4_000.0, 8_000.0),
    (8, -4_000.0, 8_000.0),
    (9, 1_500.0, 3_000.0),
];

/// Declared long-range validity for the 2010 family, in **calendar years**.
///
/// Planets: `VSOP2010/README.pdf`, table "TIME INTERVAL [-3000; +3000]".
/// Pluto is not listed there; the same documented 1500..3000 window is used.
const VALIDITY_2010: &[(u16, f64, f64)] = &[
    (1, -3_000.0, 3_000.0),
    (2, -3_000.0, 3_000.0),
    (3, -3_000.0, 3_000.0),
    (4, -3_000.0, 3_000.0),
    (5, -3_000.0, 3_000.0),
    (6, -3_000.0, 3_000.0),
    (7, -3_000.0, 3_000.0),
    (8, -3_000.0, 3_000.0),
    (9, 1_500.0, 3_000.0),
];

const VSOP_FILES_2013: &[(&str, u16)] = &[
    ("VSOP2013p1.dat", 1),
    ("VSOP2013p2.dat", 2),
    ("VSOP2013p3.dat", 3),
    ("VSOP2013p4.dat", 4),
    ("VSOP2013p5.dat", 5),
    ("VSOP2013p6.dat", 6),
    ("VSOP2013p7.dat", 7),
    ("VSOP2013p8.dat", 8),
    ("VSOP2013p9.dat", 9),
];

const VSOP_FILES_2010: &[(&str, u16)] = &[
    ("VSOP2010p1.dat", 1),
    ("VSOP2010p2.dat", 2),
    ("VSOP2010p3.dat", 3),
    ("VSOP2010p4.dat", 4),
    ("VSOP2010p5.dat", 5),
    ("VSOP2010p6.dat", 6),
    ("VSOP2010p7.dat", 7),
    ("VSOP2010p8.dat", 8),
    ("VSOP2010p9.dat", 9),
];

const TOP_FILES_2013: &[(&str, u16)] = &[
    ("TOP2013.dat", 5),
    ("TOP2013.dat", 6),
    ("TOP2013.dat", 7),
    ("TOP2013.dat", 8),
    ("TOP2013.dat", 9),
];

const TOP_FILES_2010: &[(&str, u16)] = &[
    ("TOP2010.dat", 5),
    ("TOP2010.dat", 6),
    ("TOP2010.dat", 7),
    ("TOP2010.dat", 8),
    ("TOP2010.dat", 9),
];

const VSOP_PLANETS: &[u16] = &[1, 2, 3, 4, 5, 6, 7, 8, 9];
const TOP_PLANETS: &[u16] = &[5, 6, 7, 8, 9];

/// VSOP2013.
pub const VSOP2013: Theory = Theory {
    theory_id: theory_id::VSOP2013,
    name: "vsop2013",
    label: "VSOP2013",
    arg_set: arg_set::VSOP2013,
    param_set: param_set::INPOP10A,
    arg_count: 17,
    arg_ids: VSOP_ARG_IDS,
    c0: VSOP2013_C0,
    c1: VSOP2013_C1,
    gm: INPOP10A_GM,
    gm_sun: INPOP10A_GM_SUN,
    eps_deg: EPS_21_41136,
    phi_arcsec: PHI_0_05188,
    planets: VSOP_PLANETS,
    validity: VALIDITY_2013,
    files: VSOP_FILES_2013,
};

/// VSOP2010.
pub const VSOP2010: Theory = Theory {
    theory_id: theory_id::VSOP2010,
    name: "vsop2010",
    label: "VSOP2010",
    arg_set: arg_set::VSOP2010,
    param_set: param_set::DE405,
    arg_count: 17,
    arg_ids: VSOP_ARG_IDS,
    c0: VSOP2010_C0,
    c1: VSOP2010_C1,
    gm: DE405_GM,
    gm_sun: DE405_GM_SUN,
    eps_deg: EPS_21_41136,
    phi_arcsec: PHI_0_05188,
    planets: VSOP_PLANETS,
    validity: VALIDITY_2010,
    files: VSOP_FILES_2010,
};

/// TOP2013.
pub const TOP2013: Theory = Theory {
    theory_id: theory_id::TOP2013,
    name: "top2013",
    label: "TOP2013",
    arg_set: arg_set::TOP2013,
    param_set: param_set::INPOP10A,
    arg_count: 1,
    arg_ids: TOP_ARG_IDS,
    c0: EMPTY,
    c1: EMPTY,
    gm: INPOP10A_GM,
    gm_sun: INPOP10A_GM_SUN,
    eps_deg: EPS_21_41136,
    phi_arcsec: PHI_0_05188,
    planets: TOP_PLANETS,
    validity: VALIDITY_2013,
    files: TOP_FILES_2013,
};

/// TOP2010.
pub const TOP2010: Theory = Theory {
    theory_id: theory_id::TOP2010,
    name: "top2010",
    label: "TOP2010",
    arg_set: arg_set::TOP2010,
    param_set: param_set::DE405,
    arg_count: 1,
    arg_ids: TOP_ARG_IDS,
    c0: EMPTY,
    c1: EMPTY,
    gm: DE405_GM,
    gm_sun: DE405_GM_SUN,
    eps_deg: EPS_21_40960,
    phi_arcsec: PHI_0_05028,
    planets: TOP_PLANETS,
    validity: VALIDITY_2010,
    files: TOP_FILES_2010,
};

/// All theories in output order.
pub const ALL: [&Theory; 4] = [&VSOP2013, &VSOP2010, &TOP2013, &TOP2010];

/// Resolves a theory by CLI name.
#[must_use]
pub fn by_name(name: &str) -> Option<&'static Theory> {
    ALL.iter().copied().find(|theory| theory.name == name)
}

/// Resolves a theory by container `theory_id`.
#[must_use]
pub fn by_id(id: u16) -> Option<&'static Theory> {
    ALL.iter().copied().find(|theory| theory.theory_id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theory_ids_match_library() {
        assert_eq!(VSOP2010.theory_id, 6);
        assert_eq!(VSOP2013.theory_id, 7);
        assert_eq!(TOP2010.theory_id, 8);
        assert_eq!(TOP2013.theory_id, 9);
    }

    #[test]
    fn mu_agrees_with_vsop_tables() {
        // The VSOP `c1[13]` and the TOP `(n5 - n6)/880` describe the same
        // frequency and must agree to a few ulp.
        assert!((TOP2013.mu() - VSOP2013_C1[13]).abs() < 1e-16);
        assert!((TOP2010.mu() - VSOP2010_C1[13]).abs() < 1e-16);
    }

    #[test]
    fn body_mapping() {
        assert_eq!(body_from_planet(3), body_id::EMB);
        assert_eq!(body_from_planet(9), body_id::PLUTO);
        assert_eq!(body_from_planet(0), 0);
        assert_eq!(body_name(body_id::EMB), "EMB");
    }

    #[test]
    fn validity_windows_are_calendar_years() {
        // The README tables are calendar years: [-4000; +8000] for the 2013
        // planets and [1500; 3000] for Pluto. Treating them as offsets from
        // J2000 (the original bug) shifted every window by +2000 years.
        assert!((calendar_year_to_jd(2000.0) - 2_451_545.0).abs() < 1e-9);

        let (start, end) = VSOP2013.validity(1);
        assert!((start - 260_045.0).abs() < 1e-6, "Mercury start {start}");
        assert!((end - 4_643_045.0).abs() < 1e-6, "Mercury end {end}");

        let (start, end) = VSOP2013.validity(9);
        assert!((start - 2_268_920.0).abs() < 1e-6, "Pluto start {start}");
        assert!((end - 2_816_795.0).abs() < 1e-6, "Pluto end {end}");

        let (start, end) = VSOP2010.validity(1);
        assert!((start - 625_295.0).abs() < 1e-6);
        assert!((end - 2_816_795.0).abs() < 1e-6);
    }

    #[test]
    fn control_epochs_are_inside_every_window() {
        // The official `.ctl` files sample 1890..2000; every body must accept
        // all of it, otherwise `planetary check` cannot run at all.
        for theory in ALL {
            for &planet in theory.planets {
                let (start, end) = theory.validity(planet);
                assert!(
                    start <= 2_411_545.0 && 2_451_545.0 <= end,
                    "{} planet {planet}: [{start}, {end}] excludes the .ctl grid",
                    theory.name
                );
            }
        }
    }

    #[test]
    fn every_planet_has_a_file() {
        for theory in ALL {
            for &planet in theory.planets {
                assert!(
                    theory.file_for(planet).is_some(),
                    "{} planet {planet}",
                    theory.name
                );
            }
        }
    }
}
