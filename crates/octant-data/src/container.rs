//! Parser and validator for the `.octant` container format.
//!
//! The parser is allocation-free and works on an arbitrary byte slice. All
//! multi-byte fields are little-endian and decoded with `from_le_bytes` on
//! unaligned slices, so no pointer casts are required.
//!
//! Two format versions are supported:
//!
//! * **v1** (`format_version = 1`, 64-byte section records) stores VSOP87-style
//!   `A`, `B`, `C` cosine terms in 24-byte records.
//! * **v2** (`format_version = 2`, 112-byte section records) adds `series_id`
//!   and the multi-argument extension (`arg_set`, `arg_count`, `arg_ids`,
//!   `coef_count`, calibration and period metadata). It carries term schemas
//!   `1`, `2`, `3`, `5` and `6`; schema 6 has two bank revisions, the legacy
//!   128-byte shared bank and the unified 192-byte revision 2 (see
//!   [`Schema6Bank`]). See the module-level item documentation.
//!
//! v1 files are read exactly as before; v2 is strictly additive.

use crate::checksum::sha256;
use crate::error::DataError;
use crate::ids::{BankMode, CoordinateSystem, SeriesKind, TermSchema, TimeScale, TimeUnit, Units};

/// Container magic bytes.
pub const MAGIC: [u8; 8] = *b"OCTANT\0\0";

/// Legacy container format version (VSOP87 A–E, 64-byte sections).
pub const FORMAT_VERSION: u16 = 1;

/// Multi-argument container format version (ELP82B and later, 112-byte sections).
pub const FORMAT_VERSION_V2: u16 = 2;

/// Newest format version understood by this crate.
pub const LATEST_FORMAT_VERSION: u16 = FORMAT_VERSION_V2;

/// Size of the fixed header in bytes (both format versions).
pub const HEADER_LEN: usize = 128;

/// Size of one section table record in a v1 container.
pub const SECTION_LEN: usize = 64;

/// Size of one section table record in a v2 container.
pub const SECTION_LEN_V2: usize = 112;

/// Size of one term record in bytes for schema v1 (`A`, `B`, `C`).
pub const TERM_SIZE: usize = 24;

/// Size of the SoA term-bank header in bytes (schema 3).
pub const BANK_HEADER_LEN: usize = 80;

/// Magic bytes at the start of a schema-3 SoA term bank.
pub const BANK_MAGIC: [u8; 8] = *b"OCTBANK\0";

/// Size of the linear-phase SoA bank header in bytes (schema 5).
pub const LINEAR_PHASE_BANK_HEADER_LEN: usize = 128;

/// Magic bytes at the start of a schema-5 linear-phase bank.
pub const LINEAR_PHASE_BANK_MAGIC: [u8; 8] = *b"OCTBANK2";

/// Size of the shared-argument bank header in bytes (schema 6, revision 1).
pub const SHARED_BANK_HEADER_LEN: usize = 128;

/// Magic bytes at the start of a schema-6 shared-argument bank.
pub const SHARED_BANK_MAGIC: [u8; 8] = *b"OCTBANK3";

/// Size of the unified schema-6 bank header in bytes (revision 2).
pub const SCHEMA6_BANK_HEADER_LEN: usize = 192;

/// Bank revision stored at offset 144 of a revision-2 schema-6 bank.
///
/// Revision 1 has no version field; its section leaves `time_unit` and
/// `bank_mode` at zero, which is how the reader tells the revisions apart.
pub const SCHEMA6_BANK_VERSION: u16 = 2;

/// Bank flag: linear `S`/`C` planes with `F = phi0 + phi1*T`.
pub const BANK_FLAG_LINEAR: u64 = 1 << 0;

/// Bank flag: multi-argument `A`/`B`/`m` planes.
pub const BANK_FLAG_MULTI_ARG: u64 = 1 << 1;

/// Bank flag: `(phi0, phi1)` live in one body-level table.
pub const BANK_FLAG_SHARED_TABLE: u64 = 1 << 2;

/// Bank flag: `phi0`/`phi1` are stored per term.
pub const BANK_FLAG_PER_TERM_PHI: u64 = 1 << 3;

/// Bank flag: the `coef_off` plane is present.
pub const BANK_FLAG_HAS_COEFS: u64 = 1 << 4;

/// Bank flag: the `cal_b_off`/`cal_partials_off` planes are present.
pub const BANK_FLAG_HAS_CAL: u64 = 1 << 5;

/// Bank flag: the `period_off` plane is present.
pub const BANK_FLAG_HAS_PERIOD: u64 = 1 << 6;

/// All bank flag bits defined by schema-6 revision 2.
pub const BANK_FLAGS_KNOWN: u64 = BANK_FLAG_LINEAR
    | BANK_FLAG_MULTI_ARG
    | BANK_FLAG_SHARED_TABLE
    | BANK_FLAG_PER_TERM_PHI
    | BANK_FLAG_HAS_COEFS
    | BANK_FLAG_HAS_CAL
    | BANK_FLAG_HAS_PERIOD;

/// Size in bytes of one `(phi0, phi1)` pair of a schema-6 argument table.
pub const SHARED_ARGUMENT_LEN: usize = 16;

/// Maximum number of fundamental arguments in a v2 section (`arg_count`).
pub const MAX_ARGUMENTS: usize = 17;

/// Maximum number of stored source coefficients (`coef_count`).
pub const MAX_COEFFICIENTS: usize = 6;

/// Maximum number of calibration parameters (`cal_count`).
pub const MAX_CALIBRATION_PARAMS: usize = 8;

/// Little-endian marker stored in the header.
pub const ENDIANNESS_MARKER: u32 = 0x0102_0304;

/// Offset of the coordinate index inside a section record.
///
/// Writers store the axis index (1 = X/L, 2 = Y/B, 3 = Z/R) in this byte.
pub const COORDINATE_OFFSET: usize = 11;

/// Legacy coordinate index offset accepted by the parser.
///
/// Early containers placed the axis index in this reserved slot. When the
/// primary offset is zero the parser reads this byte instead; if both are zero
/// the section is rejected with [`DataError::BadCoordinate`].
pub const ALTERNATE_COORDINATE_OFFSET: usize = 15;

/// How thoroughly [`Container::parse`] validates the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verify {
    /// Validate all structural invariants but skip the payload digest.
    HeaderOnly,
    /// Validate structure and compare the payload SHA-256 with the header.
    Payload,
}

/// Decoded fixed header of a container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// Container format version.
    pub format_version: u16,
    /// Size of one section record in bytes (64 for v1, 112 for v2).
    pub section_len: usize,
    /// Feature flags (bit 0: metadata present).
    pub flags: u32,
    /// Theory identifier (for example `1` for VSOP87A).
    pub theory_id: u16,
    /// Total file length in bytes.
    pub total_len: u64,
    /// Offset of the section table (always 128).
    pub section_table_offset: u64,
    /// Length of the section table in bytes.
    pub section_table_len: u64,
    /// Number of sections.
    pub section_count: u32,
    /// SHA-256 of `bytes[128..total_len]`.
    pub payload_sha256: [u8; 32],
    /// Offset of optional metadata, or zero.
    pub metadata_offset: u64,
    /// Length of optional metadata, or zero.
    pub metadata_len: u64,
}

impl Header {
    /// Returns whether the container carries a metadata blob.
    #[must_use]
    pub const fn has_metadata(&self) -> bool {
        self.metadata_len != 0
    }
}

/// Calibration description of a v2 section.
///
/// A v2 section may store a constant bias and a set of partial derivatives so
/// that the evaluator can compute `A_eff = A + cal.b + Σ cal.partials[k] * Δ`.
/// Legacy (v1) sections and uncalibrated v2 series carry [`Calibration::NONE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Calibration {
    /// Calibration kind: `0` = none, `1` = ELP82B main problem.
    pub kind: u8,
    /// Number of stored partial derivatives (`0..=MAX_CALIBRATION_PARAMS`).
    pub count: u8,
    /// Parameter identifiers for the first `count` partial derivatives.
    pub param_ids: [u8; MAX_CALIBRATION_PARAMS],
}

impl Calibration {
    /// No calibration: no bias and no partial derivatives.
    pub const NONE: Self = Self {
        kind: 0,
        count: 0,
        param_ids: [0; MAX_CALIBRATION_PARAMS],
    };

    /// Returns whether the section carries calibration data.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the parameter identifiers that are in use.
    #[must_use]
    pub fn parameter_ids(&self) -> &[u8] {
        let count = self.count as usize;
        if count <= MAX_CALIBRATION_PARAMS {
            &self.param_ids[..count]
        } else {
            &[]
        }
    }
}

/// A decoded section record with its term bytes.
///
/// v1 containers fill only the legacy fields; `series_id`, `arg_*`,
/// `coef_count`, `cal` and `has_period` are zero / empty for them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section<'a> {
    /// Global body identifier.
    pub body_id: u16,
    /// Reference frame identifier.
    pub frame: u8,
    /// Coordinate system identifier.
    pub coordinate_system: u8,
    /// Units identifier.
    pub units: u16,
    /// Time scale identifier.
    pub time_scale: u8,
    /// Series kind identifier.
    pub kind: u8,
    /// Term schema identifier.
    pub term_schema: u16,
    /// Power of `T` applied to the whole series (`t_power` in v2).
    pub alpha: u8,
    /// Coordinate index inside the coordinate system (1-based).
    ///
    /// The section record stores it at offset 11; when that byte is zero the
    /// legacy fallback at offset 15 is used. A value of zero in both slots is
    /// rejected with [`DataError::BadCoordinate`].
    pub coordinate: u8,
    /// Size of one term record in bytes; zero for the SoA banks (schemas 3, 5
    /// and 6).
    pub term_size: u16,
    /// Validity interval start as a Julian date in `time_scale`.
    pub validity_start: f64,
    /// Validity interval end as a Julian date in `time_scale`.
    pub validity_end: f64,
    /// Absolute offset of the first term (or of the term bank).
    pub term_offset: u64,
    /// Length of the term block in bytes.
    pub term_len: u64,
    /// Number of term records.
    pub term_count: u64,
    /// Series index inside one body (v2; `0` for v1 and single-series data).
    pub series_id: u16,
    /// Catalog of fundamental arguments (`0` = custom, `1..=6` = ELP82B,
    /// ELP/MPP02, VSOP2013/2010 and TOP2013/2010).
    pub arg_set: u8,
    /// Parameter set selector (`0` = theory default, `1..=4` = ELP calibration
    /// sets, `5..=6` = INPOP10a/DE405 planetary masses).
    pub param_set: u8,
    /// Number of fundamental arguments used by the terms (`0..=17`).
    pub arg_count: u8,
    /// Maximum power of `t` in the argument polynomials (`0..=4`).
    pub arg_max_power: u8,
    /// Fundamental argument identifiers; the first `arg_count` entries are
    /// meaningful, the rest are zero.
    pub arg_ids: [u8; MAX_ARGUMENTS],
    /// Number of stored source coefficients B1..B6 (`0..=6`).
    pub coef_count: u8,
    /// Calibration metadata.
    pub cal: Calibration,
    /// Whether each term stores an optional period in years.
    pub has_period: bool,
    /// Raw **term bytes** (for schema `3`: the complete term bank).
    pub terms: &'a [u8],
    /// Body-level `(phi0, phi1)` argument table shared by a schema-6 bank.
    ///
    /// Empty for every other schema and for per-term/multi-argument revision-2
    /// banks. The table is two contiguous `f64` planes of `argument_count`
    /// entries: `phi0[0..n]` then `phi1[0..n]`.
    pub shared_args: &'a [u8],
    /// Raw section record bytes (64 or 112 bytes).
    raw: &'a [u8],
    /// Raw `time_unit` byte (offsets 99); zero for revision-1 schema-6 data.
    time_unit: u8,
    /// Raw `bank_mode` byte (offset 100); zero for revision-1 schema-6 data.
    bank_mode: u8,
}

/// Decoded v2 section extension (offsets 64..112).
#[derive(Clone, Copy)]
struct SectionExtension {
    series_id: u16,
    arg_set: u8,
    param_set: u8,
    arg_count: u8,
    arg_max_power: u8,
    arg_ids: [u8; MAX_ARGUMENTS],
    coef_count: u8,
    cal: Calibration,
    has_period: bool,
    time_unit: u8,
    bank_mode: u8,
}

impl SectionExtension {
    const LEGACY: Self = Self {
        series_id: 0,
        arg_set: 0,
        param_set: 0,
        arg_count: 0,
        arg_max_power: 0,
        arg_ids: [0; MAX_ARGUMENTS],
        coef_count: 0,
        cal: Calibration::NONE,
        has_period: false,
        time_unit: 0,
        bank_mode: 0,
    };

    fn decode(raw: &[u8], section_len: usize) -> Option<Self> {
        if section_len < SECTION_LEN_V2 {
            return Some(Self::LEGACY);
        }
        let ext = raw.get(SECTION_LEN..SECTION_LEN_V2)?;
        let mut arg_ids = [0_u8; MAX_ARGUMENTS];
        arg_ids.copy_from_slice(ext.get(4..4 + MAX_ARGUMENTS)?);
        let mut param_ids = [0_u8; MAX_CALIBRATION_PARAMS];
        param_ids.copy_from_slice(ext.get(25..25 + MAX_CALIBRATION_PARAMS)?);
        Some(Self {
            arg_count: *ext.first()?,
            coef_count: *ext.get(1)?,
            arg_set: *ext.get(2)?,
            param_set: *ext.get(3)?,
            arg_ids,
            arg_max_power: *ext.get(21)?,
            cal: Calibration {
                kind: *ext.get(22)?,
                count: *ext.get(23)?,
                param_ids,
            },
            has_period: *ext.get(24)? != 0,
            series_id: read_u16(ext, 33)?,
            time_unit: *ext.get(35)?,
            bank_mode: *ext.get(36)?,
        })
    }
}

impl<'a> Section<'a> {
    fn decode(bytes: &'a [u8], index: usize, section_len: usize) -> Option<Self> {
        let table_offset = index.checked_mul(section_len)?.checked_add(HEADER_LEN)?;
        let raw = bytes.get(table_offset..table_offset.checked_add(section_len)?)?;
        let base = raw.get(..SECTION_LEN)?;

        let body_id = read_u16(base, 0)?;
        let alpha = *base.get(10)?;
        let coordinate = match *base.get(COORDINATE_OFFSET)? {
            0 => *base.get(ALTERNATE_COORDINATE_OFFSET)?,
            value => value,
        };

        let term_offset = read_u64(base, 32)?;
        let term_len = read_u64(base, 40)?;
        let term_count = read_u64(base, 48)?;
        let start = usize::try_from(term_offset).ok()?;
        let len = usize::try_from(term_len).ok()?;
        let terms = bytes.get(start..start.checked_add(len)?)?;

        let extension = SectionExtension::decode(raw, section_len)?;
        let term_schema = read_u16(base, 8)?;
        let revision = schema6_revision(extension.time_unit, extension.bank_mode);
        let shared_args = if term_schema == TermSchema::SharedLinearPhase.id() {
            schema6_shared_table(bytes, terms, revision)?
        } else {
            &[]
        };

        Some(Self {
            body_id,
            frame: *base.get(2)?,
            coordinate_system: *base.get(3)?,
            units: read_u16(base, 4)?,
            time_scale: *base.get(6)?,
            kind: *base.get(7)?,
            term_schema,
            alpha,
            coordinate,
            term_size: read_u16(base, 12)?,
            validity_start: read_f64(base, 16)?,
            validity_end: read_f64(base, 24)?,
            term_offset,
            term_len,
            term_count,
            series_id: extension.series_id,
            arg_set: extension.arg_set,
            param_set: extension.param_set,
            arg_count: extension.arg_count,
            arg_max_power: extension.arg_max_power,
            arg_ids: extension.arg_ids,
            coef_count: extension.coef_count,
            cal: extension.cal,
            has_period: extension.has_period,
            terms,
            shared_args,
            raw,
            time_unit: extension.time_unit,
            bank_mode: extension.bank_mode,
        })
    }

    /// Returns the independent-variable unit of a revision-2 schema-6 bank.
    ///
    /// Returns `None` for revision-1 schema-6 banks (which predate the field)
    /// and for every other term schema.
    #[must_use]
    pub fn time_unit(&self) -> Option<TimeUnit> {
        TimeUnit::from_id(self.time_unit)
    }

    /// Returns the raw `time_unit` byte (offset 99; `0` when absent).
    #[must_use]
    pub const fn time_unit_id(&self) -> u8 {
        self.time_unit
    }

    /// Returns the bank layout selector of a revision-2 schema-6 section.
    ///
    /// Returns `None` for revision-1 schema-6 banks and other schemas.
    #[must_use]
    pub fn bank_mode(&self) -> Option<BankMode> {
        BankMode::from_id(self.bank_mode)
    }

