//! Static description of the 36 official ELP2000-82B series files.
//!
//! This module is the single source of truth for the converter: file names,
//! layouts, native argument order, canonical argument ids, time powers,
//! trigonometric kind, expected term counts and validity.
//!
//! The native (file) argument order differs between the three layouts and is
//! *not* the order printed in the upstream README. The ELP2000-82B notice
//! (tables C, D and G) and the reference Fortran (`elp82b_1`, `elp82b_2`) are
//! authoritative:
//!
//! - layout A (ELP1–3): `D, l', l, F`
//! - layout B (ELP4–9, 22–36): `zeta, D, l', l, F`
//! - layout C table 1 (ELP10–15): `Me, V, T, Ma, J, S, U, N, D, l, F`
//! - layout C table 2 (ELP16–21): `Me, V, T, Ma, J, S, U, D, l', l, F`
//!
//! The converter reorders every term into the canonical global argument order
//! (`D, l', l, F, Me, Ve, EM, Ma, Ju, Sa, Ur, Ne, zeta`, ascending ids) and
//! records that order in the section's `arg_ids` array.

/// Fixed-width record layout of a series file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Layout A, 99 columns: `(4i3,2x,f13.5,6(2x,f10.2))`.
    A,
    /// Layout B, 45 columns: `(5i3,1x,f9.5,1x,f9.5,1x,f9.3)`.
    B,
    /// Layout C, 63 columns: `(11i3,1x,f9.5,1x,f9.5,1x,f9.3)`.
    C,
}

impl Layout {
    /// Width of one data record in bytes.
    pub const fn width(self) -> usize {
        match self {
            Layout::A => 99,
            Layout::B => 45,
            Layout::C => 63,
        }
    }

    /// Human-readable layout name for the manifest.
    pub const fn name(self) -> &'static str {
        match self {
            Layout::A => "A",
            Layout::B => "B",
            Layout::C => "C",
        }
    }
}

/// Trigonometric function of a series.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trig {
    /// `A_eff * sin(phase + sum m_i arg_i) * t^p`.
    Sine,
    /// `A_eff * cos(phase + sum m_i arg_i) * t^p`.
    Cosine,
}

impl Trig {
    /// Series-kind id used in the container section.
    pub const fn kind_id(self) -> u8 {
        match self {
            Trig::Sine => KIND_SINE,
            Trig::Cosine => KIND_COSINE,
        }
    }

    /// Human-readable kind name.
    pub const fn name(self) -> &'static str {
        match self {
            Trig::Sine => "sine",
            Trig::Cosine => "cosine",
        }
    }
}

/// Physical group of a series.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// ELP1–ELP3, main problem.
    Main,
    /// ELP4–ELP9, Earth figure perturbations.
    EarthFigure,
    /// ELP10–ELP15, planetary perturbations, table 1.
    Planetary1,
    /// ELP16–ELP21, planetary perturbations, table 2.
    Planetary2,
    /// ELP22–ELP27, tidal effects.
    Tidal,
    /// ELP28–ELP30, Moon figure perturbations.
    MoonFigure,
    /// ELP31–ELP33, relativistic perturbations.
    Relativity,
    /// ELP34–ELP36, planetary perturbations (solar eccentricity).
    SolarEccentricity,
}

impl Group {
    /// Human-readable group name.
    pub const fn name(self) -> &'static str {
        match self {
            Group::Main => "main-problem",
            Group::EarthFigure => "earth-figure",
            Group::Planetary1 => "planetary-table-1",
            Group::Planetary2 => "planetary-table-2",
            Group::Tidal => "tidal",
            Group::MoonFigure => "moon-figure",
            Group::Relativity => "relativity",
            Group::SolarEccentricity => "solar-eccentricity",
        }
    }
}

