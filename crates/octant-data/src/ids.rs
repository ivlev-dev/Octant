//! Stable numeric identifiers used by the container format.
//!
//! The enums in this module wrap the numeric identifiers stored in `.octant`
//! headers and section records. Their discriminants are part of the wire
//! format and never change; each enum is `#[non_exhaustive]` and converts both
//! ways with `id()` / `from_id()`, where `from_id` returns `None` for values
//! unknown to this crate.
//!
//! The constant modules ([`theory_id`], [`body_id`], [`argument_id`],
//! [`calibration_param_id`], [`arg_set`], [`param_set`] and
//! [`calibration_kind`]) expose the raw `u16`/`u8` identifiers. Numeric ranges
//! are validated by the container parser, but semantic acceptance (whether a
//! given theory accepts a body or argument) belongs to the theory crates.
//!
//! # Example
//!
//! ```
//! use octant_data::ids::{CoordinateSystem, TimeUnit, Units};
//!
//! assert_eq!(CoordinateSystem::from_id(1), Some(CoordinateSystem::Xyz));
//! assert_eq!(CoordinateSystem::Xyz.dimensions(), 3);
//! assert_eq!(Units::from_id(1), Some(Units::AuRad));
//! assert_eq!(TimeUnit::from_id(1), Some(TimeUnit::Millennium));
//! assert_eq!(TimeUnit::from_id(0), None);
//! ```

/// Theory identifiers.
///
/// Values are stable container identifiers (`Header::theory_id`). Variants
/// marked future are reserved for formats not yet accepted by this crate.
pub mod theory_id {
    /// VSOP87 variant A (heliocentric ecliptic J2000, XYZ, includes EMB).
    pub const VSOP87A: u16 = 1;
    /// VSOP87 variant B (heliocentric ecliptic J2000, LBR).
    pub const VSOP87B: u16 = 2;
    /// VSOP87 variant C (heliocentric ecliptic of date, XYZ).
    pub const VSOP87C: u16 = 3;
    /// VSOP87 variant D (heliocentric ecliptic of date, LBR).
    pub const VSOP87D: u16 = 4;
    /// VSOP87 variant E (barycentric ecliptic J2000, XYZ, includes Sun).
    pub const VSOP87E: u16 = 5;
    /// VSOP2010 (future).
    pub const VSOP2010: u16 = 6;
    /// VSOP2013 (future).
    pub const VSOP2013: u16 = 7;
    /// TOP2010 (future).
    pub const TOP2010: u16 = 8;
    /// TOP2013 (future).
    pub const TOP2013: u16 = 9;
    /// ELP2000-82B lunar theory.
    pub const ELP2000_82B: u16 = 10;
    /// ELP/MPP02 lunar theory.
    pub const ELP_MPP02: u16 = 11;
    /// JPL DE kernels (future).
    pub const JPL_DE: u16 = 12;
}

/// Global body identifiers.
///
/// Values are stable across theories; identifiers `100` and above are reserved
/// for satellites and other bodies not listed here.
pub mod body_id {
    /// Mercury.
    pub const MERCURY: u16 = 1;
    /// Venus.
    pub const VENUS: u16 = 2;
    /// Earth.
    pub const EARTH: u16 = 3;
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
    /// Earth-Moon barycentre.
    pub const EMB: u16 = 9;
    /// Sun.
    pub const SUN: u16 = 10;
    /// Pluto.
    pub const PLUTO: u16 = 11;
    /// Moon.
    pub const MOON: u16 = 12;
    // Identifiers 100 and above are reserved for satellites and other bodies.
}

/// Coordinate system stored in a section.
///
/// The enum is `#[non_exhaustive]` because future container revisions may add
/// coordinate systems; the numeric discriminants are stable.
#[repr(u8)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CoordinateSystem {
    /// Cartesian `x`, `y`, `z`.
    Xyz = 1,
    /// Spherical `longitude`, `latitude`, `radius`.
    Lbr = 2,
    /// Elliptic elements (future).
    Elements = 3,
}

impl CoordinateSystem {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            1 => Some(Self::Xyz),
            2 => Some(Self::Lbr),
            3 => Some(Self::Elements),
            _ => None,
        }
    }

    /// Number of coordinate components in this system.
    ///
    /// `Xyz` and `Lbr` have three components (`x/y/z` or
    /// `longitude/latitude/radius`); `Elements` has six.
    #[must_use]
    pub const fn dimensions(self) -> u8 {
        match self {
            Self::Xyz | Self::Lbr => 3,
            Self::Elements => 6,
        }
    }
}

