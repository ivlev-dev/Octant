//! Shared `.octant` v3 container machinery for `term_schema = 6`.
//!
//! The module owns the wire format of schema-6 containers so that every
//! converter (VSOP87, VSOP/TOP and ELP) writes the same header, section
//! records, `OCTBANK3` banks and checksums. The layout is specified in
//! `docs/container.md`:
//!
//! ```text
//! header        128 B, format_version = 3
//! section table 112 B * N
//! banks         64-byte aligned; 192-byte header with `bank_version = 3`,
//!               optional per-body shared phi0/phi1 table,
//!               S, C, optional phi0/phi1 or u32 index planes, or the
//!               multi-argument A/B/i16-m planes with optional coefs/cal/period
//! metadata      optional UTF-8 JSON, 8-byte aligned, last
//! ```
//!
//! Only `bank_version = 3` is written and accepted. The writer is
//! deterministic: the same inputs always produce the same bytes.

use crate::sha256;

/// Container magic.
pub const MAGIC: [u8; 8] = *b"OCTANT\0\0";
/// Container format version written by this module.
pub const FORMAT_VERSION: u16 = 3;
/// Header length.
pub const HEADER_LEN: usize = 128;
/// Section record length.
pub const SECTION_LEN: usize = 112;
/// Endianness marker.
pub const ENDIANNESS_MARKER: u32 = 0x0102_0304;
/// Schema-6 section `term_schema`.
pub const TERM_SCHEMA: u16 = 6;
/// Schema-6 bank magic.
pub const SHARED_BANK_MAGIC: [u8; 8] = *b"OCTBANK3";
/// Schema-6 bank header length.
pub const SCHEMA6_BANK_HEADER_LEN: usize = 192;
/// Schema-6 `bank_version`.
pub const SCHEMA6_BANK_VERSION: u16 = 3;
/// Bank flag: linear `S`/`C` terms.
pub const BANK_FLAG_LINEAR: u64 = 1 << 0;
/// Bank flag: multi-argument `A`/`B`/`m` terms.
pub const BANK_FLAG_MULTI_ARG: u64 = 1 << 1;
/// Bank flag: body-level shared `(phi0, phi1)` table.
pub const BANK_FLAG_SHARED_TABLE: u64 = 1 << 2;
/// Bank flag: per-term `phi0`/`phi1` planes.
pub const BANK_FLAG_PER_TERM_PHI: u64 = 1 << 3;
/// Bank flag: multi-argument source coefficient plane present.
pub const BANK_FLAG_HAS_COEFS: u64 = 1 << 4;
/// Bank flag: multi-argument calibration planes present.
pub const BANK_FLAG_HAS_CAL: u64 = 1 << 5;
/// Bank flag: multi-argument period plane present.
pub const BANK_FLAG_HAS_PERIOD: u64 = 1 << 6;
/// Bank flag: the sine plane is all-zero and not stored (`s_off = 0`).
pub const BANK_FLAG_ZERO_S: u64 = 1 << 7;
/// Bank flag: the cosine plane is all-zero and not stored (`c_off = 0`).
pub const BANK_FLAG_ZERO_C: u64 = 1 << 8;
/// Bank flag: the multi-argument amplitude plane is all-zero (`a_off = 0`).
pub const BANK_FLAG_ZERO_A: u64 = 1 << 9;
/// Bank flag: the multi-argument phase plane is all-zero (`b_off = 0`).
pub const BANK_FLAG_ZERO_B: u64 = 1 << 10;
/// Bank flag: the calibration-bias plane is all-zero (`cal_b_off = 0`).
pub const BANK_FLAG_ZERO_CAL_B: u64 = 1 << 11;
/// Bank flag: shared linear bank stores `[S_0, C_0, ...]` in `s_off`.
pub const BANK_FLAG_INTERLEAVED_SC: u64 = 1 << 12;
/// All bank flag bits defined by schema-6 revision 3.
pub const BANK_FLAGS_KNOWN: u64 = BANK_FLAG_LINEAR
    | BANK_FLAG_MULTI_ARG
    | BANK_FLAG_SHARED_TABLE
    | BANK_FLAG_PER_TERM_PHI
    | BANK_FLAG_HAS_COEFS
    | BANK_FLAG_HAS_CAL
    | BANK_FLAG_HAS_PERIOD
    | BANK_FLAG_ZERO_S
    | BANK_FLAG_ZERO_C
    | BANK_FLAG_ZERO_A
    | BANK_FLAG_ZERO_B
    | BANK_FLAG_ZERO_CAL_B
    | BANK_FLAG_INTERLEAVED_SC;
/// Section `time_unit`: Julian millennium.
pub const TIME_UNIT_MILLENNIUM: u8 = 1;
/// Section `time_unit`: Julian century.
pub const TIME_UNIT_CENTURY: u8 = 2;
/// Section `bank_mode`: linear with a shared body table.
pub const BANK_MODE_LINEAR_SHARED: u8 = 1;
/// Section `bank_mode`: linear with per-term phases.
pub const BANK_MODE_LINEAR_PER_TERM: u8 = 2;
/// Section `bank_mode`: multi-argument terms.
pub const BANK_MODE_MULTI_ARG: u8 = 3;

/// Resolved schema-6 bank layout of one section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankLayout {
    /// Linear terms with a shared body table.
    LinearShared,
    /// Linear terms with per-term phases.
    LinearPerTerm,
    /// Multi-argument terms.
    MultiArg,
}

impl BankLayout {
    /// Container `term_schema` identifier.
    #[must_use]
    pub const fn schema(self) -> u16 {
        TERM_SCHEMA
    }

    /// CLI/`dump` name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::LinearShared => "schema6 rev3 linear-shared",
            Self::LinearPerTerm => "schema6 rev3 linear-per-term",
            Self::MultiArg => "schema6 rev3 multi-argument",
        }
    }

    /// Bank header length in bytes.
    #[must_use]
    pub const fn header_len(self) -> usize {
        SCHEMA6_BANK_HEADER_LEN
    }

    /// True for a per-term phase bank.
    #[must_use]
    pub const fn is_per_term(self) -> bool {
        matches!(self, Self::LinearPerTerm)
    }

    /// True for a multi-argument bank.
    #[must_use]
    pub const fn is_multi_arg(self) -> bool {
        matches!(self, Self::MultiArg)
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

/// Flat columns of one multi-argument bank.
///
/// Every plane uses the on-wire SoA order: `m[j*count + i]` for argument `j`
/// and term `i`, `coefs[j*count + i]`, `partials[k*count + i]`. `count` is
/// [`MultiArgBank::amplitudes`]`.len()`.
#[derive(Clone, Copy, Debug)]
pub struct MultiArgBank<'a> {
    /// Raw amplitude `A` per term.
    pub amplitudes: &'a [f64],
    /// Phase `B` per term, radians.
    pub phases: &'a [f64],
    /// `arg_count * count` multipliers, `m[j*count + i]`.
    pub multipliers: &'a [i16],
    /// `coef_count * count` source coefficients, `coefs[j*count + i]`.
    pub coefficients: &'a [f64],
    /// `count` calibration biases; `None` when `cal_count == 0`.
    pub cal_bias: Option<&'a [f64]>,
    /// `cal_count * count` calibration partials; `None` when `cal_count == 0`.
    pub cal_partials: Option<&'a [f64]>,
    /// `count` periods in years; `None` when the section has no period.
    pub periods: Option<&'a [f64]>,
    /// Number of fundamental arguments per term.
    pub arg_count: u8,
    /// Number of source coefficients per term.
    pub coef_count: u8,
    /// Number of calibration partials per term.
    pub cal_count: u8,
}

impl MultiArgBank<'_> {
    /// Number of terms.
    #[must_use]
    pub fn term_count(&self) -> usize {
        self.amplitudes.len()
    }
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
        /// One `u16` table slot per term.
        index: &'a [u16],
        /// Owned table, or `None` when another section already owns it.
        table: Option<&'a [(f64, f64)]>,
    },
    /// Linear bank with one `phi0`/`phi1` pair per term.
    LinearPerTerm {
        /// Terms with their own phases.
        terms: &'a [LinearTerm],
    },
    /// Multi-argument bank with `A`/`B`/`m` and optional coefs/cal/period.
    MultiArg(MultiArgBank<'a>),
}