    /// Returns the raw `bank_mode` byte (offset 100; `0` when absent).
    #[must_use]
    pub const fn bank_mode_id(&self) -> u8 {
        self.bank_mode
    }

    /// Returns the sorted key of the section.
    ///
    /// v1 containers use `(body_id, coordinate, alpha)`; v2 adds `series_id`
    /// in front of `alpha`.
    #[must_use]
    pub const fn key(&self) -> (u16, u8, u16, u8) {
        (self.body_id, self.coordinate, self.series_id, self.alpha)
    }

    /// Returns the decoded term layout for this section.
    ///
    /// The container has already validated the section, so this only repeats
    /// the bounds checks needed to build the zero-copy views.
    ///
    /// Schema-6 revision 1 still yields [`TermView::SharedLinearPhase`]; the
    /// unified revision 2 yields [`TermView::Schema6`]. Use
    /// [`Section::schema6_bank`] when both revisions must be handled through
    /// one API.
    pub fn terms_view(&self) -> Result<TermView<'a>, DataError> {
        match self.term_schema {
            x if x == TermSchema::V1.id() => Ok(TermView::Aos(self.terms)),
            x if x == TermSchema::MultiArg.id() => Ok(TermView::MultiArg(
                MultiArgTerms::parse(self).ok_or(DataError::CorruptSection)?,
            )),
            x if x == TermSchema::Bank.id() => Ok(TermView::Bank(self.term_bank()?)),
            x if x == TermSchema::LinearPhase.id() => Ok(TermView::LinearPhase(
                LinearPhaseBank::parse(self.terms, self.term_count)?,
            )),
            x if x == TermSchema::SharedLinearPhase.id() => {
                let bank = self.schema6_bank()?;
                if bank.revision() == 0 {
                    Ok(TermView::SharedLinearPhase(bank.into_rev1_shared()?))
                } else {
                    Ok(TermView::Schema6(bank))
                }
            }
            found => Err(DataError::UnsupportedTermSchema { found }),
        }
    }

    /// Returns the unified schema-6 bank of this section.
    ///
    /// Both bank revisions are accepted: revision 1 is exposed as a
    /// [`LinearView`] with a shared argument table, revision 2 as either
    /// [`LinearView`] or [`MultiArgView`]. Whether the bank is revision 1
    /// describes the wire layout only; the term semantics are identical.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::UnsupportedTermSchema`] for other schemas and
    /// [`DataError::CorruptSection`] (or a more specific variant) when the
    /// bank header, its flags or its planes are inconsistent.
    pub fn schema6_bank(&self) -> Result<Schema6Bank<'a>, DataError> {
        if self.term_schema != TermSchema::SharedLinearPhase.id() {
            return Err(DataError::UnsupportedTermSchema {
                found: self.term_schema,
            });
        }
        Schema6Bank::parse(self)
    }

    /// Returns the SoA term bank of a `term_schema = 3` section.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::UnsupportedTermSchema`] for other schemas and
    /// [`DataError::CorruptSection`] when the bank header or its arrays do not
    /// match the section metadata.
    pub fn term_bank(&self) -> Result<TermBank<'a>, DataError> {
        if self.term_schema != TermSchema::Bank.id() {
            return Err(DataError::UnsupportedTermSchema {
                found: self.term_schema,
            });
        }
        TermBank::parse(
            self.terms,
            self.term_count,
            self.arg_count,
            self.coef_count,
            self.cal.count,
            self.has_period,
        )
    }
}

/// Iterator over the sections of a container.
#[derive(Clone, Copy, Debug)]
pub struct Sections<'a> {
    bytes: &'a [u8],
    section_len: usize,
    count: usize,
    index: usize,
}

impl<'a> Iterator for Sections<'a> {
    type Item = Section<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.index >= self.count {
            return None;
        }
        let section = Section::decode(self.bytes, self.index, self.section_len)?;
        self.index += 1;
        Some(section)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.count.saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for Sections<'_> {}

/// A validated view over a `.octant` byte slice.
#[derive(Clone, Copy, Debug)]
pub struct Container<'a> {
    bytes: &'a [u8],
    header: Header,
    section_len: usize,
}

impl<'a> Container<'a> {
    /// Parses and validates a container.
    ///
    /// # Errors
    ///
    /// Returns a [`DataError`] for any structural problem. With
    /// [`Verify::Payload`] the payload SHA-256 is checked as well; the check
    /// can be skipped with [`Verify::HeaderOnly`] when the caller verifies the
    /// whole file by other means.
    pub fn parse(bytes: &'a [u8], verify: Verify) -> Result<Self, DataError> {
        let header = Header::parse(bytes)?;
        let section_len = header.section_len;
        let container = Self {
            bytes,
            header,
            section_len,
        };
        container.validate_sections()?;

        if verify == Verify::Payload {
            let payload = bytes.get(HEADER_LEN..).ok_or(DataError::InvalidHeader)?;
            let actual = sha256(payload);
            if actual != header.payload_sha256 {
                return Err(DataError::ChecksumMismatch {
                    expected: header.payload_sha256,
                    actual,
                });
            }
        }

        Ok(container)
    }

    /// Returns the decoded header.
    #[must_use]
    pub const fn header(&self) -> &Header {
        &self.header
    }

    /// Returns the original byte slice.
    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the number of sections.
    #[must_use]
    pub fn section_count(&self) -> usize {
        self.header.section_count as usize
    }

    /// Returns the section at `index`.
    #[must_use]
    pub fn section(&self, index: usize) -> Option<Section<'a>> {
        if index >= self.section_count() {
            return None;
        }
        Section::decode(self.bytes, index, self.section_len)
    }

    /// Iterates over all sections in table order.
    #[must_use]
    pub fn sections(&self) -> Sections<'a> {
        Sections {
            bytes: self.bytes,
            section_len: self.section_len,
            count: self.section_count(),
            index: 0,
        }
    }

    /// Iterates over the contiguous run of sections belonging to `body_id`.
    ///
    /// The lookup is a binary search over the sorted section table, so it costs
    /// `O(log n + k)` for `k` sections of the body. The returned iterator is
    /// empty when the body is absent.
    #[must_use]
    pub fn sections_for_body(&self, body_id: u16) -> Sections<'a> {
        let start = self.lower_bound_body(body_id);
        let end = self.upper_bound_body(body_id);
        Sections {
            bytes: self.bytes,
            section_len: self.section_len,
            count: end,
            index: start,
        }
    }

    fn raw_body_id(&self, index: usize) -> Option<u16> {
        let offset = index
            .checked_mul(self.section_len)?
            .checked_add(HEADER_LEN)?;
        let raw = self
            .bytes
            .get(offset..offset.checked_add(self.section_len)?)?;
        read_u16(raw, 0)
    }

    fn lower_bound_body(&self, body_id: u16) -> usize {
        let mut low = 0;
        let mut high = self.section_count();
        while low < high {
            let middle = low + (high - low) / 2;
            match self.raw_body_id(middle) {
                Some(found) if found < body_id => low = middle + 1,
                _ => high = middle,
            }
        }
        low
    }

    fn upper_bound_body(&self, body_id: u16) -> usize {
        let mut low = 0;
        let mut high = self.section_count();
        while low < high {
            let middle = low + (high - low) / 2;
            match self.raw_body_id(middle) {
                Some(found) if found <= body_id => low = middle + 1,
                _ => high = middle,
            }
        }
        low
    }

    /// Finds a v1 section by body, coordinate index and power of `T`.
    ///
    /// For v2 containers this returns the first matching section regardless of
    /// its `series_id`; use [`Container::find_series`] to select a series.
    #[must_use]
    pub fn find(&self, body_id: u16, coordinate: u8, alpha: u8) -> Option<Section<'a>> {
        self.sections()
            .find(|s| s.body_id == body_id && s.coordinate == coordinate && s.alpha == alpha)
    }

    /// Finds a v2 section by body, coordinate index, series and power of `T`.
    ///
    /// The lookup is a binary search over the sorted section table. Passing
    /// `series_id = 0` addresses single-series data, including v1 containers.
    #[must_use]
    pub fn find_series(
        &self,
        body_id: u16,
        coordinate: u8,
        series_id: u16,
        alpha: u8,
    ) -> Option<Section<'a>> {
        let key = (body_id, coordinate, series_id, alpha);
        let mut low = 0;
        let mut high = self.section_count();
        while low < high {
            let middle = low + (high - low) / 2;
            let found = self.section(middle)?.key();
            if found < key {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        self.section(low).filter(|section| section.key() == key)
    }

    /// Returns whether any section belongs to `body_id`.
    #[must_use]
    pub fn has_body(&self, body_id: u16) -> bool {
        self.sections_for_body(body_id).next().is_some()
    }

    /// Returns the validity interval of `body_id`, if present.
    #[must_use]
    pub fn body_validity(&self, body_id: u16) -> Option<(f64, f64)> {
        self.sections_for_body(body_id)
            .next()
            .map(|s| (s.validity_start, s.validity_end))
    }

    /// Returns the optional metadata blob.
    #[must_use]
    pub fn metadata(&self) -> Option<&'a [u8]> {
        if self.header.metadata_len == 0 {
            return None;
        }
        let start = usize::try_from(self.header.metadata_offset).ok()?;
        let len = usize::try_from(self.header.metadata_len).ok()?;
        self.bytes.get(start..start.checked_add(len)?)
    }

    fn validate_sections(&self) -> Result<(), DataError> {
        let terms_start = u64::try_from(
            HEADER_LEN
                .checked_add(
                    usize::try_from(self.header.section_table_len)
                        .map_err(|_| DataError::InvalidHeader)?,
                )
                .ok_or(DataError::InvalidHeader)?,
        )
        .map_err(|_| DataError::InvalidHeader)?;

        let terms_end = if self.header.metadata_len == 0 {
            self.header.total_len
        } else {
            self.header.metadata_offset
        };

        if terms_start > terms_end {
            return Err(DataError::SectionOverlap);
        }

        let mut previous: Option<Section<'a>> = None;
        let mut previous_term_end = terms_start;
        // Argument table of the current body: `(args_off, argument_count)`.
        // Every schema-6 section of one body must reference the same table, and
        // the first such section must own it (the table lies in its bank).
        let mut shared_table: Option<(u64, usize)> = None;

        for index in 0..self.section_count() {
            let section = self.section(index).ok_or(DataError::InvalidSection)?;
            let section_term_end = self.validate_section(&section, terms_start, terms_end)?;

            if section.term_offset < previous_term_end {
                return Err(DataError::SectionOverlap);
            }

            if previous.is_some_and(|previous| previous.body_id != section.body_id) {
                shared_table = None;
            }

            if section.term_schema == TermSchema::SharedLinearPhase.id() {
                if let Some((offset, count, header_len)) = schema6_table_ref(&section)? {
                    let table_end = offset
                        .checked_add(
                            u64::try_from(count).map_err(|_| DataError::CorruptSection)?
                                * SHARED_ARGUMENT_LEN as u64,
                        )
                        .ok_or(DataError::CorruptSection)?;
                    let header_end = section
                        .term_offset
                        .checked_add(header_len as u64)
                        .ok_or(DataError::CorruptSection)?;
                    match shared_table {
                        None => {
                            if offset % 8 != 0
                                || offset < header_end
                                || table_end > section_term_end
                            {
                                return Err(DataError::CorruptSection);
                            }
                            shared_table = Some((offset, count));
                        }
                        Some(owner) if owner != (offset, count) => {
                            return Err(DataError::CorruptSection);
                        }
                        Some(_) => {}
                    }
                }
            }

            if let Some(previous) = previous {
                if section.body_id < previous.body_id {
                    return Err(DataError::InvalidIndex);
                }
                if section.body_id == previous.body_id {
                    if section.key() <= previous.key() {
                        return Err(DataError::InvalidIndex);
                    }
                    if !self.compatible_body_metadata(&section, &previous) {
                        return Err(DataError::InconsistentValidity {
                            body_id: section.body_id,
                        });
                    }
                }
            }

            previous_term_end = section_term_end;
            previous = Some(section);
        }

        Ok(())
    }

    /// Cross-section consistency required of one body.
    ///
    /// v1 also requires identical `kind`, `term_schema` and `term_size`; v2
    /// sections of one body deliberately mix schemas (ELP82B stores the main
    /// problem, planetary and tidal series separately), so only the observation
    /// metadata must agree.
    fn compatible_body_metadata(&self, section: &Section<'a>, previous: &Section<'a>) -> bool {
        let base = section.frame == previous.frame
            && section.coordinate_system == previous.coordinate_system
            && section.units == previous.units
            && section.time_scale == previous.time_scale
            && section.validity_start.to_bits() == previous.validity_start.to_bits()
            && section.validity_end.to_bits() == previous.validity_end.to_bits();
        if self.header.format_version >= FORMAT_VERSION_V2 {
            return base;
        }
        base && section.kind == previous.kind
            && section.term_schema == previous.term_schema
            && section.term_size == previous.term_size
    }

    fn validate_section(
        &self,
        section: &Section<'a>,
        terms_start: u64,
        terms_end: u64,
    ) -> Result<u64, DataError> {
        if section.body_id == 0 {
            return Err(DataError::InvalidSection);
        }

        let coordinate_system = CoordinateSystem::from_id(section.coordinate_system).ok_or(
            DataError::UnsupportedCoordinateSystem {
                found: section.coordinate_system,
            },
        )?;
        if !crate::ids::frame_id_known(section.frame) {
            return Err(DataError::UnsupportedFrame {
                found: section.frame,
            });
        }
        Units::from_id(section.units).ok_or(DataError::UnsupportedUnits {
            found: section.units,
        })?;
        TimeScale::from_id(section.time_scale).ok_or(DataError::UnsupportedTimeScale {
            found: section.time_scale,
        })?;
        SeriesKind::from_id(section.kind).ok_or(DataError::UnsupportedSeriesKind {
            found: section.kind,
        })?;
        let schema =
            TermSchema::from_id(section.term_schema).ok_or(DataError::UnsupportedTermSchema {
                found: section.term_schema,
            })?;
        if self.header.format_version == FORMAT_VERSION && schema != TermSchema::V1 {
            return Err(DataError::UnsupportedTermSchema {
                found: section.term_schema,
            });
        }
        if section.alpha > 20 {
            return Err(DataError::InvalidSection);
        }
        if section.coordinate == 0 || section.coordinate > coordinate_system.dimensions() {
            return Err(DataError::BadCoordinate {
                found: section.coordinate,
            });
        }
        if !section.validity_start.is_finite()
            || !section.validity_end.is_finite()
            || section.validity_start > section.validity_end
        {
            return Err(DataError::InvalidSection);
        }
        if section.term_count == 0 || section.term_len == 0 {
            return Err(DataError::InvalidSection);
        }
        if section.term_offset % 8 != 0 {
            return Err(DataError::Unaligned);
        }
        if section.term_offset < terms_start {
            return Err(DataError::InvalidSection);
        }
        let section_term_end = section
            .term_offset
            .checked_add(section.term_len)
            .ok_or(DataError::InvalidSection)?;
        if section_term_end > terms_end {
            return Err(DataError::InvalidSection);
        }

        if self.header.format_version >= FORMAT_VERSION_V2 {
            validate_v2_extension(section)?;
            if matches!(schema, TermSchema::V1)
                && (section.arg_count != 0
                    || section.coef_count != 0
                    || section.cal.count != 0
                    || section.has_period)
            {
                return Err(DataError::CorruptSection);
            }
        }

        match schema {
            TermSchema::V1 => {
                if usize::from(section.term_size) != TERM_SIZE {
                    return Err(DataError::UnsupportedTermSize {
                        found: section.term_size,
                    });
                }
                if section.kind != SeriesKind::Cosine.id() {
                    return Err(DataError::UnsupportedSeriesKind {
                        found: section.kind,
                    });
                }
                let expected = section
                    .term_count
                    .checked_mul(TERM_SIZE as u64)
                    .ok_or(DataError::InvalidSection)?;
                if expected != section.term_len {
                    return Err(DataError::InvalidSection);
                }
                for term in section.terms.chunks_exact(TERM_SIZE) {
                    let a = read_f64(term, 0).ok_or(DataError::InvalidSection)?;
                    let b = read_f64(term, 8).ok_or(DataError::InvalidSection)?;
                    let c = read_f64(term, 16).ok_or(DataError::InvalidSection)?;
                    if !a.is_finite() || !b.is_finite() || !c.is_finite() {
                        return Err(non_finite(section));
                    }
                }
            }
            TermSchema::MultiArg => {
                if section.arg_count == 0 {
                    return Err(DataError::BadArgumentCount { found: 0 });
                }
                let expected_size = multi_arg_term_size(
                    section.arg_count,
                    section.coef_count,
                    section.cal.count,
                    section.has_period,
                )
                .ok_or(DataError::CorruptSection)?;
                if usize::from(section.term_size) != expected_size {
                    return Err(DataError::UnsupportedTermSize {
                        found: section.term_size,
                    });
                }
                let terms = MultiArgTerms::parse(section).ok_or(DataError::CorruptSection)?;
                let expected = section
                    .term_count
                    .checked_mul(u64::from(section.term_size))
                    .ok_or(DataError::InvalidSection)?;
                if expected != section.term_len {
                    return Err(DataError::InvalidSection);
                }
                if !terms.all_finite() {
                    return Err(non_finite(section));
                }
            }
            TermSchema::Bank => {
                if section.term_size != 0 {
                    return Err(DataError::UnsupportedTermSize {
                        found: section.term_size,
                    });
                }
                let bank = TermBank::parse(
                    section.terms,
                    section.term_count,
                    section.arg_count,
                    section.coef_count,
                    section.cal.count,
                    section.has_period,
                )?;
                if !bank.all_finite() {
                    return Err(non_finite(section));
                }
            }
            TermSchema::LinearPhase => {
                if section.term_size != 0 {
                    return Err(DataError::UnsupportedTermSize {
                        found: section.term_size,
                    });
                }
                let bank = LinearPhaseBank::parse(section.terms, section.term_count)?;
                if !bank.all_finite() {
                    return Err(non_finite(section));
                }
            }
            TermSchema::SharedLinearPhase => {
                if section.term_size != 0 {
                    return Err(DataError::UnsupportedTermSize {
                        found: section.term_size,
                    });
                }
                let bank = Schema6Bank::parse(section)?;
                match bank.view() {
                    Schema6View::Linear(_) => {
                        if section.kind != SeriesKind::Sine.id() {
                            return Err(DataError::UnsupportedSeriesKind {
                                found: section.kind,
                            });
                        }
                    }
                    Schema6View::MultiArg(_) => {
                        if !matches!(
                            SeriesKind::from_id(section.kind),
                            Some(SeriesKind::Sine | SeriesKind::MultiArgCosine)
                        ) {
                            return Err(DataError::UnsupportedSeriesKind {
                                found: section.kind,
                            });
                        }
                    }
                }
                if !bank.all_finite() {
                    return Err(non_finite(section));
                }
            }
        }

        Ok(section_term_end)
    }
}