/// Units of a section.
///
/// The identifiers are stable; the enum is `#[non_exhaustive]` to allow future
/// unit combinations. `AuRad` means positions in au and angles in radians,
/// `KmRad` positions in km and angles in radians, and `ArcsecKm` angles in
/// arcseconds with positions in km (the ELP convention).
#[repr(u16)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Units {
    /// Astronomical units and radians.
    AuRad = 1,
    /// Astronomical units, radians and dimensionless elliptic elements.
    AuRadElements = 2,
    /// Kilometres and radians.
    KmRad = 3,
    /// Arcseconds and kilometres (ELP lunar theories, future).
    ArcsecKm = 4,
}

impl Units {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u16 {
        self as u16
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u16) -> Option<Self> {
        match id {
            1 => Some(Self::AuRad),
            2 => Some(Self::AuRadElements),
            3 => Some(Self::KmRad),
            4 => Some(Self::ArcsecKm),
            _ => None,
        }
    }
}

/// Time scale of a section's validity interval and series.
///
/// The enum is `#[non_exhaustive]`. The container stores the raw identifier in
/// the section; theory crates decide which scale they accept.
#[repr(u8)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimeScale {
    /// Barycentric dynamical time.
    Tdb = 1,
    /// Terrestrial time.
    Tt = 2,
    /// Coordinated universal time.
    Utc = 3,
}

impl TimeScale {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            1 => Some(Self::Tdb),
            2 => Some(Self::Tt),
            3 => Some(Self::Utc),
            _ => None,
        }
    }
}

/// Kind of series stored in a section.
///
/// The meaning of a kind depends on the section's bank kind. Analytical
/// sections use kinds `1..=3`; numerical sections use `4..=8`. The enum is
/// `#[non_exhaustive]`.
///
/// For analytical banks, `LinearView` sections must use `Sine` (`2`), and
/// `MultiArgView` sections accept either `Sine` (`2`, sine terms) or
/// `MultiArgCosine` (`3`, cosine terms); the parser rejects other
/// combinations with [`crate::DataError::UnsupportedSeriesKind`].
#[repr(u8)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SeriesKind {
    /// Cosine series `A * cos(B + C*T) * T^alpha`.
    Cosine = 1,
    /// Linear `S*sin(F) + C*cos(F)` or multi-argument sine.
    Sine = 2,
    /// Multi-argument cosine series `A * cos(B + Σ m_j*arg_j) * T^alpha`.
    MultiArgCosine = 3,
    /// Chebyshev polynomial segments (numeric encodings 1..=3).
    Chebyshev = 4,
    /// Tabular state history interpolation (numeric encoding 4).
    Tabular = 5,
    /// Modified divided differences (numeric encoding 5).
    Mda = 6,
    /// Two-body Kepler propagation (numeric encoding 6).
    Kepler = 7,
    /// Precessing conic or equinoctial elements (numeric encoding 7).
    Elements = 8,
}

impl SeriesKind {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            1 => Some(Self::Cosine),
            2 => Some(Self::Sine),
            3 => Some(Self::MultiArgCosine),
            4 => Some(Self::Chebyshev),
            5 => Some(Self::Tabular),
            6 => Some(Self::Mda),
            7 => Some(Self::Kepler),
            8 => Some(Self::Elements),
            _ => None,
        }
    }
}

/// Term record schema.
///
/// Format v6 uses the universal schema `9`: analytical banks use `OCTBANK5`
/// (`bank_version = 5`) and numerical banks use `OCTNUM5`
/// (`bank_version = 5`). Legacy schema `8` is rejected. The enum is
/// `#[non_exhaustive]` to allow future schemas.
#[repr(u16)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TermSchema {
    /// Universal v6 bank schema (`OCTBANK5` or `OCTNUM5`).
    UniversalV6 = 9,
}

impl TermSchema {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u16 {
        self as u16
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u16) -> Option<Self> {
        match id {
            9 => Some(Self::UniversalV6),
            _ => None,
        }
    }
}

/// Kind of bank referenced by a section (`bank_kind` in the section record).
#[repr(u8)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BankKind {
    /// Analytical trigonometric bank (`OCTBANK5`).
    Analytical = 1,
    /// Numerical ephemeris bank (`OCTNUM5`).
    Numerical = 2,
    /// Small-body catalog bank (`OCTCAT1`).
    Catalog = 3,
    /// Auxiliary table bank (`OCTAUX1`, reserved shell).
    AuxTable = 4,
}