/// Global ids of the ELP fundamental arguments (architecture §5.7).
pub mod arg_id {
    /// Mean elongation `D`.
    pub const D: u8 = 0;
    /// Mean anomaly of the Sun `l'`.
    pub const LP: u8 = 1;
    /// Mean anomaly of the Moon `l`.
    pub const L: u8 = 2;
    /// Argument of latitude `F`.
    pub const F: u8 = 3;
    /// Mercury mean longitude.
    pub const ME: u8 = 4;
    /// Venus mean longitude.
    pub const VE: u8 = 5;
    /// Earth-Moon barycentre mean longitude.
    pub const EM: u8 = 6;
    /// Mars mean longitude.
    pub const MA: u8 = 7;
    /// Jupiter mean longitude.
    pub const JU: u8 = 8;
    /// Saturn mean longitude.
    pub const SA: u8 = 9;
    /// Uranus mean longitude.
    pub const UR: u8 = 10;
    /// Neptune mean longitude.
    pub const NE: u8 = 11;
    /// Precession argument `zeta`.
    pub const ZETA: u8 = 12;
}

/// Description of one raw ELP file and the section built from it.
#[derive(Clone, Copy, Debug)]
pub struct FileSpec {
    /// File number 1..=36.
    pub number: u8,
    /// File name (`ELP1` … `ELP36`).
    pub name: &'static str,
    /// Record layout.
    pub layout: Layout,
    /// Physical group.
    pub group: Group,
    /// Coordinate component: 1 longitude, 2 latitude, 3 distance.
    pub coord: u8,
    /// Amplitude time power (`alpha` in the section).
    pub t_power: u8,
    /// Trigonometric function of the series.
    pub trig: Trig,
    /// Highest power of `t` in the fundamental arguments.
    pub arg_max_power: u8,
    /// Whether the file has a period column in years.
    pub has_period: bool,
    /// Number of auxiliary derivative coefficients per term (main only).
    pub coef_count: u8,
    /// Number of calibration partials per term (main only).
    pub cal_count: u8,
    /// Expected number of terms (records minus the header line).
    pub expected_terms: usize,
    /// Exact first-line text.
    pub header: &'static str,
    /// Native argument ids, in file column order.
    pub native_arg_ids: &'static [u8],
    /// Canonical argument ids, ascending, in container multiplier order.
    pub arg_ids: &'static [u8],
}

/// Canonical argument order for every group.
const ARGS_MAIN: [u8; 4] = [arg_id::D, arg_id::LP, arg_id::L, arg_id::F];
const ARGS_LUNAR: [u8; 5] = [arg_id::D, arg_id::LP, arg_id::L, arg_id::F, arg_id::ZETA];
const ARGS_PLANETARY1: [u8; 11] = [
    arg_id::D,
    arg_id::L,
    arg_id::F,
    arg_id::ME,
    arg_id::VE,
    arg_id::EM,
    arg_id::MA,
    arg_id::JU,
    arg_id::SA,
    arg_id::UR,
    arg_id::NE,
];
const ARGS_PLANETARY2: [u8; 11] = [
    arg_id::D,
    arg_id::LP,
    arg_id::L,
    arg_id::F,
    arg_id::ME,
    arg_id::VE,
    arg_id::EM,
    arg_id::MA,
    arg_id::JU,
    arg_id::SA,
    arg_id::UR,
];

const NATIVE_MAIN: [u8; 4] = [arg_id::D, arg_id::LP, arg_id::L, arg_id::F];
const NATIVE_LUNAR: [u8; 5] = [arg_id::ZETA, arg_id::D, arg_id::LP, arg_id::L, arg_id::F];
const NATIVE_PLANETARY1: [u8; 11] = [
    arg_id::ME,
    arg_id::VE,
    arg_id::EM,
    arg_id::MA,
    arg_id::JU,
    arg_id::SA,
    arg_id::UR,
    arg_id::NE,
    arg_id::D,
    arg_id::L,
    arg_id::F,
];
const NATIVE_PLANETARY2: [u8; 11] = [
    arg_id::ME,
    arg_id::VE,
    arg_id::EM,
    arg_id::MA,
    arg_id::JU,
    arg_id::SA,
    arg_id::UR,
    arg_id::D,
    arg_id::LP,
    arg_id::L,
    arg_id::F,
];