fn non_finite(section: &Section<'_>) -> DataError {
    DataError::NonFiniteTerm {
        body_id: section.body_id,
        coordinate: section.coordinate,
        alpha: section.alpha,
    }
}

/// Bank revision implied by the section extension bytes 99 and 100.
///
/// `Some(0)` is schema-6 revision 1 (both bytes zero), `Some(2)` is the unified
/// revision 2. `None` means neither marker, which validation rejects.
fn schema6_revision(time_unit: u8, bank_mode: u8) -> Option<u16> {
    match (time_unit, bank_mode) {
        (0, 0) => Some(0),
        (unit, mode) if TimeUnit::from_id(unit).is_some() && BankMode::from_id(mode).is_some() => {
            Some(SCHEMA6_BANK_VERSION)
        }
        _ => None,
    }
}

/// Returns the bank header length implied by a decoded section.
fn schema6_header_len(section: &Section<'_>) -> Option<usize> {
    match schema6_revision(section.time_unit, section.bank_mode)? {
        0 => Some(SHARED_BANK_HEADER_LEN),
        _ => Some(SCHEMA6_BANK_HEADER_LEN),
    }
}

/// Reads the shared-table reference `(args_off, args_count, header_len)`.
///
/// Returns `None` when the bank is not linear-shared (revision-2 per-term
/// `phi` or multi-argument banks have no argument table).
fn schema6_table_ref(section: &Section<'_>) -> Result<Option<(u64, usize, usize)>, DataError> {
    let header_len = schema6_header_len(section).ok_or(DataError::CorruptSection)?;
    let header = section
        .terms
        .get(..header_len)
        .ok_or(DataError::CorruptSection)?;
    if header_len == SCHEMA6_BANK_HEADER_LEN {
        let flags = read_u64(header, 8).ok_or(DataError::CorruptSection)?;
        if flags & BANK_FLAG_SHARED_TABLE == 0 {
            return Ok(None);
        }
        let offset = read_u64(header, 24).ok_or(DataError::CorruptSection)?;
        let count = usize::try_from(read_u64(header, 32).ok_or(DataError::CorruptSection)?)
            .map_err(|_| DataError::CorruptSection)?;
        if offset == 0 || count == 0 {
            return Err(DataError::CorruptSection);
        }
        Ok(Some((offset, count, header_len)))
    } else {
        let offset = read_u64(header, 16).ok_or(DataError::CorruptSection)?;
        let count = usize::try_from(read_u32(header, 24).ok_or(DataError::CorruptSection)?)
            .map_err(|_| DataError::CorruptSection)?;
        Ok(Some((offset, count, header_len)))
    }
}

/// Validates the v2 section extension at offsets 64..112.
fn validate_v2_extension(section: &Section<'_>) -> Result<(), DataError> {
    if section.arg_count as usize > MAX_ARGUMENTS {
        return Err(DataError::BadArgumentCount {
            found: section.arg_count,
        });
    }
    if section.coef_count as usize > MAX_COEFFICIENTS {
        return Err(DataError::BadCoefficientCount {
            found: section.coef_count,
        });
    }
    if section.cal.count as usize > MAX_CALIBRATION_PARAMS {
        return Err(DataError::BadCalibrationCount {
            found: section.cal.count,
        });
    }
    if section.arg_max_power > 4 {
        return Err(DataError::BadArgumentPower {
            found: section.arg_max_power,
        });
    }
    if section.arg_set > 6 {
        return Err(DataError::UnsupportedArgSet {
            found: section.arg_set,
        });
    }
    if section.param_set > 6 {
        return Err(DataError::UnsupportedParamSet {
            found: section.param_set,
        });
    }
    if section.cal.kind > 1 {
        return Err(DataError::UnsupportedCalibrationKind {
            found: section.cal.kind,
        });
    }
    if (section.cal.count != 0) != (section.cal.kind != 0) {
        return Err(DataError::CorruptSection);
    }

    let used = section.arg_count as usize;
    for (index, id) in section.arg_ids.iter().enumerate() {
        if index < used {
            if *id as usize >= crate::ids::argument_id::COUNT {
                return Err(DataError::BadArgumentId { found: *id });
            }
            if section.arg_ids[..index].contains(id) {
                return Err(DataError::DuplicateArgument { id: *id });
            }
        } else if *id != 0 {
            return Err(DataError::CorruptSection);
        }
    }

    for id in section.cal.parameter_ids() {
        if *id as usize >= crate::ids::calibration_param_id::COUNT {
            return Err(DataError::BadCalibrationParameter { found: *id });
        }
    }

    let raw = section.raw;
    if raw.get(88).is_some_and(|byte| *byte > 1) {
        return Err(DataError::CorruptSection);
    }

    if section.term_schema == TermSchema::SharedLinearPhase.id() {
        match schema6_revision(section.time_unit, section.bank_mode) {
            Some(0) => {
                if raw
                    .get(99..SECTION_LEN_V2)
                    .is_none_or(|tail| tail.iter().any(|byte| *byte != 0))
                {
                    return Err(DataError::CorruptSection);
                }
            }
            Some(_) => {
                TimeUnit::from_id(section.time_unit).ok_or(DataError::BadTimeUnit {
                    found: section.time_unit,
                })?;
                BankMode::from_id(section.bank_mode).ok_or(DataError::BadBankMode {
                    found: section.bank_mode,
                })?;
                if raw
                    .get(101..SECTION_LEN_V2)
                    .is_none_or(|tail| tail.iter().any(|byte| *byte != 0))
                {
                    return Err(DataError::CorruptSection);
                }
            }
            None => {
                if TimeUnit::from_id(section.time_unit).is_none() {
                    return Err(DataError::BadTimeUnit {
                        found: section.time_unit,
                    });
                }
                return Err(DataError::BadBankMode {
                    found: section.bank_mode,
                });
            }
        }
    } else if raw
        .get(99..SECTION_LEN_V2)
        .is_none_or(|tail| tail.iter().any(|byte| *byte != 0))
    {
        return Err(DataError::CorruptSection);
    }
    Ok(())
}

/// Read-only view of a little-endian `f64` column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct F64Array<'a> {
    bytes: &'a [u8],
}

impl<'a> F64Array<'a> {
    /// Wraps a byte slice holding consecutive little-endian `f64` values.
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// Returns the number of elements in the array.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.bytes.len() / 8
    }

    /// Returns whether the array is empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bytes.len() < 8
    }

    /// Returns the raw underlying bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the element at `index`, or `None` when out of bounds.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<f64> {
        read_f64(self.bytes, index.checked_mul(8)?)
    }

    /// Iterates over the elements.
    #[must_use]
    pub const fn iter(&self) -> F64Iter<'a> {
        F64Iter {
            bytes: self.bytes,
            index: 0,
        }
    }
}

impl<'a> IntoIterator for F64Array<'a> {
    type Item = f64;
    type IntoIter = F64Iter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterator over a [`F64Array`].
#[derive(Clone, Copy, Debug)]
pub struct F64Iter<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl Iterator for F64Iter<'_> {
    type Item = f64;

    fn next(&mut self) -> Option<f64> {
        let value = read_f64(self.bytes, self.index.checked_mul(8)?)?;
        self.index += 1;
        Some(value)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = (self.bytes.len() / 8).saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for F64Iter<'_> {}

/// Read-only view of a little-endian `i16` column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct I16Array<'a> {
    bytes: &'a [u8],
}

impl<'a> I16Array<'a> {
    /// Wraps a byte slice holding consecutive little-endian `i16` values.
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// Returns the number of elements in the array.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.bytes.len() / 2
    }

    /// Returns whether the array is empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bytes.len() < 2
    }

    /// Returns the raw underlying bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the element at `index`, or `None` when out of bounds.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<i16> {
        let offset = index.checked_mul(2)?;
        let raw: [u8; 2] = self
            .bytes
            .get(offset..offset.checked_add(2)?)?
            .try_into()
            .ok()?;
        Some(i16::from_le_bytes(raw))
    }

    /// Iterates over the elements.
    #[must_use]
    pub const fn iter(&self) -> I16Iter<'a> {
        I16Iter {
            bytes: self.bytes,
            index: 0,
        }
    }
}

impl<'a> IntoIterator for I16Array<'a> {
    type Item = i16;
    type IntoIter = I16Iter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterator over an [`I16Array`].
#[derive(Clone, Copy, Debug)]
pub struct I16Iter<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl Iterator for I16Iter<'_> {
    type Item = i16;

    fn next(&mut self) -> Option<i16> {
        let offset = self.index.checked_mul(2)?;
        let raw: [u8; 2] = self
            .bytes
            .get(offset..offset.checked_add(2)?)?
            .try_into()
            .ok()?;
        self.index += 1;
        Some(i16::from_le_bytes(raw))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = (self.bytes.len() / 2).saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for I16Iter<'_> {}

/// Read-only view of a little-endian `i32` column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct I32Array<'a> {
    bytes: &'a [u8],
}

impl<'a> I32Array<'a> {
    /// Wraps a byte slice holding consecutive little-endian `i32` values.
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// Returns the number of elements in the array.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.bytes.len() / 4
    }

    /// Returns whether the array is empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bytes.len() < 4
    }

    /// Returns the raw underlying bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the element at `index`, or `None` when out of bounds.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<i32> {
        let offset = index.checked_mul(4)?;
        let raw: [u8; 4] = self
            .bytes
            .get(offset..offset.checked_add(4)?)?
            .try_into()
            .ok()?;
        Some(i32::from_le_bytes(raw))
    }

    /// Iterates over the elements.
    #[must_use]
    pub const fn iter(&self) -> I32Iter<'a> {
        I32Iter {
            bytes: self.bytes,
            index: 0,
        }
    }
}

impl<'a> IntoIterator for I32Array<'a> {
    type Item = i32;
    type IntoIter = I32Iter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterator over an [`I32Array`].
#[derive(Clone, Copy, Debug)]
pub struct I32Iter<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl Iterator for I32Iter<'_> {
    type Item = i32;

    fn next(&mut self) -> Option<i32> {
        let offset = self.index.checked_mul(4)?;
        let raw: [u8; 4] = self
            .bytes
            .get(offset..offset.checked_add(4)?)?
            .try_into()
            .ok()?;
        self.index += 1;
        Some(i32::from_le_bytes(raw))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = (self.bytes.len() / 4).saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for I32Iter<'_> {}

/// Read-only view of a little-endian `u32` column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct U32Array<'a> {
    bytes: &'a [u8],
}

impl<'a> U32Array<'a> {
    /// Wraps a byte slice holding consecutive little-endian `u32` values.
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// Returns the number of elements in the array.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.bytes.len() / 4
    }

    /// Returns whether the array is empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bytes.len() < 4
    }

    /// Returns the raw underlying bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the element at `index`, or `None` when out of bounds.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<u32> {
        let offset = index.checked_mul(4)?;
        read_u32(self.bytes, offset)
    }

    /// Iterates over the elements.
    #[must_use]
    pub const fn iter(&self) -> U32Iter<'a> {
        U32Iter {
            bytes: self.bytes,
            index: 0,
        }
    }
}

