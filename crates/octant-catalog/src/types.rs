//! Public value types returned by and passed to the catalog resolver.

use octant_data::CatalogElements;

/// Identifier used to look up a small body in the catalog ID index.
///
/// The catalog stores several identifier namespaces in one sorted index:
/// primary NAIF/SPK identifiers (eight-digit in the current catalog), legacy
/// seven-digit SPK identifiers and MPC numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TargetId {
    /// Primary NAIF/SPK identifier, for example `20002060` for Chiron.
    ///
    /// The value is searched across the whole ID index regardless of the
    /// stored `id_kind`, matching the catalog contract.
    Naif(i32),
    /// Legacy seven-digit SPK identifier, for example `2002060` for Chiron.
    ///
    /// Only ID-index entries with `id_kind = legacy SPK` are considered.
    Legacy(i32),
    /// MPC minor-planet/comet number, for example `2060` for Chiron.
    ///
    /// Only ID-index entries with `id_kind = MPC` are considered. Values that
    /// do not fit into the stored signed 32-bit identifier resolve to
    /// [`ResolveError::NotFound`](crate::ResolveError::NotFound).
    Mpc(u32),
}

/// A human-readable name or alias to resolve in the catalog.
///
/// The query is normalized before the key-index search: ASCII uppercase is
/// folded to lowercase, leading/trailing ASCII spaces are trimmed, internal
/// runs of ASCII spaces collapse to one, and non-ASCII bytes are preserved
/// verbatim.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BodyName<'a>(pub &'a str);

/// A catalog lookup request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lookup<'a> {
    /// Resolve by NAIF, legacy or MPC identifier.
    Id(TargetId),
    /// Resolve by name, designation or alias (all key-index kinds).
    Name(BodyName<'a>),
    /// Resolve by packed MPC designation (key kind `PackedMpc` only).
    Packed(&'a str),
}

/// Error returned when a catalog lookup does not produce a unique body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolveError {
    /// No catalog entry matches the request.
    NotFound,
    /// Several distinct bodies match an identifier with the same highest
    /// priority; `candidates` is the number of distinct bodies tied at the
    /// maximum priority.
    Ambiguous {
        /// Number of distinct bodies tied at the highest priority.
        candidates: usize,
    },
    /// Several distinct bodies match a name, alias or packed designation with
    /// the same highest priority; `candidates` is the number of distinct
    /// bodies tied at the maximum priority.
    AmbiguousName {
        /// Number of distinct bodies tied at the highest priority.
        candidates: usize,
    },
}

impl core::fmt::Display for ResolveError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotFound => formatter.write_str("small body not found in catalog"),
            Self::Ambiguous { candidates } => write!(
                formatter,
                "catalog identifier matches {candidates} bodies with equal priority"
            ),
            Self::AmbiguousName { candidates } => write!(
                formatter,
                "catalog name matches {candidates} bodies with equal priority"
            ),
        }
    }
}

impl core::error::Error for ResolveError {}

/// Orbital elements of a small body in the catalog element frame.
///
/// The elements are heliocentric ecliptic J2000 (NAIF frame `17`), angles are
/// in radians, the semi-major axis is in au and the epoch is JD TT. A hyperbolic
/// orbit keeps a negative semi-major axis and `eccentricity >= 1`; the catalog
/// parser already rejected non-finite values and negative eccentricities.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Elements {
    /// Epoch of the elements in JD TT.
    pub epoch_jd_tt: f64,
    /// Semi-major axis in au.
    pub semi_major_axis_au: f64,
    /// Eccentricity (`>= 0`).
    pub eccentricity: f64,
    /// Inclination in radians.
    pub inclination_rad: f64,
    /// Longitude of the ascending node in radians.
    pub ascending_node_rad: f64,
    /// Argument of periapsis in radians.
    pub arg_periapsis_rad: f64,
    /// Mean anomaly in radians.
    pub mean_anomaly_rad: f64,
    /// Mean motion in radians per day.
    pub mean_motion_rad_day: f64,
}

impl From<CatalogElements> for Elements {
    fn from(value: CatalogElements) -> Self {
        Self {
            epoch_jd_tt: value.epoch_jd_tt,
            semi_major_axis_au: value.semi_major_axis_au,
            eccentricity: value.eccentricity,
            inclination_rad: value.inclination_rad,
            ascending_node_rad: value.ascending_node_rad,
            arg_periapsis_rad: value.arg_periapsis_rad,
            mean_anomaly_rad: value.mean_anomaly_rad,
            mean_motion_rad_day: value.mean_motion_rad_day,
        }
    }
}

/// A decoded small-body catalog entry.
///
/// All string fields borrow from the catalog container bytes; constructing a
/// `SmallBody` never allocates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmallBody<'a> {
    /// Entry index in the catalog SoA block.
    pub index: u32,
    /// Primary NAIF/SPK identifier (`> 0`).
    pub spk_id: i32,
    /// Legacy seven-digit SPK identifier, or `None` when the catalog stores
    /// `0`/no legacy ID.
    pub legacy_id: Option<i32>,
    /// Display name borrowed from the string pool, or `""` when the entry has
    /// no name.
    pub name: &'a str,
    /// Packed MPC designation (a key-index entry of kind `PackedMpc` belonging
    /// to this body), or `None` when absent.
    pub packed_designation: Option<&'a str>,
    /// Orbit class (`0` unknown, `1` asteroid, `2` comet, `3` TNO,
    /// `4` Centaur, `5` other), as defined by `octant_data::ids::OrbitClass`.
    pub orbit_class: u8,
    /// MPC condition code (`0..=9`) or `255` for unknown.
    pub condition_code: u8,
    /// Orbital elements when the entry has valid elements, otherwise `None`.
    pub elements: Option<Elements>,
}
