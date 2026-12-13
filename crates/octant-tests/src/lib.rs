//! Shared support code for the Octant workspace integration tests.
//!
//! The crate is a private (`publish = false`) test harness. It provides:
//!
//! * deterministic access to the workspace data files
//!   (`data/vsop87/octant/*.octant`) and to the official
//!   `data/vsop87/vsop87.chk` oracle;
//! * a strict parser for `vsop87.chk` that understands the CP/M `0x1A`
//!   end-of-file marker, the missing final newline and the variable line
//!   lengths;
//! * typed mappings from the oracle body names to the `octant-vsop87`
//!   variant enums.
//!
//! Only the 420 VSOP87 A–E records are returned by [`ChkFile::records`];
//! the 80 version-0 (elliptic-element) records are counted in
//! [`ChkFile::version_zero`] and otherwise ignored.

#![forbid(unsafe_code)]

use std::fmt;
use std::path::{Path, PathBuf};

pub use octant_vsop87::vsop87::{a, b, c, d, e};

/// Name of the official check file.
pub const CHK_FILE_NAME: &str = "vsop87.chk";

/// CP/M end-of-file marker used by the official `vsop87.chk`.
pub const SUB: u8 = 0x1a;

/// Number of epoch blocks in the official check file.
pub const CHK_BLOCK_COUNT: usize = 500;

/// Number of VSOP87 A–E epoch blocks.
pub const CHK_AE_BLOCK_COUNT: usize = 420;

/// Number of version-0 (elliptic element) epoch blocks.
pub const CHK_VERSION_ZERO_BLOCK_COUNT: usize = 80;

/// Number of epochs per body.
pub const CHK_EPOCH_COUNT: usize = 10;

/// Returns the workspace root directory.
#[must_use]
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Returns the directory that contains `vsop87a.octant` … `vsop87e.octant`.
///
/// `OCTANT_DATA_DIR` overrides the repository default.
#[must_use]
pub fn data_dir() -> PathBuf {
    match std::env::var_os("OCTANT_DATA_DIR") {
        Some(value) => PathBuf::from(value),
        None => workspace_root().join("data/vsop87/octant"),
    }
}

/// Returns the path to `vsop87.chk`.
///
/// `OCTANT_CHK_FILE` overrides the repository default.
#[must_use]
pub fn chk_path() -> PathBuf {
    match std::env::var_os("OCTANT_CHK_FILE") {
        Some(value) => PathBuf::from(value),
        None => workspace_root().join("data/vsop87").join(CHK_FILE_NAME),
    }
}

/// Returns the directory that contains the official raw VSOP87 files.
///
/// `OCTANT_RAW_DIR` overrides the repository default.
#[must_use]
pub fn raw_dir() -> PathBuf {
    match std::env::var_os("OCTANT_RAW_DIR") {
        Some(value) => PathBuf::from(value),
        None => workspace_root().join("data/vsop87"),
    }
}

/// Reads the official `vsop87.chk` into memory.
///
/// # Panics
///
/// Panics with an actionable message when the file is missing.
#[must_use]
pub fn chk_bytes() -> Vec<u8> {
    let path = chk_path();
    std::fs::read(&path)
        .unwrap_or_else(|error| panic!("cannot read check file {}: {error}", path.display()))
}

/// Reads one bundled container into memory.
///
/// # Panics
///
/// Panics when the data directory or the container is missing.
#[must_use]
pub fn load_bytes(variant: Variant) -> Vec<u8> {
    let path = data_dir().join(variant.file_name());
    std::fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}; set OCTANT_DATA_DIR to the directory holding the .octant files",
            path.display()
        )
    })
}

/// Opens the bundled data directory as a [`octant_data::DataRoot`].
///
/// # Panics
///
/// Panics when the directory is missing.
#[must_use]
pub fn data_root() -> octant_data::DataRoot {
    let path = data_dir();
    octant_data::DataRoot::new(&path)
        .unwrap_or_else(|error| panic!("cannot open data root {}: {error}", path.display()))
}

/// A VSOP87 variant letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Variant {
    /// VSOP87A.
    A,
    /// VSOP87B.
    B,
    /// VSOP87C.
    C,
    /// VSOP87D.
    D,
    /// VSOP87E.
    E,
}