/// Header text of every series, indexed by file number minus one.
const HEADERS: [&str; 36] = [
    "MAIN PROBLEM. LONGITUDE(SINE)",
    "MAIN PROBLEM. LATITUDE(SINE)",
    "MAIN PROBLEM. DISTANCE(COSINE)",
    "EARTH FIGURE PERTURBATIONS. LONGITUDE",
    "EARTH FIGURE PERTURBATIONS. LATITUDE",
    "EARTH FIGURE PERTURBATIONS. DISTANCE",
    "EARTH FIGURE PERTURBATIONS. LONGITUDE/T",
    "EARTH FIGURE PERTURBATIONS. LATITUDE/T",
    "EARTH FIGURE PERTURBATIONS. DISTANCE/T",
    "PLANETARY PERTURBATIONS. TABLE 1. LONGITUDE",
    "PLANETARY PERTURBATIONS. TABLE 1. LATITUDE",
    "PLANETARY PERTURBATIONS. TABLE 1. DISTANCE",
    "PLANETARY PERTURBATIONS. TABLE1. LONGITUDE/T",
    "PLANETARY PERTURBATIONS. TABLE 1. LATITUDE/T",
    "PLANETARY PERTURBATIONS. TABLE 1. DISTANCE/T",
    "PLANETARY PERTURBATIONS. TABLE 2. LONGITUDE",
    "PLANETARY PERTURBATIONS. TABLE 2. LATITUDE",
    "PLANETARY PERTURBATIONS. TABLE 2. DISTANCE",
    "PLANETARY PERTURBATIONS. TABLE 2. LONGITUDE/T",
    "PLANETARY PERTURBATIONS. TABLE 2. LATITUDE/T",
    "PLANETARY PERTURBATIONS. TABLE 2. DISTANCE/T",
    "TIDAL EFFECTS.LONGITUDE",
    "TIDAL EFFECTS.LATITUDE",
    "TIDAL EFFECTS.DISTANCE",
    "TIDAL EFFECTS.LONGITUDE/T",
    "TIDAL EFFECTS.LATITUDE/T",
    "TIDAL EFFECTS.DISTANCE/T",
    "MOON FIGURE PERTURBATIONS.LONGITUDE",
    "MOON FIGURE PERTURBATIONS.LATITUDE",
    "MOON FIGURE PERTURBATIONS.DISTANCE",
    "RELATIVISTIC PERTURBATIONS.LONGITUDE",
    "RELATIVISTIC PERTURBATIONS.LATITUDE",
    "RELATIVISTIC PERTURBATIONS.DISTANCE",
    "PLANETARY PERTURBATIONS(SOLAR ECCENTRICITY).LONGITUDE",
    "PLANETARY PERTURBATIONS(SOLAR ECCENTRICITY).LATITUDE",
    "PLANETARY PERTURBATIONS(SOLAR ECCENTRICITY).DISTANCE",
];

/// Expected term count of every series, indexed by file number minus one.
const TERMS: [usize; 36] = [
    1023, 918, 704, 347, 316, 237, 14, 11, 8, 14328, 5233, 6631, 4384, 833, 1715, 170, 150, 114,
    226, 188, 169, 3, 2, 2, 6, 4, 5, 20, 12, 14, 11, 4, 10, 28, 13, 19,
];

const fn name_for(number: u8) -> &'static str {
    match number {
        1 => "ELP1",
        2 => "ELP2",
        3 => "ELP3",
        4 => "ELP4",
        5 => "ELP5",
        6 => "ELP6",
        7 => "ELP7",
        8 => "ELP8",
        9 => "ELP9",
        10 => "ELP10",
        11 => "ELP11",
        12 => "ELP12",
        13 => "ELP13",
        14 => "ELP14",
        15 => "ELP15",
        16 => "ELP16",
        17 => "ELP17",
        18 => "ELP18",
        19 => "ELP19",
        20 => "ELP20",
        21 => "ELP21",
        22 => "ELP22",
        23 => "ELP23",
        24 => "ELP24",
        25 => "ELP25",
        26 => "ELP26",
        27 => "ELP27",
        28 => "ELP28",
        29 => "ELP29",
        30 => "ELP30",
        31 => "ELP31",
        32 => "ELP32",
        33 => "ELP33",
        34 => "ELP34",
        35 => "ELP35",
        36 => "ELP36",
        _ => "ELP?",
    }
}

