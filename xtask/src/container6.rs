//! Shared `.octant` v2 container machinery for `term_schema = 6`.
//!
//! The module owns the wire format of schema-6 containers so that every
//! converter (VSOP87, VSOP/TOP, and later ELP) writes the same header, section
//! records, `OCTBANK3` banks and checksums. The layout is specified in
//! `docs/container.md`:
//!
//! ```text
//! header        128 B, format_version = 2
//! section table 112 B * N
//! banks         64-byte aligned; revision 2 is a 192-byte header with
//!               `bank_version = 2`, revision 1 keeps the legacy 128-byte
//!               header (read and written only for compatibility),
//!               optional per-body shared phi0/phi1 table,
//!               S, C, optional phi0/phi1 or u32 index planes
//! metadata      optional UTF-8 JSON, 8-byte aligned, last
//! ```
//!
//! The writer is deterministic: the same inputs always produce the same bytes.

use crate::sha256;

/// Container magic.
pub const MAGIC: [u8; 8] = *b"OCTANT\0\0";
/// Container format version written by this module.
pub const FORMAT_VERSION: u16 = 2;
/// Header length.
pub const HEADER_LEN: usize = 128;
/// Section record length.
pub const SECTION_LEN: usize = 112;
/// Endianness marker.
pub const ENDIANNESS_MARKER: u32 = 0x0102_0304;
/// Schema-6 section `term_schema`.
pub const TERM_SCHEMA: u16 = 6;
/// Bank magic.
pub const SHARED_BANK_MAGIC: [u8; 8] = *b"OCTBANK3";
/// Schema-6 revision-1 bank header length.
pub const SHARED_BANK_HEADER_LEN: usize = 128;
/// Schema-6 revision-2 bank header length.
pub const SCHEMA6_BANK_HEADER_LEN: usize = 192;
/// Schema-6 revision-2 `bank_version`.
pub const SCHEMA6_BANK_VERSION: u16 = 2;
/// Bank flag: linear `S`/`C` terms.
pub const BANK_FLAG_LINEAR: u64 = 1 << 0;
/// Bank flag: multi-argument `A`/`B`/`m` terms.
#[allow(dead_code)]
pub const BANK_FLAG_MULTI_ARG: u64 = 1 << 1;
/// Bank flag: body-level shared `(phi0, phi1)` table.
pub const BANK_FLAG_SHARED_TABLE: u64 = 1 << 2;
/// Bank flag: per-term `phi0`/`phi1` planes.
pub const BANK_FLAG_PER_TERM_PHI: u64 = 1 << 3;
/// Section `time_unit`: Julian millennium.
pub const TIME_UNIT_MILLENNIUM: u8 = 1;
/// Section `bank_mode`: linear with a shared body table.
pub const BANK_MODE_LINEAR_SHARED: u8 = 1;
/// Section `bank_mode`: linear with per-term phases.
pub const BANK_MODE_LINEAR_PER_TERM: u8 = 2;
/// Section `bank_mode`: multi-argument terms (not written here).
pub const BANK_MODE_MULTI_ARG: u8 = 3;

/// Bank header revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankRevision {
    /// Legacy 128-byte header (no `bank_version`, shared linear only).
    Rev1,
    /// Unified 192-byte header (`bank_version = 2`).
    Rev2,
}

impl BankRevision {
    /// Header length in bytes.
    #[must_use]
    pub const fn header_len(self) -> usize {
        match self {
            Self::Rev1 => SHARED_BANK_HEADER_LEN,
            Self::Rev2 => SCHEMA6_BANK_HEADER_LEN,
        }
    }

    /// True for the legacy revision.
    #[must_use]
    pub const fn is_rev1(self) -> bool {
        matches!(self, Self::Rev1)
    }
}

/// Resolved schema-6 bank layout of one section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankLayout {
    /// Revision 1: linear terms with a shared body table.
    Rev1LinearShared,
    /// Revision 2: linear terms with a shared body table.
    Rev2LinearShared,
    /// Revision 2: linear terms with per-term phases.
    Rev2LinearPerTerm,
}

impl BankLayout {
    /// Bank header length in bytes.
    #[must_use]
    pub const fn header_len(self) -> usize {
        match self {
            Self::Rev1LinearShared => SHARED_BANK_HEADER_LEN,
            Self::Rev2LinearShared | Self::Rev2LinearPerTerm => SCHEMA6_BANK_HEADER_LEN,
        }
    }

    /// Bank revision.
    #[allow(dead_code)]
    #[must_use]
    pub const fn revision(self) -> BankRevision {
        match self {
            Self::Rev1LinearShared => BankRevision::Rev1,
            Self::Rev2LinearShared | Self::Rev2LinearPerTerm => BankRevision::Rev2,
        }
    }

    /// True for a revision-1 bank.
    #[must_use]
    pub const fn is_rev1(self) -> bool {
        matches!(self, Self::Rev1LinearShared)
    }

    /// True for a per-term phase bank.
    #[must_use]
    pub const fn is_per_term(self) -> bool {
        matches!(self, Self::Rev2LinearPerTerm)
    }
}

/// One linear term: `S*sin(phi0 + phi1*T) + C*cos(phi0 + phi1*T)`.
#[derive(Clone, Copy, Debug)]
pub struct LinearTerm {
    /// Sine amplitude.
    pub s: f64,
    /// Cosine amplitude.
    pub c: f64,
    /// Phase at `T = 0`, radians.
    pub phi0: f64,
    /// Phase rate per time unit, radians.
    pub phi1: f64,
}

/// Term payload of one section.
#[derive(Clone, Copy, Debug)]
pub enum BankData<'a> {
    /// Linear bank with a body-level `(phi0, phi1)` table.
    ///
    /// `table` is `Some` on the section that owns the table (the first shared
    /// section of a body in table order) and `None` on every other section of
    /// that body; the assembly resolves the absolute table offset.
    LinearShared {
        /// Terms; `phi0`/`phi1` are ignored in favour of the shared table.
        terms: &'a [LinearTerm],
        /// One table slot per term.
        index: &'a [u32],
        /// Owned table, or `None` when another section already owns it.
        table: Option<&'a [(f64, f64)]>,
    },
    /// Linear bank with one `phi0`/`phi1` pair per term.
    LinearPerTerm {
        /// Terms with their own phases.
        terms: &'a [LinearTerm],
    },
}

impl BankData<'_> {
    /// Number of terms.
    #[must_use]
    pub fn term_count(&self) -> usize {
        match self {
            Self::LinearShared { terms, .. } | Self::LinearPerTerm { terms } => terms.len(),
        }
    }
}

/// Complete input record of one section.
#[derive(Clone, Debug)]
pub struct SectionSpec {
    /// Global body id.
    pub body_id: u16,
    /// Frame id.
    pub frame: u8,
    /// Coordinate system id.
    pub coordinate_system: u8,
    /// Units id.
    pub units: u16,
    /// Time scale id.
    pub time_scale: u8,
    /// Series kind id.
    pub kind: u8,
    /// Time exponent.
    pub alpha: u8,
    /// Coordinate component 1..=6.
    pub coordinate: u8,
    /// Validity start (JD in `time_scale`).
    pub validity_start: f64,
    /// Validity end.
    pub validity_end: f64,
    /// Independent series id.
    pub series_id: u16,
    /// `time_unit` byte (0 for revision 1).
    pub time_unit: u8,
    /// `bank_mode` byte (0 for revision 1).
    pub bank_mode: u8,
    /// Number of fundamental arguments in the section extension.
    pub arg_count: u8,
    /// Number of source coefficients.
    pub coef_count: u8,
    /// Argument catalog id.
    pub arg_set: u8,
    /// Parameter set id.
    pub param_set: u8,
    /// Fundamental argument identifiers.
    pub arg_ids: [u8; 17],
    /// Highest argument power.
    pub arg_max_power: u8,
    /// Calibration kind.
    pub cal_kind: u8,
    /// Calibration parameter count.
    pub cal_count: u8,
    /// Whether a period plane is stored.
    pub has_period: bool,
}