impl BankKind {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            1 => Some(Self::Analytical),
            2 => Some(Self::Numerical),
            3 => Some(Self::Catalog),
            4 => Some(Self::AuxTable),
            _ => None,
        }
    }
}

/// Orbit class stored in the catalog SoA `orbit_class` column.
///
/// The enum is `#[non_exhaustive]`; values `0..=5` are defined in v6.
#[repr(u8)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OrbitClass {
    /// Unknown class.
    Unknown = 0,
    /// Asteroid.
    Asteroid = 1,
    /// Comet.
    Comet = 2,
    /// Trans-Neptunian object.
    Tno = 3,
    /// Centaur.
    Centaur = 4,
    /// Other small body.
    Other = 5,
}

impl OrbitClass {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::Unknown),
            1 => Some(Self::Asteroid),
            2 => Some(Self::Comet),
            3 => Some(Self::Tno),
            4 => Some(Self::Centaur),
            5 => Some(Self::Other),
            _ => None,
        }
    }
}

/// Kind of a catalog key-index entry.
#[repr(u8)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CatalogKeyKind {
    /// Display/primary name.
    Name = 0,
    /// Designation (for example `1977 UB`).
    Designation = 1,
    /// Packed MPC designation.
    PackedMpc = 2,
    /// Alias (for example `95P/Chiron`).
    Alias = 3,
}

impl CatalogKeyKind {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::Name),
            1 => Some(Self::Designation),
            2 => Some(Self::PackedMpc),
            3 => Some(Self::Alias),
            _ => None,
        }
    }
}

/// Kind of a catalog id-index entry.
#[repr(u8)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CatalogIdKind {
    /// Primary SPK/NAIF identifier (eight digits in the current catalog).
    PrimarySpk = 0,
    /// Legacy seven-digit SPK identifier.
    LegacySpk = 1,
    /// MPC number.
    Mpc = 2,
    /// Other identifier.
    Other = 3,
}

impl CatalogIdKind {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::PrimarySpk),
            1 => Some(Self::LegacySpk),
            2 => Some(Self::Mpc),
            3 => Some(Self::Other),
            _ => None,
        }
    }
}

/// Service identifiers stored in `section.series_id` for service sections.
///
/// `0` is reserved (forbidden for service sections); `1..=5` are assigned to
/// the known services, other values are reserved for future services.
pub mod service_id {
    /// Small-body catalog (`OCTCAT1`).
    pub const CATALOG: u32 = 1;
    /// Earth orientation parameters table.
    pub const EOP: u32 = 2;
    /// Leap-second table.
    pub const LEAP_SECONDS: u32 = 3;
    /// PCK orientation table.
    pub const PCK_ORIENTATION: u32 = 4;
    /// Star catalog.
    pub const STAR_CATALOG: u32 = 5;
}

/// Encoding of a numerical bank (`OCTNUM5` header offset 14).
#[repr(u16)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NumericEncoding {
    /// Uniform-grid fixed-order Chebyshev records (SPK types 2/3).
    ChebUniformFixed = 1,
    /// Descriptor-selected Chebyshev records (SPK type 14).
    ChebTable = 2,
    /// Uniform-grid velocity Chebyshev records (SPK type 20).
    ChebVelocity = 3,
    /// Tabular Lagrange/Hermite state history (SPK types 8/9/12/13/18).
    Tabular = 4,
    /// Modified divided differences (SPK types 1/21).
    Mda = 5,
    /// Two-body Kepler propagation (SPK type 5).
    Kepler = 6,
    /// Precessing conic or equinoctial elements (SPK types 15/17).
    Elements = 7,
}

impl NumericEncoding {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u16 {
        self as u16
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u16) -> Option<Self> {
        match id {
            1 => Some(Self::ChebUniformFixed),
            2 => Some(Self::ChebTable),
            3 => Some(Self::ChebVelocity),
            4 => Some(Self::Tabular),
            5 => Some(Self::Mda),
            6 => Some(Self::Kepler),
            7 => Some(Self::Elements),
            _ => None,
        }
    }