impl<'a> IntoIterator for U32Array<'a> {
    type Item = u32;
    type IntoIter = U32Iter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterator over a [`U32Array`].
#[derive(Clone, Copy, Debug)]
pub struct U32Iter<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl Iterator for U32Iter<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        let offset = self.index.checked_mul(4)?;
        let value = read_u32(self.bytes, offset)?;
        self.index += 1;
        Some(value)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = (self.bytes.len() / 4).saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for U32Iter<'_> {}

/// Zero-copy view of the terms of a section.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TermView<'a> {
    /// `term_schema = 1`: 24-byte `A`, `B`, `C` records (v1 layout).
    Aos(&'a [u8]),
    /// `term_schema = 2`: variable-size multi-argument AoS records.
    MultiArg(MultiArgTerms<'a>),
    /// `term_schema = 3`: SoA term bank.
    Bank(TermBank<'a>),
    /// `term_schema = 5`: linear-phase SoA bank.
    LinearPhase(LinearPhaseBank<'a>),
    /// `term_schema = 6`: shared-argument linear-phase bank (revision 1).
    SharedLinearPhase(SharedLinearPhaseBank<'a>),
    /// `term_schema = 6`: unified revision-2 bank, linear or multi-argument.
    Schema6(Schema6Bank<'a>),
}

/// Returns the record size of a multi-argument term (`term_schema = 2`).
///
/// The size is `align8(2*arg_count + 16 + 8*coef_count + cal_bytes +
/// period_bytes)`, matching the wire layout of [`MultiArgTerms`].
/// Returns `None` on arithmetic overflow.
#[must_use]
pub fn multi_arg_term_size(
    arg_count: u8,
    coef_count: u8,
    cal_count: u8,
    has_period: bool,
) -> Option<usize> {
    let mut size = usize::from(arg_count).checked_mul(2)?;
    size = size.checked_add(16)?;
    size = size.checked_add(usize::from(coef_count).checked_mul(8)?)?;
    if cal_count > 0 {
        size = size
            .checked_add(8)?
            .checked_add(usize::from(cal_count).checked_mul(8)?)?;
    }
    if has_period {
        size = size.checked_add(8)?;
    }
    align8(size)
}

/// AoS multi-argument terms (`term_schema = 2`).
///
/// Record layout, relative to the start of each term:
///
/// ```text
/// 0                    2*arg_count   multipliers: [i16; arg_count]
/// 2*arg_count          +8            A: f64 (raw amplitude)
/// 2*arg_count + 8      +8            B: f64 (phase, rad)
/// 2*arg_count + 16     +8*coef_count coefs: [f64; coef_count]
/// ...                  +8            cal.b (only when cal_count > 0)
/// ...                  +8*cal_count  cal.partials (only when cal_count > 0)
/// ...                  +8            period_years (only when has_period)
/// ...                  padding       up to align8(total)
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MultiArgTerms<'a> {
    raw: &'a [u8],
    count: usize,
    arg_count: u8,
    coef_count: u8,
    cal_count: u8,
    has_period: bool,
    term_size: usize,
    amplitude_offset: usize,
    phase_offset: usize,
    coefficient_offset: usize,
    calibration_offset: usize,
    period_offset: usize,
}

impl<'a> MultiArgTerms<'a> {
    fn parse(section: &Section<'a>) -> Option<Self> {
        let count = usize::try_from(section.term_count).ok()?;
        let arg_count = usize::from(section.arg_count);
        let coef_count = usize::from(section.coef_count);
        let cal_count = usize::from(section.cal.count);
        let mut offset = arg_count.checked_mul(2)?;

        let amplitude_offset = offset;
        offset = offset.checked_add(8)?;
        let phase_offset = offset;
        offset = offset.checked_add(8)?;
        let coefficient_offset = offset;
        offset = offset.checked_add(coef_count.checked_mul(8)?)?;
        let calibration_offset = offset;
        if cal_count > 0 {
            offset = offset
                .checked_add(8)?
                .checked_add(cal_count.checked_mul(8)?)?;
        }
        let period_offset = offset;
        if section.has_period {
            offset = offset.checked_add(8)?;
        }
        let term_size = align8(offset)?;
        if term_size != usize::from(section.term_size) {
            return None;
        }
        let total = count.checked_mul(term_size)?;

        Some(Self {
            raw: section.terms.get(..total)?,
            count,
            arg_count: section.arg_count,
            coef_count: section.coef_count,
            cal_count: section.cal.count,
            has_period: section.has_period,
            term_size: usize::from(section.term_size),
            amplitude_offset,
            phase_offset,
            coefficient_offset,
            calibration_offset,
            period_offset,
        })
    }

    /// Returns the number of terms.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Returns whether the view holds no terms.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the record size in bytes.
    #[must_use]
    pub const fn term_size(&self) -> usize {
        self.term_size
    }

    /// Returns the number of fundamental arguments per term.
    #[must_use]
    pub const fn arg_count(&self) -> u8 {
        self.arg_count
    }

    /// Returns the number of stored source coefficients per term.
    #[must_use]
    pub const fn coefficient_count(&self) -> u8 {
        self.coef_count
    }

    /// Returns the number of calibration partial derivatives per term.
    #[must_use]
    pub const fn calibration_count(&self) -> u8 {
        self.cal_count
    }

    /// Returns whether every term stores a period in years.
    #[must_use]
    pub const fn has_period(&self) -> bool {
        self.has_period
    }

    /// Returns the raw term bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.raw
    }

    fn term(&self, index: usize) -> Option<&'a [u8]> {
        if index >= self.count {
            return None;
        }
        let start = index.checked_mul(self.term_size)?;
        self.raw.get(start..start.checked_add(self.term_size)?)
    }

    /// Returns multiplier `arg` of term `index`.
    #[must_use]
    pub fn multiplier(&self, index: usize, arg: usize) -> Option<i16> {
        if arg >= usize::from(self.arg_count) {
            return None;
        }
        let term = self.term(index)?;
        let offset = arg.checked_mul(2)?;
        let raw: [u8; 2] = term.get(offset..offset.checked_add(2)?)?.try_into().ok()?;
        Some(i16::from_le_bytes(raw))
    }

    /// Returns the raw amplitude `A` of term `index`.
    #[must_use]
    pub fn amplitude(&self, index: usize) -> Option<f64> {
        read_f64(self.term(index)?, self.amplitude_offset)
    }

    /// Returns the phase `B` of term `index`.
    #[must_use]
    pub fn phase(&self, index: usize) -> Option<f64> {
        read_f64(self.term(index)?, self.phase_offset)
    }

    /// Returns source coefficient `coef` of term `index`.
    #[must_use]
    pub fn coefficient(&self, index: usize, coef: usize) -> Option<f64> {
        if coef >= usize::from(self.coef_count) {
            return None;
        }
        let offset = self.coefficient_offset.checked_add(coef.checked_mul(8)?)?;
        read_f64(self.term(index)?, offset)
    }

    /// Returns the constant calibration bias of term `index`.
    #[must_use]
    pub fn calibration_bias(&self, index: usize) -> Option<f64> {
        if self.cal_count == 0 {
            return None;
        }
        read_f64(self.term(index)?, self.calibration_offset)
    }

    /// Returns calibration partial `partial` of term `index`.
    #[must_use]
    pub fn calibration_partial(&self, index: usize, partial: usize) -> Option<f64> {
        if partial >= usize::from(self.cal_count) {
            return None;
        }
        let offset = self
            .calibration_offset
            .checked_add(8)?
            .checked_add(partial.checked_mul(8)?)?;
        read_f64(self.term(index)?, offset)
    }

    /// Returns the optional period in years of term `index`.
    #[must_use]
    pub fn period(&self, index: usize) -> Option<f64> {
        if !self.has_period {
            return None;
        }
        read_f64(self.term(index)?, self.period_offset)
    }

    fn all_finite(&self) -> bool {
        for index in 0..self.count {
            let Some(term) = self.term(index) else {
                return false;
            };
            let check = |offset: usize| read_f64(term, offset).is_some_and(f64::is_finite);
            if !check(self.amplitude_offset) || !check(self.phase_offset) {
                return false;
            }
            for coef in 0..usize::from(self.coef_count) {
                if !check(self.coefficient_offset + coef * 8) {
                    return false;
                }
            }
            if self.cal_count > 0 {
                if !check(self.calibration_offset) {
                    return false;
                }
                for partial in 0..usize::from(self.cal_count) {
                    if !check(self.calibration_offset + 8 + partial * 8) {
                        return false;
                    }
                }
            }
            if self.has_period && !check(self.period_offset) {
                return false;
            }
        }
        true
    }
}

/// Zero-copy linear-phase SoA bank (`term_schema = 5`).
///
/// The bank starts with a 128-byte header (`OCTBANK2` magic) followed by four
/// required `f64` planes (`phi0`, `phi1`, `S`, `C`) and an optional `i32`
/// multiplier plane. The contribution of term `i` is
/// `(S_i*sin(phi0_i + phi1_i*T) + C_i*cos(phi0_i + phi1_i*T)) * T^alpha`,
/// where `T` is the theory time argument owned by the theory crate.
///
/// Header layout, relative to the bank start:
///
/// | Offset | Size | Field |
/// |---:|---:|---|
/// | 0 | 8 | magic `OCTBANK2` |
/// | 8 | 8 | `count`, must equal the section `term_count` |
/// | 16 | 8 | `phi0_off` |
/// | 24 | 8 | `phi1_off` |
/// | 32 | 8 | `s_off` |
/// | 40 | 8 | `c_off` |
/// | 48 | 8 | `m_off` (`0` when absent) |
/// | 56 | 8 | flags (bit 0: multiplier plane present) |
/// | 64 | 8 | `bank_len`, must equal `term_len` |
/// | 72 | 56 | reserved (zero) |
///
/// Planes are 8-aligned and follow the header. The multiplier plane stores
/// `17 * count` little-endian `i32` values as `m[j*count + i]` for provenance.
/// The reference converter pads `bank_len` up to 64 bytes, so up to 63 bytes
/// of trailing zero padding are accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinearPhaseBank<'a> {
    count: usize,
    bank_len: usize,
    phase0: F64Array<'a>,
    phase1: F64Array<'a>,
    sine: F64Array<'a>,
    cosine: F64Array<'a>,
    multipliers: Option<I32Array<'a>>,
}

impl<'a> LinearPhaseBank<'a> {
    fn parse(bytes: &'a [u8], term_count: u64) -> Result<Self, DataError> {
        let count = usize::try_from(term_count).map_err(|_| DataError::InvalidSection)?;
        let header = bytes
            .get(..LINEAR_PHASE_BANK_HEADER_LEN)
            .ok_or(DataError::CorruptSection)?;
        if header.get(..LINEAR_PHASE_BANK_MAGIC.len()) != Some(LINEAR_PHASE_BANK_MAGIC.as_slice()) {
            return Err(DataError::CorruptSection);
        }
        if read_u64(header, 8) != Some(term_count) {
            return Err(DataError::CorruptSection);
        }
        let flags = read_u64(header, 56).ok_or(DataError::CorruptSection)?;
        if flags & !1 != 0 {
            return Err(DataError::CorruptSection);
        }
        let bank_len = usize::try_from(read_u64(header, 64).ok_or(DataError::CorruptSection)?)
            .map_err(|_| DataError::CorruptSection)?;
        if bank_len != bytes.len() || bank_len % 8 != 0 {
            return Err(DataError::CorruptSection);
        }
        if header.get(72..LINEAR_PHASE_BANK_HEADER_LEN) != Some([0_u8; 56].as_slice()) {
            return Err(DataError::CorruptSection);
        }

        let mut ranges = BankRanges::new();
        let phase0 = linear_plane(
            bytes,
            &mut ranges,
            read_u64(header, 16).ok_or(DataError::CorruptSection)?,
            count,
            8,
        )?;
        let phase1 = linear_plane(
            bytes,
            &mut ranges,
            read_u64(header, 24).ok_or(DataError::CorruptSection)?,
            count,
            8,
        )?;
        let sine = linear_plane(
            bytes,
            &mut ranges,
            read_u64(header, 32).ok_or(DataError::CorruptSection)?,
            count,
            8,
        )?;
        let cosine = linear_plane(
            bytes,
            &mut ranges,
            read_u64(header, 40).ok_or(DataError::CorruptSection)?,
            count,
            8,
        )?;
        let multipliers = if flags & 1 == 0 {
            if read_u64(header, 48) != Some(0) {
                return Err(DataError::CorruptSection);
            }
            None
        } else {
            let offset = read_u64(header, 48).ok_or(DataError::CorruptSection)?;
            Some(I32Array::new(linear_plane(
                bytes,
                &mut ranges,
                offset,
                count
                    .checked_mul(MAX_ARGUMENTS)
                    .ok_or(DataError::CorruptSection)?,
                4,
            )?))
        };

        let end = ranges.end();
        if bytes.len() < end || bytes.len() - end >= 64 {
            return Err(DataError::CorruptSection);
        }

        Ok(Self {
            count,
            bank_len,
            phase0: F64Array::new(phase0),
            phase1: F64Array::new(phase1),
            sine: F64Array::new(sine),
            cosine: F64Array::new(cosine),
            multipliers,
        })
    }

    /// Returns the number of terms.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Returns whether the bank holds no terms.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the total bank size in bytes, including trailing padding.
    #[must_use]
    pub const fn bank_len(&self) -> usize {
        self.bank_len
    }

    /// Returns whether the multiplier plane is present.
    #[must_use]
    pub const fn has_multipliers(&self) -> bool {
        self.multipliers.is_some()
    }

    /// Returns the `phi0` plane.
    #[must_use]
    pub const fn phase0_plane(&self) -> F64Array<'a> {
        self.phase0
    }

    /// Returns the `phi1` plane.
    #[must_use]
    pub const fn phase1_plane(&self) -> F64Array<'a> {
        self.phase1
    }

    /// Returns the sine amplitude plane `S`.
    #[must_use]
    pub const fn sine_plane(&self) -> F64Array<'a> {
        self.sine
    }

    /// Returns the cosine amplitude plane `C`.
    #[must_use]
    pub const fn cosine_plane(&self) -> F64Array<'a> {
        self.cosine
    }

    /// Returns the optional provenance multiplier plane.
    #[must_use]
    pub const fn multiplier_plane(&self) -> Option<I32Array<'a>> {
        self.multipliers
    }

    /// Returns the phase at `T = 0` of term `index`.
    #[must_use]
    pub fn phase0(&self, index: usize) -> Option<f64> {
        self.phase0.get(index)
    }

    /// Returns the phase rate of term `index`.
    #[must_use]
    pub fn phase1(&self, index: usize) -> Option<f64> {
        self.phase1.get(index)
    }

    /// Returns the sine amplitude of term `index`.
    #[must_use]
    pub fn sine(&self, index: usize) -> Option<f64> {
        self.sine.get(index)
    }

    /// Returns the cosine amplitude of term `index`.
    #[must_use]
    pub fn cosine(&self, index: usize) -> Option<f64> {
        self.cosine.get(index)
    }

    /// Returns multiplier `argument` of term `index`.
    #[must_use]
    pub fn multiplier(&self, index: usize, argument: usize) -> Option<i32> {
        if argument >= MAX_ARGUMENTS {
            return None;
        }
        self.multipliers?
            .get(argument.checked_mul(self.count)?.checked_add(index)?)
    }

    /// Returns term `index` as a decoded record.
    #[must_use]
    pub fn term(&self, index: usize) -> Option<LinearPhaseTerm> {
        Some(LinearPhaseTerm {
            s: self.sine.get(index)?,
            c: self.cosine.get(index)?,
            phase0: self.phase0.get(index)?,
            phase1: self.phase1.get(index)?,
        })
    }

    /// Iterates over the decoded terms.
    #[must_use]
    pub const fn iter(&self) -> LinearPhaseIter<'a> {
        LinearPhaseIter {
            bank: *self,
            index: 0,
        }
    }

    fn all_finite(&self) -> bool {
        self.phase0
            .iter()
            .chain(self.phase1.iter())
            .chain(self.sine.iter())
            .chain(self.cosine.iter())
            .all(f64::is_finite)
    }
}

fn linear_plane<'a>(
    bytes: &'a [u8],
    ranges: &mut BankRanges,
    offset: u64,
    count: usize,
    item_size: usize,
) -> Result<&'a [u8], DataError> {
    plane_at(
        bytes,
        ranges,
        offset,
        count,
        item_size,
        LINEAR_PHASE_BANK_HEADER_LEN,
    )
}

/// Resolves one `count`-element plane that must start at or after `min_offset`.
fn plane_at<'a>(
    bytes: &'a [u8],
    ranges: &mut BankRanges,
    offset: u64,
    count: usize,
    item_size: usize,
    min_offset: usize,
) -> Result<&'a [u8], DataError> {
    let start = usize::try_from(offset).map_err(|_| DataError::CorruptSection)?;
    if start % 8 != 0 || start < min_offset {
        return Err(DataError::CorruptSection);
    }
    if count == 0 {
        return Err(DataError::CorruptSection);
    }
    let size = count
        .checked_mul(item_size)
        .ok_or(DataError::CorruptSection)?;
    let end = start.checked_add(size).ok_or(DataError::CorruptSection)?;
    let slice = bytes.get(start..end).ok_or(DataError::CorruptSection)?;
    ranges.push((start, end))?;
    Ok(slice)
}

/// One decoded linear-phase term.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinearPhaseTerm {
    /// Sine amplitude `S`.
    pub s: f64,
    /// Cosine amplitude `C`.
    pub c: f64,
    /// Phase at `T = 0`, radians.
    pub phase0: f64,
    /// Phase rate per time unit, radians.
    pub phase1: f64,
}

/// Iterator over [`LinearPhaseBank`].
#[derive(Clone, Copy, Debug)]
pub struct LinearPhaseIter<'a> {
    bank: LinearPhaseBank<'a>,
    index: usize,
}