/// One section to assemble: metadata, bank revision and payload.
#[derive(Clone, Copy, Debug)]
pub struct SectionInput<'a> {
    /// Section record.
    pub spec: &'a SectionSpec,
    /// Bank revision.
    pub revision: BankRevision,
    /// Bank payload.
    pub bank: BankData<'a>,
}

/// Metadata of one written section.
#[derive(Clone, Debug)]
pub struct SectionInfo {
    /// Global body id.
    pub body_id: u16,
    /// Coordinate component.
    pub coord: u8,
    /// Time power.
    pub alpha: u8,
    /// Series id.
    pub series_id: u16,
    /// Number of terms.
    pub term_count: u64,
    /// Absolute bank offset.
    pub term_offset: u64,
    /// Bank length.
    pub term_len: u64,
    /// Validity start.
    pub validity_start: f64,
    /// Validity end.
    pub validity_end: f64,
}

/// A built container.
#[derive(Debug)]
pub struct BuiltContainer {
    /// Complete file bytes.
    pub bytes: Vec<u8>,
    /// Section table as written.
    pub sections: Vec<SectionInfo>,
    /// SHA-256 of the complete file.
    pub file_sha256: [u8; 32],
    /// SHA-256 of the payload (`bytes[128..]`).
    pub payload_sha256: [u8; 32],
}

impl BuiltContainer {
    /// Lowercase hex digest of the whole file.
    #[must_use]
    pub fn file_hash_hex(&self) -> String {
        sha256::to_hex(&self.file_sha256)
    }

    /// Lowercase hex digest of the payload.
    #[must_use]
    pub fn payload_hash_hex(&self) -> String {
        sha256::to_hex(&self.payload_sha256)
    }

    /// Number of terms over all sections.
    #[must_use]
    pub fn term_count(&self) -> u64 {
        self.sections.iter().map(|section| section.term_count).sum()
    }

    /// Groups the section table by body, in body-id order.
    #[must_use]
    pub fn summaries(&self) -> Vec<BodySummary> {
        let mut out: Vec<BodySummary> = Vec::new();
        for section in &self.sections {
            match out
                .iter_mut()
                .find(|entry| entry.body_id == section.body_id)
            {
                Some(entry) => {
                    entry.sections += 1;
                    entry.terms += section.term_count;
                    entry.max_alpha = entry.max_alpha.max(section.alpha);
                    if !entry.coordinates.contains(&section.coord) {
                        entry.coordinates.push(section.coord);
                    }
                }
                None => out.push(BodySummary {
                    body_id: section.body_id,
                    sections: 1,
                    terms: section.term_count,
                    max_alpha: section.alpha,
                    coordinates: vec![section.coord],
                    validity_start: section.validity_start,
                    validity_end: section.validity_end,
                }),
            }
        }
        out
    }
}

/// Per-body aggregate of a built container.
#[derive(Clone, Debug)]
pub struct BodySummary {
    /// Global body id.
    pub body_id: u16,
    /// Number of sections.
    pub sections: usize,
    /// Number of terms.
    pub terms: u64,
    /// Highest time power.
    pub max_alpha: u8,
    /// Coordinate components present.
    pub coordinates: Vec<u8>,
    /// Validity start.
    pub validity_start: f64,
    /// Validity end.
    pub validity_end: f64,
}