    /// Returns the expected section series kind for this encoding.
    #[must_use]
    pub const fn series_kind(self) -> SeriesKind {
        match self {
            Self::ChebUniformFixed | Self::ChebTable | Self::ChebVelocity => SeriesKind::Chebyshev,
            Self::Tabular => SeriesKind::Tabular,
            Self::Mda => SeriesKind::Mda,
            Self::Kepler => SeriesKind::Kepler,
            Self::Elements => SeriesKind::Elements,
        }
    }
}

/// Independent variable `T` of an analytical term bank or the time base of a
/// numerical bank.
///
/// The container never guesses the time base: the section stores it and the
/// theory crate computes `T` before evaluating an analytical bank, while
/// numerical banks store epochs as TDB seconds past J2000. The enum is
/// `#[non_exhaustive]`.
#[repr(u8)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimeUnit {
    /// Julian millennium, `T = (JD - 2451545.0) / 365250` (VSOP87, VSOP/TOP).
    Millennium = 1,
    /// Julian century, `T = (JD - 2451545.0) / 36525` (ELP2000-82B).
    Century = 2,
    /// TDB seconds past J2000.0, used by numerical banks.
    TdbSecond = 3,
}

impl TimeUnit {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            1 => Some(Self::Millennium),
            2 => Some(Self::Century),
            3 => Some(Self::TdbSecond),
            _ => None,
        }
    }
}

/// Layout selector of an analytical term bank (`bank_mode` in the section).
///
/// Analytical sections use values `1..=3`; numerical sections store a
/// [`NumericEncoding`] identifier in the same field. The enum is
/// `#[non_exhaustive]`. The parser checks that `bank_mode` agrees with the bank
/// flags; disagreement is reported as [`crate::DataError::BadBankMode`].
#[repr(u8)]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BankMode {
    /// Linear terms whose `(phi0, phi1)` pairs live in one body-level table.
    LinearShared = 1,
    /// Linear terms that store their own `phi0`/`phi1` planes.
    LinearPerTerm = 2,
    /// Multi-argument terms with `A`, `B`, `m` and optional coefs/cal/period.
    MultiArg = 3,
}

impl BankMode {
    /// Returns the numeric container identifier.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Converts a numeric identifier, returning `None` when unknown.
    #[must_use]
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            1 => Some(Self::LinearShared),
            2 => Some(Self::LinearPerTerm),
            3 => Some(Self::MultiArg),
            _ => None,
        }
    }
}

/// Fundamental argument identifiers used by analytical sections.
///
/// The identifiers are global and stable across theories; a section lists the
/// ones it uses in `arg_ids` and stores multipliers in that order. The count of
/// defined identifiers is [`COUNT`](argument_id::COUNT) (`19`).
pub mod argument_id {
    /// Moon's mean elongation `D`.
    pub const D: u8 = 0;
    /// Moon's mean anomaly `l'` (`lp`).
    pub const LP: u8 = 1;
    /// Moon's mean longitude `l`.
    pub const L: u8 = 2;
    /// Moon's argument of latitude `F`.
    pub const F: u8 = 3;
    /// Mercury mean longitude.
    pub const MERCURY: u8 = 4;
    /// Venus mean longitude.
    pub const VENUS: u8 = 5;
    /// Earth–Moon barycentre mean longitude.
    pub const EARTH_MOON: u8 = 6;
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
    /// Precession argument `ζ` (`zeta`).
    pub const ZETA: u8 = 12;
    /// Vesta mean longitude (VSOP2010/2013).
    pub const VESTA: u8 = 13;
    /// Iris mean longitude (VSOP2010/2013).
    pub const IRIS: u8 = 14;
    /// Bamberga mean longitude (VSOP2010/2013).
    pub const BAMBERGA: u8 = 15;
    /// Ceres mean longitude (VSOP2010/2013).
    pub const CERES: u8 = 16;
    /// Pallas mean longitude (VSOP2010/2013).
    pub const PALLAS: u8 = 17;
    /// Jupiter–Saturn beat frequency `μ` (Pluto in VSOP, all TOP bodies).
    pub const MU: u8 = 18;
    /// Number of defined argument identifiers.
    pub const COUNT: usize = 19;
}

/// Calibration parameter identifiers used by analytical sections.
///
/// The identifiers index the `cal_param_ids` array of a section and the
/// `partials` plane of a multi-argument bank.
pub mod calibration_param_id {
    /// `DELNU` (ELP82B).
    pub const DELNU: u8 = 0;
    /// `DELNP` (ELP82B).
    pub const DELNP: u8 = 1;
    /// `DELG` (ELP82B).
    pub const DELG: u8 = 2;
    /// `DELE` (ELP82B).
    pub const DELE: u8 = 3;
    /// `DELEP` (ELP82B).
    pub const DELEP: u8 = 4;
    /// Number of defined calibration parameters.
    pub const COUNT: usize = 5;
}