impl Iterator for LinearPhaseIter<'_> {
    type Item = LinearPhaseTerm;

    fn next(&mut self) -> Option<Self::Item> {
        let term = self.bank.term(self.index)?;
        self.index += 1;
        Some(term)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.bank.count.saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for LinearPhaseIter<'_> {}

/// Zero-copy schema-6 bank (`term_schema = 6`), revision 1 or revision 2.
///
/// Revision 1 (`OCTBANK3`, 128-byte header, `bank_version` implicit) stores a
/// linear `S`/`C` bank whose `(phi0, phi1)` pairs live in one body-level table.
/// Revision 2 (`OCTBANK3`, 192-byte header, `bank_version = 2`) stores either
/// the same linear layout with a shared table or per-term phases, or a
/// multi-argument bank with `A`, `B`, `m` and optional coefficients,
/// calibration and period planes.
///
/// The contribution of a linear term `i` is
/// `(S_i*sin(F_i) + C_i*cos(F_i)) * T^alpha` with
/// `F_i = phi0_k + phi1_k*T` for the shared layout (`k = index_i`) and
/// `F_i = phi0_i + phi1_i*T` for the per-term layout.
///
/// A multi-argument term `i` contributes
/// `(A_i + cal_b_i + Σ partials_ik*Δ_k) * sin_or_cos(B_i + Σ m_ij*arg_j) * T^alpha`.
///
/// The bank never allocates: every plane is addressed in place and `T^alpha`
/// and the argument values are owned by the theory crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schema6Bank<'a> {
    revision: u16,
    bank_len: usize,
    kind: Schema6Kind<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Schema6Kind<'a> {
    Linear(LinearView<'a>),
    MultiArg(MultiArgView<'a>),
}

/// Borrowed view of one schema-6 bank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Schema6View<'a> {
    /// Linear `S*sin(F) + C*cos(F)` terms (shared or per-term phases).
    Linear(LinearView<'a>),
    /// Multi-argument terms `A*sin_or_cos(B + Σ m_j*arg_j)`.
    MultiArg(MultiArgView<'a>),
}

impl<'a> Schema6Bank<'a> {
    fn parse(section: &Section<'a>) -> Result<Self, DataError> {
        let header = section
            .terms
            .get(..SHARED_BANK_HEADER_LEN)
            .ok_or(DataError::CorruptSection)?;
        if header.get(..SHARED_BANK_MAGIC.len()) != Some(SHARED_BANK_MAGIC.as_slice()) {
            return Err(DataError::CorruptSection);
        }
        match schema6_revision(section.time_unit, section.bank_mode) {
            Some(0) => {
                if section.coef_count != 0 || section.cal.count != 0 || section.has_period {
                    return Err(DataError::CorruptSection);
                }
                let view =
                    LinearView::parse_rev1(section.terms, section.shared_args, section.term_count)?;
                Ok(Self {
                    revision: 0,
                    bank_len: view.bank_len(),
                    kind: Schema6Kind::Linear(view),
                })
            }
            Some(_) => Self::parse_rev2(section),
            None => Err(DataError::CorruptSection),
        }
    }

    fn parse_rev2(section: &Section<'a>) -> Result<Self, DataError> {
        let bytes = section.terms;
        let count = usize::try_from(section.term_count).map_err(|_| DataError::InvalidSection)?;
        let header = bytes
            .get(..SCHEMA6_BANK_HEADER_LEN)
            .ok_or(DataError::CorruptSection)?;
        let version = read_u16(header, 144).ok_or(DataError::CorruptSection)?;
        if version != SCHEMA6_BANK_VERSION {
            return Err(DataError::UnsupportedBankVersion { found: version });
        }
        if header.get(146..SCHEMA6_BANK_HEADER_LEN) != Some([0_u8; 46].as_slice()) {
            return Err(DataError::CorruptSection);
        }
        if read_u64(header, 16) != Some(section.term_count) {
            return Err(DataError::CorruptSection);
        }
        let flags = read_u64(header, 8).ok_or(DataError::CorruptSection)?;
        if flags & !BANK_FLAGS_KNOWN != 0 {
            return Err(DataError::BadBankFlags { found: flags });
        }
        let linear = flags & BANK_FLAG_LINEAR != 0;
        let multi_arg = flags & BANK_FLAG_MULTI_ARG != 0;
        if linear == multi_arg {
            return Err(DataError::BadBankFlags { found: flags });
        }
        let bank_len = usize::try_from(read_u64(header, 136).ok_or(DataError::CorruptSection)?)
            .map_err(|_| DataError::CorruptSection)?;
        if bank_len != bytes.len() || bank_len < SCHEMA6_BANK_HEADER_LEN || bank_len % 8 != 0 {
            return Err(DataError::CorruptSection);
        }

        let expected_mode = if multi_arg {
            BankMode::MultiArg
        } else if flags & BANK_FLAG_SHARED_TABLE != 0 {
            BankMode::LinearShared
        } else {
            BankMode::LinearPerTerm
        };
        if section.bank_mode != expected_mode.id() {
            return Err(DataError::BadBankMode {
                found: section.bank_mode,
            });
        }

        let mut ranges = BankRanges::new();
        let kind = if linear {
            Schema6Kind::Linear(LinearView::parse_rev2(
                section,
                count,
                flags,
                header,
                &mut ranges,
            )?)
        } else {
            Schema6Kind::MultiArg(MultiArgView::parse_rev2(
                section,
                count,
                flags,
                header,
                &mut ranges,
            )?)
        };

        let end = ranges.end();
        if bytes.len() < end || bytes.len() - end >= 64 {
            return Err(DataError::CorruptSection);
        }

        Ok(Self {
            revision: SCHEMA6_BANK_VERSION,
            bank_len,
            kind,
        })
    }

    /// Returns the bank revision: `0` for revision 1, `2` for revision 2.
    #[must_use]
    pub const fn revision(&self) -> u16 {
        self.revision
    }

    /// Returns the number of terms.
    #[must_use]
    pub const fn len(&self) -> usize {
        match &self.kind {
            Schema6Kind::Linear(view) => view.len(),
            Schema6Kind::MultiArg(view) => view.len(),
        }
    }

    /// Returns whether the bank holds no terms.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the total bank size in bytes, including trailing padding.
    #[must_use]
    pub const fn bank_len(&self) -> usize {
        self.bank_len
    }

    /// Returns whether this is a multi-argument bank.
    #[must_use]
    pub const fn is_multi_arg(&self) -> bool {
        matches!(self.kind, Schema6Kind::MultiArg(_))
    }

    /// Returns the typed view of the bank.
    #[must_use]
    pub const fn view(&self) -> Schema6View<'a> {
        match self.kind {
            Schema6Kind::Linear(view) => Schema6View::Linear(view),
            Schema6Kind::MultiArg(view) => Schema6View::MultiArg(view),
        }
    }

    fn into_rev1_shared(self) -> Result<SharedLinearPhaseBank<'a>, DataError> {
        match self.kind {
            Schema6Kind::Linear(view) if self.revision == 0 && view.has_shared_table() => {
                Ok(SharedLinearPhaseBank { inner: view })
            }
            _ => Err(DataError::CorruptSection),
        }
    }

    fn all_finite(&self) -> bool {
        match &self.kind {
            Schema6Kind::Linear(view) => view.all_finite(),
            Schema6Kind::MultiArg(view) => view.all_finite(),
        }
    }
}

impl<'a> Schema6View<'a> {
    /// Returns the number of terms.
    #[must_use]
    pub const fn len(&self) -> usize {
        match self {
            Self::Linear(view) => view.len(),
            Self::MultiArg(view) => view.len(),
        }
    }

    /// Returns whether the view holds no terms.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Shared body-level `(phi0, phi1)` table of a linear schema-6 bank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharedTable<'a> {
    offset: u64,
    phase0: F64Array<'a>,
    phase1: F64Array<'a>,
}

/// Zero-copy linear schema-6 view (shared or per-term phases).
///
/// Planes are addressed in place. With a shared table the term only stores a
/// `u32` index into the body-level table; with per-term phases the `phi0` and
/// `phi1` planes have one entry per term. The two layouts are mutually
/// exclusive, which the bank flags enforce.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinearView<'a> {
    count: usize,
    bank_len: usize,
    sine: F64Array<'a>,
    cosine: F64Array<'a>,
    indices: Option<U32Array<'a>>,
    table: Option<SharedTable<'a>>,
    phase0: Option<F64Array<'a>>,
    phase1: Option<F64Array<'a>>,
}

impl<'a> LinearView<'a> {
    fn parse_rev1(bytes: &'a [u8], args: &'a [u8], term_count: u64) -> Result<Self, DataError> {
        let count = usize::try_from(term_count).map_err(|_| DataError::InvalidSection)?;
        let header = bytes
            .get(..SHARED_BANK_HEADER_LEN)
            .ok_or(DataError::CorruptSection)?;
        if header.get(..SHARED_BANK_MAGIC.len()) != Some(SHARED_BANK_MAGIC.as_slice()) {
            return Err(DataError::CorruptSection);
        }
        if read_u64(header, 8) != Some(term_count) {
            return Err(DataError::CorruptSection);
        }
        let table_offset = read_u64(header, 16).ok_or(DataError::CorruptSection)?;
        let argument_count =
            usize::try_from(read_u32(header, 24).ok_or(DataError::CorruptSection)?)
                .map_err(|_| DataError::CorruptSection)?;
        if argument_count == 0 {
            return Err(DataError::CorruptSection);
        }
        let table_len = argument_count
            .checked_mul(SHARED_ARGUMENT_LEN)
            .ok_or(DataError::CorruptSection)?;
        if args.len() != table_len {
            return Err(DataError::CorruptSection);
        }
        if read_u32(header, 28) != Some(0) {
            return Err(DataError::CorruptSection);
        }
        if read_u64(header, 56) != Some(0) {
            return Err(DataError::CorruptSection);
        }
        let bank_len = usize::try_from(read_u64(header, 64).ok_or(DataError::CorruptSection)?)
            .map_err(|_| DataError::CorruptSection)?;
        if bank_len != bytes.len() || bank_len % 8 != 0 {
            return Err(DataError::CorruptSection);
        }
        if header.get(72..SHARED_BANK_HEADER_LEN) != Some([0_u8; 56].as_slice()) {
            return Err(DataError::CorruptSection);
        }

        let mut ranges = BankRanges::new();
        let sine = plane_at(
            bytes,
            &mut ranges,
            read_u64(header, 32).ok_or(DataError::CorruptSection)?,
            count,
            8,
            SHARED_BANK_HEADER_LEN,
        )?;
        let cosine = plane_at(
            bytes,
            &mut ranges,
            read_u64(header, 40).ok_or(DataError::CorruptSection)?,
            count,
            8,
            SHARED_BANK_HEADER_LEN,
        )?;
        let indices = plane_at(
            bytes,
            &mut ranges,
            read_u64(header, 48).ok_or(DataError::CorruptSection)?,
            count,
            4,
            SHARED_BANK_HEADER_LEN,
        )?;
        let (phase0, phase1) = args.split_at(argument_count * 8);
        let indices = U32Array::new(indices);
        for value in indices.iter() {
            if usize::try_from(value).map_or(true, |value| value >= argument_count) {
                return Err(DataError::CorruptSection);
            }
        }

        Ok(Self {
            count,
            bank_len,
            sine: F64Array::new(sine),
            cosine: F64Array::new(cosine),
            indices: Some(indices),
            table: Some(SharedTable {
                offset: table_offset,
                phase0: F64Array::new(phase0),
                phase1: F64Array::new(phase1),
            }),
            phase0: None,
            phase1: None,
        })
    }

    fn parse_rev2(
        section: &Section<'a>,
        count: usize,
        flags: u64,
        header: &[u8],
        ranges: &mut BankRanges,
    ) -> Result<Self, DataError> {
        let shared = flags & BANK_FLAG_SHARED_TABLE != 0;
        let per_term = flags & BANK_FLAG_PER_TERM_PHI != 0;
        if shared == per_term
            || flags & (BANK_FLAG_HAS_COEFS | BANK_FLAG_HAS_CAL | BANK_FLAG_HAS_PERIOD) != 0
        {
            return Err(DataError::BadBankFlags { found: flags });
        }
        if section.coef_count != 0 || section.cal.count != 0 || section.has_period {
            return Err(DataError::CorruptSection);
        }
        for offset in [80_usize, 88, 96, 104, 112, 120, 128] {
            if read_u64(header, offset) != Some(0) {
                return Err(DataError::CorruptSection);
            }
        }
        let bytes = section.terms;
        let sine = F64Array::new(plane_at(
            bytes,
            ranges,
            read_u64(header, 40).ok_or(DataError::CorruptSection)?,
            count,
            8,
            SCHEMA6_BANK_HEADER_LEN,
        )?);
        let cosine = F64Array::new(plane_at(
            bytes,
            ranges,
            read_u64(header, 48).ok_or(DataError::CorruptSection)?,
            count,
            8,
            SCHEMA6_BANK_HEADER_LEN,
        )?);

        let (indices, table, phase0, phase1) = if shared {
            let args_offset = read_u64(header, 24).ok_or(DataError::CorruptSection)?;
            let argument_count =
                usize::try_from(read_u64(header, 32).ok_or(DataError::CorruptSection)?)
                    .map_err(|_| DataError::CorruptSection)?;
            if args_offset == 0 || argument_count == 0 {
                return Err(DataError::CorruptSection);
            }
            let table_len = argument_count
                .checked_mul(SHARED_ARGUMENT_LEN)
                .ok_or(DataError::CorruptSection)?;
            if section.shared_args.len() != table_len {
                return Err(DataError::CorruptSection);
            }
            let indices = U32Array::new(plane_at(
                bytes,
                ranges,
                read_u64(header, 56).ok_or(DataError::CorruptSection)?,
                count,
                4,
                SCHEMA6_BANK_HEADER_LEN,
            )?);
            for value in indices.iter() {
                if usize::try_from(value).map_or(true, |value| value >= argument_count) {
                    return Err(DataError::CorruptSection);
                }
            }
            let (phase0, phase1) = section.shared_args.split_at(argument_count * 8);
            (
                Some(indices),
                Some(SharedTable {
                    offset: args_offset,
                    phase0: F64Array::new(phase0),
                    phase1: F64Array::new(phase1),
                }),
                None,
                None,
            )
        } else {
            if read_u64(header, 24) != Some(0)
                || read_u64(header, 32) != Some(0)
                || read_u64(header, 56) != Some(0)
            {
                return Err(DataError::CorruptSection);
            }
            let phase0 = F64Array::new(plane_at(
                bytes,
                ranges,
                read_u64(header, 64).ok_or(DataError::CorruptSection)?,
                count,
                8,
                SCHEMA6_BANK_HEADER_LEN,
            )?);
            let phase1 = F64Array::new(plane_at(
                bytes,
                ranges,
                read_u64(header, 72).ok_or(DataError::CorruptSection)?,
                count,
                8,
                SCHEMA6_BANK_HEADER_LEN,
            )?);
            (None, None, Some(phase0), Some(phase1))
        };

        Ok(Self {
            count,
            bank_len: section.terms.len(),
            sine,
            cosine,
            indices,
            table,
            phase0,
            phase1,
        })
    }

    /// Returns the number of terms.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Returns whether the view holds no terms.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the total bank size in bytes, including trailing padding.
    #[must_use]
    pub const fn bank_len(&self) -> usize {
        self.bank_len
    }

    /// Returns whether the bank references one shared argument table.
    #[must_use]
    pub const fn has_shared_table(&self) -> bool {
        self.table.is_some()
    }

    /// Returns whether every term stores its own `phi0`/`phi1` pair.
    #[must_use]
    pub const fn has_per_term_phases(&self) -> bool {
        self.phase0.is_some() && self.phase1.is_some()
    }

    /// Returns the number of entries in the shared argument table.
    ///
    /// Zero for a per-term bank.
    #[must_use]
    pub fn argument_count(&self) -> usize {
        self.table.map_or(0, |table| table.phase0.len())
    }

    /// Returns the absolute offset of the shared argument table, or zero.
    #[must_use]
    pub fn table_offset(&self) -> u64 {
        self.table.map_or(0, |table| table.offset)
    }

    /// Returns the `phi0` plane: the table for a shared bank, per-term values
    /// otherwise.
    #[must_use]
    pub fn phase0_plane(&self) -> F64Array<'a> {
        match (&self.table, self.phase0) {
            (Some(table), _) => table.phase0,
            (None, Some(plane)) => plane,
            (None, None) => F64Array::new(&[]),
        }
    }

    /// Returns the `phi1` plane: the table for a shared bank, per-term values
    /// otherwise.
    #[must_use]
    pub fn phase1_plane(&self) -> F64Array<'a> {
        match (&self.table, self.phase1) {
            (Some(table), _) => table.phase1,
            (None, Some(plane)) => plane,
            (None, None) => F64Array::new(&[]),
        }
    }

    /// Returns the sine amplitude plane `S`.
    #[must_use]
    pub const fn sine_plane(&self) -> F64Array<'a> {
        self.sine
    }

    /// Returns the cosine amplitude plane `C`.
    #[must_use]
    pub const fn cosine_plane(&self) -> F64Array<'a> {
        self.cosine
    }

    /// Returns the `u32` argument-index plane of a shared bank.
    #[must_use]
    pub const fn index_plane(&self) -> Option<U32Array<'a>> {
        self.indices
    }

    /// Returns the shared table entry `index`.
    #[must_use]
    pub fn shared_argument(&self, index: usize) -> Option<(f64, f64)> {
        let table = self.table?;
        Some((table.phase0.get(index)?, table.phase1.get(index)?))
    }

    /// Returns the argument index of term `index`.
    #[must_use]
    pub fn argument_index(&self, index: usize) -> Option<u32> {
        self.indices?.get(index)
    }

    /// Returns the phase at `T = 0` of term `index`.
    #[must_use]
    pub fn phase0(&self, index: usize) -> Option<f64> {
        match &self.table {
            Some(table) => table
                .phase0
                .get(usize::try_from(self.indices?.get(index)?).ok()?),
            None => self.phase0?.get(index),
        }
    }

    /// Returns the phase rate of term `index`.
    #[must_use]
    pub fn phase1(&self, index: usize) -> Option<f64> {
        match &self.table {
            Some(table) => table
                .phase1
                .get(usize::try_from(self.indices?.get(index)?).ok()?),
            None => self.phase1?.get(index),
        }
    }

    /// Returns the `(phi0, phi1)` pair of term `index`.
    #[must_use]
    pub fn argument(&self, index: usize) -> Option<(f64, f64)> {
        Some((self.phase0(index)?, self.phase1(index)?))
    }

    /// Returns the sine amplitude of term `index`.
    #[must_use]
    pub fn sine(&self, index: usize) -> Option<f64> {
        self.sine.get(index)
    }

    /// Returns the cosine amplitude of term `index`.
    #[must_use]
    pub fn cosine(&self, index: usize) -> Option<f64> {
        self.cosine.get(index)
    }

    /// Returns term `index` as a decoded record.
    #[must_use]
    pub fn term(&self, index: usize) -> Option<LinearTerm> {
        Some(LinearTerm {
            s: self.sine.get(index)?,
            c: self.cosine.get(index)?,
            phase0: self.phase0(index)?,
            phase1: self.phase1(index)?,
        })
    }

    /// Iterates over the decoded terms.
    #[must_use]
    pub const fn iter(&self) -> LinearIter<'a> {
        LinearIter {
            view: *self,
            index: 0,
        }
    }

    fn all_finite(&self) -> bool {
        let planes = [Some(self.sine), Some(self.cosine), self.phase0, self.phase1];
        let table_finite = self.table.into_iter().all(|table| {
            table
                .phase0
                .iter()
                .chain(table.phase1.iter())
                .all(f64::is_finite)
        });
        table_finite
            && planes
                .into_iter()
                .flatten()
                .all(|plane| plane.iter().all(f64::is_finite))
    }
}