impl Variant {
    /// Every variant, in file order.
    pub const ALL: [Self; 5] = [Self::A, Self::B, Self::C, Self::D, Self::E];

    /// Returns the uppercase variant letter.
    #[must_use]
    pub const fn letter(self) -> char {
        match self {
            Self::A => 'A',
            Self::B => 'B',
            Self::C => 'C',
            Self::D => 'D',
            Self::E => 'E',
        }
    }

    /// Converts a variant letter.
    #[must_use]
    pub const fn from_letter(letter: char) -> Option<Self> {
        match letter {
            'A' => Some(Self::A),
            'B' => Some(Self::B),
            'C' => Some(Self::C),
            'D' => Some(Self::D),
            'E' => Some(Self::E),
            _ => None,
        }
    }

    /// Returns the container file name.
    #[must_use]
    pub const fn file_name(self) -> &'static str {
        match self {
            Self::A => "vsop87a.octant",
            Self::B => "vsop87b.octant",
            Self::C => "vsop87c.octant",
            Self::D => "vsop87d.octant",
            Self::E => "vsop87e.octant",
        }
    }

    /// Returns the container theory identifier.
    #[must_use]
    pub const fn theory_id(self) -> u16 {
        match self {
            Self::A => 1,
            Self::B => 2,
            Self::C => 3,
            Self::D => 4,
            Self::E => 5,
        }
    }

    /// Returns whether the variant stores Cartesian coordinates.
    #[must_use]
    pub const fn is_cartesian(self) -> bool {
        matches!(self, Self::A | Self::C | Self::E)
    }

    /// Returns the number of bodies in the variant.
    #[must_use]
    pub const fn body_count(self) -> usize {
        match self {
            Self::A | Self::E => 9,
            Self::B | Self::C | Self::D => 8,
        }
    }

    /// Returns the number of oracle records expected for the variant.
    #[must_use]
    pub const fn chk_block_count(self) -> usize {
        self.body_count() * CHK_EPOCH_COUNT
    }

    /// Returns the coordinate kind stored by the variant.
    #[must_use]
    pub const fn coordinates(self) -> ChkCoordinates {
        if self.is_cartesian() {
            ChkCoordinates::Cartesian
        } else {
            ChkCoordinates::Spherical
        }
    }
}

/// A body name as printed by `vsop87.chk`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ChkBody {
    /// Mercury.
    Mercury,
    /// Venus.
    Venus,
    /// Earth.
    Earth,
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
    /// Earth–Moon barycentre, printed as `EARTH-MOON`.
    Emb,
    /// Sun (version E only).
    Sun,
}

impl ChkBody {
    /// Every body that the oracle can print.
    pub const ALL: [Self; 10] = [
        Self::Mercury,
        Self::Venus,
        Self::Earth,
        Self::Mars,
        Self::Jupiter,
        Self::Saturn,
        Self::Uranus,
        Self::Neptune,
        Self::Emb,
        Self::Sun,
    ];

    /// Parses a body name from the oracle.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "MERCURY" => Some(Self::Mercury),
            "VENUS" => Some(Self::Venus),
            "EARTH" => Some(Self::Earth),
            "MARS" => Some(Self::Mars),
            "JUPITER" => Some(Self::Jupiter),
            "SATURN" => Some(Self::Saturn),
            "URANUS" => Some(Self::Uranus),
            "NEPTUNE" => Some(Self::Neptune),
            "EARTH-MOON" => Some(Self::Emb),
            "SUN" => Some(Self::Sun),
            _ => None,
        }
    }

    /// Returns the global container body identifier.
    #[must_use]
    pub const fn body_id(self) -> u16 {
        match self {
            Self::Mercury => 1,
            Self::Venus => 2,
            Self::Earth => 3,
            Self::Mars => 4,
            Self::Jupiter => 5,
            Self::Saturn => 6,
            Self::Uranus => 7,
            Self::Neptune => 8,
            Self::Emb => 9,
            Self::Sun => 10,
        }
    }

    /// Returns the name used in `vsop87.chk`.
    #[must_use]
    pub const fn chk_name(self) -> &'static str {
        match self {
            Self::Mercury => "MERCURY",
            Self::Venus => "VENUS",
            Self::Earth => "EARTH",
            Self::Mars => "MARS",
            Self::Jupiter => "JUPITER",
            Self::Saturn => "SATURN",
            Self::Uranus => "URANUS",
            Self::Neptune => "NEPTUNE",
            Self::Emb => "EARTH-MOON",
            Self::Sun => "SUN",
        }
    }

    /// Returns whether the body is part of the variant.
    #[must_use]
    pub const fn belongs_to(self, variant: Variant) -> bool {
        match self {
            Self::Sun => matches!(variant, Variant::E),
            Self::Emb => matches!(variant, Variant::A),
            _ => true,
        }
    }
}