impl BankData<'_> {
    /// Number of terms.
    #[must_use]
    pub fn term_count(&self) -> usize {
        match self {
            Self::LinearShared { terms, .. } | Self::LinearPerTerm { terms } => terms.len(),
            Self::MultiArg(bank) => bank.amplitudes.len(),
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
    /// `time_unit` byte (`1` millennium, `2` century).
    pub time_unit: u8,
    /// `bank_mode` byte (`1` linear-shared, `2` linear per-term, `3` multi-arg).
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
    /// Calibration partial-derivative identifiers (`cal_param_ids`).
    pub cal_param_ids: [u8; 8],
    /// Whether a period plane is stored.
    pub has_period: bool,
}

/// One section to assemble: metadata and payload.
#[derive(Clone, Copy, Debug)]
pub struct SectionInput<'a> {
    /// Section record.
    pub spec: &'a SectionSpec,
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
        let mode_ok = match &input.bank {
            BankData::LinearShared { .. } => input.spec.bank_mode == BANK_MODE_LINEAR_SHARED,
            BankData::LinearPerTerm { .. } => input.spec.bank_mode == BANK_MODE_LINEAR_PER_TERM,
            BankData::MultiArg(_) => input.spec.bank_mode == BANK_MODE_MULTI_ARG,
        };
        if !mode_ok {
            return Err(format!(
                "section {index}: bank payload does not match bank_mode {} / time_unit {}",
                input.spec.bank_mode, input.spec.time_unit
            ));
        }
        let (geometry, args) = match &input.bank {
            BankData::LinearShared {
                terms,
                index: indices,
                table,
            } => {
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
                    if args.len() > 65_536 {
                        return Err(format!(
                            "section {index}: argument table has {} entries, exceeds the u16 limit 65_536 (rev3)",
                            args.len()
                        ));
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
                        .checked_add(SCHEMA6_BANK_HEADER_LEN)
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
                if args_count == 0 || args_count > 65_536 {
                    return Err(format!(
                        "section {index}: argument table has {args_count} entries, outside 1..=65_536"
                    ));
                }
                if indices.iter().any(|&slot| usize::from(slot) >= args_count) {
                    return Err(format!(
                        "section {index}: argument index is outside the body table"
                    ));
                }
                if owned {
                    body_args = Some((input.spec.body_id, args_offset, args_count));
                }
                let owned_len = if owned { Some(args_count) } else { None };
                (
                    linear_shared_geometry(terms, owned_len),
                    Some((args_offset, args_count)),
                )
            }
            BankData::LinearPerTerm { terms } => (linear_per_term_geometry(terms), None),
            BankData::MultiArg(bank) => {
                validate_multi_arg_bank(index, input.spec, bank)?;
                (multi_arg_geometry(bank), None)
            }
        };
        let length = geometry.length;

        plans.push(BankPlan {
            offset: cursor,
            length,
            args,
            geometry,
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
    match (spec.time_unit, spec.bank_mode) {
        (
            TIME_UNIT_MILLENNIUM | TIME_UNIT_CENTURY,
            BANK_MODE_LINEAR_SHARED | BANK_MODE_LINEAR_PER_TERM | BANK_MODE_MULTI_ARG,
        ) => {}
        (time_unit, bank_mode) => {
            return Err(format!(
                "unsupported time_unit {time_unit}/bank_mode {bank_mode}; \
                 revision 1 and other layouts are rejected"
            ));
        }
    }
    if spec.coef_count > 6 {
        return Err(format!("coef_count {} exceeds 6", spec.coef_count));
    }
    if spec.cal_kind > 1 {
        return Err(format!("cal_kind {} is unknown", spec.cal_kind));
    }
    if spec.cal_count > 8 {
        return Err(format!("cal_count {} exceeds 8", spec.cal_count));
    }
    if (spec.cal_count != 0) != (spec.cal_kind != 0) {
        return Err("cal_kind and cal_count disagree".to_string());
    }
    let used_cal = usize::from(spec.cal_count);
    for (index, &id) in spec.cal_param_ids.iter().enumerate() {
        if index < used_cal {
            if id >= 5 {
                return Err(format!("calibration parameter id {id} is unknown"));
            }
        } else if id != 0 {
            return Err("unused calibration parameter id must be zero".to_string());
        }
    }
    if spec.arg_max_power > 4 {
        return Err(format!("arg_max_power {} exceeds 4", spec.arg_max_power));
    }
    if spec.arg_set > 6 || spec.param_set > 6 {
        return Err("argument/parameter set id is unknown".to_string());
    }
    match spec.bank_mode {
        BANK_MODE_MULTI_ARG => {
            if spec.arg_count == 0 {
                return Err("a multi-argument bank needs at least one argument".to_string());
            }
            if !matches!(spec.kind, 2 | 3) {
                return Err(format!(
                    "a multi-argument bank needs kind 2 or 3, found {}",
                    spec.kind
                ));
            }
        }
        BANK_MODE_LINEAR_SHARED | BANK_MODE_LINEAR_PER_TERM => {
            if spec.coef_count != 0 || spec.cal_kind != 0 || spec.cal_count != 0 || spec.has_period
            {
                return Err(
                    "linear schema-6 banks cannot carry coefficients, calibration or a period"
                        .to_string(),
                );
            }
            if spec.kind != 2 {
                return Err(format!(
                    "a linear schema-6 bank needs kind 2, found {}",
                    spec.kind
                ));
            }
        }
        bank_mode => return Err(format!("unknown bank_mode {bank_mode}")),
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
    geometry: BankGeometry,
}

/// Bank-relative plane offsets, flags and total length of one bank.
#[derive(Clone, Copy, Debug)]
struct BankGeometry {
    flags: u64,
    length: usize,
    s: usize,
    c: usize,
    idx: usize,
    phi0: usize,
    phi1: usize,
    a: usize,
    b: usize,
    m: usize,
    coefs: usize,
    cal_b: usize,
    cal_partials: usize,
    period: usize,
}

impl BankGeometry {
    fn empty(flags: u64) -> Self {
        Self {
            flags,
            length: SCHEMA6_BANK_HEADER_LEN,
            s: 0,
            c: 0,
            idx: 0,
            phi0: 0,
            phi1: 0,
            a: 0,
            b: 0,
            m: 0,
            coefs: 0,
            cal_b: 0,
            cal_partials: 0,
            period: 0,
        }
    }

    fn plane(&mut self, items: usize, size: usize) -> usize {
        self.length = align(self.length, 64);
        let start = self.length;
        self.length += items * size;
        start
    }

    fn finish(mut self) -> Self {
        self.length = align(self.length, 64);
        self
    }
}

fn linear_shared_geometry(terms: &[LinearTerm], table_args: Option<usize>) -> BankGeometry {
    let count = terms.len();
    let s_zero = terms.iter().all(|term| term.s == 0.0);
    let c_zero = terms.iter().all(|term| term.c == 0.0);
    let interleaved = !s_zero && !c_zero;
    let mut geometry = BankGeometry::empty(BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE);
    if let Some(args) = table_args {
        geometry.length += args * 16;
    }
    if interleaved {
        geometry.flags |= BANK_FLAG_INTERLEAVED_SC;
        geometry.s = geometry.plane(count * 2, 8);
    } else {
        if s_zero {
            geometry.flags |= BANK_FLAG_ZERO_S;
        } else {
            geometry.s = geometry.plane(count, 8);
        }
        if c_zero {
            geometry.flags |= BANK_FLAG_ZERO_C;
        } else {
            geometry.c = geometry.plane(count, 8);
        }
    }
    geometry.idx = geometry.plane(count, 2);
    geometry.finish()
}

fn linear_per_term_geometry(terms: &[LinearTerm]) -> BankGeometry {
    let count = terms.len();
    let s_zero = terms.iter().all(|term| term.s == 0.0);
    let c_zero = terms.iter().all(|term| term.c == 0.0);
    let mut geometry = BankGeometry::empty(BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI);
    if s_zero {
        geometry.flags |= BANK_FLAG_ZERO_S;
    } else {
        geometry.s = geometry.plane(count, 8);
    }
    if c_zero {
        geometry.flags |= BANK_FLAG_ZERO_C;
    } else {
        geometry.c = geometry.plane(count, 8);
    }
    geometry.phi0 = geometry.plane(count, 8);
    geometry.phi1 = geometry.plane(count, 8);
    geometry.finish()
}

fn multi_arg_geometry(bank: &MultiArgBank<'_>) -> BankGeometry {
    let count = bank.term_count();
    let arg_count = usize::from(bank.arg_count);
    let coef_count = usize::from(bank.coef_count);
    let cal_count = usize::from(bank.cal_count);
    let mut geometry = BankGeometry::empty(BANK_FLAG_MULTI_ARG);
    let a_zero = bank.amplitudes.iter().all(|value| *value == 0.0);
    let b_zero = bank.phases.iter().all(|value| *value == 0.0);
    if a_zero {
        geometry.flags |= BANK_FLAG_ZERO_A;
    } else {
        geometry.a = geometry.plane(count, 8);
    }
    if b_zero {
        geometry.flags |= BANK_FLAG_ZERO_B;
    } else {
        geometry.b = geometry.plane(count, 8);
    }
    geometry.m = geometry.plane(arg_count * count, 2);
    if coef_count > 0 {
        geometry.flags |= BANK_FLAG_HAS_COEFS;
        geometry.coefs = geometry.plane(coef_count * count, 8);
    }
    if cal_count > 0 {
        geometry.flags |= BANK_FLAG_HAS_CAL;
        let zero_cal_b = bank
            .cal_bias
            .unwrap_or(&[])
            .iter()
            .all(|value| *value == 0.0);
        if zero_cal_b {
            geometry.flags |= BANK_FLAG_ZERO_CAL_B;
        } else {
            geometry.cal_b = geometry.plane(count, 8);
        }
        geometry.cal_partials = geometry.plane(cal_count * count, 8);
    }
    if bank.periods.is_some() {
        geometry.flags |= BANK_FLAG_HAS_PERIOD;
        geometry.period = geometry.plane(count, 8);
    }
    geometry.finish()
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
    bytes[extension + 25..extension + 33].copy_from_slice(&spec.cal_param_ids);
    write_u16(bytes, table + 97, spec.series_id);
    bytes[table + 99] = spec.time_unit;
    bytes[table + 100] = spec.bank_mode;
    // Bytes 101..112 stay zero.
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

/// Bank length for a shared linear bank with both S and C planes present
/// (canonical interleaved layout), including alignment and padding.
///
/// The writer sizes actual banks from the values so that all-zero planes are
/// omitted; this helper is the full-plane reference size.
#[allow(dead_code)]
#[must_use]
pub fn bank_len_linear(count: usize, table_args: Option<usize>) -> usize {
    let mut length = SCHEMA6_BANK_HEADER_LEN;
    if let Some(args) = table_args {
        length += args * 16;
    }
    length = align(length, 64);
    length += count * 16;
    length = align(length, 64);
    length += count * 2;
    align(length, 64)
}

/// Bank length for a per-term phase bank with both S and C planes present.
#[allow(dead_code)]
#[must_use]
pub fn bank_len_per_term(count: usize) -> usize {
    let mut length = SCHEMA6_BANK_HEADER_LEN;
    for _ in 0..4 {
        length = align(length, 64);
        length += count * 8;
    }
    align(length, 64)
}

/// Bank length for a multi-argument bank, accounting for absent zero planes.
#[allow(dead_code)]
#[must_use]
pub fn bank_len_multi_arg(bank: &MultiArgBank<'_>) -> usize {
    multi_arg_geometry(bank).length
}

fn validate_multi_arg_bank(
    index: usize,
    spec: &SectionSpec,
    bank: &MultiArgBank<'_>,
) -> Result<(), String> {
    let count = bank.term_count();
    if count == 0 {
        return Err(format!("section {index}: multi-argument bank has no terms"));
    }
    if bank.phases.len() != count {
        return Err(format!(
            "section {index}: {} amplitudes but {} phases",
            count,
            bank.phases.len()
        ));
    }
    if bank.arg_count == 0 || bank.arg_count != spec.arg_count {
        return Err(format!(
            "section {index}: bank arg_count {} does not match the section ({})",
            bank.arg_count, spec.arg_count
        ));
    }
    let expected_multipliers = usize::from(bank.arg_count)
        .checked_mul(count)
        .ok_or_else(|| format!("section {index}: multiplier count overflow"))?;
    if bank.multipliers.len() != expected_multipliers {
        return Err(format!(
            "section {index}: {} multipliers, expected {expected_multipliers}",
            bank.multipliers.len()
        ));
    }
    if bank.coef_count != spec.coef_count {
        return Err(format!(
            "section {index}: bank coef_count {} does not match the section ({})",
            bank.coef_count, spec.coef_count
        ));
    }
    let expected_coefficients = usize::from(bank.coef_count)
        .checked_mul(count)
        .ok_or_else(|| format!("section {index}: coefficient count overflow"))?;
    if bank.coefficients.len() != expected_coefficients {
        return Err(format!(
            "section {index}: {} coefficients, expected {expected_coefficients}",
            bank.coefficients.len()
        ));
    }
    if bank.cal_count != spec.cal_count {
        return Err(format!(
            "section {index}: bank cal_count {} does not match the section ({})",
            bank.cal_count, spec.cal_count
        ));
    }
    match (bank.cal_bias, bank.cal_partials) {
        (None, None) if bank.cal_count == 0 => {}
        (Some(bias), Some(partials)) if bank.cal_count > 0 => {
            if bias.len() != count {
                return Err(format!(
                    "section {index}: {} calibration biases, expected {count}",
                    bias.len()
                ));
            }
            let expected_partials = usize::from(bank.cal_count)
                .checked_mul(count)
                .ok_or_else(|| format!("section {index}: partial count overflow"))?;
            if partials.len() != expected_partials {
                return Err(format!(
                    "section {index}: {} calibration partials, expected {expected_partials}",
                    partials.len()
                ));
            }
        }
        _ => {
            return Err(format!(
                "section {index}: calibration planes disagree with cal_count {}",
                bank.cal_count
            ));
        }
    }
    match bank.periods {
        Some(periods) if spec.has_period => {
            if periods.len() != count {
                return Err(format!(
                    "section {index}: {} periods, expected {count}",
                    periods.len()
                ));
            }
        }
        None if !spec.has_period => {}
        _ => {
            return Err(format!(
                "section {index}: period plane disagrees with has_period"
            ));
        }
    }
    Ok(())
}

fn write_bank(buffer: &mut [u8], input: &SectionInput<'_>, plan: &BankPlan) -> Result<(), String> {
    let geometry = plan.geometry;
    if buffer.len() != plan.length || buffer.len() != geometry.length || plan.length % 64 != 0 {
        return Err("bank buffer has the wrong length".to_string());
    }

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
                let table_base = SCHEMA6_BANK_HEADER_LEN;
                for (slot, &(phase0, phase1)) in table.iter().enumerate() {
                    if !phase0.is_finite() || !phase1.is_finite() {
                        return Err("non-finite shared argument".to_string());
                    }
                    write_f64(buffer, table_base + slot * 8, phase0);
                    write_f64(buffer, table_base + args_count * 8 + slot * 8, phase1);
                }
            }
            let interleaved = geometry.flags & BANK_FLAG_INTERLEAVED_SC != 0;
            let zero_s = geometry.flags & BANK_FLAG_ZERO_S != 0;
            let zero_c = geometry.flags & BANK_FLAG_ZERO_C != 0;
            for (slot, term) in terms.iter().enumerate() {
                if !term.s.is_finite() || !term.c.is_finite() {
                    return Err("non-finite term".to_string());
                }
                if interleaved {
                    write_f64(buffer, geometry.s + slot * 16, term.s);
                    write_f64(buffer, geometry.s + slot * 16 + 8, term.c);
                } else {
                    if !zero_s {
                        write_f64(buffer, geometry.s + slot * 8, term.s);
                    }
                    if !zero_c {
                        write_f64(buffer, geometry.c + slot * 8, term.c);
                    }
                }
                write_u16(buffer, geometry.idx + slot * 2, index[slot]);
            }
            write_bank_header(
                buffer,
                geometry.flags,
                terms.len(),
                Some((args_offset, args_count)),
                Some((geometry.s, geometry.c, geometry.idx)),
                None,
                None,
            );
        }
        BankData::LinearPerTerm { terms } => {
            let zero_s = geometry.flags & BANK_FLAG_ZERO_S != 0;
            let zero_c = geometry.flags & BANK_FLAG_ZERO_C != 0;
            for (slot, term) in terms.iter().enumerate() {
                if !term.s.is_finite()
                    || !term.c.is_finite()
                    || !term.phi0.is_finite()
                    || !term.phi1.is_finite()
                {
                    return Err("non-finite term".to_string());
                }
                if !zero_s {
                    write_f64(buffer, geometry.s + slot * 8, term.s);
                }
                if !zero_c {
                    write_f64(buffer, geometry.c + slot * 8, term.c);
                }
                write_f64(buffer, geometry.phi0 + slot * 8, term.phi0);
                write_f64(buffer, geometry.phi1 + slot * 8, term.phi1);
            }
            write_bank_header(
                buffer,
                geometry.flags,
                terms.len(),
                None,
                Some((geometry.s, geometry.c, 0)),
                Some((geometry.phi0, geometry.phi1)),
                None,
            );
        }
        BankData::MultiArg(bank) => {
            let count = bank.term_count();
            let arg_count = usize::from(bank.arg_count);
            let coef_count = usize::from(bank.coef_count);
            let cal_count = usize::from(bank.cal_count);
            if bank.amplitudes.iter().any(|value| !value.is_finite())
                || bank.phases.iter().any(|value| !value.is_finite())
                || bank.coefficients.iter().any(|value| !value.is_finite())
            {
                return Err("non-finite multi-argument coefficient".to_string());
            }
            if let Some(bias) = bank.cal_bias {
                if bias.iter().any(|value| !value.is_finite()) {
                    return Err("non-finite calibration bias".to_string());
                }
            }
            if let Some(partials) = bank.cal_partials {
                if partials.iter().any(|value| !value.is_finite()) {
                    return Err("non-finite calibration partial".to_string());
                }
            }
            if let Some(periods) = bank.periods {
                if periods.iter().any(|value| !value.is_finite()) {
                    return Err("non-finite period".to_string());
                }
            }

            let zero_a = geometry.flags & BANK_FLAG_ZERO_A != 0;
            let zero_b = geometry.flags & BANK_FLAG_ZERO_B != 0;
            let zero_cal_b = geometry.flags & BANK_FLAG_ZERO_CAL_B != 0;
            for slot in 0..count {
                if !zero_a {
                    write_f64(buffer, geometry.a + slot * 8, bank.amplitudes[slot]);
                }
                if !zero_b {
                    write_f64(buffer, geometry.b + slot * 8, bank.phases[slot]);
                }
            }
            for argument in 0..arg_count {
                for slot in 0..count {
                    write_i16(
                        buffer,
                        geometry.m + (argument * count + slot) * 2,
                        bank.multipliers[argument * count + slot],
                    );
                }
            }
            for coefficient in 0..coef_count {
                for slot in 0..count {
                    write_f64(
                        buffer,
                        geometry.coefs + (coefficient * count + slot) * 8,
                        bank.coefficients[coefficient * count + slot],
                    );
                }
            }
            if let (Some(bias), Some(partials)) = (bank.cal_bias, bank.cal_partials) {
                if !zero_cal_b {
                    for (slot, &value) in bias.iter().enumerate() {
                        write_f64(buffer, geometry.cal_b + slot * 8, value);
                    }
                }
                for partial in 0..cal_count {
                    for slot in 0..count {
                        write_f64(
                            buffer,
                            geometry.cal_partials + (partial * count + slot) * 8,
                            partials[partial * count + slot],
                        );
                    }
                }
            }
            if let Some(periods) = bank.periods {
                for (slot, &value) in periods.iter().enumerate() {
                    write_f64(buffer, geometry.period + slot * 8, value);
                }
            }

            write_bank_header(
                buffer,
                geometry.flags,
                count,
                None,
                None,
                None,
                Some(MultiOffsets {
                    a: geometry.a,
                    b: geometry.b,
                    m: geometry.m,
                    coefs: geometry.coefs,
                    cal_b: geometry.cal_b,
                    cal_partials: geometry.cal_partials,
                    period: geometry.period,
                }),
            );
        }
    }

    let bank_len = buffer.len();
    write_u64(buffer, 136, bank_len as u64);
    write_u16(buffer, 144, SCHEMA6_BANK_VERSION);
    Ok(())
}

/// Relative offsets of the planes of a multi-argument bank.
#[derive(Clone, Copy, Debug)]
struct MultiOffsets {
    a: usize,
    b: usize,
    m: usize,
    coefs: usize,
    cal_b: usize,
    cal_partials: usize,
    period: usize,
}

#[allow(clippy::too_many_arguments)]
fn write_bank_header(
    buffer: &mut [u8],
    flags: u64,
    count: usize,
    args: Option<(u64, usize)>,
    linear: Option<(usize, usize, usize)>,
    phases: Option<(usize, usize)>,
    multi: Option<MultiOffsets>,
) {
    buffer[0..8].copy_from_slice(&SHARED_BANK_MAGIC);
    let count = u64::try_from(count).unwrap_or(0);
    write_u64(buffer, 8, flags);
    write_u64(buffer, 16, count);
    if let Some((offset, args_count)) = args {
        write_u64(buffer, 24, offset);
        write_u64(buffer, 32, args_count as u64);
    }
    if let Some((s, c, idx)) = linear {
        write_u64(buffer, 40, s as u64);
        write_u64(buffer, 48, c as u64);
        write_u64(buffer, 56, idx as u64);
    }
    if let Some((phi0, phi1)) = phases {
        write_u64(buffer, 64, phi0 as u64);
        write_u64(buffer, 72, phi1 as u64);
    }
    if let Some(multi) = multi {
        write_u64(buffer, 80, multi.a as u64);
        write_u64(buffer, 88, multi.b as u64);
        write_u64(buffer, 96, multi.m as u64);
        write_u64(buffer, 104, multi.coefs as u64);
        write_u64(buffer, 112, multi.cal_b as u64);
        write_u64(buffer, 120, multi.cal_partials as u64);
        write_u64(buffer, 128, multi.period as u64);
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

pub(crate) fn write_i16(bytes: &mut [u8], offset: usize, value: i16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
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
    /// Bank flags.
    pub flags: u64,
    /// Offset of the argument-index plane relative to the bank.
    pub idx: u64,
    /// Offset of the per-term `phi0` plane relative to the bank.
    pub phi0: u64,
    /// Offset of the per-term `phi1` plane relative to the bank.
    pub phi1: u64,
    /// Offset of the multi-argument `A` plane relative to the bank.
    pub a: u64,
    /// Offset of the multi-argument `B`/phase plane relative to the bank.
    pub b: u64,
    /// Offset of the `i16` multiplier plane relative to the bank.
    pub m: u64,
    /// Offset of the source coefficient plane relative to the bank.
    pub coefs: u64,
    /// Offset of the calibration bias plane relative to the bank.
    pub cal_b: u64,
    /// Offset of the calibration partial plane relative to the bank.
    pub cal_partials: u64,
    /// Offset of the period plane relative to the bank.
    pub period: u64,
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
    /// Calibration parameter identifiers.
    pub cal_param_ids: [u8; 8],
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
        return Err(format!(
            "unsupported format_version {format_version} (expected {FORMAT_VERSION}; \
             schema-6 revision 2 and older formats are rejected)"
        ));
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
        let mut cal_param_ids = [0_u8; 8];
        cal_param_ids.copy_from_slice(&raw[89..97]);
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
            cal_param_ids,
            has_period: raw[88],
            series_id: read_u16(raw, 97).ok_or("truncated section")?,
            time_unit: raw[99],
            bank_mode: raw[100],
            layout: BankLayout::LinearShared,
            bank: BankView {
                count: 0,
                s: 0,
                c: 0,
                flags: 0,
                idx: 0,
                phi0: 0,
                phi1: 0,
                a: 0,
                b: 0,
                m: 0,
                coefs: 0,
                cal_b: 0,
                cal_partials: 0,
                period: 0,
                args_offset: 0,
                arg_table_count: 0,
            },
        };
        section.layout = resolve_layout(section.time_unit, section.bank_mode, section.kind)?;
        validate_section(&section)?;
        if raw[101..].iter().any(|&byte| byte != 0) {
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
            BankLayout::LinearShared => {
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
            BankLayout::LinearPerTerm => {}
            BankLayout::MultiArg => {}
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
        (TIME_UNIT_MILLENNIUM | TIME_UNIT_CENTURY, BANK_MODE_LINEAR_SHARED) => {
            Ok(BankLayout::LinearShared)
        }
        (TIME_UNIT_MILLENNIUM | TIME_UNIT_CENTURY, BANK_MODE_LINEAR_PER_TERM) => {
            Ok(BankLayout::LinearPerTerm)
        }
        (TIME_UNIT_MILLENNIUM | TIME_UNIT_CENTURY, BANK_MODE_MULTI_ARG) => Ok(BankLayout::MultiArg),
        (time_unit, bank_mode) => Err(format!(
            "unsupported schema-6 time_unit {time_unit}/bank_mode {bank_mode} (kind {kind}); \
             revision 1 and other layouts are rejected"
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
    if section.term_size != 0 {
        return Err("term_size must be zero for a term bank".to_string());
    }
    if !matches!(section.kind, 1..=3) {
        return Err(format!("unexpected kind {}", section.kind));
    }
    if section.layout.is_multi_arg() {
        if !matches!(section.kind, 2 | 3) {
            return Err("a multi-argument bank requires kind 2 or 3".to_string());
        }
    } else if section.kind != 2 {
        return Err("a linear schema-6 bank requires kind 2".to_string());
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
    if section.coef_count > 6 {
        return Err(format!("coef_count {} exceeds 6", section.coef_count));
    }
    if section.cal_kind > 1 {
        return Err(format!("cal_kind {} is unknown", section.cal_kind));
    }
    if section.cal_count > 8 {
        return Err(format!("cal_count {} exceeds 8", section.cal_count));
    }
    if (section.cal_count != 0) != (section.cal_kind != 0) {
        return Err("cal_kind and cal_count disagree".to_string());
    }
    let used_cal = usize::from(section.cal_count);
    for (index, &id) in section.cal_param_ids.iter().enumerate() {
        if index < used_cal {
            if id >= 5 {
                return Err(format!("calibration parameter id {id} is unknown"));
            }
        } else if id != 0 {
            return Err("unused calibration parameter id must be zero".to_string());
        }
    }
    if section.layout.is_multi_arg() {
        if section.arg_count == 0 {
            return Err("a multi-argument bank needs at least one argument".to_string());
        }
    } else if section.coef_count != 0
        || section.cal_kind != 0
        || section.cal_count != 0
        || section.has_period != 0
    {
        return Err(
            "linear schema-6 section carries coefficients, calibration or a period".to_string(),
        );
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
    if bank.len() % 64 != 0 {
        return Err("schema 6 bank length is not 64-aligned".to_string());
    }
    let count = usize::try_from(section.term_count).map_err(|_| "term count too large")?;

    let bank_version = read_u16(bank, 144).ok_or("truncated bank")?;
    if bank_version != SCHEMA6_BANK_VERSION {
        return Err(format!(
            "unsupported schema 6 bank_version {bank_version} (expected {SCHEMA6_BANK_VERSION}; \
             revision 2 is no longer accepted)"
        ));
    }
    if bank[146..header_len].iter().any(|&byte| byte != 0) {
        return Err("reserved schema 6 bank header bytes are not zero".to_string());
    }
    if read_u64(bank, 16) != Some(section.term_count) {
        return Err("schema 6 bank count does not match the section".to_string());
    }
    let flags = read_u64(bank, 8).ok_or("truncated bank")?;
    if flags & !BANK_FLAGS_KNOWN != 0 {
        return Err(format!("unexpected schema 6 bank flags {flags:#x}"));
    }
    let linear = flags & BANK_FLAG_LINEAR != 0;
    let multi = flags & BANK_FLAG_MULTI_ARG != 0;
    if linear == multi {
        return Err(format!(
            "schema 6 bank must set exactly one of LINEAR/MULTI_ARG, flags {flags:#x}"
        ));
    }
    if multi != section.layout.is_multi_arg() {
        return Err("bank mode does not match the section flags".to_string());
    }
    let len = read_u64(bank, 136).ok_or("truncated bank")?;
    if usize::try_from(len).ok() != Some(bank.len()) {
        return Err("schema 6 bank length does not match the section".to_string());
    }

    if multi {
        return parse_multi_arg_bank(bank, section, flags, count);
    }

    for offset in [80_usize, 88, 96, 104, 112, 120, 128] {
        if read_u64(bank, offset) != Some(0) {
            return Err("linear schema 6 bank carries multi-argument planes".to_string());
        }
    }
    let linear_extra_flags = BANK_FLAG_HAS_COEFS
        | BANK_FLAG_HAS_CAL
        | BANK_FLAG_HAS_PERIOD
        | BANK_FLAG_ZERO_A
        | BANK_FLAG_ZERO_B
        | BANK_FLAG_ZERO_CAL_B;
    if flags & linear_extra_flags != 0 {
        return Err("linear schema 6 bank carries multi-argument flags".to_string());
    }
    let s = read_u64(bank, 40).ok_or("truncated bank")?;
    let c = read_u64(bank, 48).ok_or("truncated bank")?;
    let idx = read_u64(bank, 56).ok_or("truncated bank")?;
    let zero_s = flags & BANK_FLAG_ZERO_S != 0;
    let zero_c = flags & BANK_FLAG_ZERO_C != 0;
    if section.layout.is_per_term() {
        if flags & (BANK_FLAG_SHARED_TABLE | BANK_FLAG_PER_TERM_PHI) != BANK_FLAG_PER_TERM_PHI {
            return Err("per-term bank flags do not match the section".to_string());
        }
        if flags & BANK_FLAG_INTERLEAVED_SC != 0 {
            return Err("per-term bank cannot set INTERLEAVED_SC".to_string());
        }
        if read_u64(bank, 24) != Some(0)
            || read_u64(bank, 32) != Some(0)
            || read_u64(bank, 56) != Some(0)
        {
            return Err("per-term bank carries a shared-table reference".to_string());
        }
        let phi0 = read_u64(bank, 64).ok_or("truncated bank")?;
        let phi1 = read_u64(bank, 72).ok_or("truncated bank")?;
        let mut planes = vec![(phi0, count, 8), (phi1, count, 8)];
        validate_linear_plane_offsets(&mut planes, s, count, zero_s, "S", "ZERO_S")?;
        validate_linear_plane_offsets(&mut planes, c, count, zero_c, "C", "ZERO_C")?;
        validate_plane_ranges(bank, &section.layout, &planes)?;
        if !zero_s {
            require_plane_nonzero(bank, s, count, "S")?;
        }
        if !zero_c {
            require_plane_nonzero(bank, c, count, "C")?;
        }
        return Ok(BankView {
            count: section.term_count,
            s,
            c,
            flags,
            idx: 0,
            phi0,
            phi1,
            a: 0,
            b: 0,
            m: 0,
            coefs: 0,
            cal_b: 0,
            cal_partials: 0,
            period: 0,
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
    validate_shared_args(args_offset, arg_table_count)?;
    if idx == 0 {
        return Err("shared bank has no index plane".to_string());
    }
    let interleaved = flags & BANK_FLAG_INTERLEAVED_SC != 0;
    let mut planes = vec![(idx, count, 2)];
    if interleaved {
        if zero_s || zero_c {
            return Err("interleaved S/C bank cannot also set ZERO_S or ZERO_C".to_string());
        }
        if s == 0 || c != 0 {
            return Err("interleaved S/C plane must live at s_off with c_off zero".to_string());
        }
        planes.push((s, count * 2, 8));
    } else {
        if !zero_s && !zero_c {
            return Err(
                "shared linear bank with both S and C present must set INTERLEAVED_SC".to_string(),
            );
        }
        validate_linear_plane_offsets(&mut planes, s, count, zero_s, "S", "ZERO_S")?;
        validate_linear_plane_offsets(&mut planes, c, count, zero_c, "C", "ZERO_C")?;
    }
    validate_plane_ranges(bank, &section.layout, &planes)?;
    let start = usize::try_from(idx).map_err(|_| "index plane offset too large")?;
    for slot in 0..count {
        let value = read_u16(bank, start + slot * 2).ok_or("truncated index plane")?;
        if u64::from(value) >= arg_table_count {
            return Err("argument index is outside the body table".to_string());
        }
    }
    if interleaved {
        let start = usize::try_from(s).map_err(|_| "interleaved SC offset too large")?;
        let (s_nonzero, c_nonzero) = interleaved_sc_nonzero(bank, start, count);
        if !s_nonzero || !c_nonzero {
            return Err(
                "interleaved S/C plane has an all-zero component; use ZERO_S/ZERO_C instead"
                    .to_string(),
            );
        }
    } else {
        if !zero_s {
            require_plane_nonzero(bank, s, count, "S")?;
        }
        if !zero_c {
            require_plane_nonzero(bank, c, count, "C")?;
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
        a: 0,
        b: 0,
        m: 0,
        coefs: 0,
        cal_b: 0,
        cal_partials: 0,
        period: 0,
        args_offset,
        arg_table_count,
    })
}

fn validate_linear_plane_offsets(
    planes: &mut Vec<(u64, usize, usize)>,
    offset: u64,
    count: usize,
    zero: bool,
    plane: &str,
    flag: &str,
) -> Result<(), String> {
    if zero {
        if offset != 0 {
            return Err(format!(
                "{plane} plane is all zero ({flag}) but its offset is {offset}"
            ));
        }
    } else {
        if offset == 0 {
            return Err(format!(
                "{plane} plane offset is zero without the {flag} flag"
            ));
        }
        planes.push((offset, count, 8));
    }
    Ok(())
}

fn require_plane_nonzero(
    bank: &[u8],
    offset: u64,
    items: usize,
    plane: &str,
) -> Result<(), String> {
    let start = usize::try_from(offset).map_err(|_| "plane offset too large")?;
    if (0..items).all(|index| read_f64(bank, start + index * 8) == Some(0.0)) {
        return Err(format!(
            "{plane} plane is all zero but its ZERO flag is not set"
        ));
    }
    Ok(())
}

fn interleaved_sc_nonzero(bank: &[u8], start: usize, count: usize) -> (bool, bool) {
    let mut s_nonzero = false;
    let mut c_nonzero = false;
    for index in 0..count {
        if read_f64(bank, start + index * 16) != Some(0.0) {
            s_nonzero = true;
        }
        if read_f64(bank, start + index * 16 + 8) != Some(0.0) {
            c_nonzero = true;
        }
    }
    (s_nonzero, c_nonzero)
}

fn parse_multi_arg_bank(
    bank: &[u8],
    section: &SectionView,
    flags: u64,
    count: usize,
) -> Result<BankView, String> {
    if flags & (BANK_FLAG_SHARED_TABLE | BANK_FLAG_PER_TERM_PHI) != 0 {
        return Err("multi-argument bank carries linear phase flags".to_string());
    }
    if flags & (BANK_FLAG_ZERO_S | BANK_FLAG_ZERO_C | BANK_FLAG_INTERLEAVED_SC) != 0 {
        return Err("multi-argument bank carries linear zero/interleaved flags".to_string());
    }
    for offset in [24_usize, 32, 56, 64, 72] {
        if read_u64(bank, offset) != Some(0) {
            return Err("multi-argument bank carries linear planes".to_string());
        }
    }
    let a = read_u64(bank, 80).ok_or("truncated bank")?;
    let b = read_u64(bank, 88).ok_or("truncated bank")?;
    let m = read_u64(bank, 96).ok_or("truncated bank")?;
    let coefs = read_u64(bank, 104).ok_or("truncated bank")?;
    let cal_b = read_u64(bank, 112).ok_or("truncated bank")?;
    let cal_partials = read_u64(bank, 120).ok_or("truncated bank")?;
    let period = read_u64(bank, 128).ok_or("truncated bank")?;

    let arg_count = usize::from(section.arg_count);
    if arg_count == 0 {
        return Err("multi-argument bank has arg_count 0".to_string());
    }
    let has_coefs = flags & BANK_FLAG_HAS_COEFS != 0;
    if has_coefs != (section.coef_count != 0) || (coefs == 0) != !has_coefs {
        return Err("multi-argument coefficient plane disagrees with the section".to_string());
    }
    let has_cal = flags & BANK_FLAG_HAS_CAL != 0;
    if has_cal != (section.cal_count != 0)
        || has_cal != (section.cal_kind != 0)
        || ((cal_partials == 0) != !has_cal)
    {
        return Err("multi-argument calibration planes disagree with the section".to_string());
    }
    let zero_a = flags & BANK_FLAG_ZERO_A != 0;
    let zero_b = flags & BANK_FLAG_ZERO_B != 0;
    let zero_cal_b = flags & BANK_FLAG_ZERO_CAL_B != 0;
    if !has_cal && zero_cal_b {
        return Err("multi-argument bank sets ZERO_CAL_B without HAS_CAL".to_string());
    }
    if zero_a != (a == 0) || zero_b != (b == 0) {
        return Err("multi-argument A/B zero flags disagree with their offsets".to_string());
    }
    if has_cal {
        if zero_cal_b != (cal_b == 0) {
            return Err("multi-argument ZERO_CAL_B disagrees with cal_b_off".to_string());
        }
    } else if cal_b != 0 {
        return Err("multi-argument bank carries cal_b without HAS_CAL".to_string());
    }
    let has_period = flags & BANK_FLAG_HAS_PERIOD != 0;
    if has_period != (section.has_period != 0) || (period == 0) != !has_period {
        return Err("multi-argument period plane disagrees with the section".to_string());
    }

    let mut planes = vec![(m, arg_count * count, 2)];
    if !zero_a {
        planes.push((a, count, 8));
    }
    if !zero_b {
        planes.push((b, count, 8));
    }
    if has_coefs {
        planes.push((coefs, usize::from(section.coef_count) * count, 8));
    }
    if has_cal {
        if !zero_cal_b {
            planes.push((cal_b, count, 8));
        }
        planes.push((cal_partials, usize::from(section.cal_count) * count, 8));
    }
    if has_period {
        planes.push((period, count, 8));
    }
    validate_plane_ranges(bank, &section.layout, &planes)?;
    if !zero_a {
        require_plane_nonzero(bank, a, count, "A")?;
    }
    if !zero_b {
        require_plane_nonzero(bank, b, count, "B")?;
    }
    if has_cal && !zero_cal_b {
        require_plane_nonzero(bank, cal_b, count, "cal.b")?;
    }

    Ok(BankView {
        count: section.term_count,
        s: 0,
        c: 0,
        flags,
        idx: 0,
        phi0: 0,
        phi1: 0,
        a,
        b,
        m,
        coefs,
        cal_b,
        cal_partials,
        period,
        args_offset: 0,
        arg_table_count: 0,
    })
}

fn validate_plane_ranges(
    bank: &[u8],
    layout: &BankLayout,
    planes: &[(u64, usize, usize)],
) -> Result<(), String> {
    let header_len = layout.header_len();
    let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(planes.len());
    for &(offset, items, item_size) in planes {
        if offset == 0 && items == 0 {
            continue;
        }
        if offset == 0 {
            return Err("required plane offset is zero".to_string());
        }
        let start = usize::try_from(offset).map_err(|_| "plane offset too large")?;
        if start % 64 != 0 || start < header_len {
            return Err("plane offset is not 64-aligned or lies in the bank header".to_string());
        }
        let end = start
            .checked_add(items.checked_mul(item_size).ok_or("plane size overflow")?)
            .ok_or("plane end overflow")?;
        if end > bank.len() {
            return Err("plane is out of bounds".to_string());
        }
        ranges.push((start, end));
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
    if bank[end..].iter().any(|&byte| byte != 0) {
        return Err("bank trailing padding is not zero".to_string());
    }
    Ok(())
}

fn validate_shared_args(args_offset: u64, args_count: u64) -> Result<(), String> {
    if args_offset == 0 || args_count == 0 {
        return Err("shared bank has an empty argument table".to_string());
    }
    if args_count > 65_536 {
        return Err(format!(
            "shared argument table has {args_count} entries, exceeds 65_536"
        ));
    }
    if args_offset % 8 != 0 {
        return Err("shared argument table is not 8-aligned".to_string());
    }
    Ok(())
}

/// Decodes the four planes of a bank as `[phi0, phi1, S, C]`.
///
/// Shared phases are expanded through the `u16` index plane, zero-flagged
/// planes decode as zeros, and interleaved shared S/C pairs are split, so
/// callers see one phase pair and one S/C pair per term.
#[must_use]
pub fn read_planes(bytes: &[u8], section: &SectionView) -> [Vec<f64>; 4] {
    if section.layout.is_multi_arg() {
        return [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    }
    let start = section.term_offset as usize;
    let bank = &bytes[start..start + section.term_len as usize];
    let count = section.bank.count as usize;
    let read = |offset: u64| -> Vec<f64> {
        if offset == 0 {
            return vec![0.0; count];
        }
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
        let slot = usize::from(slot);
        phi0.push(table0.get(slot).copied().unwrap_or(0.0));
        phi1.push(table1.get(slot).copied().unwrap_or(0.0));
    }
    if section.bank.flags & BANK_FLAG_INTERLEAVED_SC != 0 {
        let offset = section.bank.s as usize;
        let mut s = Vec::with_capacity(count);
        let mut c = Vec::with_capacity(count);
        for term in 0..count {
            let at = offset + term * 16;
            s.push(f64::from_le_bytes(
                bank[at..at + 8].try_into().unwrap_or([0; 8]),
            ));
            c.push(f64::from_le_bytes(
                bank[at + 8..at + 16].try_into().unwrap_or([0; 8]),
            ));
        }
        return [phi0, phi1, s, c];
    }
    [phi0, phi1, read(section.bank.s), read(section.bank.c)]
}

/// Decodes the shared argument table and the per-term index of a shared bank.
#[must_use]
pub fn read_shared(bytes: &[u8], section: &SectionView) -> (Vec<f64>, Vec<f64>, Vec<u16>) {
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
            let at = idx_off + slot * 2;
            u16::from_le_bytes(bank[at..at + 2].try_into().unwrap_or([0; 2]))
        })
        .collect();
    (table0, table1, index)
}

/// Decoded planes of one multi-argument bank.
#[derive(Clone, Debug, Default)]
pub struct MultiArgPlanes {
    /// Raw amplitudes `A`.
    pub amplitudes: Vec<f64>,
    /// Phases `B`.
    pub phases: Vec<f64>,
    /// `arg_count * count` multipliers, `m[j*count + i]`.
    pub multipliers: Vec<i16>,
    /// `coef_count * count` coefficients, `coefs[j*count + i]`.
    pub coefficients: Vec<f64>,
    /// `count` calibration biases.
    pub cal_bias: Vec<f64>,
    /// `cal_count * count` calibration partials, `partials[k*count + i]`.
    pub cal_partials: Vec<f64>,
    /// `count` periods in years.
    pub periods: Vec<f64>,
}

impl MultiArgPlanes {
    /// Returns the scale-1 amplitude of term `index`.
    #[must_use]
    pub fn amplitude(&self, index: usize) -> f64 {
        self.amplitudes[index]
    }

    /// Returns multiplier `arg` of term `index`.
    #[must_use]
    pub fn multiplier(&self, index: usize, arg: usize, count: usize) -> i16 {
        self.multipliers[arg * count + index]
    }
}

/// Decodes every plane of a multi-argument bank.
///
/// Returns empty vectors for a linear bank. Vector layout matches
/// [`MultiArgBank`]: `m[j*count + i]`, `coefs[j*count + i]`,
/// `partials[k*count + i]`.
#[must_use]
pub fn read_multi_arg(bytes: &[u8], section: &SectionView) -> MultiArgPlanes {
    if !section.layout.is_multi_arg() {
        return MultiArgPlanes::default();
    }
    let start = section.term_offset as usize;
    let bank = &bytes[start..start + section.term_len as usize];
    let count = section.bank.count as usize;
    let read = |offset: u64, items: usize| -> Vec<f64> {
        if offset == 0 {
            return vec![0.0; items];
        }
        let offset = offset as usize;
        (0..items)
            .map(|index| {
                let at = offset + index * 8;
                f64::from_le_bytes(bank[at..at + 8].try_into().unwrap_or([0; 8]))
            })
            .collect()
    };
    let read_m = |offset: u64, items: usize| -> Vec<i16> {
        if offset == 0 {
            return vec![0; items];
        }
        let offset = offset as usize;
        (0..items)
            .map(|index| {
                let at = offset + index * 2;
                i16::from_le_bytes(bank[at..at + 2].try_into().unwrap_or([0; 2]))
            })
            .collect()
    };
    let arg_count = usize::from(section.arg_count);
    let coef_count = usize::from(section.coef_count);
    let cal_count = usize::from(section.cal_count);
    MultiArgPlanes {
        amplitudes: read(section.bank.a, count),
        phases: read(section.bank.b, count),
        multipliers: read_m(section.bank.m, arg_count * count),
        coefficients: read(section.bank.coefs, coef_count * count),
        cal_bias: if cal_count > 0 {
            read(section.bank.cal_b, count)
        } else {
            Vec::new()
        },
        cal_partials: read(section.bank.cal_partials, cal_count * count),
        periods: if section.has_period != 0 {
            read(section.bank.period, count)
        } else {
            Vec::new()
        },
    }
}

/// Resolves the bank layout of every section, rejecting a mixed container.
pub fn detect_layout(bytes: &[u8]) -> Result<BankLayout, String> {
    let format_version = read_u16(bytes, 8).ok_or("truncated header")?;
    if format_version != FORMAT_VERSION {
        return Err(format!(
            "unsupported format_version {format_version} (expected {FORMAT_VERSION}; \
             schema-6 revision 2 is no longer accepted)"
        ));
    }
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
            time_unit: match bank_mode {
                BANK_MODE_MULTI_ARG => TIME_UNIT_CENTURY,
                _ => TIME_UNIT_MILLENNIUM,
            },
            bank_mode,
            arg_count: 0,
            coef_count: 0,
            arg_set: 0,
            param_set: 0,
            arg_ids: [0; 17],
            arg_max_power: 0,
            cal_kind: 0,
            cal_count: 0,
            cal_param_ids: [0; 8],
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
            bank: BankData::LinearPerTerm { terms: &terms },
        };
        let built = build(1, "", &[input]).expect("build");
        assert_eq!(built.sections.len(), 1);
        let view = parse(&built.bytes).expect("parse");
        assert_eq!(view.sections[0].layout, BankLayout::LinearPerTerm);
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
        let index = [0_u16, 1];
        let first = spec(1, 1, 0, BANK_MODE_LINEAR_SHARED);
        let second = spec(1, 2, 0, BANK_MODE_LINEAR_SHARED);
        let sections = [
            SectionInput {
                spec: &first,
                bank: BankData::LinearShared {
                    terms: &terms,
                    index: &index,
                    table: Some(&table),
                },
            },
            SectionInput {
                spec: &second,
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

    fn multi_spec(bank_mode: u8) -> SectionSpec {
        let mut spec = spec(1, 1, 0, bank_mode);
        spec.kind = 3;
        spec.arg_count = 2;
        spec.coef_count = 6;
        spec.arg_set = 1;
        spec.param_set = 1;
        spec.arg_ids[0] = 0;
        spec.arg_ids[1] = 3;
        spec.arg_max_power = 4;
        spec.cal_kind = 1;
        spec.cal_count = 5;
        spec.cal_param_ids = [0, 1, 2, 3, 4, 0, 0, 0];
        spec.has_period = true;
        spec
    }

    #[allow(clippy::too_many_arguments)]
    fn multi_bank<'a>(
        amplitudes: &'a [f64],
        phases: &'a [f64],
        multipliers: &'a [i16],
        coefficients: &'a [f64],
        cal_bias: &'a [f64],
        cal_partials: &'a [f64],
        periods: &'a [f64],
        arg_count: u8,
        coef_count: u8,
        cal_count: u8,
    ) -> MultiArgBank<'a> {
        MultiArgBank {
            amplitudes,
            phases,
            multipliers,
            coefficients,
            cal_bias: Some(cal_bias),
            cal_partials: Some(cal_partials),
            periods: Some(periods),
            arg_count,
            coef_count,
            cal_count,
        }
    }

    #[test]
    fn multi_arg_round_trips() {
        let amplitudes = [22_639.55, -20_905.322_06, 0.25];
        let phases = [0.0, core::f64::consts::PI, 0.5];
        // m[j*count + i]: D = [1, 0, -2], F = [0, 1, 3].
        let multipliers = [1, 0, -2, 0, 1, 3];
        let coefficients: Vec<f64> = (0..18).map(|index| index as f64 * 0.5).collect();
        let cal_bias = [0.0, 0.25, -0.5];
        let cal_partials: Vec<f64> = (0..15).map(|index| index as f64 * 1.25).collect();
        let periods = [6_798.383, 3_399.191, 1_234.5];
        let spec = multi_spec(BANK_MODE_MULTI_ARG);
        let bank = multi_bank(
            &amplitudes,
            &phases,
            &multipliers,
            &coefficients,
            &cal_bias,
            &cal_partials,
            &periods,
            2,
            6,
            5,
        );
        let input = SectionInput {
            spec: &spec,
            bank: BankData::MultiArg(bank),
        };
        let built = build(10, "", &[input]).expect("build");
        let again = build(10, "", &[input]).expect("build");
        assert_eq!(
            built.bytes, again.bytes,
            "multi-argument build is not deterministic"
        );

        let view = parse(&built.bytes).expect("parse");
        let section = &view.sections[0];
        assert_eq!(section.layout, BankLayout::MultiArg);
        assert_eq!(section.time_unit, TIME_UNIT_CENTURY);
        assert_eq!(section.bank_mode, BANK_MODE_MULTI_ARG);
        assert_eq!(
            section.bank.flags,
            BANK_FLAG_MULTI_ARG | BANK_FLAG_HAS_COEFS | BANK_FLAG_HAS_CAL | BANK_FLAG_HAS_PERIOD
        );
        assert_eq!(section.cal_param_ids, [0, 1, 2, 3, 4, 0, 0, 0]);
        assert_eq!(section.bank.a, SCHEMA6_BANK_HEADER_LEN as u64);
        assert_eq!(section.bank.a % 64, 0);
        assert_eq!(section.bank.b % 64, 0);
        assert_eq!(section.bank.m % 64, 0);
        assert_eq!(section.bank.coefs % 64, 0);
        assert_eq!(section.bank.cal_b % 64, 0);
        assert_eq!(section.bank.cal_partials % 64, 0);
        assert_eq!(section.bank.period % 64, 0);

        let planes = read_multi_arg(&built.bytes, section);
        for (index, expected) in amplitudes.iter().enumerate() {
            assert_eq!(planes.amplitudes[index].to_bits(), expected.to_bits());
            assert_eq!(planes.phases[index].to_bits(), phases[index].to_bits());
            assert_eq!(planes.cal_bias[index].to_bits(), cal_bias[index].to_bits());
            assert_eq!(planes.periods[index].to_bits(), periods[index].to_bits());
        }
        for argument in 0..2 {
            for index in 0..3 {
                assert_eq!(
                    planes.multiplier(index, argument, 3),
                    multipliers[argument * 3 + index]
                );
            }
        }
        for coefficient in 0..6 {
            for index in 0..3 {
                let at = coefficient * 3 + index;
                assert_eq!(
                    planes.coefficients[at].to_bits(),
                    coefficients[at].to_bits()
                );
            }
        }
        for partial in 0..5 {
            for index in 0..3 {
                let at = partial * 3 + index;
                assert_eq!(
                    planes.cal_partials[at].to_bits(),
                    cal_partials[at].to_bits()
                );
            }
        }
    }

    #[test]
    fn multi_arg_without_optional_planes_round_trips() {
        let amplitudes = [1.0, 2.0];
        let phases = [0.0, 1.0];
        let multipliers = [1, 2]; // one argument
        let spec = {
            let mut spec = spec(1, 1, 0, BANK_MODE_MULTI_ARG);
            spec.arg_count = 1;
            spec.arg_ids[0] = 0;
            spec.arg_max_power = 4;
            spec
        };
        let bank = MultiArgBank {
            amplitudes: &amplitudes,
            phases: &phases,
            multipliers: &multipliers,
            coefficients: &[],
            cal_bias: None,
            cal_partials: None,
            periods: None,
            arg_count: 1,
            coef_count: 0,
            cal_count: 0,
        };
        let input = SectionInput {
            spec: &spec,
            bank: BankData::MultiArg(bank),
        };
        let built = build(10, "", &[input]).expect("build");
        let view = parse(&built.bytes).expect("parse");
        assert_eq!(view.sections[0].bank.flags, BANK_FLAG_MULTI_ARG);
        assert_eq!(view.sections[0].bank.coefs, 0);
        assert_eq!(view.sections[0].bank.cal_b, 0);
        assert_eq!(view.sections[0].bank.cal_partials, 0);
        assert_eq!(view.sections[0].bank.period, 0);
        let planes = read_multi_arg(&built.bytes, &view.sections[0]);
        assert!(planes.coefficients.is_empty());
        assert!(planes.periods.is_empty());
    }

    #[test]
    fn multi_arg_and_linear_sections_mix() {
        let amplitudes = [1.0];
        let phases = [0.0];
        let multipliers = [1];
        let periods = [12.0];
        let mut spec = spec(12, 1, 0, BANK_MODE_MULTI_ARG);
        spec.arg_count = 1;
        spec.arg_ids[0] = 0;
        spec.arg_max_power = 4;
        spec.has_period = true;
        let bank = MultiArgBank {
            amplitudes: &amplitudes,
            phases: &phases,
            multipliers: &multipliers,
            coefficients: &[],
            cal_bias: None,
            cal_partials: None,
            periods: Some(&periods),
            arg_count: 1,
            coef_count: 0,
            cal_count: 0,
        };
        let linear_terms = [LinearTerm {
            s: 2.0,
            c: 0.0,
            phi0: 0.5,
            phi1: 1.5,
        }];
        let mut linear = spec.clone();
        linear.series_id = 2;
        linear.kind = 2;
        linear.bank_mode = BANK_MODE_LINEAR_PER_TERM;
        linear.arg_count = 0;
        linear.arg_ids = [0; 17];
        linear.arg_max_power = 1;
        linear.has_period = false;
        let inputs = [
            SectionInput {
                spec: &spec,
                bank: BankData::MultiArg(bank),
            },
            SectionInput {
                spec: &linear,
                bank: BankData::LinearPerTerm {
                    terms: &linear_terms,
                },
            },
        ];
        let built = build(10, "", &inputs).expect("build");
        let view = parse(&built.bytes).expect("parse mixed container");
        assert_eq!(view.sections[0].layout, BankLayout::MultiArg);
        assert_eq!(view.sections[1].layout, BankLayout::LinearPerTerm);
        assert!(
            detect_layout(&built.bytes).is_err(),
            "detect_layout stays a uniform-layout helper"
        );
    }

    #[test]
    fn bank_payload_must_match_bank_mode() {
        let terms = [LinearTerm {
            s: 1.0,
            c: 0.0,
            phi0: 0.0,
            phi1: 1.0,
        }];
        let spec = multi_spec(BANK_MODE_MULTI_ARG);
        let input = SectionInput {
            spec: &spec,
            bank: BankData::LinearPerTerm { terms: &terms },
        };
        let error = build(10, "", &[input]).unwrap_err();
        assert!(error.contains("bank_mode"), "{error}");
    }

    #[test]
    fn multi_arg_bank_field_mismatches_are_rejected() {
        let amplitudes = [1.0];
        let phases = [0.0];
        let multipliers = [1, 2];
        let coefficients = [0.0; 6];
        let cal_bias = [0.0];
        let cal_partials = [0.0; 5];
        let periods = [1.0];
        let spec = multi_spec(BANK_MODE_MULTI_ARG);

        let bank = multi_bank(
            &amplitudes,
            &phases,
            &multipliers,
            &coefficients,
            &cal_bias,
            &cal_partials,
            &periods,
            2,
            6,
            5,
        );
        let missing_period = MultiArgBank {
            periods: None,
            ..bank
        };
        let input_missing_period = SectionInput {
            spec: &spec,
            bank: BankData::MultiArg(missing_period),
        };
        assert!(
            build(10, "", &[input_missing_period])
                .unwrap_err()
                .contains("period plane")
        );

        let short_coefficients = &coefficients[..5];
        let wrong_coefs = MultiArgBank {
            coefficients: short_coefficients,
            ..bank
        };
        let input_short_coefs = SectionInput {
            spec: &spec,
            bank: BankData::MultiArg(wrong_coefs),
        };
        assert!(
            build(10, "", &[input_short_coefs])
                .unwrap_err()
                .contains("coefficients")
        );
    }
    fn reseal(bytes: &mut [u8]) {
        let digest = crate::sha256::hash(&bytes[HEADER_LEN..]);
        bytes[56..88].copy_from_slice(&digest);
    }

    fn plan_offsets(view: &SectionView) -> Vec<u64> {
        let bank = view.bank;
        [
            bank.s,
            bank.c,
            bank.idx,
            bank.phi0,
            bank.phi1,
            bank.a,
            bank.b,
            bank.m,
            bank.coefs,
            bank.cal_b,
            bank.cal_partials,
            bank.period,
        ]
        .into_iter()
        .filter(|offset| *offset != 0)
        .collect()
    }

    #[test]
    fn rejects_revision_2_header_and_bank() {
        let terms = [LinearTerm {
            s: 1.0,
            c: 2.0,
            phi0: 0.5,
            phi1: 1.5,
        }];
        let spec = spec(1, 1, 0, BANK_MODE_LINEAR_PER_TERM);
        let input = SectionInput {
            spec: &spec,
            bank: BankData::LinearPerTerm { terms: &terms },
        };
        let built = build(7, "", &[input]).expect("build");
        assert_eq!(read_u16(&built.bytes, 8), Some(3));
        let view = parse(&built.bytes).expect("parse");
        let offset = view.sections[0].term_offset as usize;
        assert_eq!(read_u16(&built.bytes, offset + 144), Some(3));

        let mut old_header = built.bytes.clone();
        write_u16(&mut old_header, 8, 2);
        reseal(&mut old_header);
        let error = parse(&old_header).expect_err("rev2 header");
        assert!(error.contains("format_version 2"), "{error}");

        let mut old_bank = built.bytes.clone();
        write_u16(&mut old_bank, offset + 144, 2);
        reseal(&mut old_bank);
        let error = parse(&old_bank).expect_err("rev2 bank");
        assert!(error.contains("bank_version 2"), "{error}");
        assert!(
            detect_layout(&old_bank).is_ok(),
            "layout ignores bank version"
        );
        let mut old_layout = built.bytes.clone();
        write_u16(&mut old_layout, 8, 2);
        let error = detect_layout(&old_layout).expect_err("rev2 detect_layout");
        assert!(error.contains("format_version 2"), "{error}");
    }

    #[test]
    fn per_term_zero_flags_omit_planes() {
        let terms = [
            LinearTerm {
                s: 0.0,
                c: -2.0,
                phi0: 0.25,
                phi1: 3.0,
            },
            LinearTerm {
                s: -0.0,
                c: 1.5,
                phi0: -1.0,
                phi1: 0.5,
            },
        ];
        let spec = spec(1, 1, 0, BANK_MODE_LINEAR_PER_TERM);
        let input = SectionInput {
            spec: &spec,
            bank: BankData::LinearPerTerm { terms: &terms },
        };
        let built = build(1, "", &[input]).expect("build");
        let view = parse(&built.bytes).expect("parse");
        let section = &view.sections[0];
        assert_eq!(
            section.bank.flags,
            BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI | BANK_FLAG_ZERO_S
        );
        assert_eq!(section.bank.s, 0);
        assert_ne!(section.bank.c, 0);
        assert!(section.bank.c >= SCHEMA6_BANK_HEADER_LEN as u64);
        assert_eq!(section.bank.c % 64, 0);
        assert_eq!(section.term_len % 64, 0);
        let [_, _, s, c] = read_planes(&built.bytes, section);
        assert_eq!(s, vec![0.0, 0.0]);
        assert_eq!(c[0].to_bits(), (-2.0_f64).to_bits());
        assert_eq!(c[1].to_bits(), 1.5_f64.to_bits());

        let both_zero = [
            LinearTerm {
                s: 0.0,
                c: -0.0,
                phi0: 0.5,
                phi1: 1.0,
            },
            LinearTerm {
                s: -0.0,
                c: 0.0,
                phi0: 2.0,
                phi1: 3.0,
            },
        ];
        let input = SectionInput {
            spec: &spec,
            bank: BankData::LinearPerTerm { terms: &both_zero },
        };
        let built = build(1, "", &[input]).expect("build");
        let view = parse(&built.bytes).expect("parse");
        let section = &view.sections[0];
        assert_eq!(
            section.bank.flags,
            BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI | BANK_FLAG_ZERO_S | BANK_FLAG_ZERO_C
        );
        assert_eq!(section.bank.s, 0);
        assert_eq!(section.bank.c, 0);
        assert_ne!(section.bank.phi0, 0);
        assert_ne!(section.bank.phi1, 0);
        assert_eq!(section.term_len % 64, 0);

        // Clearing a mandatory zero flag makes the bank non-canonical.
        let mut broken = built.bytes.clone();
        let flags = read_u64(&broken, section.term_offset as usize + 8).expect("flags");
        write_u64(
            &mut broken,
            section.term_offset as usize + 8,
            flags & !BANK_FLAG_ZERO_C,
        );
        reseal(&mut broken);
        let error = parse(&broken).expect_err("missing ZERO_C flag");
        assert!(error.contains("C plane"), "{error}");
    }

    #[test]
    fn shared_linear_interleaves_present_sc_and_omits_zeros() {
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
        let index = [1_u16, 0];
        let spec = spec(1, 1, 0, BANK_MODE_LINEAR_SHARED);
        let input = SectionInput {
            spec: &spec,
            bank: BankData::LinearShared {
                terms: &terms,
                index: &index,
                table: Some(&table),
            },
        };
        let built = build(1, "", &[input]).expect("build");
        let view = parse(&built.bytes).expect("parse");
        let section = &view.sections[0];
        assert_eq!(
            section.bank.flags,
            BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE | BANK_FLAG_INTERLEAVED_SC
        );
        assert_eq!(section.bank.c, 0);
        assert_ne!(section.bank.s, 0);
        assert_eq!(section.bank.s % 64, 0);
        assert_eq!(section.bank.idx % 64, 0);
        assert_eq!(section.term_len % 64, 0);
        // Table is 2 entries = 32 B after the 192-byte header, so the first
        // aligned plane starts at 256.
        assert_eq!(section.bank.args_offset, section.term_offset + 192);
        assert_eq!(section.bank.s, 256);
        assert_eq!(
            section.bank.idx,
            align(section.bank.s as usize + 2 * 16, 64) as u64
        );
        let bank = &built.bytes[section.term_offset as usize..][..section.term_len as usize];
        let pairs: Vec<f64> = (0..4)
            .map(|i| read_f64(bank, section.bank.s as usize + i * 8).expect("pair"))
            .collect();
        assert_eq!(pairs, vec![1.0, 2.0, 3.0, 4.0]);
        let (table0, table1, indices) = read_shared(&built.bytes, section);
        assert_eq!(indices, vec![1, 0]);
        assert_eq!(table0, vec![0.0, 2.0]);
        assert_eq!(table1, vec![1.0, 3.0]);
        let [phi0, phi1, s, c] = read_planes(&built.bytes, section);
        assert_eq!(phi0, vec![2.0, 0.0]);
        assert_eq!(phi1, vec![3.0, 1.0]);
        assert_eq!(s, vec![1.0, 3.0]);
        assert_eq!(c, vec![2.0, 4.0]);
        assert_eq!(
            section.bank.args_offset,
            section.term_offset + SCHEMA6_BANK_HEADER_LEN as u64
        );

        // Only S present: C is zero-flagged and omitted, no interleaving.
        let only_s = [
            LinearTerm {
                s: 1.0,
                c: -0.0,
                phi0: 0.0,
                phi1: 0.0,
            },
            LinearTerm {
                s: 0.0,
                c: 0.0,
                phi0: 0.0,
                phi1: 0.0,
            },
        ];
        let input = SectionInput {
            spec: &spec,
            bank: BankData::LinearShared {
                terms: &only_s,
                index: &index,
                table: Some(&table),
            },
        };
        let built = build(1, "", &[input]).expect("build");
        let view = parse(&built.bytes).expect("parse");
        let section = &view.sections[0];
        assert_eq!(
            section.bank.flags,
            BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE | BANK_FLAG_ZERO_C
        );
        assert_eq!(section.bank.c, 0);
        assert_ne!(section.bank.s, 0);
        let [_, _, s, c] = read_planes(&built.bytes, section);
        assert_eq!(s, vec![1.0, 0.0]);
        assert_eq!(c, vec![0.0, 0.0]);

        // Both zero: both offsets are zero; only the index plane remains.
        let both_zero = [
            LinearTerm {
                s: 0.0,
                c: 0.0,
                phi0: 0.0,
                phi1: 0.0,
            },
            LinearTerm {
                s: -0.0,
                c: -0.0,
                phi0: 0.0,
                phi1: 0.0,
            },
        ];
        let input = SectionInput {
            spec: &spec,
            bank: BankData::LinearShared {
                terms: &both_zero,
                index: &index,
                table: Some(&table),
            },
        };
        let built = build(1, "", &[input]).expect("build");
        let view = parse(&built.bytes).expect("parse");
        let section = &view.sections[0];
        assert_eq!(
            section.bank.flags,
            BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE | BANK_FLAG_ZERO_S | BANK_FLAG_ZERO_C
        );
        assert_eq!(section.bank.s, 0);
        assert_eq!(section.bank.c, 0);
        assert_ne!(section.bank.idx, 0);
        let [_, _, s, c] = read_planes(&built.bytes, section);
        assert_eq!(s, vec![0.0, 0.0]);
        assert_eq!(c, vec![0.0, 0.0]);
    }

    #[test]
    fn shared_linear_rejects_noncanonical_sc_and_bad_indices() {
        let table = [(0.0, 1.0)];
        let terms = [LinearTerm {
            s: 1.0,
            c: 2.0,
            phi0: 0.0,
            phi1: 0.0,
        }];
        let index = [0_u16];
        let spec = spec(1, 1, 0, BANK_MODE_LINEAR_SHARED);
        let input = SectionInput {
            spec: &spec,
            bank: BankData::LinearShared {
                terms: &terms,
                index: &index,
                table: Some(&table),
            },
        };
        let built = build(1, "", &[input]).expect("build");
        let view = parse(&built.bytes).expect("parse");
        let section = &view.sections[0];

        // Index is u16 and must stay inside the table.
        let mut bad_index = built.bytes.clone();
        let base = section.term_offset as usize + section.bank.idx as usize;
        write_u16(&mut bad_index, base, 7);
        reseal(&mut bad_index);
        let error = parse(&bad_index).expect_err("out of range index");
        assert!(error.contains("argument index"), "{error}");

        // Both S and C present without INTERLEAVED_SC is non-canonical.
        let mut not_interleaved = built.bytes.clone();
        let bank_base = section.term_offset as usize;
        let flags = read_u64(&not_interleaved, bank_base + 8).expect("flags");
        write_u64(
            &mut not_interleaved,
            bank_base + 8,
            flags & !BANK_FLAG_INTERLEAVED_SC,
        );
        reseal(&mut not_interleaved);
        let error = parse(&not_interleaved).expect_err("missing interleave");
        assert!(error.contains("INTERLEAVED_SC"), "{error}");

        // Interleaved component all-zero is also non-canonical.
        let mut zero_component = built.bytes.clone();
        let s_base = section.term_offset as usize + section.bank.s as usize;
        write_f64(&mut zero_component, s_base, 0.0);
        reseal(&mut zero_component);
        let error = parse(&zero_component).expect_err("zero S component");
        assert!(error.contains("all-zero component"), "{error}");
    }

    #[test]
    fn shared_argument_table_u16_limit() {
        let terms = [LinearTerm {
            s: 1.0,
            c: 2.0,
            phi0: 0.0,
            phi1: 0.0,
        }];
        let index = [0_u16];
        let spec = spec(1, 1, 0, BANK_MODE_LINEAR_SHARED);
        let table: Vec<(f64, f64)> = (0..=65_536).map(|i| (i as f64, 0.0)).collect();
        let input = SectionInput {
            spec: &spec,
            bank: BankData::LinearShared {
                terms: &terms,
                index: &index,
                table: Some(&table),
            },
        };
        let error = build(1, "", &[input]).expect_err("too many arguments");
        assert_eq!(
            error,
            "section 0: argument table has 65537 entries, exceeds the u16 limit 65_536 (rev3)"
        );

        // Exactly 65_536 entries is allowed and the last slot fits in u16.
        let table = &table[..65_536];
        let last = [65_535_u16];
        let input = SectionInput {
            spec: &spec,
            bank: BankData::LinearShared {
                terms: &terms,
                index: &last,
                table: Some(table),
            },
        };
        let built = build(1, "", &[input]).expect("max table");
        let view = parse(&built.bytes).expect("parse max table");
        assert_eq!(view.sections[0].bank.arg_table_count, 65_536);
        let (_, _, indices) = read_shared(&built.bytes, &view.sections[0]);
        assert_eq!(indices, vec![65_535]);
    }

    #[test]
    fn multi_arg_zero_flags_omit_planes() {
        let amplitudes = [0.0, 0.0];
        let phases = [0.0, -0.0];
        let multipliers = [1, 2, 3, 4];
        let coefficients = [0.0; 12];
        let cal_bias = [0.0, -0.0];
        let cal_partials = [1.0; 10];
        let periods = [1.0, 2.0];
        let spec = multi_spec(BANK_MODE_MULTI_ARG);
        let bank = multi_bank(
            &amplitudes,
            &phases,
            &multipliers,
            &coefficients,
            &cal_bias,
            &cal_partials,
            &periods,
            2,
            6,
            5,
        );
        let input = SectionInput {
            spec: &spec,
            bank: BankData::MultiArg(bank),
        };
        let built = build(10, "", &[input]).expect("build");
        let view = parse(&built.bytes).expect("parse");
        let section = &view.sections[0];
        assert_eq!(
            section.bank.flags,
            BANK_FLAG_MULTI_ARG
                | BANK_FLAG_HAS_COEFS
                | BANK_FLAG_HAS_CAL
                | BANK_FLAG_HAS_PERIOD
                | BANK_FLAG_ZERO_A
                | BANK_FLAG_ZERO_B
                | BANK_FLAG_ZERO_CAL_B
        );
        assert_eq!(section.bank.a, 0);
        assert_eq!(section.bank.b, 0);
        assert_eq!(section.bank.cal_b, 0);
        for offset in plan_offsets(section) {
            assert!(offset >= SCHEMA6_BANK_HEADER_LEN as u64);
            assert_eq!(offset % 64, 0);
        }
        let planes = read_multi_arg(&built.bytes, section);
        assert_eq!(planes.amplitudes, vec![0.0, 0.0]);
        assert_eq!(planes.phases, vec![0.0, 0.0]);
        assert_eq!(planes.cal_bias, vec![0.0, 0.0]);
        assert_eq!(planes.cal_partials.len(), 10);

        // A present plane with an all-zero component must set its flag.
        let mut broken = built.bytes.clone();
        let bank_base = section.term_offset as usize;
        let flags = read_u64(&broken, bank_base + 8).expect("flags");
        write_u64(&mut broken, bank_base + 8, flags & !BANK_FLAG_ZERO_A);
        reseal(&mut broken);
        let error = parse(&broken).expect_err("inconsistent ZERO_A");
        assert!(error.contains("A/B zero flags"), "{error}");
    }

    #[test]
    fn header_reserved_padding_and_tail_are_zero() {
        let terms = [LinearTerm {
            s: 1.0,
            c: 0.0,
            phi0: 0.5,
            phi1: 1.5,
        }];
        let spec = spec(1, 1, 0, BANK_MODE_LINEAR_PER_TERM);
        let input = SectionInput {
            spec: &spec,
            bank: BankData::LinearPerTerm { terms: &terms },
        };
        let built = build(1, "", &[input]).expect("build");
        let view = parse(&built.bytes).expect("parse");
        let section = &view.sections[0];
        let bank_base = section.term_offset as usize;
        let bank = &built.bytes[bank_base..bank_base + section.term_len as usize];
        assert_eq!(section.term_offset % 64, 0);
        assert_eq!(section.term_len % 64, 0);
        assert_eq!(read_u16(bank, 144), Some(3));
        assert!(bank[146..192].iter().all(|&byte| byte == 0));
        let count = section.term_count as usize;
        let last_end = [
            (section.bank.s, 8),
            (section.bank.c, 8),
            (section.bank.phi0, 8),
            (section.bank.phi1, 8),
        ]
        .into_iter()
        .filter(|(offset, _)| *offset != 0)
        .map(|(offset, size)| offset as usize + count * size)
        .max()
        .expect("planes");
        assert!(bank[last_end..].iter().all(|&byte| byte == 0));
        let padding = bank.len() - last_end;
        assert!(padding < 64);

        let mut broken = built.bytes.clone();
        let last = bank_base + section.term_len as usize - 1;
        broken[last] = 0x7f;
        reseal(&mut broken);
        let error = parse(&broken).expect_err("non-zero trailing padding");
        assert!(error.contains("padding"), "{error}");
    }

    #[test]
    fn bank_reserved_bytes_and_alignment_are_validated() {
        let terms = [LinearTerm {
            s: 1.0,
            c: 2.0,
            phi0: 0.5,
            phi1: 1.5,
        }];
        let spec = spec(1, 1, 0, BANK_MODE_LINEAR_PER_TERM);
        let input = SectionInput {
            spec: &spec,
            bank: BankData::LinearPerTerm { terms: &terms },
        };
        let built = build(1, "", &[input]).expect("build");
        let view = parse(&built.bytes).expect("parse");
        let section = &view.sections[0];
        let bank_base = section.term_offset as usize;

        let mut reserved = built.bytes.clone();
        reserved[bank_base + 150] = 1;
        reseal(&mut reserved);
        let error = parse(&reserved).expect_err("reserved nonzero");
        assert!(error.contains("reserved"), "{error}");

        // An offset that is only 8- but not 64-aligned must be rejected.
        let mut unaligned = built.bytes.clone();
        let bank = &unaligned[bank_base..bank_base + section.term_len as usize];
        let c_off = section.bank.c as usize;
        let count = section.term_count as usize;
        let c_bytes: Vec<u8> = bank[c_off..c_off + count * 8].to_vec();
        unaligned[bank_base + 200..bank_base + 200 + count * 8].copy_from_slice(&c_bytes);
        write_u64(&mut unaligned, bank_base + 48, 200);
        reseal(&mut unaligned);
        let error = parse(&unaligned).expect_err("8-aligned plane offset");
        assert!(error.contains("64-aligned"), "{error}");
    }
}