/// One decoded linear schema-6 term.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinearTerm {
    /// Sine amplitude `S`.
    pub s: f64,
    /// Cosine amplitude `C`.
    pub c: f64,
    /// Phase at `T = 0`, radians.
    pub phase0: f64,
    /// Phase rate per time unit, radians.
    pub phase1: f64,
}

/// Iterator over [`LinearView`].
#[derive(Clone, Copy, Debug)]
pub struct LinearIter<'a> {
    view: LinearView<'a>,
    index: usize,
}

impl Iterator for LinearIter<'_> {
    type Item = LinearTerm;

    fn next(&mut self) -> Option<Self::Item> {
        let term = self.view.term(self.index)?;
        self.index += 1;
        Some(term)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.view.count.saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for LinearIter<'_> {}

/// Zero-copy multi-argument schema-6 view.
///
/// Plane layout matches the schema-3 bank: one `A` and one `B` value per term,
/// `m[j*count + i]` multipliers for argument `j` and term `i`, and optional
/// `coefs[j*count + i]`, `cal_b[i]`, `partials[k*count + i]` and `period[i]`
/// planes. `T^alpha`, the arguments and the calibration deltas are owned by
/// the theory crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MultiArgView<'a> {
    count: usize,
    bank_len: usize,
    arg_count: u8,
    coef_count: u8,
    cal_count: u8,
    amplitude: F64Array<'a>,
    phase: F64Array<'a>,
    multipliers: I16Array<'a>,
    coefficients: Option<F64Array<'a>>,
    calibration_bias: Option<F64Array<'a>>,
    calibration_partials: Option<F64Array<'a>>,
    periods: Option<F64Array<'a>>,
}

impl<'a> MultiArgView<'a> {
    fn parse_rev2(
        section: &Section<'a>,
        count: usize,
        flags: u64,
        header: &[u8],
        ranges: &mut BankRanges,
    ) -> Result<Self, DataError> {
        for offset in [24_usize, 32, 56, 64, 72] {
            if read_u64(header, offset) != Some(0) {
                return Err(DataError::CorruptSection);
            }
        }
        let arg_count = usize::from(section.arg_count);
        if arg_count == 0 || arg_count > MAX_ARGUMENTS {
            return Err(DataError::BadArgumentCount {
                found: section.arg_count,
            });
        }
        let bytes = section.terms;
        let amplitude = F64Array::new(plane_at(
            bytes,
            ranges,
            read_u64(header, 80).ok_or(DataError::CorruptSection)?,
            count,
            8,
            SCHEMA6_BANK_HEADER_LEN,
        )?);
        let phase = F64Array::new(plane_at(
            bytes,
            ranges,
            read_u64(header, 88).ok_or(DataError::CorruptSection)?,
            count,
            8,
            SCHEMA6_BANK_HEADER_LEN,
        )?);
        let multipliers = I16Array::new(plane_at(
            bytes,
            ranges,
            read_u64(header, 96).ok_or(DataError::CorruptSection)?,
            arg_count
                .checked_mul(count)
                .ok_or(DataError::CorruptSection)?,
            2,
            SCHEMA6_BANK_HEADER_LEN,
        )?);

        let has_coefs = flags & BANK_FLAG_HAS_COEFS != 0;
        if has_coefs != (section.coef_count != 0) {
            return Err(DataError::CorruptSection);
        }
        let coefficients = if has_coefs {
            let coefficient_len = usize::from(section.coef_count)
                .checked_mul(count)
                .ok_or(DataError::CorruptSection)?;
            Some(F64Array::new(plane_at(
                bytes,
                ranges,
                read_u64(header, 104).ok_or(DataError::CorruptSection)?,
                coefficient_len,
                8,
                SCHEMA6_BANK_HEADER_LEN,
            )?))
        } else {
            if read_u64(header, 104) != Some(0) {
                return Err(DataError::CorruptSection);
            }
            None
        };

        let has_cal = flags & BANK_FLAG_HAS_CAL != 0;
        if has_cal != (section.cal.count != 0) || has_cal != (section.cal.kind != 0) {
            return Err(DataError::CorruptSection);
        }
        let (calibration_bias, calibration_partials) = if has_cal {
            let bias = F64Array::new(plane_at(
                bytes,
                ranges,
                read_u64(header, 112).ok_or(DataError::CorruptSection)?,
                count,
                8,
                SCHEMA6_BANK_HEADER_LEN,
            )?);
            let partial_len = usize::from(section.cal.count)
                .checked_mul(count)
                .ok_or(DataError::CorruptSection)?;
            let partials = F64Array::new(plane_at(
                bytes,
                ranges,
                read_u64(header, 120).ok_or(DataError::CorruptSection)?,
                partial_len,
                8,
                SCHEMA6_BANK_HEADER_LEN,
            )?);
            (Some(bias), Some(partials))
        } else {
            if read_u64(header, 112) != Some(0) || read_u64(header, 120) != Some(0) {
                return Err(DataError::CorruptSection);
            }
            (None, None)
        };

        let has_period = flags & BANK_FLAG_HAS_PERIOD != 0;
        if has_period != section.has_period {
            return Err(DataError::CorruptSection);
        }
        let periods = if has_period {
            Some(F64Array::new(plane_at(
                bytes,
                ranges,
                read_u64(header, 128).ok_or(DataError::CorruptSection)?,
                count,
                8,
                SCHEMA6_BANK_HEADER_LEN,
            )?))
        } else {
            if read_u64(header, 128) != Some(0) {
                return Err(DataError::CorruptSection);
            }
            None
        };

        Ok(Self {
            count,
            bank_len: bytes.len(),
            arg_count: section.arg_count,
            coef_count: section.coef_count,
            cal_count: section.cal.count,
            amplitude,
            phase,
            multipliers,
            coefficients,
            calibration_bias,
            calibration_partials,
            periods,
        })
    }

    /// Returns the number of terms.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Returns whether the view holds no terms.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the total bank size in bytes, including trailing padding.
    #[must_use]
    pub const fn bank_len(&self) -> usize {
        self.bank_len
    }

    /// Returns the number of fundamental arguments per term.
    #[must_use]
    pub const fn arg_count(&self) -> u8 {
        self.arg_count
    }

    /// Returns the number of stored source coefficients per term.
    #[must_use]
    pub const fn coefficient_count(&self) -> u8 {
        self.coef_count
    }

    /// Returns the number of calibration partial derivatives per term.
    #[must_use]
    pub const fn calibration_count(&self) -> u8 {
        self.cal_count
    }

    /// Returns whether every term stores a period in years.
    #[must_use]
    pub const fn has_period(&self) -> bool {
        self.periods.is_some()
    }

    /// Returns the raw amplitude plane `A`.
    #[must_use]
    pub const fn amplitude_plane(&self) -> F64Array<'a> {
        self.amplitude
    }

    /// Returns the raw phase plane `B`.
    #[must_use]
    pub const fn phase_plane(&self) -> F64Array<'a> {
        self.phase
    }

    /// Returns the multiplier plane, `arg_count * count` elements laid out as
    /// `m[j*count + i]`.
    #[must_use]
    pub const fn multiplier_plane(&self) -> I16Array<'a> {
        self.multipliers
    }

    /// Returns the source coefficient plane, `coef_count * count` elements
    /// laid out as `coefs[j*count + i]`.
    #[must_use]
    pub const fn coefficient_plane(&self) -> Option<F64Array<'a>> {
        self.coefficients
    }

    /// Returns the constant calibration bias plane `cal.b`.
    #[must_use]
    pub const fn calibration_bias_plane(&self) -> Option<F64Array<'a>> {
        self.calibration_bias
    }

    /// Returns the calibration partial plane, `cal_count * count` elements
    /// laid out as `partials[k*count + i]`.
    #[must_use]
    pub const fn calibration_partial_plane(&self) -> Option<F64Array<'a>> {
        self.calibration_partials
    }

    /// Returns the optional period plane, in years.
    #[must_use]
    pub const fn period_plane(&self) -> Option<F64Array<'a>> {
        self.periods
    }

    /// Returns multiplier `arg` of term `index`.
    #[must_use]
    pub fn multiplier(&self, index: usize, arg: usize) -> Option<i16> {
        if arg >= usize::from(self.arg_count) {
            return None;
        }
        self.multipliers
            .get(arg.checked_mul(self.count)?.checked_add(index)?)
    }

    /// Returns the raw amplitude `A` of term `index`.
    #[must_use]
    pub fn amplitude(&self, index: usize) -> Option<f64> {
        self.amplitude.get(index)
    }

    /// Returns the phase `B` of term `index`.
    #[must_use]
    pub fn phase(&self, index: usize) -> Option<f64> {
        self.phase.get(index)
    }

    /// Returns source coefficient `coef` of term `index`.
    #[must_use]
    pub fn coefficient(&self, index: usize, coef: usize) -> Option<f64> {
        if coef >= usize::from(self.coef_count) {
            return None;
        }
        self.coefficients?
            .get(coef.checked_mul(self.count)?.checked_add(index)?)
    }

    /// Returns the constant calibration bias of term `index`.
    #[must_use]
    pub fn calibration_bias(&self, index: usize) -> Option<f64> {
        self.calibration_bias?.get(index)
    }

    /// Returns calibration partial `partial` of term `index`.
    #[must_use]
    pub fn calibration_partial(&self, index: usize, partial: usize) -> Option<f64> {
        if partial >= usize::from(self.cal_count) {
            return None;
        }
        self.calibration_partials?
            .get(partial.checked_mul(self.count)?.checked_add(index)?)
    }

    /// Returns the optional period in years of term `index`.
    #[must_use]
    pub fn period(&self, index: usize) -> Option<f64> {
        self.periods?.get(index)
    }

    /// Returns term `index` as a decoded record.
    #[must_use]
    pub fn term(&self, index: usize) -> Option<MultiArgTerm> {
        let mut multipliers = [0_i16; MAX_ARGUMENTS];
        for (arg, slot) in multipliers
            .iter_mut()
            .take(usize::from(self.arg_count))
            .enumerate()
        {
            *slot = self.multiplier(index, arg)?;
        }
        Some(MultiArgTerm {
            multipliers,
            arg_count: self.arg_count,
            amplitude: self.amplitude.get(index)?,
            phase: self.phase.get(index)?,
        })
    }

    /// Iterates over the decoded terms.
    #[must_use]
    pub const fn iter(&self) -> MultiArgIter<'a> {
        MultiArgIter {
            view: *self,
            index: 0,
        }
    }

    fn all_finite(&self) -> bool {
        let planes = [
            Some(self.amplitude),
            Some(self.phase),
            self.coefficients,
            self.calibration_bias,
            self.calibration_partials,
            self.periods,
        ];
        planes
            .into_iter()
            .flatten()
            .all(|plane| plane.iter().all(f64::is_finite))
    }
}

/// One decoded multi-argument schema-6 term.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MultiArgTerm {
    /// Multipliers `m_j` for the first `arg_count` arguments (zero padded).
    pub multipliers: [i16; MAX_ARGUMENTS],
    /// Number of meaningful multiplier entries.
    pub arg_count: u8,
    /// Raw amplitude `A`.
    pub amplitude: f64,
    /// Phase `B`, radians.
    pub phase: f64,
}

impl MultiArgTerm {
    /// Returns the multipliers that are in use.
    #[must_use]
    pub fn multipliers(&self) -> &[i16] {
        &self.multipliers[..usize::from(self.arg_count).min(MAX_ARGUMENTS)]
    }
}

/// Iterator over [`MultiArgView`].
#[derive(Clone, Copy, Debug)]
pub struct MultiArgIter<'a> {
    view: MultiArgView<'a>,
    index: usize,
}

impl Iterator for MultiArgIter<'_> {
    type Item = MultiArgTerm;

    fn next(&mut self) -> Option<Self::Item> {
        let term = self.view.term(self.index)?;
        self.index += 1;
        Some(term)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.view.count.saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for MultiArgIter<'_> {}

/// Zero-copy shared-argument linear-phase bank (`term_schema = 6`, revision 1).
///
/// Revision 1 is the original 128-byte `OCTBANK3` layout: `S`, `C` and a `u32`
/// argument index per term plus one body-level `(phi0, phi1)` table. The type
/// is kept as a thin view over [`LinearView`] so that revision-1 containers and
/// their consumers keep working unchanged while revision 2 is introduced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharedLinearPhaseBank<'a> {
    inner: LinearView<'a>,
}

impl<'a> SharedLinearPhaseBank<'a> {
    /// Returns the number of terms.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.inner.len()
    }

    /// Returns whether the bank holds no terms.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Returns the total bank size in bytes, including trailing padding.
    #[must_use]
    pub const fn bank_len(&self) -> usize {
        self.inner.bank_len()
    }

    /// Returns the absolute file offset of the argument table.
    #[must_use]
    pub fn args_offset(&self) -> u64 {
        self.inner.table_offset()
    }

    /// Returns the number of distinct arguments in the table.
    #[must_use]
    pub fn argument_count(&self) -> usize {
        self.inner.argument_count()
    }

    /// Returns the `phi0` plane of the shared argument table.
    #[must_use]
    pub fn argument_phase0_plane(&self) -> F64Array<'a> {
        self.inner.phase0_plane()
    }

    /// Returns the `phi1` plane of the shared argument table.
    #[must_use]
    pub fn argument_phase1_plane(&self) -> F64Array<'a> {
        self.inner.phase1_plane()
    }

    /// Returns the sine amplitude plane `S`.
    #[must_use]
    pub const fn sine_plane(&self) -> F64Array<'a> {
        self.inner.sine_plane()
    }

    /// Returns the cosine amplitude plane `C`.
    #[must_use]
    pub const fn cosine_plane(&self) -> F64Array<'a> {
        self.inner.cosine_plane()
    }

    /// Returns the `u32` argument-index plane.
    #[must_use]
    pub const fn index_plane(&self) -> U32Array<'a> {
        match self.inner.index_plane() {
            Some(plane) => plane,
            None => U32Array::new(&[]),
        }
    }

    /// Returns the `(phi0, phi1)` pair of argument `index`.
    #[must_use]
    pub fn argument(&self, index: usize) -> Option<(f64, f64)> {
        self.inner.shared_argument(index)
    }

    /// Returns the argument index of term `index`.
    #[must_use]
    pub fn argument_index(&self, index: usize) -> Option<u32> {
        self.inner.argument_index(index)
    }

    /// Returns the sine amplitude of term `index`.
    #[must_use]
    pub fn sine(&self, index: usize) -> Option<f64> {
        self.inner.sine(index)
    }

    /// Returns the cosine amplitude of term `index`.
    #[must_use]
    pub fn cosine(&self, index: usize) -> Option<f64> {
        self.inner.cosine(index)
    }

    /// Returns term `index` as a decoded record.
    #[must_use]
    pub fn term(&self, index: usize) -> Option<SharedLinearPhaseTerm> {
        Some(SharedLinearPhaseTerm {
            s: self.inner.sine(index)?,
            c: self.inner.cosine(index)?,
            argument: self.inner.argument_index(index)?,
        })
    }

    /// Iterates over the decoded terms.
    #[must_use]
    pub const fn iter(&self) -> SharedLinearPhaseIter<'a> {
        SharedLinearPhaseIter {
            bank: *self,
            index: 0,
        }
    }
}

/// One decoded shared-argument term.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SharedLinearPhaseTerm {
    /// Sine amplitude `S`.
    pub s: f64,
    /// Cosine amplitude `C`.
    pub c: f64,
    /// Index into the body argument table.
    pub argument: u32,
}

/// Iterator over [`SharedLinearPhaseBank`].
#[derive(Clone, Copy, Debug)]
pub struct SharedLinearPhaseIter<'a> {
    bank: SharedLinearPhaseBank<'a>,
    index: usize,
}