const fn layout_for(number: u8) -> Layout {
    if number <= 3 {
        Layout::A
    } else if number <= 21 && number >= 10 {
        Layout::C
    } else {
        Layout::B
    }
}

const fn group_for(number: u8) -> Group {
    match number {
        1..=3 => Group::Main,
        4..=9 => Group::EarthFigure,
        10..=15 => Group::Planetary1,
        16..=21 => Group::Planetary2,
        22..=27 => Group::Tidal,
        28..=30 => Group::MoonFigure,
        31..=33 => Group::Relativity,
        _ => Group::SolarEccentricity,
    }
}

const fn t_power_for(number: u8) -> u8 {
    match number {
        7..=9 | 13..=15 | 19..=21 | 25..=27 => 1,
        34..=36 => 2,
        _ => 0,
    }
}

/// Builds one file specification from its number.
const fn make(number: u8) -> FileSpec {
    let group = group_for(number);
    let (native, canonical): (&'static [u8], &'static [u8]) = match group {
        Group::Main => (&NATIVE_MAIN, &ARGS_MAIN),
        Group::EarthFigure
        | Group::Tidal
        | Group::MoonFigure
        | Group::Relativity
        | Group::SolarEccentricity => (&NATIVE_LUNAR, &ARGS_LUNAR),
        Group::Planetary1 => (&NATIVE_PLANETARY1, &ARGS_PLANETARY1),
        Group::Planetary2 => (&NATIVE_PLANETARY2, &ARGS_PLANETARY2),
    };
    let main = matches!(group, Group::Main);
    FileSpec {
        number,
        name: name_for(number),
        layout: layout_for(number),
        group,
        coord: (number - 1) % 3 + 1,
        t_power: t_power_for(number),
        trig: if number == 3 {
            Trig::Cosine
        } else {
            Trig::Sine
        },
        arg_max_power: if main { 4 } else { 1 },
        has_period: !matches!(layout_for(number), Layout::A),
        coef_count: if main { 6 } else { 0 },
        cal_count: if main { 5 } else { 0 },
        expected_terms: TERMS[(number - 1) as usize],
        header: HEADERS[(number - 1) as usize],
        native_arg_ids: native,
        arg_ids: canonical,
    }
}

const fn make_all() -> [FileSpec; 36] {
    let mut files = [make(1); 36];
    let mut index = 0;
    while index < 36 {
        files[index] = make((index + 1) as u8);
        index += 1;
    }
    files
}

/// All 36 series in file order.
pub const FILES: [FileSpec; 36] = make_all();

/// Total number of terms in the official archive.
pub const TOTAL_TERMS: usize = 37_872;

/// Total number of sections (one per raw file).
pub const TOTAL_SECTIONS: usize = 36;

/// Expected number of terms per group.
pub const fn group_terms(group: Group) -> usize {
    match group {
        Group::Main => 2_645,
        Group::EarthFigure => 933,
        Group::Planetary1 => 33_124,
        Group::Planetary2 => 1_017,
        Group::Tidal => 22,
        Group::MoonFigure => 46,
        Group::Relativity => 25,
        Group::SolarEccentricity => 60,
    }
}

/// Looks up a file by series id (`1..=36`).
pub fn file(number: u8) -> Option<&'static FileSpec> {
    FILES.get(usize::from(number).checked_sub(1)?)
}

/// Canonical position of every native argument column.
///
/// The returned vector has the same length as `spec.native_arg_ids`; entry `i`
/// is the index in `spec.arg_ids` where the native column `i` is stored.
pub fn canonical_order(spec: &FileSpec) -> Vec<usize> {
    spec.native_arg_ids
        .iter()
        .map(|native| {
            spec.arg_ids
                .iter()
                .position(|canonical| canonical == native)
                .expect("file spec argument ids are internally consistent")
        })
        .collect()
}