/// Catalogs of fundamental arguments (`arg_set`).
pub mod arg_set {
    /// Theory-specific or custom argument set.
    pub const CUSTOM: u8 = 0;
    /// ELP2000-82B argument set.
    pub const ELP2000_82B: u8 = 1;
    /// ELP/MPP02 argument set.
    pub const ELP_MPP02: u8 = 2;
    /// VSOP2013 argument set.
    pub const VSOP2013: u8 = 3;
    /// VSOP2010 argument set.
    pub const VSOP2010: u8 = 4;
    /// TOP2013 argument set.
    pub const TOP2013: u8 = 5;
    /// TOP2010 argument set.
    pub const TOP2010: u8 = 6;
}

/// Parameter-set selectors (`param_set`).
pub mod param_set {
    /// Fixed by the theory; no calibration.
    pub const THEORY: u8 = 0;
    /// ELP2000-82B with DE200/LE200 constants.
    pub const ELP82B_DE200: u8 = 1;
    /// ELP/MPP02 with LLR constants.
    pub const MPP02_LLR: u8 = 2;
    /// ELP/MPP02 with DE405 constants.
    pub const MPP02_DE405: u8 = 3;
    /// ELP/MPP02 with DE406 constants.
    pub const MPP02_DE406: u8 = 4;
    /// Planetary masses of INPOP10a (VSOP2013, TOP2013).
    pub const INPOP10A: u8 = 5;
    /// Planetary masses of DE405 (VSOP2010, TOP2010).
    pub const DE405: u8 = 6;
}

/// Calibration kinds (`cal_kind`).
pub mod calibration_kind {
    /// No calibration data.
    pub const NONE: u8 = 0;
    /// ELP2000-82B main-problem calibration.
    pub const ELP82B_MAIN: u8 = 1;
}

/// Converts a container frame identifier into an [`octant_core::Frame`].
///
/// Returns `None` for unknown identifiers; equivalent to
/// [`octant_core::Frame::from_id`].
#[must_use]
pub const fn frame_from_id(id: u8) -> Option<octant_core::Frame> {
    octant_core::Frame::from_id(id)
}

/// Container frame identifier for geocentric ecliptic coordinates referred to
/// the J2000.0 equinox (ELP82B and later lunar theories).
///
/// Matches [`octant_core::Frame::GeocentricEclipticJ2000`] in the container
/// format (numeric value `4`).
pub const FRAME_GEOCENTRIC_ECLIPTIC_J2000: u8 = octant_core::Frame::GeocentricEclipticJ2000.id();

/// Container frame identifier for ICRF/J2000 equatorial coordinates (JPL DE
/// numerical ephemerides).
pub const FRAME_ICRF_EQUATORIAL_J2000: u8 = octant_core::Frame::IcrfEquatorialJ2000.id();

/// Section `frame_scheme`: Octant legacy frame identifier.
pub const FRAME_SCHEME_OCTANT: u8 = 0;
/// Section `frame_scheme`: NAIF frame identifier.
pub const FRAME_SCHEME_NAIF: u8 = 1;

/// Returns whether `id` is a frame identifier known to the container format.
///
/// Known identifiers are the contiguous range `1..=5`.
#[must_use]
pub const fn frame_id_known(id: u8) -> bool {
    matches!(id, 1..=FRAME_ICRF_EQUATORIAL_J2000)
}