/// The coordinate kind of an oracle record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChkCoordinates {
    /// `x`, `y`, `z` in AU and AU/day.
    Cartesian,
    /// `l`, `b`, `r` in radians/AU and radians/day/AU/day.
    Spherical,
}

/// One VSOP87 A–E record from `vsop87.chk`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChkRecord {
    /// Variant letter.
    pub variant: Variant,
    /// Body.
    pub body: ChkBody,
    /// Terrestrial-time Julian date of the block.
    pub jd: f64,
    /// Position in the record's coordinate system.
    pub position: [f64; 3],
    /// Velocity in the record's coordinate system, per day.
    pub velocity: [f64; 3],
    /// Coordinate kind.
    pub coordinates: ChkCoordinates,
    /// 1-based line number of the block header.
    pub line: usize,
}

/// Parsed contents of `vsop87.chk`.
#[derive(Clone, Debug, Default)]
pub struct ChkFile {
    records: Vec<ChkRecord>,
    version_zero: usize,
}

impl ChkFile {
    /// Parses a complete `vsop87.chk` image.
    ///
    /// The parser stops at the first `0x1A` byte (CP/M end-of-file marker) and
    /// accepts a missing final newline as well as `\r\n` line endings.
    ///
    /// # Errors
    ///
    /// Returns [`ChkError`] for malformed headers, unknown labels, wrong units
    /// or non-finite numbers.
    pub fn parse(bytes: &[u8]) -> Result<Self, ChkError> {
        let end = bytes
            .iter()
            .position(|byte| *byte == SUB)
            .unwrap_or(bytes.len());
        let text = std::str::from_utf8(&bytes[..end])
            .map_err(|error| ChkError::new(0, format!("check file is not valid UTF-8: {error}")))?;
        let lines: Vec<&str> = text
            .split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line))
            .collect();

        let mut records = Vec::with_capacity(CHK_AE_BLOCK_COUNT);
        let mut version_zero = 0_usize;
        let mut index = 0_usize;

        while index < lines.len() {
            let line = lines[index];
            if line.trim().is_empty() {
                index += 1;
                continue;
            }

            let line_number = index + 1;
            if !line.starts_with(" VSOP87") {
                return Err(ChkError::new(
                    line_number,
                    format!("expected a `VSOP87` header, found {line:?}"),
                ));
            }

            let variant = match line.as_bytes().get(7).copied() {
                Some(letter @ b'A'..=b'E') => {
                    Some(Variant::from_letter(char::from(letter)).expect("A..=E"))
                }
                _ => None,
            };

            let jd_marker = line.find("JD").ok_or_else(|| {
                ChkError::new(line_number, "header has no `JD` epoch field".to_owned())
            })?;
            let body_text = line
                .get(10..jd_marker)
                .ok_or_else(|| {
                    ChkError::new(
                        line_number,
                        "header is too short for a body name".to_owned(),
                    )
                })?
                .trim();
            let body = ChkBody::parse(body_text).ok_or_else(|| {
                ChkError::new(line_number, format!("unknown body name {body_text:?}"))
            })?;
            let jd_text = line
                .get(jd_marker + 2..)
                .and_then(|rest| rest.split_whitespace().next())
                .ok_or_else(|| {
                    ChkError::new(line_number, "header has no Julian date value".to_owned())
                })?;
            let jd: f64 = jd_text.parse().map_err(|error| {
                ChkError::new(
                    line_number,
                    format!("invalid Julian date {jd_text:?}: {error}"),
                )
            })?;
            if !jd.is_finite() {
                return Err(ChkError::new(
                    line_number,
                    "non-finite Julian date".to_owned(),
                ));
            }

            if variant.is_none() {
                // Version 0 stores elliptic elements (`a`, `k`, `q`, `l`, `h`,
                // `p`). v0.1 does not evaluate those, but the block shape is
                // still validated so a truncated file is detected.
                version_zero += 1;
                index += 1;
                for _ in 0..2 {
                    let (values, _) = next_non_empty(&lines, &mut index).ok_or_else(|| {
                        ChkError::new(line_number, "truncated version-0 block".to_owned())
                    })?;
                    if values.split_whitespace().count() != 9 {
                        return Err(ChkError::new(
                            line_number,
                            "version-0 value line does not have three label/value/unit triples"
                                .to_owned(),
                        ));
                    }
                }
                continue;
            }

            let variant = variant.expect("checked above");
            if !body.belongs_to(variant) {
                return Err(ChkError::new(
                    line_number,
                    format!(
                        "body {:?} does not belong to VSOP87{}",
                        body,
                        variant.letter()
                    ),
                ));
            }

            index += 1;
            let (position_line, position_line_number) = next_non_empty(&lines, &mut index)
                .ok_or_else(|| {
                    ChkError::new(line_number, "block has no position line".to_owned())
                })?;
            let (velocity_line, velocity_line_number) = next_non_empty(&lines, &mut index)
                .ok_or_else(|| {
                    ChkError::new(line_number, "block has no velocity line".to_owned())
                })?;

            let (position_kind, position) =
                parse_values(position_line, position_line_number, false)?;
            let (velocity_kind, velocity) =
                parse_values(velocity_line, velocity_line_number, true)?;
            if position_kind != velocity_kind {
                return Err(ChkError::new(
                    line_number,
                    "position and velocity lines use different coordinate kinds".to_owned(),
                ));
            }
            if position_kind != variant.coordinates() {
                return Err(ChkError::new(
                    line_number,
                    format!(
                        "VSOP87{} should use {:?} coordinates, found {:?}",
                        variant.letter(),
                        variant.coordinates(),
                        position_kind
                    ),
                ));
            }

            records.push(ChkRecord {
                variant,
                body,
                jd,
                position,
                velocity,
                coordinates: position_kind,
                line: line_number,
            });
        }

        Ok(Self {
            records,
            version_zero,
        })
    }

    /// All parsed VSOP87 A–E records.
    #[must_use]
    pub fn records(&self) -> &[ChkRecord] {
        &self.records
    }

    /// Number of skipped version-0 blocks.
    #[must_use]
    pub const fn version_zero(&self) -> usize {
        self.version_zero
    }

    /// Iterates over the records of one variant.
    pub fn records_for(&self, variant: Variant) -> impl Iterator<Item = &ChkRecord> {
        self.records
            .iter()
            .filter(move |record| record.variant == variant)
    }
}