// Container constants that belong to the theory description.
/// `theory_id` for ELP2000-82B.
pub const THEORY_ID: u16 = 10;
/// `body_id` for the Moon.
pub const BODY_ID: u16 = 12;
/// `frame` id for the geocentric ecliptic J2000 frame.
pub const FRAME_ID: u8 = 4;
/// `coordinate_system` id for LBR.
pub const COORDINATE_SYSTEM_ID: u8 = 2;
/// `units` id for arcseconds and kilometres.
pub const UNITS_ID: u16 = 4;
/// `time_scale` id for TDB.
pub const TIME_SCALE_ID: u8 = 1;
/// `arg_set` id for ELP2000-82B.
pub const ARG_SET_ID: u8 = 1;
/// `param_set` id for the ELP2000-82B DE200/LE200 fit.
pub const PARAM_SET_ID: u8 = 1;
/// Section series-kind id for sine series.
pub const KIND_SINE: u8 = 2;
/// Section series-kind id for cosine series.
pub const KIND_COSINE: u8 = 3;
/// `term_schema` id for the SoA term bank.
pub const TERM_SCHEMA_SOA: u16 = 3;

/// `JD_J2000`, the ELP epoch.
pub const JD_J2000: f64 = 2_451_545.0;
/// Conservative validity half-width around J2000, in Julian years.
///
/// The official ELP2000-82B notice does not publish a validity interval. The
/// theory is explicitly intended for historical times and its arguments are
/// fourth-degree polynomials. The converter therefore records a conservative
/// `J2000 ± 4000` Julian-year window and marks it in the manifest; it is a
/// project policy, not an upstream guarantee.
pub const VALIDITY_YEARS: f64 = 4_000.0;
/// Days per Julian year.
pub const DAYS_PER_JULIAN_YEAR: f64 = 365.25;

/// Validity window as `(start_jd, end_jd)`.
pub fn validity() -> (f64, f64) {
    let half_width = VALIDITY_YEARS * DAYS_PER_JULIAN_YEAR;
    (JD_J2000 - half_width, JD_J2000 + half_width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_match_the_archive() {
        let total: usize = FILES.iter().map(|file| file.expected_terms).sum();
        assert_eq!(total, TOTAL_TERMS);
        assert_eq!(FILES.len(), TOTAL_SECTIONS);

        let groups = [
            Group::Main,
            Group::EarthFigure,
            Group::Planetary1,
            Group::Planetary2,
            Group::Tidal,
            Group::MoonFigure,
            Group::Relativity,
            Group::SolarEccentricity,
        ];
        for group in groups {
            let count: usize = FILES
                .iter()
                .filter(|file| file.group == group)
                .map(|file| file.expected_terms)
                .sum();
            assert_eq!(count, group_terms(group), "{}", group.name());
        }
    }

    #[test]
    fn layouts_and_powers_are_correct() {
        assert_eq!(FILES[0].layout, Layout::A);
        assert_eq!(FILES[3].layout, Layout::B);
        assert_eq!(FILES[9].layout, Layout::C);
        assert_eq!(FILES[33].layout, Layout::B);
        assert_eq!(FILES[2].trig, Trig::Cosine);
        assert_eq!(FILES[6].t_power, 1);
        assert_eq!(FILES[33].t_power, 2);
        assert_eq!(FILES[0].arg_max_power, 4);
        assert_eq!(FILES[4].arg_max_power, 1);
    }

    #[test]
    fn native_arguments_are_permutations_of_canonical() {
        for file in &FILES {
            let order = canonical_order(file);
            let mut seen = vec![false; file.arg_ids.len()];
            for index in order {
                assert!(!seen[index], "duplicate mapping in {}", file.name);
                seen[index] = true;
            }
            assert!(seen.into_iter().all(|value| value));
        }
    }
}