/// Returns the container frame identifier for a [`octant_core::Frame`].
///
/// This is the inverse of [`frame_from_id`] and calls
/// [`octant_core::Frame::id`].
#[must_use]
pub const fn frame_id(frame: octant_core::Frame) -> u8 {
    frame.id()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_ids_roundtrip() {
        for id in 1..=3 {
            let system = CoordinateSystem::from_id(id).expect("known coordinate system");
            assert_eq!(system.id(), id);
            let scale = TimeScale::from_id(id).expect("known time scale");
            assert_eq!(scale.id(), id);
            if id <= 4 {
                let kind = SeriesKind::from_id(id).expect("known series kind");
                assert_eq!(kind.id(), id);
            }
        }
        for id in 4..=8 {
            let kind = SeriesKind::from_id(id).expect("known series kind");
            assert_eq!(kind.id(), id);
        }
        for id in 1..=4 {
            let units = Units::from_id(id).expect("known units");
            assert_eq!(units.id(), id);
        }
        let schema = TermSchema::from_id(9).expect("known term schema");
        assert_eq!(schema, TermSchema::UniversalV6);
        assert_eq!(schema.id(), 9);
        for id in 1_u8..=3 {
            let unit = TimeUnit::from_id(id).expect("known time unit");
            assert_eq!(unit.id(), id);
            assert_eq!(
                unit,
                match id {
                    1 => TimeUnit::Millennium,
                    2 => TimeUnit::Century,
                    _ => TimeUnit::TdbSecond,
                }
            );
        }
        for id in 1_u8..=3 {
            let mode = BankMode::from_id(id).expect("known bank mode");
            assert_eq!(mode.id(), id);
        }
        for id in 1_u8..=4 {
            let kind = BankKind::from_id(id).expect("known bank kind");
            assert_eq!(kind.id(), id);
        }
        for id in 0_u8..=5 {
            let class = OrbitClass::from_id(id).expect("known orbit class");
            assert_eq!(class.id(), id);
        }
        assert_eq!(OrbitClass::from_id(6), None);
        for id in 0_u8..=3 {
            let kind = CatalogKeyKind::from_id(id).expect("known catalog key kind");
            assert_eq!(kind.id(), id);
            let id_kind = CatalogIdKind::from_id(id).expect("known catalog id kind");
            assert_eq!(id_kind.id(), id);
        }
        assert_eq!(CatalogKeyKind::from_id(4), None);
        assert_eq!(CatalogIdKind::from_id(4), None);
        assert_eq!(service_id::CATALOG, 1);
        for id in 1_u16..=7 {
            let encoding = NumericEncoding::from_id(id).expect("known encoding");
            assert_eq!(encoding.id(), id);
            assert!(SeriesKind::from_id(encoding.series_kind().id()).is_some());
        }
        assert_eq!(TimeUnit::from_id(0), None);
        assert_eq!(BankMode::from_id(0), None);
        assert_eq!(BankMode::from_id(4), None);
        assert_eq!(BankMode::from_id(5), None);
        assert_eq!(BankKind::from_id(0), None);
        assert_eq!(BankKind::from_id(5), None);
        assert_eq!(NumericEncoding::from_id(0), None);
        assert_eq!(NumericEncoding::from_id(8), None);
        assert_eq!(Units::from_id(4), Some(Units::ArcsecKm));
        assert_eq!(theory_id::ELP2000_82B, 10);
        assert_eq!(theory_id::ELP_MPP02, 11);
        assert_eq!(theory_id::JPL_DE, 12);
        assert_eq!(body_id::MOON, 12);
        assert_eq!(CoordinateSystem::from_id(0), None);
        assert_eq!(Units::from_id(0), None);
        assert_eq!(TimeScale::from_id(0), None);
        assert_eq!(SeriesKind::from_id(0), None);
        assert_eq!(SeriesKind::from_id(9), None);
        assert_eq!(TermSchema::from_id(0), None);
        assert_eq!(TermSchema::from_id(2), None);
        assert_eq!(TermSchema::from_id(8), None);
        assert_eq!(TermSchema::from_id(4), None);
        assert_eq!(TermSchema::from_id(6), None);
        assert_eq!(TermSchema::from_id(7), None);
        assert_eq!(argument_id::COUNT, 19);
        assert_eq!(argument_id::MU as usize, argument_id::COUNT - 1);
        assert_eq!(calibration_param_id::COUNT, 5);
        assert_eq!(arg_set::ELP2000_82B, 1);
        assert_eq!(arg_set::VSOP2013, 3);
        assert_eq!(arg_set::TOP2010, 6);
        assert_eq!(param_set::ELP82B_DE200, 1);
        assert_eq!(param_set::INPOP10A, 5);
        assert_eq!(param_set::DE405, 6);
        assert_eq!(calibration_kind::ELP82B_MAIN, 1);
    }

    #[test]
    fn frame_ids_roundtrip() {
        for id in 1..=5 {
            let frame = frame_from_id(id).expect("known frame");
            assert_eq!(frame_id(frame), id);
        }
        assert_eq!(frame_from_id(6), None);
        assert_eq!(FRAME_ICRF_EQUATORIAL_J2000, 5);
        assert_eq!(frame_from_id(9), None);
    }
}