/// Builds a schema-6 container from already ordered sections.
///
/// The caller owns ordering and the per-body shared-table plan: every section
/// must appear in strictly increasing `(body_id, coordinate, series_id, alpha)`
/// order, and the first shared section of a body must carry `table: Some`.
pub fn build(
    theory_id: u16,
    metadata: &str,
    sections: &[SectionInput<'_>],
) -> Result<BuiltContainer, String> {
    if sections.is_empty() {
        return Err("container has no sections".to_string());
    }

    let mut plans: Vec<BankPlan> = Vec::with_capacity(sections.len());
    let mut previous_key: Option<(u16, u8, u16, u8)> = None;
    let mut body_window: Option<(u16, u8, u8, u16, u8, u64, u64)> = None;
    let mut body_args: Option<(u16, u64, usize)> = None;
    let table_len = sections
        .len()
        .checked_mul(SECTION_LEN)
        .ok_or_else(|| "section table length overflow".to_string())?;
    let mut cursor = HEADER_LEN
        .checked_add(table_len)
        .ok_or_else(|| "section table offset overflow".to_string())?;

    for (index, input) in sections.iter().enumerate() {
        validate_spec(input.spec)?;
        if input.bank.term_count() == 0 {
            return Err(format!("section {index}: no terms"));
        }
        let key = (
            input.spec.body_id,
            input.spec.coordinate,
            input.spec.series_id,
            input.spec.alpha,
        );
        if let Some(previous) = previous_key {
            if key <= previous {
                return Err(format!(
                    "section {index}: key {key:?} is not greater than {previous:?}"
                ));
            }
        }
        previous_key = Some(key);

        let window = (
            input.spec.body_id,
            input.spec.frame,
            input.spec.coordinate_system,
            input.spec.units,
            input.spec.time_scale,
            input.spec.validity_start.to_bits(),
            input.spec.validity_end.to_bits(),
        );
        match body_window {
            None => body_window = Some(window),
            Some(previous) if previous.0 == window.0 => {
                if previous != window {
                    return Err(format!(
                        "section {index}: frame/coordinates/units/time scale/validity differ \
                         from the previous section of body {}",
                        window.0
                    ));
                }
            }
            Some(_) => body_window = Some(window),
        }

        cursor = align(cursor, 64);
        let (length, args) = match (&input.bank, input.revision) {
            (
                BankData::LinearShared {
                    terms,
                    index: indices,
                    table,
                },
                revision,
            ) => {
                if indices.len() != terms.len() {
                    return Err(format!(
                        "section {index}: {} terms but {} argument indices",
                        terms.len(),
                        indices.len()
                    ));
                }
                let owned = table.is_some();
                let (args_offset, args_count) = if owned {
                    let args = table.expect("checked above");
                    if args.is_empty() {
                        return Err(format!("section {index}: empty shared argument table"));
                    }
                    if let Some((body, _, _)) = body_args {
                        if body == input.spec.body_id {
                            return Err(format!(
                                "section {index}: body {} has two shared argument tables",
                                body
                            ));
                        }
                    }
                    let offset = cursor
                        .checked_add(revision.header_len())
                        .ok_or_else(|| "argument table offset overflow".to_string())?;
                    (
                        u64::try_from(offset).map_err(|_| "offset overflow")?,
                        args.len(),
                    )
                } else {
                    let Some((body, offset, count)) = body_args else {
                        return Err(format!(
                            "section {index}: shared bank has no table owner for body {}",
                            input.spec.body_id
                        ));
                    };
                    if body != input.spec.body_id {
                        return Err(format!(
                            "section {index}: shared bank references the table of body {body}, \
                             not body {}",
                            input.spec.body_id
                        ));
                    }
                    (offset, count)
                };
                if indices.iter().any(|&slot| slot as usize >= args_count) {
                    return Err(format!(
                        "section {index}: argument index is outside the body table"
                    ));
                }
                if owned {
                    body_args = Some((input.spec.body_id, args_offset, args_count));
                }
                let owned_len = if owned { Some(args_count) } else { None };
                (
                    bank_len_linear(terms.len(), owned_len, revision),
                    Some((args_offset, args_count)),
                )
            }
            (BankData::LinearPerTerm { terms }, BankRevision::Rev2) => {
                (bank_len_per_term(terms.len()), None)
            }
            (BankData::LinearPerTerm { .. }, BankRevision::Rev1) => {
                return Err(format!(
                    "section {index}: revision 1 has no per-term phase layout"
                ));
            }
        };

        plans.push(BankPlan {
            offset: cursor,
            length,
            args,
        });
        cursor = cursor
            .checked_add(length)
            .ok_or_else(|| "term bank length overflow".to_string())?;
    }

    let (metadata_offset, metadata_len, total_len) = if metadata.is_empty() {
        (0, 0, cursor)
    } else {
        let offset = align(cursor, 8);
        let length = align(metadata.len(), 8);
        let total = offset
            .checked_add(length)
            .ok_or_else(|| "container length overflow".to_string())?;
        (offset, length, total)
    };
    if total_len % 8 != 0 {
        return Err(format!("container length {total_len} is not 8-aligned"));
    }

    let mut bytes = vec![0_u8; total_len];
    write_header(
        &mut bytes,
        theory_id,
        sections.len(),
        total_len,
        table_len,
        metadata_offset,
        metadata_len,
    )?;

    let mut infos = Vec::with_capacity(sections.len());
    for (index, (input, plan)) in sections.iter().zip(&plans).enumerate() {
        write_section(
            &mut bytes,
            HEADER_LEN + index * SECTION_LEN,
            input.spec,
            plan,
            input.bank.term_count(),
        )?;
        let buffer = &mut bytes[plan.offset..plan.offset + plan.length];
        write_bank(buffer, input, plan)?;
        infos.push(SectionInfo {
            body_id: input.spec.body_id,
            coord: input.spec.coordinate,
            alpha: input.spec.alpha,
            series_id: input.spec.series_id,
            term_count: u64::try_from(input.bank.term_count()).unwrap_or(0),
            term_offset: u64::try_from(plan.offset).unwrap_or(0),
            term_len: u64::try_from(plan.length).unwrap_or(0),
            validity_start: input.spec.validity_start,
            validity_end: input.spec.validity_end,
        });
    }

    let bank_end = infos
        .last()
        .map(|section| section.term_offset + section.term_len)
        .ok_or_else(|| "container has no sections".to_string())?;
    let expected_end = if metadata.is_empty() {
        u64::try_from(total_len).unwrap_or(0)
    } else {
        u64::try_from(metadata_offset).unwrap_or(0)
    };
    if bank_end != expected_end {
        return Err(format!(
            "internal error: banks end at {bank_end}, payload ends at {expected_end}"
        ));
    }

    if !metadata.is_empty() {
        bytes[metadata_offset..metadata_offset + metadata.len()]
            .copy_from_slice(metadata.as_bytes());
    }

    let payload_sha256 = sha256::hash(&bytes[HEADER_LEN..]);
    bytes[56..88].copy_from_slice(&payload_sha256);
    let file_sha256 = sha256::hash(&bytes);

    Ok(BuiltContainer {
        bytes,
        sections: infos,
        file_sha256,
        payload_sha256,
    })
}

fn validate_spec(spec: &SectionSpec) -> Result<(), String> {
    if spec.body_id == 0 {
        return Err("section body_id is zero".to_string());
    }
    if spec.coordinate == 0 || spec.coordinate > 6 {
        return Err(format!("coordinate {} is outside 1..=6", spec.coordinate));
    }
    if spec.alpha > 20 {
        return Err(format!("alpha {} is outside 0..=20", spec.alpha));
    }
    if !spec.validity_start.is_finite()
        || !spec.validity_end.is_finite()
        || spec.validity_start > spec.validity_end
    {
        return Err("invalid validity window".to_string());
    }
    if spec.term_schema() == 0 {
        return Err("term_schema is zero".to_string());
    }
    if spec.arg_count as usize > 17 {
        return Err(format!("arg_count {} exceeds 17", spec.arg_count));
    }
    if spec.coef_count != 0 || spec.cal_kind != 0 || spec.cal_count != 0 || spec.has_period {
        return Err(
            "linear schema-6 banks cannot carry coefficients, calibration or a period".to_string(),
        );
    }
    if spec.arg_max_power > 4 {
        return Err(format!("arg_max_power {} exceeds 4", spec.arg_max_power));
    }
    if spec.arg_set > 6 || spec.param_set > 6 {
        return Err("argument/parameter set id is unknown".to_string());
    }
    let used = usize::from(spec.arg_count);
    for (index, &id) in spec.arg_ids.iter().enumerate() {
        if index < used {
            if id as usize >= 19 {
                return Err(format!("argument id {id} is unknown"));
            }
            if spec.arg_ids[..index].contains(&id) {
                return Err(format!("duplicate argument id {id}"));
            }
        } else if id != 0 {
            return Err("unused argument id must be zero".to_string());
        }
    }
    Ok(())
}

impl SectionSpec {
    const fn term_schema(&self) -> u16 {
        // Every section written by this module is schema 6; the helper keeps
        // the constant check close to the validator without a struct field.
        TERM_SCHEMA
    }
}

struct BankPlan {
    offset: usize,
    length: usize,
    args: Option<(u64, usize)>,
}

fn write_section(
    bytes: &mut [u8],
    table: usize,
    spec: &SectionSpec,
    plan: &BankPlan,
    term_count: usize,
) -> Result<(), String> {
    write_u16(bytes, table, spec.body_id);
    bytes[table + 2] = spec.frame;
    bytes[table + 3] = spec.coordinate_system;
    write_u16(bytes, table + 4, spec.units);
    bytes[table + 6] = spec.time_scale;
    bytes[table + 7] = spec.kind;
    write_u16(bytes, table + 8, TERM_SCHEMA);
    bytes[table + 10] = spec.alpha;
    bytes[table + 11] = spec.coordinate;
    write_u16(bytes, table + 12, 0);
    bytes[table + 14] = 0;
    bytes[table + 15] = 0;
    write_f64(bytes, table + 16, spec.validity_start);
    write_f64(bytes, table + 24, spec.validity_end);
    write_u64(
        bytes,
        table + 32,
        u64::try_from(plan.offset).map_err(|_| "bank offset overflow")?,
    );
    write_u64(
        bytes,
        table + 40,
        u64::try_from(plan.length).map_err(|_| "bank length overflow")?,
    );
    write_u64(
        bytes,
        table + 48,
        u64::try_from(term_count).map_err(|_| "term count overflow")?,
    );

    let extension = table + 64;
    bytes[extension] = spec.arg_count;
    bytes[extension + 1] = spec.coef_count;
    bytes[extension + 2] = spec.arg_set;
    bytes[extension + 3] = spec.param_set;
    bytes[extension + 4..extension + 21].copy_from_slice(&spec.arg_ids);
    bytes[extension + 21] = spec.arg_max_power;
    bytes[extension + 22] = spec.cal_kind;
    bytes[extension + 23] = spec.cal_count;
    bytes[extension + 24] = u8::from(spec.has_period);
    bytes[extension + 25..extension + 33].fill(0);
    write_u16(bytes, table + 97, spec.series_id);
    bytes[table + 99] = spec.time_unit;
    bytes[table + 100] = spec.bank_mode;
    // Revision 1 keeps 99..112 zero; revision 2 keeps 101..112 zero. Both are
    // already zero because the file starts zeroed and the two mode bytes are
    // the only ones set.
    Ok(())
}

fn write_header(
    bytes: &mut [u8],
    theory_id: u16,
    section_count: usize,
    total_len: usize,
    table_len: usize,
    metadata_offset: usize,
    metadata_len: usize,
) -> Result<(), String> {
    bytes[0..8].copy_from_slice(&MAGIC);
    write_u16(bytes, 8, FORMAT_VERSION);
    write_u16(
        bytes,
        10,
        u16::try_from(HEADER_LEN).map_err(|_| "header length overflow")?,
    );
    write_u32(bytes, 12, ENDIANNESS_MARKER);
    write_u32(bytes, 16, if metadata_len == 0 { 0 } else { 1 });
    write_u16(bytes, 20, theory_id);
    write_u64(
        bytes,
        24,
        u64::try_from(total_len).map_err(|_| "container length overflow")?,
    );
    write_u64(
        bytes,
        32,
        u64::try_from(HEADER_LEN).map_err(|_| "header length overflow")?,
    );
    write_u64(
        bytes,
        40,
        u64::try_from(table_len).map_err(|_| "section table length overflow")?,
    );
    write_u32(
        bytes,
        48,
        u32::try_from(section_count).map_err(|_| "too many sections")?,
    );
    write_u64(
        bytes,
        88,
        u64::try_from(metadata_offset).map_err(|_| "metadata offset overflow")?,
    );
    write_u64(
        bytes,
        96,
        u64::try_from(metadata_len).map_err(|_| "metadata length overflow")?,
    );
    Ok(())
}

/// Bank length for a linear bank, including alignment and padding.
///
/// `table_args` is `Some(n)` for the section that owns the shared table and
/// `None` for every other section.
#[must_use]
pub fn bank_len_linear(count: usize, table_args: Option<usize>, revision: BankRevision) -> usize {
    let mut length = revision.header_len();
    if let Some(args) = table_args {
        length += args * 16;
    }
    for size in [8_usize, 8, 4] {
        length = align(length, 64);
        length += count * size;
    }
    align(length, 64)
}

/// Bank length for a per-term phase bank (revision 2 only).
#[must_use]
pub fn bank_len_per_term(count: usize) -> usize {
    let mut length = SCHEMA6_BANK_HEADER_LEN;
    for size in [8_usize, 8, 8, 8] {
        length = align(length, 64);
        length += count * size;
    }
    align(length, 64)
}

fn write_bank(buffer: &mut [u8], input: &SectionInput<'_>, plan: &BankPlan) -> Result<(), String> {
    let expected = match input.revision {
        BankRevision::Rev1 => match &input.bank {
            BankData::LinearShared { terms, table, .. } => {
                bank_len_linear(terms.len(), table.map(<[(f64, f64)]>::len), input.revision)
            }
            BankData::LinearPerTerm { .. } => {
                return Err("revision 1 cannot store per-term phases".to_string());
            }
        },
        BankRevision::Rev2 => match &input.bank {
            BankData::LinearShared { terms, table, .. } => {
                bank_len_linear(terms.len(), table.map(<[(f64, f64)]>::len), input.revision)
            }
            BankData::LinearPerTerm { terms } => bank_len_per_term(terms.len()),
        },
    };
    if buffer.len() != expected {
        return Err("bank buffer has the wrong length".to_string());
    }
    if buffer.len() != plan.length {
        return Err("bank plan length mismatch".to_string());
    }

    let header_len = input.revision.header_len();
    let mut cursor = header_len;

    match &input.bank {
        BankData::LinearShared {
            terms,
            index,
            table,
        } => {
            let (args_offset, args_count) = plan
                .args
                .ok_or_else(|| "shared bank is missing its table reference".to_string())?;
            if let Some(table) = table {
                if table.len() != args_count {
                    return Err("owned table length does not match args_count".to_string());
                }
                for (slot, &(phase0, phase1)) in table.iter().enumerate() {
                    if !phase0.is_finite() || !phase1.is_finite() {
                        return Err("non-finite shared argument".to_string());
                    }
                    write_f64(buffer, cursor + slot * 8, phase0);
                    write_f64(buffer, cursor + args_count * 8 + slot * 8, phase1);
                }
                cursor += args_count * 16;
            }
            let mut plane = |bytes: usize| -> usize {
                cursor = align(cursor, 64);
                let start = cursor;
                cursor += bytes;
                start
            };
            let s_off = plane(terms.len() * 8);
            let c_off = plane(terms.len() * 8);
            let idx_off = plane(terms.len() * 4);
            for (slot, term) in terms.iter().enumerate() {
                if !term.s.is_finite() || !term.c.is_finite() {
                    return Err("non-finite term".to_string());
                }
                write_f64(buffer, s_off + slot * 8, term.s);
                write_f64(buffer, c_off + slot * 8, term.c);
                buffer[idx_off + slot * 4..idx_off + slot * 4 + 4]
                    .copy_from_slice(&index[slot].to_le_bytes());
            }
            write_bank_header(
                buffer,
                input.revision,
                BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE,
                terms.len(),
                Some((args_offset, args_count)),
                Some((s_off, c_off, idx_off)),
                None,
            );
        }
        BankData::LinearPerTerm { terms } => {
            let mut plane = |bytes: usize| -> usize {
                cursor = align(cursor, 64);
                let start = cursor;
                cursor += bytes;
                start
            };
            let s_off = plane(terms.len() * 8);
            let c_off = plane(terms.len() * 8);
            let phi0_off = plane(terms.len() * 8);
            let phi1_off = plane(terms.len() * 8);
            for (slot, term) in terms.iter().enumerate() {
                if !term.s.is_finite()
                    || !term.c.is_finite()
                    || !term.phi0.is_finite()
                    || !term.phi1.is_finite()
                {
                    return Err("non-finite term".to_string());
                }
                write_f64(buffer, s_off + slot * 8, term.s);
                write_f64(buffer, c_off + slot * 8, term.c);
                write_f64(buffer, phi0_off + slot * 8, term.phi0);
                write_f64(buffer, phi1_off + slot * 8, term.phi1);
            }
            write_bank_header(
                buffer,
                input.revision,
                BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI,
                terms.len(),
                None,
                Some((s_off, c_off, 0)),
                Some((phi0_off, phi1_off)),
            );
        }
    }

    if cursor > buffer.len() {
        return Err("bank planes overflow the buffer".to_string());
    }
    let bank_len = buffer.len();
    match input.revision {
        BankRevision::Rev1 => write_u64(buffer, 64, bank_len as u64),
        BankRevision::Rev2 => {
            write_u64(buffer, 136, bank_len as u64);
            write_u16(buffer, 144, SCHEMA6_BANK_VERSION);
        }
    }
    Ok(())
}

fn write_bank_header(
    buffer: &mut [u8],
    revision: BankRevision,
    flags: u64,
    count: usize,
    args: Option<(u64, usize)>,
    linear: Option<(usize, usize, usize)>,
    phases: Option<(usize, usize)>,
) {
    buffer[0..8].copy_from_slice(&SHARED_BANK_MAGIC);
    let count = u64::try_from(count).unwrap_or(0);
    if revision.is_rev1() {
        write_u64(buffer, 8, count);
        if let Some((offset, args_count)) = args {
            write_u64(buffer, 16, offset);
            write_u32(buffer, 24, u32::try_from(args_count).unwrap_or(0));
        }
        if let Some((s, c, idx)) = linear {
            write_u64(buffer, 32, s as u64);
            write_u64(buffer, 40, c as u64);
            write_u64(buffer, 48, idx as u64);
        }
    } else {
        write_u64(buffer, 8, flags);
        write_u64(buffer, 16, count);
        if let Some((offset, args_count)) = args {
            write_u64(buffer, 24, offset);
            write_u64(buffer, 32, args_count as u64);
        }
        if let Some((s, c, idx)) = linear {
            write_u64(buffer, 40, s as u64);
            write_u64(buffer, 48, c as u64);
            if idx != 0 {
                write_u64(buffer, 56, idx as u64);
            }
        }
        if let Some((phi0, phi1)) = phases {
            write_u64(buffer, 64, phi0 as u64);
            write_u64(buffer, 72, phi1 as u64);
        }
    }
}

fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

pub(crate) fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

pub(crate) fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

pub(crate) fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

pub(crate) fn write_f64(bytes: &mut [u8], offset: usize, value: f64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

pub(crate) fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    bytes
        .get(offset..offset + 2)
        .map(|slice| u16::from_le_bytes([slice[0], slice[1]]))
}

pub(crate) fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    bytes
        .get(offset..offset + 4)
        .map(|slice| u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

pub(crate) fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    let slice = bytes.get(offset..offset + 8)?;
    Some(u64::from_le_bytes(slice.try_into().ok()?))
}

pub(crate) fn read_f64(bytes: &[u8], offset: usize) -> Option<f64> {
    let slice = bytes.get(offset..offset + 8)?;
    Some(f64::from_le_bytes(slice.try_into().ok()?))
}

/// Parsed header of a v2 container.
#[derive(Clone, Debug)]
pub struct HeaderView {
    /// `format_version`.
    pub format_version: u16,
    /// `theory_id`.
    pub theory_id: u16,
    /// Total length.
    pub total_len: u64,
    /// Number of sections.
    pub section_count: u32,
    /// Payload digest stored in the header.
    pub payload_sha256: [u8; 32],
    /// Metadata offset (0 when absent).
    pub metadata_offset: u64,
    /// Metadata length.
    pub metadata_len: u64,
}

/// Parsed bank.
#[derive(Clone, Copy, Debug)]
pub struct BankView {
    /// Number of terms.
    pub count: u64,
    /// Offset of the sine plane relative to the bank.
    pub s: u64,
    /// Offset of the cosine plane relative to the bank.
    pub c: u64,
    /// Bank flags (zero for revision 1).
    pub flags: u64,
    /// Offset of the argument-index plane relative to the bank.
    pub idx: u64,
    /// Offset of the per-term `phi0` plane relative to the bank.
    pub phi0: u64,
    /// Offset of the per-term `phi1` plane relative to the bank.
    pub phi1: u64,
    /// Absolute offset of the body argument table (zero when absent).
    pub args_offset: u64,
    /// Number of distinct arguments in the body table (zero when absent).
    pub arg_table_count: u64,
}

/// Parsed section.
#[derive(Clone, Debug)]
pub struct SectionView {
    /// Body id.
    pub body_id: u16,
    /// Frame id.
    pub frame: u8,
    /// Coordinate system id.
    pub coordinate_system: u8,
    /// Coordinate component.
    pub coordinate: u8,
    /// Units id.
    pub units: u16,
    /// Time scale id.
    pub time_scale: u8,
    /// Series kind id.
    pub kind: u8,
    /// Term schema id.
    pub term_schema: u16,
    /// Time power.
    pub alpha: u8,
    /// Term record size (zero for banks).
    pub term_size: u16,
    /// Validity start.
    pub validity_start: f64,
    /// Validity end.
    pub validity_end: f64,
    /// Bank offset.
    pub term_offset: u64,
    /// Bank length.
    pub term_len: u64,
    /// Term count.
    pub term_count: u64,
    /// Argument count.
    pub arg_count: u8,
    /// Coefficient count.
    pub coef_count: u8,
    /// Argument set id.
    pub arg_set: u8,
    /// Parameter set id.
    pub param_set: u8,
    /// Argument identifiers.
    pub arg_ids: [u8; 17],
    /// Highest argument power.
    pub arg_max_power: u8,
    /// Calibration kind.
    pub cal_kind: u8,
    /// Calibration count.
    pub cal_count: u8,
    /// Period flag.
    pub has_period: u8,
    /// Series id.
    pub series_id: u16,
    /// Independent-variable unit.
    pub time_unit: u8,
    /// Schema-6 bank mode.
    pub bank_mode: u8,
    /// Resolved bank layout.
    pub layout: BankLayout,
    /// Parsed bank.
    pub bank: BankView,
}

/// Parsed container.
#[derive(Debug)]
pub struct ContainerView {
    /// Header fields.
    pub header: HeaderView,
    /// Sections in file order.
    pub sections: Vec<SectionView>,
}

/// Parses and structurally validates a v2 schema-6 container.
pub fn parse(bytes: &[u8]) -> Result<ContainerView, String> {
    if bytes.len() < HEADER_LEN {
        return Err("file is shorter than the header".to_string());
    }
    if bytes[0..8] != MAGIC {
        return Err("bad magic".to_string());
    }
    let format_version = read_u16(bytes, 8).ok_or("truncated header")?;
    if format_version != FORMAT_VERSION {
        return Err(format!("unsupported format_version {format_version}"));
    }
    let header_len = read_u16(bytes, 10).ok_or("truncated header")?;
    if usize::from(header_len) != HEADER_LEN {
        return Err(format!("header_len is {header_len}"));
    }
    if read_u32(bytes, 12) != Some(ENDIANNESS_MARKER) {
        return Err("bad endianness marker".to_string());
    }
    let theory_id = read_u16(bytes, 20).ok_or("truncated header")?;
    let total_len = read_u64(bytes, 24).ok_or("truncated header")?;
    if usize::try_from(total_len).ok() != Some(bytes.len()) {
        return Err(format!("total_len {total_len} does not match the file"));
    }
    if read_u64(bytes, 32) != Some(HEADER_LEN as u64) {
        return Err("section_table_offset is not 128".to_string());
    }
    let table_len = read_u64(bytes, 40).ok_or("truncated header")?;
    let section_count = read_u32(bytes, 48).ok_or("truncated header")?;
    if section_count == 0 {
        return Err("container has no sections".to_string());
    }
    let expected_table = u64::from(section_count)
        .checked_mul(SECTION_LEN as u64)
        .ok_or("section table length overflow")?;
    if table_len != expected_table {
        return Err(format!(
            "section_table_len {table_len} does not match {section_count} sections"
        ));
    }
    let mut payload_sha256 = [0_u8; 32];
    payload_sha256.copy_from_slice(&bytes[56..88]);
    let actual_payload = sha256::hash(&bytes[HEADER_LEN..]);
    if payload_sha256 != actual_payload {
        return Err(format!(
            "payload SHA-256 mismatch: header {}, actual {}",
            sha256::to_hex(&payload_sha256),
            sha256::to_hex(&actual_payload)
        ));
    }
    let metadata_offset = read_u64(bytes, 88).ok_or("truncated header")?;
    let metadata_len = read_u64(bytes, 96).ok_or("truncated header")?;

    let terms_start = HEADER_LEN + usize::try_from(table_len).map_err(|_| "table too large")?;
    let terms_end = if metadata_offset == 0 {
        bytes.len()
    } else {
        usize::try_from(metadata_offset).map_err(|_| "metadata offset too large")?
    };
    if terms_end > bytes.len() {
        return Err("metadata offset is beyond the file".to_string());
    }
    if metadata_offset != 0 {
        if metadata_offset % 8 != 0 {
            return Err("metadata offset is not 8-aligned".to_string());
        }
        let end = usize::try_from(metadata_offset + metadata_len)
            .map_err(|_| "metadata length overflow")?;
        if end != bytes.len() {
            return Err("metadata does not end at the end of the file".to_string());
        }
    } else if metadata_len != 0 {
        return Err("metadata length set without a metadata offset".to_string());
    }

    let mut sections = Vec::with_capacity(section_count as usize);
    let mut previous_key: Option<(u16, u8, u16, u8)> = None;
    let mut previous_window: Option<SectionWindow> = None;
    let mut previous_end = terms_start;
    // Shared argument table of the current body: `(args_offset, args_count)`.
    let mut shared_table: Option<(u64, u64)> = None;
    let mut current_body: Option<u16> = None;
    for index in 0..section_count as usize {
        let offset = HEADER_LEN + index * SECTION_LEN;
        let raw = bytes
            .get(offset..offset + SECTION_LEN)
            .ok_or("section table is truncated")?;
        let coordinate = match raw[11] {
            0 => raw[15],
            value => value,
        };
        let mut arg_ids = [0_u8; 17];
        arg_ids.copy_from_slice(&raw[68..85]);
        let mut section = SectionView {
            body_id: read_u16(raw, 0).ok_or("truncated section")?,
            frame: raw[2],
            coordinate_system: raw[3],
            units: read_u16(raw, 4).ok_or("truncated section")?,
            time_scale: raw[6],
            kind: raw[7],
            term_schema: read_u16(raw, 8).ok_or("truncated section")?,
            alpha: raw[10],
            coordinate,
            term_size: read_u16(raw, 12).ok_or("truncated section")?,
            validity_start: read_f64(raw, 16).ok_or("truncated section")?,
            validity_end: read_f64(raw, 24).ok_or("truncated section")?,
            term_offset: read_u64(raw, 32).ok_or("truncated section")?,
            term_len: read_u64(raw, 40).ok_or("truncated section")?,
            term_count: read_u64(raw, 48).ok_or("truncated section")?,
            arg_count: raw[64],
            coef_count: raw[65],
            arg_set: raw[66],
            param_set: raw[67],
            arg_ids,
            arg_max_power: raw[85],
            cal_kind: raw[86],
            cal_count: raw[87],
            has_period: raw[88],
            series_id: read_u16(raw, 97).ok_or("truncated section")?,
            time_unit: raw[99],
            bank_mode: raw[100],
            layout: BankLayout::Rev2LinearShared,
            bank: BankView {
                count: 0,
                s: 0,
                c: 0,
                flags: 0,
                idx: 0,
                phi0: 0,
                phi1: 0,
                args_offset: 0,
                arg_table_count: 0,
            },
        };
        section.layout = resolve_layout(section.time_unit, section.bank_mode, section.kind)?;
        validate_section(&section)?;
        let tail = match section.layout {
            BankLayout::Rev1LinearShared => 99,
            _ => 101,
        };
        if raw[tail..].iter().any(|&byte| byte != 0) {
            return Err(format!("section {index}: reserved bytes are not zero"));
        }

        let window = SectionWindow {
            body_id: section.body_id,
            frame: section.frame,
            coordinate_system: section.coordinate_system,
            units: section.units,
            time_scale: section.time_scale,
            validity_start: section.validity_start.to_bits(),
            validity_end: section.validity_end.to_bits(),
        };
        if let Some(previous) = previous_window {
            if previous.body_id == window.body_id {
                if previous != window {
                    return Err(format!(
                        "section {index}: metadata differs from the previous section of body {}",
                        window.body_id
                    ));
                }
            } else if window.body_id < previous.body_id {
                return Err(format!("section {index}: body ids are not increasing"));
            }
        }
        previous_window = Some(window);

        let start = usize::try_from(section.term_offset).map_err(|_| "bank offset too large")?;
        let length = usize::try_from(section.term_len).map_err(|_| "bank length too large")?;
        if start < previous_end {
            return Err(format!("section {index} overlaps the previous one"));
        }
        if start + length > terms_end {
            return Err(format!("section {index} extends past the term region"));
        }
        let key = (
            section.body_id,
            section.coordinate,
            section.series_id,
            section.alpha,
        );
        if let Some(previous) = previous_key {
            if key <= previous {
                return Err(format!("section key {key:?} is not increasing"));
            }
        }
        previous_key = Some(key);
        previous_end = start + length;

        if current_body != Some(section.body_id) {
            current_body = Some(section.body_id);
            shared_table = None;
        }

        let bank = &bytes[start..start + length];
        let bank_view = parse_bank6(bank, &section)?;
        section.bank = bank_view;
        match section.layout {
            BankLayout::Rev1LinearShared | BankLayout::Rev2LinearShared => {
                let entry = (bank_view.args_offset, bank_view.arg_table_count);
                match shared_table {
                    None => {
                        let args_start = usize::try_from(entry.0)
                            .map_err(|_| "argument table offset too large".to_string())?;
                        let table_len = usize::try_from(entry.1)
                            .map_err(|_| "argument count too large".to_string())?
                            .checked_mul(16)
                            .ok_or_else(|| "argument table length overflow".to_string())?;
                        let header_end = section.term_offset as usize + section.layout.header_len();
                        let table_end = args_start
                            .checked_add(table_len)
                            .ok_or_else(|| "argument table end overflow".to_string())?;
                        if args_start % 8 != 0
                            || args_start < header_end
                            || table_end > start + length
                        {
                            return Err(format!(
                                "section {index}: argument table is outside its bank"
                            ));
                        }
                        shared_table = Some(entry);
                    }
                    Some(owner) if owner != entry => {
                        return Err(format!(
                            "section {index}: argument table differs from the body's first bank"
                        ));
                    }
                    Some(_) => {}
                }
            }
            BankLayout::Rev2LinearPerTerm => {}
        }
        sections.push(section);
    }

    Ok(ContainerView {
        header: HeaderView {
            format_version,
            theory_id,
            total_len,
            section_count,
            payload_sha256,
            metadata_offset,
            metadata_len,
        },
        sections,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SectionWindow {
    body_id: u16,
    frame: u8,
    coordinate_system: u8,
    units: u16,
    time_scale: u8,
    validity_start: u64,
    validity_end: u64,
}

fn resolve_layout(time_unit: u8, bank_mode: u8, kind: u8) -> Result<BankLayout, String> {
    match (time_unit, bank_mode) {
        (0, 0) => Ok(BankLayout::Rev1LinearShared),
        (TIME_UNIT_MILLENNIUM, BANK_MODE_LINEAR_SHARED) => Ok(BankLayout::Rev2LinearShared),
        (TIME_UNIT_MILLENNIUM, BANK_MODE_LINEAR_PER_TERM) => Ok(BankLayout::Rev2LinearPerTerm),
        (TIME_UNIT_MILLENNIUM, BANK_MODE_MULTI_ARG) => {
            Err("schema-6 multi-argument banks are not supported by this reader".to_string())
        }
        (time_unit, bank_mode) => Err(format!(
            "unsupported schema-6 time_unit {time_unit}/bank_mode {bank_mode} (kind {kind})"
        )),
    }
}

fn validate_section(section: &SectionView) -> Result<(), String> {
    if section.body_id == 0 {
        return Err("section has body_id 0".to_string());
    }
    if !(1..=4).contains(&section.frame) {
        return Err(format!("unexpected frame {}", section.frame));
    }
    if !(1..=3).contains(&section.coordinate_system) {
        return Err(format!(
            "unexpected coordinate_system {}",
            section.coordinate_system
        ));
    }
    if !(1..=4).contains(&section.units) {
        return Err(format!("unexpected units {}", section.units));
    }
    if !(1..=3).contains(&section.time_scale) {
        return Err(format!("unexpected time_scale {}", section.time_scale));
    }
    if section.term_schema != TERM_SCHEMA {
        return Err(format!("unexpected term_schema {}", section.term_schema));
    }
    if !matches!(section.kind, 1..=3) {
        return Err(format!("unexpected kind {}", section.kind));
    }
    if section.layout.is_per_term() && section.kind != 2 {
        return Err("a linear per-term bank requires kind 2".to_string());
    }
    if section.term_size != 0 {
        return Err("term_size must be zero for a term bank".to_string());
    }
    if section.coordinate == 0 || section.coordinate > 6 {
        return Err(format!("coordinate {} is out of 1..=6", section.coordinate));
    }
    if section.alpha > 20 {
        return Err(format!("alpha {} is out of 0..=20", section.alpha));
    }
    if !section.validity_start.is_finite()
        || !section.validity_end.is_finite()
        || section.validity_start > section.validity_end
    {
        return Err("invalid validity window".to_string());
    }
    if section.term_count == 0 || section.term_len == 0 {
        return Err("empty section".to_string());
    }
    if section.term_offset % 8 != 0 {
        return Err("bank offset is not 8-aligned".to_string());
    }
    if section.coef_count != 0
        || section.cal_kind != 0
        || section.cal_count != 0
        || section.has_period != 0
    {
        return Err("linear schema-6 section carries calibration or coefficients".to_string());
    }
    if section.arg_count as usize > 17 {
        return Err(format!("arg_count {}", section.arg_count));
    }
    if section.arg_max_power > 4 {
        return Err(format!("arg_max_power {}", section.arg_max_power));
    }
    if section.arg_set > 6 {
        return Err(format!("arg_set {}", section.arg_set));
    }
    if section.param_set > 6 {
        return Err(format!("param_set {}", section.param_set));
    }
    let used = usize::from(section.arg_count);
    for (index, &id) in section.arg_ids.iter().enumerate() {
        if index < used {
            if id >= 19 {
                return Err(format!("argument id {id} is unknown"));
            }
            if section.arg_ids[..index].contains(&id) {
                return Err(format!("duplicate argument id {id}"));
            }
        } else if id != 0 {
            return Err("unused argument id must be zero".to_string());
        }
    }
    Ok(())
}

fn parse_bank6(bank: &[u8], section: &SectionView) -> Result<BankView, String> {
    let header_len = section.layout.header_len();
    if bank.len() < header_len {
        return Err("schema 6 bank is shorter than its header".to_string());
    }
    if bank[0..8] != SHARED_BANK_MAGIC {
        return Err("bad schema 6 bank magic".to_string());
    }
    if bank.len() % 8 != 0 {
        return Err("schema 6 bank length is not 8-aligned".to_string());
    }
    let count = usize::try_from(section.term_count).map_err(|_| "term count too large")?;

    if section.layout.is_rev1() {
        if read_u64(bank, 8) != Some(section.term_count) {
            return Err("schema 6 bank count does not match the section".to_string());
        }
        if read_u64(bank, 56) != Some(0) {
            return Err("schema 6 bank flags must be zero".to_string());
        }
        let len = read_u64(bank, 64).ok_or("truncated bank")?;
        if usize::try_from(len).ok() != Some(bank.len()) {
            return Err("schema 6 bank length does not match the section".to_string());
        }
        if bank[72..header_len].iter().any(|&byte| byte != 0) {
            return Err("reserved schema 6 bank header bytes are not zero".to_string());
        }
        if read_u32(bank, 28) != Some(0) {
            return Err("reserved schema 6 bank field is not zero".to_string());
        }
        let args_offset = read_u64(bank, 16).ok_or("truncated bank")?;
        let arg_table_count = u64::from(read_u32(bank, 24).ok_or("truncated bank")?);
        let s = read_u64(bank, 32).ok_or("truncated bank")?;
        let c = read_u64(bank, 40).ok_or("truncated bank")?;
        let idx = read_u64(bank, 48).ok_or("truncated bank")?;
        validate_planes(bank, &section.layout, count, [s, c, idx, 0, 0])?;
        validate_shared_args(args_offset, arg_table_count)?;
        return Ok(BankView {
            count: section.term_count,
            s,
            c,
            flags: 0,
            idx,
            phi0: 0,
            phi1: 0,
            args_offset,
            arg_table_count,
        });
    }

    if read_u16(bank, 144) != Some(SCHEMA6_BANK_VERSION) {
        return Err("bad schema 6 bank version".to_string());
    }
    if bank[146..header_len].iter().any(|&byte| byte != 0) {
        return Err("reserved schema 6 bank header bytes are not zero".to_string());
    }
    if read_u64(bank, 16) != Some(section.term_count) {
        return Err("schema 6 bank count does not match the section".to_string());
    }
    let flags = read_u64(bank, 8).ok_or("truncated bank")?;
    let known = BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE | BANK_FLAG_PER_TERM_PHI;
    if flags & !known != 0 || flags & BANK_FLAG_LINEAR == 0 {
        return Err(format!("unexpected schema 6 bank flags {flags:#x}"));
    }
    let len = read_u64(bank, 136).ok_or("truncated bank")?;
    if usize::try_from(len).ok() != Some(bank.len()) {
        return Err("schema 6 bank length does not match the section".to_string());
    }
    for offset in [80_usize, 88, 96, 104, 112, 120, 128] {
        if read_u64(bank, offset) != Some(0) {
            return Err("reserved schema 6 bank plane pointer is not zero".to_string());
        }
    }
    let s = read_u64(bank, 40).ok_or("truncated bank")?;
    let c = read_u64(bank, 48).ok_or("truncated bank")?;
    let idx = read_u64(bank, 56).ok_or("truncated bank")?;
    if section.layout.is_per_term() {
        if flags & (BANK_FLAG_SHARED_TABLE | BANK_FLAG_PER_TERM_PHI) != BANK_FLAG_PER_TERM_PHI {
            return Err("per-term bank flags do not match the section".to_string());
        }
        if read_u64(bank, 24) != Some(0)
            || read_u64(bank, 32) != Some(0)
            || read_u64(bank, 56) != Some(0)
        {
            return Err("per-term bank carries a shared-table reference".to_string());
        }
        let phi0 = read_u64(bank, 64).ok_or("truncated bank")?;
        let phi1 = read_u64(bank, 72).ok_or("truncated bank")?;
        validate_planes(bank, &section.layout, count, [s, c, 0, phi0, phi1])?;
        return Ok(BankView {
            count: section.term_count,
            s,
            c,
            flags,
            idx: 0,
            phi0,
            phi1,
            args_offset: 0,
            arg_table_count: 0,
        });
    }
    if flags & (BANK_FLAG_SHARED_TABLE | BANK_FLAG_PER_TERM_PHI) != BANK_FLAG_SHARED_TABLE {
        return Err("shared bank flags do not match the section".to_string());
    }
    if read_u64(bank, 64) != Some(0) || read_u64(bank, 72) != Some(0) {
        return Err("shared bank carries per-term phase planes".to_string());
    }
    let args_offset = read_u64(bank, 24).ok_or("truncated bank")?;
    let arg_table_count = read_u64(bank, 32).ok_or("truncated bank")?;
    validate_planes(bank, &section.layout, count, [s, c, idx, 0, 0])?;
    validate_shared_args(args_offset, arg_table_count)?;
    if idx == 0 {
        return Err("shared bank has no index plane".to_string());
    }
    let start = usize::try_from(idx).map_err(|_| "index plane offset too large")?;
    for slot in 0..count {
        let value = read_u32(bank, start + slot * 4).ok_or("truncated index plane")?;
        if u64::from(value) >= arg_table_count {
            return Err("argument index is outside the body table".to_string());
        }
    }
    Ok(BankView {
        count: section.term_count,
        s,
        c,
        flags,
        idx,
        phi0: 0,
        phi1: 0,
        args_offset,
        arg_table_count,
    })
}

fn validate_planes(
    bank: &[u8],
    layout: &BankLayout,
    count: usize,
    [s, c, idx, phi0, phi1]: [u64; 5],
) -> Result<(), String> {
    let header_len = layout.header_len();
    let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(5);
    let mut plane = |offset: u64, items: usize, item_size: usize| -> Result<(), String> {
        if offset == 0 && items == 0 {
            return Ok(());
        }
        let start = usize::try_from(offset).map_err(|_| "plane offset too large")?;
        if start % 8 != 0 || start < header_len {
            return Err("plane offset is not 8-aligned".to_string());
        }
        let end = start
            .checked_add(items.checked_mul(item_size).ok_or("plane size overflow")?)
            .ok_or("plane end overflow")?;
        if end > bank.len() {
            return Err("plane is out of bounds".to_string());
        }
        ranges.push((start, end));
        Ok(())
    };
    plane(s, count, 8)?;
    plane(c, count, 8)?;
    if idx != 0 {
        plane(idx, count, 4)?;
    }
    if phi0 != 0 || phi1 != 0 {
        plane(phi0, count, 8)?;
        plane(phi1, count, 8)?;
    }
    ranges.sort_unstable();
    for pair in ranges.windows(2) {
        if pair[0].1 > pair[1].0 {
            return Err("planes overlap".to_string());
        }
    }
    let end = ranges.last().map_or(header_len, |range| range.1);
    if bank.len() - end >= 64 {
        return Err("bank has more than 63 bytes of trailing padding".to_string());
    }
    Ok(())
}

fn validate_shared_args(args_offset: u64, args_count: u64) -> Result<(), String> {
    if args_offset == 0 || args_count == 0 {
        return Err("shared bank has an empty argument table".to_string());
    }
    if args_offset % 8 != 0 {
        return Err("shared argument table is not 8-aligned".to_string());
    }
    Ok(())
}

/// Decodes the four planes of a bank as `[phi0, phi1, S, C]`.
///
/// Shared phases are expanded through the `u32` index plane, so callers see
/// one phase pair per term.
#[must_use]
pub fn read_planes(bytes: &[u8], section: &SectionView) -> [Vec<f64>; 4] {
    let start = section.term_offset as usize;
    let bank = &bytes[start..start + section.term_len as usize];
    let count = section.bank.count as usize;
    let read = |offset: u64| -> Vec<f64> {
        let offset = offset as usize;
        (0..count)
            .map(|index| {
                let at = offset + index * 8;
                f64::from_le_bytes(bank[at..at + 8].try_into().unwrap_or([0; 8]))
            })
            .collect()
    };
    if section.layout.is_per_term() {
        return [
            read(section.bank.phi0),
            read(section.bank.phi1),
            read(section.bank.s),
            read(section.bank.c),
        ];
    }
    let (table0, table1, index) = read_shared(bytes, section);
    let mut phi0 = Vec::with_capacity(count);
    let mut phi1 = Vec::with_capacity(count);
    for slot in index {
        let slot = slot as usize;
        phi0.push(table0.get(slot).copied().unwrap_or(0.0));
        phi1.push(table1.get(slot).copied().unwrap_or(0.0));
    }
    [phi0, phi1, read(section.bank.s), read(section.bank.c)]
}

/// Decodes the shared argument table and the per-term index of a shared bank.
#[must_use]
pub fn read_shared(bytes: &[u8], section: &SectionView) -> (Vec<f64>, Vec<f64>, Vec<u32>) {
    if section.layout.is_per_term() {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let args = section.bank.args_offset as usize;
    let arguments = section.bank.arg_table_count as usize;
    let read = |index: usize| -> f64 {
        let at = args + index * 8;
        f64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or([0; 8]))
    };
    let table0: Vec<f64> = (0..arguments).map(read).collect();
    let table1: Vec<f64> = (0..arguments)
        .map(|index| read(arguments + index))
        .collect();
    let bank =
        &bytes[section.term_offset as usize..(section.term_offset + section.term_len) as usize];
    let count = section.bank.count as usize;
    let idx_off = section.bank.idx as usize;
    let index = (0..count)
        .map(|slot| {
            let at = idx_off + slot * 4;
            u32::from_le_bytes(bank[at..at + 4].try_into().unwrap_or([0; 4]))
        })
        .collect();
    (table0, table1, index)
}

/// Resolves the bank layout of every section, rejecting a mixed container.
pub fn detect_layout(bytes: &[u8]) -> Result<BankLayout, String> {
    let section_count = read_u32(bytes, 48).ok_or("truncated header")?;
    if section_count == 0 {
        return Err("container has no sections".to_string());
    }
    let mut layout: Option<BankLayout> = None;
    for index in 0..section_count as usize {
        let table = HEADER_LEN + index * SECTION_LEN;
        let schema = read_u16(bytes, table + 8).ok_or("truncated section")?;
        if schema != TERM_SCHEMA {
            return Err(format!("section {index}: unsupported term_schema {schema}"));
        }
        let kind = *bytes
            .get(table + 7)
            .ok_or_else(|| "truncated section".to_string())?;
        let found = resolve_layout(
            *bytes
                .get(table + 99)
                .ok_or_else(|| "truncated section".to_string())?,
            *bytes
                .get(table + 100)
                .ok_or_else(|| "truncated section".to_string())?,
            kind,
        )
        .map_err(|error| format!("section {index}: {error}"))?;
        match layout {
            None => layout = Some(found),
            Some(previous) if previous != found => {
                return Err(format!(
                    "container mixes {previous:?} and {found:?}; rebuild it with one layout"
                ));
            }
            Some(_) => {}
        }
    }
    layout.ok_or_else(|| "container has no sections".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(body_id: u16, coordinate: u8, alpha: u8, bank_mode: u8) -> SectionSpec {
        SectionSpec {
            body_id,
            frame: 1,
            coordinate_system: 1,
            units: 1,
            time_scale: 1,
            kind: 2,
            alpha,
            coordinate,
            validity_start: 2_400_000.0,
            validity_end: 2_500_000.0,
            series_id: 0,
            time_unit: if bank_mode == 0 { 0 } else { 1 },
            bank_mode,
            arg_count: 0,
            coef_count: 0,
            arg_set: 0,
            param_set: 0,
            arg_ids: [0; 17],
            arg_max_power: 0,
            cal_kind: 0,
            cal_count: 0,
            has_period: false,
        }
    }

    #[test]
    fn per_term_round_trips() {
        let terms = [
            LinearTerm {
                s: 0.0,
                c: 1.5,
                phi0: 0.25,
                phi1: 3.0,
            },
            LinearTerm {
                s: 0.0,
                c: -2.0,
                phi0: -1.0,
                phi1: 0.5,
            },
        ];
        let spec = spec(1, 1, 0, BANK_MODE_LINEAR_PER_TERM);
        let input = SectionInput {
            spec: &spec,
            revision: BankRevision::Rev2,
            bank: BankData::LinearPerTerm { terms: &terms },
        };
        let built = build(1, "", &[input]).expect("build");
        assert_eq!(built.sections.len(), 1);
        let view = parse(&built.bytes).expect("parse");
        assert_eq!(view.sections[0].layout, BankLayout::Rev2LinearPerTerm);
        let [phi0, phi1, s, c] = read_planes(&built.bytes, &view.sections[0]);
        for (index, term) in terms.iter().enumerate() {
            assert_eq!(phi0[index].to_bits(), term.phi0.to_bits());
            assert_eq!(phi1[index].to_bits(), term.phi1.to_bits());
            assert_eq!(s[index].to_bits(), term.s.to_bits());
            assert_eq!(c[index].to_bits(), term.c.to_bits());
        }
        let again = build(1, "", &[input]).expect("build");
        assert_eq!(built.bytes, again.bytes);
    }

    #[test]
    fn empty_metadata_has_zero_bounds() {
        let terms = [LinearTerm {
            s: 0.0,
            c: 1.0,
            phi0: 0.0,
            phi1: 1.0,
        }];
        let spec = spec(1, 1, 0, BANK_MODE_LINEAR_PER_TERM);
        let input = SectionInput {
            spec: &spec,
            revision: BankRevision::Rev2,
            bank: BankData::LinearPerTerm { terms: &terms },
        };
        let built = build(1, "", &[input]).expect("build");
        assert_eq!(read_u64(&built.bytes, 88), Some(0));
        assert_eq!(read_u64(&built.bytes, 96), Some(0));
        let view = parse(&built.bytes).expect("parse");
        assert_eq!(view.header.metadata_offset, 0);
        assert_eq!(view.header.metadata_len, 0);
    }

    #[test]
    fn shared_round_trips() {
        let table = [(0.0, 1.0), (2.0, 3.0)];
        let terms = [
            LinearTerm {
                s: 1.0,
                c: 2.0,
                phi0: 0.0,
                phi1: 0.0,
            },
            LinearTerm {
                s: 3.0,
                c: 4.0,
                phi0: 0.0,
                phi1: 0.0,
            },
        ];
        let index = [0_u32, 1];
        let first = spec(1, 1, 0, BANK_MODE_LINEAR_SHARED);
        let second = spec(1, 2, 0, BANK_MODE_LINEAR_SHARED);
        let sections = [
            SectionInput {
                spec: &first,
                revision: BankRevision::Rev2,
                bank: BankData::LinearShared {
                    terms: &terms,
                    index: &index,
                    table: Some(&table),
                },
            },
            SectionInput {
                spec: &second,
                revision: BankRevision::Rev2,
                bank: BankData::LinearShared {
                    terms: &terms,
                    index: &index,
                    table: None,
                },
            },
        ];
        let built = build(1, "", &sections).expect("build");
        let view = parse(&built.bytes).expect("parse");
        assert_eq!(view.sections.len(), 2);
        assert_eq!(
            view.sections[0].bank.args_offset,
            view.sections[0].term_offset + SCHEMA6_BANK_HEADER_LEN as u64
        );
        assert_eq!(
            view.sections[0].bank.args_offset,
            view.sections[1].bank.args_offset
        );
        let [phi0, phi1, _, _] = read_planes(&built.bytes, &view.sections[0]);
        assert_eq!(phi0, vec![0.0, 2.0]);
        assert_eq!(phi1, vec![1.0, 3.0]);
    }

    #[test]
    fn revision_1_round_trips() {
        let table = [(0.0, 1.0)];
        let terms = [LinearTerm {
            s: 1.0,
            c: 2.0,
            phi0: 0.0,
            phi1: 0.0,
        }];
        let index = [0_u32];
        let spec = spec(1, 1, 0, 0);
        let input = SectionInput {
            spec: &spec,
            revision: BankRevision::Rev1,
            bank: BankData::LinearShared {
                terms: &terms,
                index: &index,
                table: Some(&table),
            },
        };
        let built = build(1, "", &[input]).expect("build");
        let view = parse(&built.bytes).expect("parse");
        assert_eq!(view.sections[0].layout, BankLayout::Rev1LinearShared);
        assert_eq!(
            detect_layout(&built.bytes).expect("layout"),
            BankLayout::Rev1LinearShared
        );
    }
}