impl Iterator for SharedLinearPhaseIter<'_> {
    type Item = SharedLinearPhaseTerm;

    fn next(&mut self) -> Option<Self::Item> {
        let term = self.bank.term(self.index)?;
        self.index += 1;
        Some(term)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.bank.len().saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for SharedLinearPhaseIter<'_> {}

/// Resolves the argument table of a schema-6 section.
///
/// Returns `Some(&[])` for a per-term or multi-argument revision-2 bank and
/// `None` when the declared table lies outside the mapped bytes.
fn schema6_shared_table<'a>(
    bytes: &'a [u8],
    terms: &[u8],
    revision: Option<u16>,
) -> Option<&'a [u8]> {
    match revision {
        Some(0) => {
            let header = terms.get(..SHARED_BANK_HEADER_LEN)?;
            let offset = usize::try_from(read_u64(header, 16)?).ok()?;
            let count = usize::try_from(read_u32(header, 24)?).ok()?;
            let len = count.checked_mul(SHARED_ARGUMENT_LEN)?;
            bytes.get(offset..offset.checked_add(len)?)
        }
        Some(_) => {
            let header = terms.get(..SCHEMA6_BANK_HEADER_LEN)?;
            let flags = read_u64(header, 8)?;
            if flags & BANK_FLAG_SHARED_TABLE == 0 {
                return Some(&[]);
            }
            let offset = usize::try_from(read_u64(header, 24)?).ok()?;
            let count = usize::try_from(read_u64(header, 32)?).ok()?;
            let len = count.checked_mul(SHARED_ARGUMENT_LEN)?;
            bytes.get(offset..offset.checked_add(len)?)
        }
        // Neither revision marker: let validation report the exact byte.
        None => Some(&[]),
    }
}

/// Zero-copy SoA term bank (`term_schema = 3`).
///
/// The bank starts with an 80-byte header (`OCTBANK\0` magic, eight `u64`
/// array offsets, flags) followed by the arrays. Every offset is relative to
/// the start of the bank, 8-aligned and either zero (array absent) or an exact
/// fit for the array implied by the section metadata. Arrays follow each other
/// with optional 8-byte padding; up to 7 bytes of trailing padding are
/// accepted.
///
/// | Accessor | Length | Layout |
/// |---|---|---|
/// | [`TermBank::amplitudes`] | `count` | `A` |
/// | [`TermBank::phases`] | `count` | `B` / phase |
/// | [`TermBank::linear_coefficients`] | `count` | `C` (VSOP87; optional) |
/// | [`TermBank::multipliers`] | `arg_count * count` | `m[j*count + i]` |
/// | [`TermBank::coefficients`] | `coef_count * count` | `coefs[j*count + i]` |
/// | [`TermBank::calibration_biases`] | `count` | `cal.b` |
/// | [`TermBank::calibration_partials`] | `cal_count * count` | `partials[k*count + i]` |
/// | [`TermBank::periods`] | `count` | `period_years` |
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TermBank<'a> {
    count: usize,
    arg_count: u8,
    coef_count: u8,
    cal_count: u8,
    amplitudes: Option<F64Array<'a>>,
    phases: Option<F64Array<'a>>,
    linear: Option<F64Array<'a>>,
    multipliers: Option<I16Array<'a>>,
    coefficients: Option<F64Array<'a>>,
    calibration_biases: Option<F64Array<'a>>,
    calibration_partials: Option<F64Array<'a>>,
    periods: Option<F64Array<'a>>,
}

/// Collects the byte ranges of a bank so that overlaps can be rejected.
struct BankRanges {
    ranges: [Option<(usize, usize)>; 16],
    used: usize,
}

impl BankRanges {
    fn new() -> Self {
        Self {
            ranges: [None; 16],
            used: 0,
        }
    }

    fn push(&mut self, range: (usize, usize)) -> Result<(), DataError> {
        for existing in self.ranges.iter().flatten() {
            if range.0 < existing.1 && existing.0 < range.1 {
                return Err(DataError::CorruptSection);
            }
        }
        let slot = self
            .ranges
            .get_mut(self.used)
            .ok_or(DataError::CorruptSection)?;
        *slot = Some(range);
        self.used += 1;
        Ok(())
    }

    fn end(&self) -> usize {
        self.ranges
            .iter()
            .flatten()
            .map(|(_, end)| *end)
            .max()
            .unwrap_or(BANK_HEADER_LEN)
    }
}

fn bank_array<'a>(
    bytes: &'a [u8],
    ranges: &mut BankRanges,
    offset: u64,
    expected_len: usize,
    item_size: usize,
    absent_allowed: bool,
) -> Result<Option<&'a [u8]>, DataError> {
    if offset == 0 {
        return if absent_allowed {
            Ok(None)
        } else {
            Err(DataError::CorruptSection)
        };
    }
    if expected_len == 0 {
        return Err(DataError::CorruptSection);
    }
    let start = usize::try_from(offset).map_err(|_| DataError::CorruptSection)?;
    if start % 8 != 0 || start < BANK_HEADER_LEN {
        return Err(DataError::CorruptSection);
    }
    let size = expected_len
        .checked_mul(item_size)
        .ok_or(DataError::CorruptSection)?;
    let end = start.checked_add(size).ok_or(DataError::CorruptSection)?;
    let slice = bytes.get(start..end).ok_or(DataError::CorruptSection)?;
    ranges.push((start, end))?;
    Ok(Some(slice))
}

impl<'a> TermBank<'a> {
    fn parse(
        bytes: &'a [u8],
        term_count: u64,
        arg_count: u8,
        coef_count: u8,
        cal_count: u8,
        has_period: bool,
    ) -> Result<Self, DataError> {
        let count = usize::try_from(term_count).map_err(|_| DataError::InvalidSection)?;
        let header = bytes
            .get(..BANK_HEADER_LEN)
            .ok_or(DataError::CorruptSection)?;
        if header.get(..BANK_MAGIC.len()) != Some(BANK_MAGIC.as_slice()) {
            return Err(DataError::CorruptSection);
        }
        if header.get(72..BANK_HEADER_LEN) != Some([0_u8; 8].as_slice()) {
            return Err(DataError::CorruptSection);
        }

        let mut ranges = BankRanges::new();
        let amplitudes = bank_array(
            bytes,
            &mut ranges,
            read_u64(header, 8).ok_or(DataError::CorruptSection)?,
            count,
            8,
            false,
        )?;
        let phases = bank_array(
            bytes,
            &mut ranges,
            read_u64(header, 16).ok_or(DataError::CorruptSection)?,
            count,
            8,
            false,
        )?;
        let linear = bank_array(
            bytes,
            &mut ranges,
            read_u64(header, 24).ok_or(DataError::CorruptSection)?,
            count,
            8,
            true,
        )?;
        let multiplier_len = usize::from(arg_count)
            .checked_mul(count)
            .ok_or(DataError::CorruptSection)?;
        let multipliers = bank_array(
            bytes,
            &mut ranges,
            read_u64(header, 32).ok_or(DataError::CorruptSection)?,
            multiplier_len,
            2,
            arg_count == 0,
        )?
        .map(I16Array::new);
        let coefficient_len = usize::from(coef_count)
            .checked_mul(count)
            .ok_or(DataError::CorruptSection)?;
        let coefficients = bank_array(
            bytes,
            &mut ranges,
            read_u64(header, 40).ok_or(DataError::CorruptSection)?,
            coefficient_len,
            8,
            coef_count == 0,
        )?
        .map(F64Array::new);
        let calibration_biases = bank_array(
            bytes,
            &mut ranges,
            read_u64(header, 48).ok_or(DataError::CorruptSection)?,
            count,
            8,
            cal_count == 0,
        )?
        .map(F64Array::new);
        let partial_len = usize::from(cal_count)
            .checked_mul(count)
            .ok_or(DataError::CorruptSection)?;
        let calibration_partials = bank_array(
            bytes,
            &mut ranges,
            read_u64(header, 56).ok_or(DataError::CorruptSection)?,
            partial_len,
            8,
            cal_count == 0,
        )?
        .map(F64Array::new);
        let periods = bank_array(
            bytes,
            &mut ranges,
            read_u64(header, 64).ok_or(DataError::CorruptSection)?,
            count,
            8,
            !has_period,
        )?
        .map(F64Array::new);

        if ranges.end() > bytes.len() || bytes.len() - ranges.end() >= 8 {
            return Err(DataError::CorruptSection);
        }

        Ok(Self {
            count,
            arg_count,
            coef_count,
            cal_count,
            amplitudes: amplitudes.map(F64Array::new),
            phases: phases.map(F64Array::new),
            linear: linear.map(F64Array::new),
            multipliers,
            coefficients,
            calibration_biases,
            calibration_partials,
            periods,
        })
    }

    /// Returns the number of terms.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Returns whether the bank holds no terms.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the number of fundamental arguments per term.
    #[must_use]
    pub const fn arg_count(&self) -> u8 {
        self.arg_count
    }

    /// Returns the number of stored source coefficients per term.
    #[must_use]
    pub const fn coefficient_count(&self) -> u8 {
        self.coef_count
    }

    /// Returns the number of calibration partial derivatives per term.
    #[must_use]
    pub const fn calibration_count(&self) -> u8 {
        self.cal_count
    }

    /// Returns whether every term stores a period in years.
    #[must_use]
    pub const fn has_period(&self) -> bool {
        self.periods.is_some()
    }

    /// Returns the amplitude column `A`.
    #[must_use]
    pub const fn amplitudes(&self) -> Option<F64Array<'a>> {
        self.amplitudes
    }

    /// Returns the phase column `B`.
    #[must_use]
    pub const fn phases(&self) -> Option<F64Array<'a>> {
        self.phases
    }

    /// Returns the linear coefficient column `C` (VSOP87-style banks only).
    #[must_use]
    pub const fn linear_coefficients(&self) -> Option<F64Array<'a>> {
        self.linear
    }

    /// Returns the multiplier rows, `arg_count * count` elements,
    /// row-major by argument (`m[j*count + i]`).
    #[must_use]
    pub const fn multipliers(&self) -> Option<I16Array<'a>> {
        self.multipliers
    }

    /// Returns the source coefficients, `coef_count * count` elements,
    /// row-major by coefficient (`coefs[j*count + i]`).
    #[must_use]
    pub const fn coefficients(&self) -> Option<F64Array<'a>> {
        self.coefficients
    }

    /// Returns the constant calibration bias column.
    #[must_use]
    pub const fn calibration_biases(&self) -> Option<F64Array<'a>> {
        self.calibration_biases
    }

    /// Returns the calibration partial derivatives, `cal_count * count`
    /// elements, row-major by parameter (`partials[k*count + i]`).
    #[must_use]
    pub const fn calibration_partials(&self) -> Option<F64Array<'a>> {
        self.calibration_partials
    }

    /// Returns the optional period column, in years.
    #[must_use]
    pub const fn periods(&self) -> Option<F64Array<'a>> {
        self.periods
    }

    /// Returns the amplitude of term `index`.
    #[must_use]
    pub fn amplitude(&self, index: usize) -> Option<f64> {
        self.amplitudes?.get(index)
    }

    /// Returns the phase of term `index`.
    #[must_use]
    pub fn phase(&self, index: usize) -> Option<f64> {
        self.phases?.get(index)
    }

    /// Returns the linear coefficient of term `index`.
    #[must_use]
    pub fn linear_coefficient(&self, index: usize) -> Option<f64> {
        self.linear?.get(index)
    }

    /// Returns multiplier `arg` of term `index`.
    #[must_use]
    pub fn multiplier(&self, index: usize, arg: usize) -> Option<i16> {
        if arg >= usize::from(self.arg_count) {
            return None;
        }
        self.multipliers?
            .get(arg.checked_mul(self.count)?.checked_add(index)?)
    }

    /// Returns source coefficient `coef` of term `index`.
    #[must_use]
    pub fn coefficient(&self, index: usize, coef: usize) -> Option<f64> {
        if coef >= usize::from(self.coef_count) {
            return None;
        }
        self.coefficients?
            .get(coef.checked_mul(self.count)?.checked_add(index)?)
    }

    /// Returns the constant calibration bias of term `index`.
    #[must_use]
    pub fn calibration_bias(&self, index: usize) -> Option<f64> {
        self.calibration_biases?.get(index)
    }

    /// Returns calibration partial `partial` of term `index`.
    #[must_use]
    pub fn calibration_partial(&self, index: usize, partial: usize) -> Option<f64> {
        if partial >= usize::from(self.cal_count) {
            return None;
        }
        self.calibration_partials?
            .get(partial.checked_mul(self.count)?.checked_add(index)?)
    }

    /// Returns the optional period in years of term `index`.
    #[must_use]
    pub fn period(&self, index: usize) -> Option<f64> {
        self.periods?.get(index)
    }

    fn all_finite(&self) -> bool {
        let columns = [
            self.amplitudes,
            self.phases,
            self.linear,
            self.coefficients,
            self.calibration_biases,
            self.calibration_partials,
            self.periods,
        ];
        columns
            .into_iter()
            .flatten()
            .all(|column| column.iter().all(f64::is_finite))
    }
}

impl Header {
    fn parse(bytes: &[u8]) -> Result<Self, DataError> {
        if bytes.len() < HEADER_LEN {
            return Err(DataError::Truncated {
                needed: HEADER_LEN,
                available: bytes.len(),
            });
        }

        if bytes.get(..MAGIC.len()) != Some(MAGIC.as_slice()) {
            return Err(DataError::InvalidMagic);
        }

        let format_version = read_u16(bytes, 8).ok_or(DataError::InvalidHeader)?;
        let section_len = match format_version {
            FORMAT_VERSION => SECTION_LEN,
            FORMAT_VERSION_V2 => SECTION_LEN_V2,
            _ => {
                return Err(DataError::UnsupportedVersion {
                    found: format_version,
                    supported: LATEST_FORMAT_VERSION,
                });
            }
        };

        if read_u16(bytes, 10) != Some(HEADER_LEN as u16) {
            return Err(DataError::InvalidHeader);
        }
        if read_u32(bytes, 12) != Some(ENDIANNESS_MARKER) {
            return Err(DataError::UnsupportedEndianness);
        }

        let flags = read_u32(bytes, 16).ok_or(DataError::InvalidHeader)?;
        if flags & !1 != 0 {
            return Err(DataError::InvalidHeader);
        }

        let theory_id = read_u16(bytes, 20).ok_or(DataError::InvalidHeader)?;
        if theory_id == 0 || read_u16(bytes, 22) != Some(0) {
            return Err(DataError::InvalidHeader);
        }

        let total_len = read_u64(bytes, 24).ok_or(DataError::InvalidHeader)?;
        if total_len != bytes.len() as u64 {
            return if total_len > bytes.len() as u64 {
                Err(DataError::Truncated {
                    needed: match usize::try_from(total_len) {
                        Ok(value) => value,
                        Err(_) => usize::MAX,
                    },
                    available: bytes.len(),
                })
            } else {
                Err(DataError::InvalidHeader)
            };
        }
        if total_len % 8 != 0 {
            return Err(DataError::Unaligned);
        }

        let section_table_offset = read_u64(bytes, 32).ok_or(DataError::InvalidHeader)?;
        if section_table_offset != HEADER_LEN as u64 {
            return Err(DataError::InvalidHeader);
        }

        let section_count = read_u32(bytes, 48).ok_or(DataError::InvalidHeader)?;
        if section_count == 0 || read_u32(bytes, 52) != Some(0) {
            return Err(DataError::InvalidHeader);
        }

        let section_table_len = read_u64(bytes, 40).ok_or(DataError::InvalidHeader)?;
        let expected_table_len = u64::from(section_count)
            .checked_mul(section_len as u64)
            .ok_or(DataError::InvalidHeader)?;
        if section_table_len != expected_table_len {
            return Err(DataError::InvalidHeader);
        }

        let table_end = (HEADER_LEN as u64)
            .checked_add(section_table_len)
            .ok_or(DataError::InvalidHeader)?;
        if table_end > total_len {
            return Err(DataError::Truncated {
                needed: match usize::try_from(table_end) {
                    Ok(value) => value,
                    Err(_) => usize::MAX,
                },
                available: bytes.len(),
            });
        }

        let mut payload_sha256 = [0_u8; 32];
        payload_sha256.copy_from_slice(bytes.get(56..88).ok_or(DataError::InvalidHeader)?);

        let metadata_offset = read_u64(bytes, 88).ok_or(DataError::InvalidHeader)?;
        let metadata_len = read_u64(bytes, 96).ok_or(DataError::InvalidHeader)?;
        if read_u64(bytes, 104) != Some(0)
            || read_u64(bytes, 112) != Some(0)
            || read_u64(bytes, 120) != Some(0)
        {
            return Err(DataError::InvalidHeader);
        }
        if (metadata_offset == 0) != (metadata_len == 0) {
            return Err(DataError::InvalidHeader);
        }
        if (flags & 1 == 1) != (metadata_len != 0) {
            return Err(DataError::InvalidHeader);
        }
        if metadata_len != 0 {
            if metadata_offset % 8 != 0 {
                return Err(DataError::Unaligned);
            }
            if metadata_offset < table_end {
                return Err(DataError::SectionOverlap);
            }
            let metadata_end = metadata_offset
                .checked_add(metadata_len)
                .ok_or(DataError::InvalidHeader)?;
            if metadata_end > total_len {
                return Err(DataError::InvalidHeader);
            }
            let padding = total_len - metadata_end;
            if padding >= 8 {
                return Err(DataError::InvalidHeader);
            }
            if bytes
                .get(metadata_end as usize..)
                .ok_or(DataError::InvalidHeader)?
                .iter()
                .any(|byte| *byte != 0)
            {
                return Err(DataError::InvalidHeader);
            }
        }

        Ok(Self {
            format_version,
            section_len,
            flags,
            theory_id,
            total_len,
            section_table_offset,
            section_table_len,
            section_count,
            payload_sha256,
            metadata_offset,
            metadata_len,
        })
    }
}