fn next_non_empty<'a>(lines: &'a [&'a str], index: &mut usize) -> Option<(&'a str, usize)> {
    while *index < lines.len() {
        let line = lines[*index];
        *index += 1;
        if !line.trim().is_empty() {
            return Some((line, *index));
        }
    }
    None
}

fn parse_values(
    line: &str,
    line_number: usize,
    velocity: bool,
) -> Result<(ChkCoordinates, [f64; 3]), ChkError> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() != 9 {
        return Err(ChkError::new(
            line_number,
            format!(
                "expected three label/value/unit triples, found {} tokens",
                tokens.len()
            ),
        ));
    }

    let (kind, labels, units): (ChkCoordinates, [&str; 3], [&str; 3]) = match tokens[0] {
        "x" | "x'" => (
            ChkCoordinates::Cartesian,
            if velocity {
                ["x'", "y'", "z'"]
            } else {
                ["x", "y", "z"]
            },
            if velocity {
                ["au/d", "au/d", "au/d"]
            } else {
                ["au", "au", "au"]
            },
        ),
        "l" | "l'" => (
            ChkCoordinates::Spherical,
            if velocity {
                ["l'", "b'", "r'"]
            } else {
                ["l", "b", "r"]
            },
            if velocity {
                ["rad/d", "rad/d", "au/d"]
            } else {
                ["rad", "rad", "au"]
            },
        ),
        other => {
            return Err(ChkError::new(
                line_number,
                format!("unknown coordinate label {other:?}"),
            ));
        }
    };

    let mut values = [0.0_f64; 3];
    for component in 0..3 {
        let label = tokens[component * 3];
        let value = tokens[component * 3 + 1];
        let unit = tokens[component * 3 + 2];
        if label != labels[component] {
            return Err(ChkError::new(
                line_number,
                format!("expected label {:?}, found {label:?}", labels[component]),
            ));
        }
        if unit != units[component] {
            return Err(ChkError::new(
                line_number,
                format!(
                    "expected unit {:?} for {label}, found {unit:?}",
                    units[component]
                ),
            ));
        }
        let parsed: f64 = value.parse().map_err(|error| {
            ChkError::new(line_number, format!("invalid value {value:?}: {error}"))
        })?;
        if !parsed.is_finite() {
            return Err(ChkError::new(
                line_number,
                format!("non-finite value {value:?}"),
            ));
        }
        values[component] = parsed;
    }

    Ok((kind, values))
}

