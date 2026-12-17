//! Solar-system bodies addressable through a JPL DE container.

/// A body whose geometric state can be evaluated from a JPL DE container.
///
/// Planet variants resolve to the planet target (`199`, `299`, `399`, `499`,
/// …) when the kernel carries a segment for that target; otherwise they use
/// the planet barycentre target (`1`, `2`, `4`, `5`, …), which is how the
/// giant planets and Pluto are usually represented in DE kernels. Explicit
/// `*Barycenter` variants always select the barycentre.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Body {
    /// Mercury (`199`, falling back to barycenter `1`).
    Mercury,
    /// Venus (`299`, falling back to barycenter `2`).
    Venus,
    /// Earth (`399` relative to the EMB `3`, plus EMB relative to SSB).
    Earth,
    /// Moon (`301` relative to the EMB `3`, plus EMB relative to SSB).
    Moon,
    /// Mars (`499`, falling back to barycenter `4`).
    Mars,
    /// Jupiter (`599`, falling back to barycenter `5`).
    Jupiter,
    /// Saturn (`699`, falling back to barycenter `6`).
    Saturn,
    /// Uranus (`799`, falling back to barycenter `7`).
    Uranus,
    /// Neptune (`899`, falling back to barycenter `8`).
    Neptune,
    /// Pluto (`999`, falling back to barycenter `9`).
    Pluto,
    /// Sun (NAIF target `10` relative to SSB).
    Sun,
    /// Earth–Moon barycentre (NAIF target `3` relative to SSB).
    Emb,
    /// Mercury barycentre (NAIF target `1` relative to SSB).
    MercuryBarycenter,
    /// Venus barycentre (NAIF target `2` relative to SSB).
    VenusBarycenter,
    /// Mars barycentre (NAIF target `4` relative to SSB).
    MarsBarycenter,
    /// Jupiter barycentre (NAIF target `5` relative to SSB).
    JupiterBarycenter,
    /// Saturn barycentre (NAIF target `6` relative to SSB).
    SaturnBarycenter,
    /// Uranus barycentre (NAIF target `7` relative to SSB).
    UranusBarycenter,
    /// Neptune barycentre (NAIF target `8` relative to SSB).
    NeptuneBarycenter,
    /// Pluto barycentre (NAIF target `9` relative to SSB).
    PlutoBarycenter,
}

impl Body {
    /// Canonical Octant body identifier stored in the section record.
    #[must_use]
    pub const fn id(self) -> u16 {
        match self {
            Self::Mercury | Self::MercuryBarycenter => 1,
            Self::Venus | Self::VenusBarycenter => 2,
            Self::Earth => 3,
            Self::Mars | Self::MarsBarycenter => 4,
            Self::Jupiter | Self::JupiterBarycenter => 5,
            Self::Saturn | Self::SaturnBarycenter => 6,
            Self::Uranus | Self::UranusBarycenter => 7,
            Self::Neptune | Self::NeptuneBarycenter => 8,
            Self::Emb => 9,
            Self::Sun => 10,
            Self::Pluto | Self::PlutoBarycenter => 11,
            Self::Moon => 12,
        }
    }

    /// Resolves the canonical Octant body identifier (`1`…`12`).
    #[must_use]
    pub const fn from_id(id: u16) -> Option<Self> {
        match id {
            1 => Some(Self::Mercury),
            2 => Some(Self::Venus),
            3 => Some(Self::Earth),
            4 => Some(Self::Mars),
            5 => Some(Self::Jupiter),
            6 => Some(Self::Saturn),
            7 => Some(Self::Uranus),
            8 => Some(Self::Neptune),
            9 => Some(Self::Emb),
            10 => Some(Self::Sun),
            11 => Some(Self::Pluto),
            12 => Some(Self::Moon),
            _ => None,
        }
    }

    /// Stable short name (`"Mercury"`, `"Earth"`, `"Emb"`, `"Sun"`, …).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Mercury => "Mercury",
            Self::Venus => "Venus",
            Self::Earth => "Earth",
            Self::Moon => "Moon",
            Self::Mars => "Mars",
            Self::Jupiter => "Jupiter",
            Self::Saturn => "Saturn",
            Self::Uranus => "Uranus",
            Self::Neptune => "Neptune",
            Self::Pluto => "Pluto",
            Self::Sun => "Sun",
            Self::Emb => "Emb",
            Self::MercuryBarycenter => "MercuryBarycenter",
            Self::VenusBarycenter => "VenusBarycenter",
            Self::MarsBarycenter => "MarsBarycenter",
            Self::JupiterBarycenter => "JupiterBarycenter",
            Self::SaturnBarycenter => "SaturnBarycenter",
            Self::UranusBarycenter => "UranusBarycenter",
            Self::NeptuneBarycenter => "NeptuneBarycenter",
            Self::PlutoBarycenter => "PlutoBarycenter",
        }
    }
}