fn align8(value: usize) -> Option<usize> {
    value.checked_add(7).map(|value| value & !7)
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let raw: [u8; 2] = bytes.get(offset..offset.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_le_bytes(raw))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let raw: [u8; 4] = bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(raw))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    let raw: [u8; 8] = bytes.get(offset..offset.checked_add(8)?)?.try_into().ok()?;
    Some(u64::from_le_bytes(raw))
}

fn read_f64(bytes: &[u8], offset: usize) -> Option<f64> {
    let raw: [u8; 8] = bytes.get(offset..offset.checked_add(8)?)?.try_into().ok()?;
    Some(f64::from_le_bytes(raw))
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    #[derive(Clone, Copy)]
    struct TestSection {
        body: u16,
        coordinate: u8,
        alpha: u8,
        validity: (f64, f64),
        terms: &'static [(f64, f64, f64)],
    }

    const VALID: (f64, f64) = (2_400_000.0, 2_500_000.0);

    fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn write_f64(bytes: &mut [u8], offset: usize, value: f64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn align8(value: usize) -> usize {
        (value + 7) & !7
    }

    fn build_with(theory: u16, sections: &[TestSection], metadata: &[u8]) -> Vec<u8> {
        let table_len = SECTION_LEN * sections.len();
        let terms_start = HEADER_LEN + table_len;
        let terms_len: usize = sections.iter().map(|s| s.terms.len() * TERM_SIZE).sum();
        let terms_end = terms_start + terms_len;
        let (metadata_offset, metadata_len, total_len) = if metadata.is_empty() {
            (0, 0, terms_end)
        } else {
            let offset = align8(terms_end);
            (offset, metadata.len(), align8(offset + metadata.len()))
        };

        let mut bytes = vec![0_u8; total_len];
        bytes[..8].copy_from_slice(&MAGIC);
        write_u16(&mut bytes, 8, FORMAT_VERSION);
        write_u16(&mut bytes, 10, HEADER_LEN as u16);
        write_u32(&mut bytes, 12, ENDIANNESS_MARKER);
        write_u32(&mut bytes, 16, u32::from(!metadata.is_empty()));
        write_u16(&mut bytes, 20, theory);
        write_u64(&mut bytes, 24, total_len as u64);
        write_u64(&mut bytes, 32, HEADER_LEN as u64);
        write_u64(&mut bytes, 40, table_len as u64);
        write_u32(&mut bytes, 48, sections.len() as u32);

        let mut term_cursor = terms_start;
        for (index, section) in sections.iter().enumerate() {
            let base = HEADER_LEN + index * SECTION_LEN;
            write_u16(&mut bytes, base, section.body);
            bytes[base + 2] = 1;
            bytes[base + 3] = 1;
            write_u16(&mut bytes, base + 4, 1);
            bytes[base + 6] = 1;
            bytes[base + 7] = 1;
            write_u16(&mut bytes, base + 8, 1);
            bytes[base + 10] = section.alpha;
            bytes[base + 11] = section.coordinate;
            write_u16(&mut bytes, base + 12, TERM_SIZE as u16);
            write_f64(&mut bytes, base + 16, section.validity.0);
            write_f64(&mut bytes, base + 24, section.validity.1);
            write_u64(&mut bytes, base + 32, term_cursor as u64);
            write_u64(
                &mut bytes,
                base + 40,
                (section.terms.len() * TERM_SIZE) as u64,
            );
            write_u64(&mut bytes, base + 48, section.terms.len() as u64);
            for term in section.terms {
                write_f64(&mut bytes, term_cursor, term.0);
                write_f64(&mut bytes, term_cursor + 8, term.1);
                write_f64(&mut bytes, term_cursor + 16, term.2);
                term_cursor += TERM_SIZE;
            }
        }

        if !metadata.is_empty() {
            write_u64(&mut bytes, 88, metadata_offset as u64);
            write_u64(&mut bytes, 96, metadata_len as u64);
            bytes[metadata_offset..metadata_offset + metadata.len()].copy_from_slice(metadata);
            write_u32(&mut bytes, 16, 1);
        }

        let digest = sha256(&bytes[HEADER_LEN..]);
        bytes[56..88].copy_from_slice(&digest);
        bytes
    }

    fn build(theory: u16, sections: &[TestSection]) -> Vec<u8> {
        build_with(theory, sections, &[])
    }

    fn one_section() -> TestSection {
        TestSection {
            body: 1,
            coordinate: 1,
            alpha: 0,
            validity: VALID,
            terms: &[(1.0, 0.0, 0.0)],
        }
    }

    #[test]
    fn parses_minimal_container() {
        let bytes = build(1, &[one_section()]);
        let container = Container::parse(&bytes, Verify::Payload).expect("valid container");
        assert_eq!(container.header().format_version, FORMAT_VERSION);
        assert_eq!(container.header().theory_id, 1);
        assert_eq!(container.section_count(), 1);

        let section = container.section(0).expect("section");
        assert_eq!(section.body_id, 1);
        assert_eq!(section.coordinate, 1);
        assert_eq!(section.alpha, 0);
        assert_eq!(section.term_count, 1);
        assert_eq!(section.terms.len(), TERM_SIZE);
        assert_eq!(container.metadata(), None);
        assert!(container.has_body(1));
        assert!(!container.has_body(2));
        assert_eq!(container.body_validity(1), Some(VALID));
        assert!(container.find(1, 1, 0).is_some());
        assert!(container.find(1, 1, 1).is_none());
        assert_eq!(container.sections_for_body(1).count(), 1);
        assert_eq!(container.sections_for_body(9).count(), 0);
        assert!(container.find_series(1, 1, 0, 0).is_some());
    }

    #[test]
    fn exposes_v1_defaults_for_series_extension() {
        let bytes = build(1, &[one_section()]);
        let container = Container::parse(&bytes, Verify::HeaderOnly).expect("valid");
        let section = container.section(0).expect("section");
        assert_eq!(section.series_id, 0);
        assert_eq!(section.arg_set, 0);
        assert_eq!(section.param_set, 0);
        assert_eq!(section.arg_count, 0);
        assert_eq!(section.coef_count, 0);
        assert_eq!(section.arg_max_power, 0);
        assert!(section.cal.is_empty());
        assert!(!section.has_period);
        assert_eq!(section.key(), (1, 1, 0, 0));
        assert!(matches!(
            section.terms_view().expect("view"),
            TermView::Aos(_)
        ));
    }

    #[test]
    fn parses_metadata() {
        let bytes = build_with(1, &[one_section()], b"hello");
        let container = Container::parse(&bytes, Verify::Payload).expect("valid container");
        assert!(container.header().has_metadata());
        assert_eq!(container.metadata(), Some(b"hello".as_slice()));
    }

    #[test]
    fn header_only_skips_checksum() {
        let mut bytes = build(1, &[one_section()]);
        bytes[56] ^= 0xff;
        assert!(Container::parse(&bytes, Verify::Payload).is_err());
        assert!(Container::parse(&bytes, Verify::HeaderOnly).is_ok());
    }

    #[test]
    fn detects_checksum_mismatch() {
        let mut bytes = build(1, &[one_section()]);
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        let error = Container::parse(&bytes, Verify::Payload).expect_err("checksum must fail");
        assert!(matches!(error, DataError::ChecksumMismatch { .. }));
    }

    #[test]
    fn detects_short_header() {
        let error = Container::parse(&[0_u8; 32], Verify::HeaderOnly).expect_err("short");
        assert!(matches!(error, DataError::Truncated { .. }));
    }

    #[test]
    fn detects_bad_magic_version_endianness() {
        let mut bytes = build(1, &[one_section()]);
        bytes[0] = b'X';
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidMagic)
        ));

        let mut bytes = build(1, &[one_section()]);
        write_u16(&mut bytes, 8, 99);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::UnsupportedVersion { .. })
        ));

        let mut bytes = build(1, &[one_section()]);
        write_u32(&mut bytes, 12, 0x0403_0201);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::UnsupportedEndianness)
        ));
    }

    #[test]
    fn detects_bad_header_lengths() {
        let mut bytes = build(1, &[one_section()]);
        write_u16(&mut bytes, 10, 64);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidHeader)
        ));

        let mut bytes = build(1, &[one_section()]);
        write_u64(&mut bytes, 40, 65);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidHeader)
        ));

        let mut bytes = build(1, &[one_section()]);
        write_u32(&mut bytes, 48, 0);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidHeader)
        ));
    }

    #[test]
    fn detects_total_length_mismatch() {
        let mut bytes = build(1, &[one_section()]);
        let extended = bytes.len() as u64 + 16;
        write_u64(&mut bytes, 24, extended);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::Truncated { .. })
        ));

        let mut bytes = build(1, &[one_section()]);
        let shortened = bytes.len() as u64 - 8;
        write_u64(&mut bytes, 24, shortened);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidHeader)
        ));
    }

    #[test]
    fn detects_bad_section_metadata() {
        for offset in [2_usize, 3, 6, 7] {
            let mut bytes = build(1, &[one_section()]);
            bytes[HEADER_LEN + offset] = 99;
            assert!(Container::parse(&bytes, Verify::HeaderOnly).is_err());
        }
        let mut bytes = build(1, &[one_section()]);
        write_u16(&mut bytes, HEADER_LEN + 4, 99);
        assert!(Container::parse(&bytes, Verify::HeaderOnly).is_err());
        let mut bytes = build(1, &[one_section()]);
        write_u16(&mut bytes, HEADER_LEN + 8, 2);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::UnsupportedTermSchema { .. })
        ));
        let mut bytes = build(1, &[one_section()]);
        write_u16(&mut bytes, HEADER_LEN + 12, 32);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::UnsupportedTermSize { .. })
        ));
    }

    #[test]
    fn detects_bad_alpha_and_coordinate() {
        let mut bytes = build(1, &[one_section()]);
        bytes[HEADER_LEN + 10] = 21;
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidSection)
        ));

        let mut bytes = build(1, &[one_section()]);
        bytes[HEADER_LEN + 11] = 0;
        bytes[HEADER_LEN + 15] = 0;
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::BadCoordinate { found: 0 })
        ));

        let mut bytes = build(1, &[one_section()]);
        bytes[HEADER_LEN + 11] = 4;
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::BadCoordinate { found: 4 })
        ));
    }

    #[test]
    fn rejects_missing_coordinate_in_every_section() {
        let mut sections = Vec::new();
        for coordinate in 1_u8..=3 {
            sections.push(TestSection {
                body: 1,
                coordinate,
                alpha: 0,
                validity: VALID,
                terms: &[(1.0, 0.0, 0.0)],
            });
        }
        let mut bytes = build(1, &sections);
        for index in 0..sections.len() {
            bytes[HEADER_LEN + index * SECTION_LEN + 11] = 0;
            bytes[HEADER_LEN + index * SECTION_LEN + 15] = 0;
        }
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::BadCoordinate { found: 0 })
        ));
    }

    #[test]
    fn accepts_coordinate_in_alternate_slot() {
        let mut bytes = build(1, &[one_section()]);
        bytes[HEADER_LEN + 11] = 0;
        bytes[HEADER_LEN + 15] = 1;
        let container = Container::parse(&bytes, Verify::HeaderOnly).expect("alternate slot");
        assert_eq!(container.section(0).expect("section").coordinate, 1);
    }

    #[test]
    fn detects_invalid_validity() {
        let mut section = one_section();
        section.validity = (f64::NAN, 2_500_000.0);
        let bytes = build(1, &[section]);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidSection)
        ));

        let mut section = one_section();
        section.validity = (2_500_000.0, 2_400_000.0);
        let bytes = build(1, &[section]);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidSection)
        ));
    }

    #[test]
    fn detects_term_length_mismatch() {
        let mut bytes = build(1, &[one_section()]);
        write_u64(&mut bytes, HEADER_LEN + 40, TERM_SIZE as u64 + 8);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidSection)
        ));
    }

    #[test]
    fn detects_unaligned_term_offset() {
        let first = one_section();
        let second = TestSection {
            body: 1,
            coordinate: 1,
            alpha: 1,
            validity: VALID,
            terms: &[(1.0, 0.0, 0.0)],
        };
        let mut bytes = build(1, &[first, second]);
        let terms_start = HEADER_LEN + 2 * SECTION_LEN;
        let unaligned = (terms_start + 1) as u64;
        write_u64(&mut bytes, HEADER_LEN + 32, unaligned);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::Unaligned)
        ));
    }

    #[test]
    fn detects_overlap_and_unsorted_sections() {
        let first = TestSection {
            body: 1,
            coordinate: 1,
            alpha: 0,
            validity: VALID,
            terms: &[(1.0, 0.0, 0.0)],
        };
        let second = TestSection {
            body: 1,
            coordinate: 1,
            alpha: 1,
            validity: VALID,
            terms: &[(1.0, 0.0, 0.0)],
        };

        let bytes = build(1, &[second, first]);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidIndex)
        ));

        let bytes = build(1, &[first, first]);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InvalidIndex)
        ));

        let mut bytes = build(1, &[first, second]);
        let second_offset = HEADER_LEN + SECTION_LEN + 32;
        write_u64(&mut bytes, second_offset, (header_table_end()) as u64);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::SectionOverlap)
        ));
    }

    fn header_table_end() -> usize {
        HEADER_LEN + 2 * SECTION_LEN
    }

    #[test]
    fn detects_inconsistent_body_metadata() {
        let first = TestSection {
            body: 1,
            coordinate: 1,
            alpha: 0,
            validity: VALID,
            terms: &[(1.0, 0.0, 0.0)],
        };
        let second = TestSection {
            body: 1,
            coordinate: 2,
            alpha: 0,
            validity: (2_300_000.0, 2_600_000.0),
            terms: &[(1.0, 0.0, 0.0)],
        };
        let bytes = build(1, &[first, second]);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::InconsistentValidity { body_id: 1 })
        ));
    }

    #[test]
    fn detects_non_finite_term() {
        let section = TestSection {
            body: 1,
            coordinate: 1,
            alpha: 0,
            validity: VALID,
            terms: &[(f64::INFINITY, 0.0, 0.0)],
        };
        let bytes = build(1, &[section]);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::NonFiniteTerm { .. })
        ));
    }

    #[test]
    fn detects_metadata_bounds() {
        let mut bytes = build(1, &[one_section()]);
        write_u64(&mut bytes, 88, 128);
        write_u64(&mut bytes, 96, 8);
        write_u32(&mut bytes, 16, 1);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::SectionOverlap) | Err(DataError::InvalidHeader)
        ));
    }

    #[test]
    fn accepts_any_section_order_within_body() {
        let sections = [
            TestSection {
                body: 1,
                coordinate: 1,
                alpha: 0,
                validity: VALID,
                terms: &[(1.0, 0.0, 0.0)],
            },
            TestSection {
                body: 1,
                coordinate: 2,
                alpha: 0,
                validity: VALID,
                terms: &[(2.0, 0.0, 0.0)],
            },
            TestSection {
                body: 1,
                coordinate: 3,
                alpha: 0,
                validity: VALID,
                terms: &[(3.0, 0.0, 0.0)],
            },
        ];
        let bytes = build(1, &sections);
        let container = Container::parse(&bytes, Verify::Payload).expect("valid");
        assert_eq!(container.section_count(), 3);
        assert_eq!(
            container
                .sections()
                .map(|s| s.coordinate)
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
    }

    #[test]
    fn prefixes_never_panic() {
        let bytes = build(1, &[one_section()]);
        for end in 0..=bytes.len() {
            let _ = Container::parse(&bytes[..end], Verify::Payload);
        }
    }

    #[test]
    fn random_bytes_never_panic() {
        let mut state = 0x1234_5678_9abc_def0_u64;
        for length in [0_usize, 1, 7, 63, 127, 128, 129, 256, 1024] {
            let mut bytes = vec![0_u8; length];
            for byte in &mut bytes {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                *byte = state as u8;
            }
            let _ = Container::parse(&bytes, Verify::Payload);
        }
    }
}
