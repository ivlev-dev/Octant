//! Static description of the VSOP87 variants and bodies handled by v0.1.
//!
//! This module is the single source of truth for the converter: file names,
//! body codes, global `body_id`s, frames, validity horizons and the expected
//! aggregate counts.

/// A body of one VSOP87 variant.
#[derive(Clone, Copy, Debug)]
pub struct BodySpec {
    /// Body name as it appears in the raw header (`MERCURY`, ..., `EMB`, `SUN`).
    pub name: &'static str,
    /// File-name suffix (`mer`, `ven`, ...).
    pub suffix: &'static str,
    /// Official VSOP87 body code stored in the term records.
    pub code: u8,
    /// Global `body_id` used in the `.octant` container.
    pub body_id: u16,
    /// Conservative validity half-width in years around J2000.
    pub valid_years: i32,
}

/// One VSOP87 variant (`A`..`E`).
#[derive(Clone, Copy, Debug)]
pub struct VariantSpec {
    /// Variant letter (`A`..`E`).
    pub letter: char,
    /// Version digit written in the raw records (`1`..`5`).
    pub version: u8,
    /// `theory_id` in the container header.
    pub theory_id: u16,
    /// Frame id (1 = heliocentric J2000, 2 = heliocentric of date,
    /// 3 = barycentric J2000).
    pub frame_id: u8,
    /// Human-readable frame name for `manifest.toml`.
    pub frame_name: &'static str,
    /// Coordinate system id (1 = XYZ, 2 = LBR), stored at section offset 3.
    pub coord_id: u8,
    /// Coordinate system name for `manifest.toml`.
    pub coord_name: &'static str,
    /// Coordinate tag in the raw header (`XYZ` or `LBR`).
    pub coord_tag: &'static str,
    /// Container file name.
    pub file: &'static str,
    /// Bodies in this variant.
    pub bodies: &'static [BodySpec],
    /// Expected number of sections.
    pub expected_sections: usize,
    /// Expected number of terms.
    pub expected_terms: usize,
}

const fn body(
    name: &'static str,
    suffix: &'static str,
    code: u8,
    body_id: u16,
    valid_years: i32,
) -> BodySpec {
    BodySpec {
        name,
        suffix,
        code,
        body_id,
        valid_years,
    }
}

const MERCURY: BodySpec = body("MERCURY", "mer", 1, 1, 4000);
const VENUS: BodySpec = body("VENUS", "ven", 2, 2, 4000);
const EARTH: BodySpec = body("EARTH", "ear", 3, 3, 4000);
const MARS: BodySpec = body("MARS", "mar", 4, 4, 4000);
const JUPITER: BodySpec = body("JUPITER", "jup", 5, 5, 2000);
const SATURN: BodySpec = body("SATURN", "sat", 6, 6, 2000);
const URANUS: BodySpec = body("URANUS", "ura", 7, 7, 6000);
const NEPTUNE: BodySpec = body("NEPTUNE", "nep", 8, 8, 6000);
const EMB: BodySpec = body("EMB", "emb", 9, 9, 4000);
const SUN: BodySpec = body("SUN", "sun", 9, 10, 4000);

const PLANETS: [BodySpec; 8] = [
    MERCURY, VENUS, EARTH, MARS, JUPITER, SATURN, URANUS, NEPTUNE,
];

const BODIES_A: [BodySpec; 9] = [
    MERCURY, VENUS, EARTH, EMB, MARS, JUPITER, SATURN, URANUS, NEPTUNE,
];

const BODIES_E: [BodySpec; 9] = [
    SUN, MERCURY, VENUS, EARTH, MARS, JUPITER, SATURN, URANUS, NEPTUNE,
];

/// All five supported variants.
pub const VARIANTS: [VariantSpec; 5] = [
    VariantSpec {
        letter: 'A',
        version: 1,
        theory_id: 1,
        frame_id: 1,
        frame_name: "heliocentric-ecliptic-j2000",
        coord_id: 1,
        coord_name: "XYZ",
        coord_tag: "XYZ",
        file: "vsop87a.octant",
        bodies: &BODIES_A,
        expected_sections: 154,
        expected_terms: 42_520,
    },
    VariantSpec {
        letter: 'B',
        version: 2,
        theory_id: 2,
        frame_id: 1,
        frame_name: "heliocentric-ecliptic-j2000",
        coord_id: 2,
        coord_name: "LBR",
        coord_tag: "LBR",
        file: "vsop87b.octant",
        bodies: &PLANETS,
        expected_sections: 135,
        expected_terms: 35_080,
    },
    VariantSpec {
        letter: 'C',
        version: 3,
        theory_id: 3,
        frame_id: 2,
        frame_name: "heliocentric-ecliptic-of-date",
        coord_id: 1,
        coord_name: "XYZ",
        coord_tag: "XYZ",
        file: "vsop87c.octant",
        bodies: &PLANETS,
        expected_sections: 143,
        expected_terms: 47_766,
    },
    VariantSpec {
        letter: 'D',
        version: 4,
        theory_id: 4,
        frame_id: 2,
        frame_name: "heliocentric-ecliptic-of-date",
        coord_id: 2,
        coord_name: "LBR",
        coord_tag: "LBR",
        file: "vsop87d.octant",
        bodies: &PLANETS,
        expected_sections: 140,
        expected_terms: 31_577,
    },
    VariantSpec {
        letter: 'E',
        version: 5,
        theory_id: 5,
        frame_id: 3,
        frame_name: "barycentric-ecliptic-j2000",
        coord_id: 1,
        coord_name: "XYZ",
        coord_tag: "XYZ",
        file: "vsop87e.octant",
        bodies: &BODIES_E,
        expected_sections: 154,
        expected_terms: 51_880,
    },
];

/// Documentation files that must be present in the raw directory.
pub const RAW_DOC_FILES: [&str; 3] = ["README", "vsop87.chk", "vsop87.doc"];

/// Extra metadata files allowed in the raw directory but not part of the
/// checksummed upstream set.
pub const RAW_EXTRA_FILES: [&str; 2] = ["PROVENANCE.md", "SHA256SUMS"];

/// Total number of terms over all variants.
pub const TOTAL_TERMS: usize = 208_823;

/// Total number of sections over all variants.
pub const TOTAL_SECTIONS: usize = 726;

/// `JD_J2000`, see `docs/container.md`.
pub const JD_J2000: f64 = 2_451_545.0;

/// Days per Julian year used for the conservative validity window.
pub const DAYS_PER_JULIAN_YEAR: f64 = 365.25;

/// Raw file name for a variant and body.
pub fn raw_file_name(variant: &VariantSpec, body: &BodySpec) -> String {
    format!("VSOP87{}.{}", variant.letter, body.suffix)
}

/// Every raw series file expected by the converter, sorted.
pub fn expected_raw_files() -> Vec<String> {
    let mut files = Vec::new();
    for variant in &VARIANTS {
        for body in variant.bodies {
            files.push(raw_file_name(variant, body));
        }
    }
    files.sort();
    files
}

/// Validity window for a body as `(start_jd, end_jd)`.
pub fn validity(body: &BodySpec) -> (f64, f64) {
    let half_width = f64::from(body.valid_years) * DAYS_PER_JULIAN_YEAR;
    (JD_J2000 - half_width, JD_J2000 + half_width)
}