/// An error produced while parsing `vsop87.chk`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChkError {
    line: usize,
    message: String,
}

impl ChkError {
    fn new(line: usize, message: String) -> Self {
        Self { line, message }
    }

    /// 1-based line number, or `0` when the problem is not line-specific.
    #[must_use]
    pub const fn line(&self) -> usize {
        self.line
    }

    /// Human-readable description.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ChkError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(formatter, "{}", self.message)
        } else {
            write!(formatter, "line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for ChkError {}

/// Maps an oracle body to the VSOP87A body enum.
///
/// # Panics
///
/// Panics for bodies that do not belong to variant A.
#[must_use]
pub fn body_a(body: ChkBody) -> a::Body {
    match body {
        ChkBody::Mercury => a::Body::Mercury,
        ChkBody::Venus => a::Body::Venus,
        ChkBody::Earth => a::Body::Earth,
        ChkBody::Emb => a::Body::Emb,
        ChkBody::Mars => a::Body::Mars,
        ChkBody::Jupiter => a::Body::Jupiter,
        ChkBody::Saturn => a::Body::Saturn,
        ChkBody::Uranus => a::Body::Uranus,
        ChkBody::Neptune => a::Body::Neptune,
        ChkBody::Sun => panic!("the Sun is not part of VSOP87A"),
    }
}

/// Maps an oracle body to the VSOP87B body enum.
///
/// # Panics
///
/// Panics for bodies that do not belong to variant B.
#[must_use]
pub fn body_b(body: ChkBody) -> b::Body {
    match body {
        ChkBody::Mercury => b::Body::Mercury,
        ChkBody::Venus => b::Body::Venus,
        ChkBody::Earth => b::Body::Earth,
        ChkBody::Mars => b::Body::Mars,
        ChkBody::Jupiter => b::Body::Jupiter,
        ChkBody::Saturn => b::Body::Saturn,
        ChkBody::Uranus => b::Body::Uranus,
        ChkBody::Neptune => b::Body::Neptune,
        ChkBody::Emb | ChkBody::Sun => {
            panic!("EMB and the Sun are not part of VSOP87B")
        }
    }
}

/// Maps an oracle body to the VSOP87C body enum.
///
/// # Panics
///
/// Panics for bodies that do not belong to variant C.
#[must_use]
pub fn body_c(body: ChkBody) -> c::Body {
    match body {
        ChkBody::Mercury => c::Body::Mercury,
        ChkBody::Venus => c::Body::Venus,
        ChkBody::Earth => c::Body::Earth,
        ChkBody::Mars => c::Body::Mars,
        ChkBody::Jupiter => c::Body::Jupiter,
        ChkBody::Saturn => c::Body::Saturn,
        ChkBody::Uranus => c::Body::Uranus,
        ChkBody::Neptune => c::Body::Neptune,
        ChkBody::Emb | ChkBody::Sun => {
            panic!("EMB and the Sun are not part of VSOP87C")
        }
    }
}

/// Maps an oracle body to the VSOP87D body enum.
///
/// # Panics
///
/// Panics for bodies that do not belong to variant D.
#[must_use]
pub fn body_d(body: ChkBody) -> d::Body {
    match body {
        ChkBody::Mercury => d::Body::Mercury,
        ChkBody::Venus => d::Body::Venus,
        ChkBody::Earth => d::Body::Earth,
        ChkBody::Mars => d::Body::Mars,
        ChkBody::Jupiter => d::Body::Jupiter,
        ChkBody::Saturn => d::Body::Saturn,
        ChkBody::Uranus => d::Body::Uranus,
        ChkBody::Neptune => d::Body::Neptune,
        ChkBody::Emb | ChkBody::Sun => {
            panic!("EMB and the Sun are not part of VSOP87D")
        }
    }
}

/// Maps an oracle body to the VSOP87E body enum.
///
/// # Panics
///
/// Panics for bodies that do not belong to variant E.
#[must_use]
pub fn body_e(body: ChkBody) -> e::Body {
    match body {
        ChkBody::Mercury => e::Body::Mercury,
        ChkBody::Venus => e::Body::Venus,
        ChkBody::Earth => e::Body::Earth,
        ChkBody::Mars => e::Body::Mars,
        ChkBody::Jupiter => e::Body::Jupiter,
        ChkBody::Saturn => e::Body::Saturn,
        ChkBody::Uranus => e::Body::Uranus,
        ChkBody::Neptune => e::Body::Neptune,
        ChkBody::Sun => e::Body::Sun,
        ChkBody::Emb => panic!("EMB is not part of VSOP87E"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = concat!(
        " VSOP87A  MERCURY     JD2451545.0  01/01/2000 12h TDB\n",
        " x   -.1300934115  au       y   -.4472876716  au       z   -.0245983802  au\n",
        " x'   .0213663982  au/d     y'  -.0064479797  au/d     z'  -.0024878668  au/d\n",
        "\n",
        " VSOP87B  EARTH       JD2451545.0  01/01/2000 12h TDB\n",
        " l   1.7515647336 rad       b   -.0000000001 rad       r    .9833276518  au\n",
        " l'   .0172021242 rad/d     b'   .0000000002 rad/d     r'   .0000000000  au/d\n"
    );

    #[test]
    fn parses_without_final_newline_or_sub() {
        let parsed = ChkFile::parse(MINIMAL.as_bytes()).expect("valid minimal");
        assert_eq!(parsed.records().len(), 2);
        assert_eq!(parsed.version_zero(), 0);
        assert_eq!(parsed.records()[0].variant, Variant::A);
        assert_eq!(parsed.records()[0].coordinates, ChkCoordinates::Cartesian);
        assert_eq!(parsed.records()[1].variant, Variant::B);
        assert_eq!(parsed.records()[1].coordinates, ChkCoordinates::Spherical);
    }

    #[test]
    fn sub_marker_and_crlf_are_accepted() {
        let mut bytes = MINIMAL.replace('\n', "\r\n").into_bytes();
        bytes.extend_from_slice(b"\r\n\x1a");
        let parsed = ChkFile::parse(&bytes).expect("valid CRLF image");
        assert_eq!(parsed.records().len(), 2);
    }

    #[test]
    fn version_zero_blocks_are_skipped() {
        let text = concat!(
            " VSOP87   MERCURY     JD2451545.0  01/01/2000 12h TDB\n",
            " a    .3870982122  au       k    .0446647518 rad       q    .0406161541 rad\n",
            " l   4.4026057779 rad       h    .2007208958 rad       p    .0456355031 rad\n"
        );
        let parsed = ChkFile::parse(text.as_bytes()).expect("version 0 block");
        assert!(parsed.records().is_empty());
        assert_eq!(parsed.version_zero(), 1);
    }

    #[test]
    fn wrong_units_are_rejected() {
        let text = MINIMAL.replace("au/d", "au");
        let error = ChkFile::parse(text.as_bytes()).expect_err("wrong unit");
        assert!(error.message().contains("unit"), "{error}");
    }

    #[test]
    fn body_outside_variant_is_rejected() {
        let text = MINIMAL.replace("VSOP87B  EARTH", "VSOP87B  SUN  ");
        let error = ChkFile::parse(text.as_bytes()).expect_err("foreign body");
        assert!(error.message().contains("does not belong"), "{error}");
    }

    #[test]
    fn truncated_block_is_rejected() {
        // A real prefix: the header is complete but the position and velocity
        // lines are missing.
        let truncated = &MINIMAL.as_bytes()[..40];
        let error = ChkFile::parse(truncated).expect_err("truncated block");
        assert!(!error.message().is_empty());
    }
}
