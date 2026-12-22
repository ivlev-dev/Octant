//! Structural tests for the unified schema-6 revision-3 bank.
//!
//! Fixtures are byte-built so that every layout of the `bank_version = 3` bank
//! can be exercised: VSOP87-like linear per-term phases, planetary linear terms
//! with a shared body table and `u16` indices, interleaved `S`/`C` pair planes,
//! logical zero planes, and ELP82B multi-argument terms with coefficients,
//! calibration and period planes. Legacy schemas, format/bank revisions and
//! reserved bytes are rejected.

use octant_data::ids::{
    BankMode, SeriesKind, TermSchema, TimeUnit, arg_set, argument_id, calibration_kind,
    calibration_param_id, param_set,
};
use octant_data::{
    BANK_FLAG_HAS_CAL, BANK_FLAG_HAS_COEFS, BANK_FLAG_HAS_PERIOD, BANK_FLAG_INTERLEAVED_SC,
    BANK_FLAG_LINEAR, BANK_FLAG_MULTI_ARG, BANK_FLAG_PER_TERM_PHI, BANK_FLAG_SHARED_TABLE,
    BANK_FLAG_ZERO_A, BANK_FLAG_ZERO_B, BANK_FLAG_ZERO_C, BANK_FLAG_ZERO_CAL_B, BANK_FLAG_ZERO_S,
    CHUNK_SIZE, Container, DataError, F64Array, FORMAT_VERSION_V6, HEADER_FLAG_CHUNKED_SHA256,
    HEADER_LEN, MAX_ARGUMENTS, MAX_SHARED_ARGUMENTS, ROOT_DOMAIN, SCHEMA6_BANK_HEADER_LEN,
    SCHEMA6_BANK_VERSION, SECTION_LEN_V2, Section, TermView, Verify,
};

const VALIDITY: (f64, f64) = (2_400_000.0, 2_500_000.0);
const BANK_HEADER: usize = SCHEMA6_BANK_HEADER_LEN;
const BODY_MOON: u16 = 12;
const BODY_MERCURY: u16 = 1;

// ---------------------------------------------------------------------------
// Byte helpers
// ---------------------------------------------------------------------------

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

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    let mut raw = [0_u8; 8];
    raw.copy_from_slice(&bytes[offset..offset + 8]);
    u64::from_le_bytes(raw)
}

fn align64(value: usize) -> usize {
    (value + 63) & !63
}

fn chunk_digests(bytes: &[u8], chunk_table_offset: usize) -> Vec<[u8; 32]> {
    let mut digests = Vec::new();
    let mut start = HEADER_LEN;
    while start < chunk_table_offset {
        let end = (start + CHUNK_SIZE).min(chunk_table_offset);
        digests.push(octant_data::sha256(&bytes[start..end]));
        start = end;
    }
    digests
}

fn root_digest(hashed_len: u64, digests: &[[u8; 32]]) -> [u8; 32] {
    let mut data = Vec::new();
    data.extend_from_slice(ROOT_DOMAIN);
    data.extend_from_slice(&(CHUNK_SIZE as u64).to_le_bytes());
    data.extend_from_slice(&hashed_len.to_le_bytes());
    data.extend_from_slice(&(digests.len() as u64).to_le_bytes());
    for digest in digests {
        data.extend_from_slice(digest);
    }
    octant_data::sha256(&data)
}

fn seal_v5(bytes: &mut Vec<u8>, chunk_table_offset: usize) {
    let hashed_len = chunk_table_offset as u64 - HEADER_LEN as u64;
    let digests = chunk_digests(bytes, chunk_table_offset);
    let total_len = align64(chunk_table_offset + digests.len() * 32);
    bytes.resize(total_len, 0);
    for (index, digest) in digests.iter().enumerate() {
        let base = chunk_table_offset + index * 32;
        bytes[base..base + 32].copy_from_slice(digest);
    }
    let root = root_digest(hashed_len, &digests);
    bytes[56..88].copy_from_slice(&root);
    write_u64(bytes, 24, total_len as u64);
    write_u64(bytes, 120, chunk_table_offset as u64);
    let flags = u32::from_le_bytes(bytes[16..20].try_into().expect("flags"));
    write_u32(bytes, 16, flags | HEADER_FLAG_CHUNKED_SHA256);
}

fn recompute_v5_digests(bytes: &mut [u8]) {
    let chunk_table_offset = read_u64(bytes, 120) as usize;
    let digests = chunk_digests(bytes, chunk_table_offset);
    for (index, digest) in digests.iter().enumerate() {
        let base = chunk_table_offset + index * 32;
        bytes[base..base + 32].copy_from_slice(digest);
    }
    let root = root_digest(chunk_table_offset as u64 - HEADER_LEN as u64, &digests);
    bytes[56..88].copy_from_slice(&root);
}

fn arg_ids<const N: usize>(ids: [u8; N]) -> [u8; MAX_ARGUMENTS] {
    let mut out = [0_u8; MAX_ARGUMENTS];
    out[..N].copy_from_slice(&ids);
    out
}

fn cal_ids<const N: usize>(ids: [u8; N]) -> [u8; 8] {
    let mut out = [0_u8; 8];
    out[..N].copy_from_slice(&ids);
    out
}

// ---------------------------------------------------------------------------
// Bank builders
// ---------------------------------------------------------------------------

fn new_bank() -> Vec<u8> {
    vec![0_u8; BANK_HEADER]
}

/// Appends a 64-aligned plane and returns its bank-relative offset.
fn push_f64(out: &mut Vec<u8>, values: &[f64]) -> u64 {
    while out.len() % 64 != 0 {
        out.push(0);
    }
    let offset = out.len();
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
    offset as u64
}

fn push_u16(out: &mut Vec<u8>, values: &[u16]) -> u64 {
    while out.len() % 64 != 0 {
        out.push(0);
    }
    let offset = out.len();
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
    offset as u64
}

fn push_i16(out: &mut Vec<u8>, values: &[i16]) -> u64 {
    while out.len() % 64 != 0 {
        out.push(0);
    }
    let offset = out.len();
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
    offset as u64
}

/// Writes the revision-3 header fields shared by every layout.
fn finish_bank(mut out: Vec<u8>, count: usize, flags: u64) -> Vec<u8> {
    while out.len() % 64 != 0 {
        out.push(0);
    }
    let bank_len = out.len() as u64;
    out[..8].copy_from_slice(b"OCTBANK5");
    write_u64(&mut out, 8, flags);
    write_u64(&mut out, 16, count as u64);
    write_u64(&mut out, 136, bank_len);
    write_u16(&mut out, 144, SCHEMA6_BANK_VERSION);
    out
}

/// Linear bank with per-term `(phi0, phi1)` planes (VSOP87-like).
fn linear_per_term_bank(terms: &[(f64, f64, f64, f64)]) -> Vec<u8> {
    linear_per_term_bank_with_zero(terms, false, false)
}

/// Linear per-term bank with optional logical zero `S`/`C` planes.
fn linear_per_term_bank_with_zero(
    terms: &[(f64, f64, f64, f64)],
    zero_s: bool,
    zero_c: bool,
) -> Vec<u8> {
    let mut out = new_bank();
    let s = if zero_s {
        0
    } else {
        push_f64(&mut out, &terms.iter().map(|t| t.2).collect::<Vec<_>>())
    };
    let c = if zero_c {
        0
    } else {
        push_f64(&mut out, &terms.iter().map(|t| t.3).collect::<Vec<_>>())
    };
    let p0 = push_f64(&mut out, &terms.iter().map(|t| t.0).collect::<Vec<_>>());
    let p1 = push_f64(&mut out, &terms.iter().map(|t| t.1).collect::<Vec<_>>());
    write_u64(&mut out, 40, s);
    write_u64(&mut out, 48, c);
    write_u64(&mut out, 64, p0);
    write_u64(&mut out, 72, p1);
    let mut flags = BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI;
    if zero_s {
        flags |= BANK_FLAG_ZERO_S;
    }
    if zero_c {
        flags |= BANK_FLAG_ZERO_C;
    }
    finish_bank(out, terms.len(), flags)
}

/// Linear bank with a body-level `(phi0, phi1)` table (planetary-like).
///
/// `own_table` writes the table at `BANK_HEADER`; otherwise the builder patches
/// `args_off` to the owning bank of the same body.
fn linear_shared_bank(
    arguments: &[(f64, f64)],
    terms: &[(usize, f64, f64)],
    own_table: bool,
) -> Vec<u8> {
    let mut out = new_bank();
    if own_table {
        out.resize(BANK_HEADER + arguments.len() * 16, 0);
        for (slot, (phase0, phase1)) in arguments.iter().enumerate() {
            write_f64(&mut out, BANK_HEADER + slot * 8, *phase0);
            write_f64(
                &mut out,
                BANK_HEADER + arguments.len() * 8 + slot * 8,
                *phase1,
            );
        }
    }
    let s = push_f64(&mut out, &terms.iter().map(|t| t.1).collect::<Vec<_>>());
    let c = push_f64(&mut out, &terms.iter().map(|t| t.2).collect::<Vec<_>>());
    let idx = push_u16(
        &mut out,
        &terms.iter().map(|t| t.0 as u16).collect::<Vec<_>>(),
    );
    write_u64(&mut out, 32, arguments.len() as u64);
    write_u64(&mut out, 40, s);
    write_u64(&mut out, 48, c);
    write_u64(&mut out, 56, idx);
    finish_bank(out, terms.len(), BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE)
}

/// Linear shared bank with an interleaved `[S_i, C_i]` pair plane.
fn linear_shared_interleaved_bank(
    arguments: &[(f64, f64)],
    terms: &[(usize, f64, f64)],
    own_table: bool,
) -> Vec<u8> {
    let mut out = new_bank();
    if own_table {
        out.resize(BANK_HEADER + arguments.len() * 16, 0);
        for (slot, (phase0, phase1)) in arguments.iter().enumerate() {
            write_f64(&mut out, BANK_HEADER + slot * 8, *phase0);
            write_f64(
                &mut out,
                BANK_HEADER + arguments.len() * 8 + slot * 8,
                *phase1,
            );
        }
    }
    let mut pairs = Vec::with_capacity(terms.len() * 2);
    for (_, s, c) in terms {
        pairs.push(*s);
        pairs.push(*c);
    }
    let pair = push_f64(&mut out, &pairs);
    let idx = push_u16(
        &mut out,
        &terms.iter().map(|t| t.0 as u16).collect::<Vec<_>>(),
    );
    write_u64(&mut out, 32, arguments.len() as u64);
    write_u64(&mut out, 40, pair);
    write_u64(&mut out, 48, 0);
    write_u64(&mut out, 56, idx);
    finish_bank(
        out,
        terms.len(),
        BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE | BANK_FLAG_INTERLEAVED_SC,
    )
}

struct MultiArg {
    arg_count: usize,
    coef_count: usize,
    cal_count: usize,
    period: bool,
    amplitude: Vec<f64>,
    phase: Vec<f64>,
    multipliers: Vec<i16>,
    coefficients: Vec<f64>,
    calibration_bias: Vec<f64>,
    calibration_partials: Vec<f64>,
    periods: Vec<f64>,
}

fn multi_arg_bank(spec: &MultiArg, flags_extra: u64) -> Vec<u8> {
    multi_arg_bank_custom(spec, flags_extra, false, false, false)
}

fn multi_arg_bank_custom(
    spec: &MultiArg,
    flags_extra: u64,
    zero_a: bool,
    zero_b: bool,
    zero_cal_b: bool,
) -> Vec<u8> {
    let count = spec.amplitude.len();
    let mut out = new_bank();
    let a = if zero_a {
        0
    } else {
        push_f64(&mut out, &spec.amplitude)
    };
    let b = if zero_b {
        0
    } else {
        push_f64(&mut out, &spec.phase)
    };
    let m = if spec.arg_count == 0 {
        0
    } else {
        push_i16(&mut out, &spec.multipliers)
    };
    write_u64(&mut out, 80, a);
    write_u64(&mut out, 88, b);
    write_u64(&mut out, 96, m);

    let mut flags = BANK_FLAG_MULTI_ARG | flags_extra;
    if zero_a {
        flags |= BANK_FLAG_ZERO_A;
    }
    if zero_b {
        flags |= BANK_FLAG_ZERO_B;
    }
    if spec.coef_count > 0 {
        let coef = push_f64(&mut out, &spec.coefficients);
        write_u64(&mut out, 104, coef);
        flags |= BANK_FLAG_HAS_COEFS;
    }
    if spec.cal_count > 0 {
        let bias = if zero_cal_b {
            0
        } else {
            push_f64(&mut out, &spec.calibration_bias)
        };
        let partials = push_f64(&mut out, &spec.calibration_partials);
        write_u64(&mut out, 112, bias);
        write_u64(&mut out, 120, partials);
        flags |= BANK_FLAG_HAS_CAL;
        if zero_cal_b {
            flags |= BANK_FLAG_ZERO_CAL_B;
        }
    }
    if spec.period {
        let period = push_f64(&mut out, &spec.periods);
        write_u64(&mut out, 128, period);
        flags |= BANK_FLAG_HAS_PERIOD;
    }
    finish_bank(out, count, flags)
}

fn elp_multi_arg() -> MultiArg {
    let amplitude = vec![22_639.55, 7_693.0, -1.25];
    let phase = vec![0.0, std::f64::consts::PI, 0.5];
    let multipliers = vec![
        1, 2, 0, // D
        2, 0, 1, // l'
        0, 0, 0, // l
        0, 1, 1, // F
    ];
    let coefficients = vec![
        10.0, 20.0, 30.0, 11.0, 21.0, 31.0, 12.0, 22.0, 32.0, 13.0, 23.0, 33.0, 14.0, 24.0, 34.0,
        15.0, 25.0, 35.0,
    ];
    let calibration_bias = vec![0.0, 0.5, -0.5];
    let calibration_partials = vec![
        0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.3, 1.4, 1.5,
    ];
    let periods = vec![6_798.383, 3_399.191, 1_234.5];
    MultiArg {
        arg_count: 4,
        coef_count: 6,
        cal_count: 5,
        period: true,
        amplitude,
        phase,
        multipliers,
        coefficients,
        calibration_bias,
        calibration_partials,
        periods,
    }
}

// ---------------------------------------------------------------------------
// Container builder
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct SectionSpec {
    body_id: u16,
    frame: u8,
    coordinate_system: u8,
    units: u16,
    coordinate: u8,
    series_id: u32,
    alpha: u8,
    kind: u8,
    arg_set: u8,
    param_set: u8,
    arg_count: u8,
    arg_max_power: u8,
    arg_ids: [u8; MAX_ARGUMENTS],
    coef_count: u8,
    cal_kind: u8,
    cal_count: u8,
    cal_param_ids: [u8; 8],
    has_period: bool,
    time_unit: u8,
    bank_mode: u8,
    term_count: u64,
    payload: Vec<u8>,
}

impl SectionSpec {
    fn linear(
        body_id: u16,
        coordinate: u8,
        alpha: u8,
        time_unit: TimeUnit,
        per_term: bool,
    ) -> Self {
        Self {
            body_id,
            frame: 1,
            coordinate_system: 1,
            units: 1,
            coordinate,
            series_id: 0,
            alpha,
            kind: SeriesKind::Sine.id(),
            arg_set: arg_set::CUSTOM,
            param_set: param_set::THEORY,
            arg_count: 0,
            arg_max_power: 1,
            arg_ids: [0; MAX_ARGUMENTS],
            coef_count: 0,
            cal_kind: 0,
            cal_count: 0,
            cal_param_ids: [0; 8],
            has_period: false,
            time_unit: time_unit.id(),
            bank_mode: if per_term {
                BankMode::LinearPerTerm.id()
            } else {
                BankMode::LinearShared.id()
            },
            term_count: 0,
            payload: Vec::new(),
        }
    }

    fn multi_arg(body_id: u16, coordinate: u8, series_id: u32) -> Self {
        Self {
            body_id,
            frame: 4,
            coordinate_system: 2,
            units: 4,
            coordinate,
            series_id,
            alpha: 0,
            kind: SeriesKind::Sine.id(),
            arg_set: arg_set::ELP2000_82B,
            param_set: param_set::ELP82B_DE200,
            arg_count: 4,
            arg_max_power: 4,
            arg_ids: arg_ids([
                argument_id::D,
                argument_id::LP,
                argument_id::L,
                argument_id::F,
            ]),
            coef_count: 6,
            cal_kind: calibration_kind::ELP82B_MAIN,
            cal_count: 5,
            cal_param_ids: cal_ids([
                calibration_param_id::DELNU,
                calibration_param_id::DELNP,
                calibration_param_id::DELG,
                calibration_param_id::DELE,
                calibration_param_id::DELEP,
            ]),
            has_period: true,
            time_unit: TimeUnit::Century.id(),
            bank_mode: BankMode::MultiArg.id(),
            term_count: 0,
            payload: Vec::new(),
        }
    }

    fn with_payload(mut self, payload: Vec<u8>) -> Self {
        self.term_count = read_u64(&payload, 16);
        self.payload = payload;
        self
    }
}

fn build(sections: &[SectionSpec]) -> Vec<u8> {
    let mut sorted = sections.to_vec();
    sorted.sort_by_key(|s| {
        (
            s.body_id,
            0_i32,
            0_i32,
            0_u8,
            s.frame as i32,
            s.coordinate,
            s.series_id,
            s.alpha,
        )
    });

    let table_len = SECTION_LEN_V2 * sorted.len();
    let mut cursor = HEADER_LEN + table_len;
    let mut offsets = Vec::with_capacity(sorted.len());
    for section in &sorted {
        cursor = align64(cursor);
        offsets.push(cursor);
        cursor += section.payload.len();
    }
    let total_len = align64(cursor);
    let mut bytes = vec![0_u8; total_len];

    bytes[..8].copy_from_slice(&octant_data::MAGIC);
    write_u16(&mut bytes, 8, FORMAT_VERSION_V6);
    write_u16(&mut bytes, 10, HEADER_LEN as u16);
    write_u32(&mut bytes, 12, octant_data::ENDIANNESS_MARKER);
    write_u32(&mut bytes, 16, HEADER_FLAG_CHUNKED_SHA256);
    write_u16(&mut bytes, 20, 3);
    write_u64(&mut bytes, 24, total_len as u64);
    write_u64(&mut bytes, 32, HEADER_LEN as u64);
    write_u64(&mut bytes, 40, table_len as u64);
    write_u32(&mut bytes, 48, sorted.len() as u32);

    for (index, section) in sorted.iter().enumerate() {
        let base = HEADER_LEN + index * SECTION_LEN_V2;
        write_u16(&mut bytes, base, section.body_id);
        bytes[base + 2] = 0;
        bytes[base + 3] = section.coordinate_system;
        write_u16(&mut bytes, base + 4, section.units);
        bytes[base + 6] = 1;
        bytes[base + 7] = section.kind;
        write_u16(&mut bytes, base + 8, TermSchema::UniversalV6.id());
        bytes[base + 10] = octant_data::ids::BankKind::Analytical.id();
        bytes[base + 11] = section.coordinate;
        bytes[base + 12..base + 16].copy_from_slice(&(section.frame as i32).to_le_bytes());
        write_f64(&mut bytes, base + 16, VALIDITY.0);
        write_f64(&mut bytes, base + 24, VALIDITY.1);
        write_u64(&mut bytes, base + 32, offsets[index] as u64);
        write_u64(&mut bytes, base + 40, section.payload.len() as u64);
        write_u64(&mut bytes, base + 48, section.term_count);
        write_u32(&mut bytes, base + 64, section.series_id);
        write_u16(&mut bytes, base + 68, u16::from(section.bank_mode));
        bytes[base + 70] = section.alpha;
        bytes[base + 71] = section.time_unit;
        bytes[base + 80] = section.arg_count;
        bytes[base + 81] = section.coef_count;
        bytes[base + 82] = section.arg_set;
        bytes[base + 83] = section.param_set;
        bytes[base + 84..base + 101].copy_from_slice(&section.arg_ids);
        bytes[base + 101] = section.arg_max_power;
        bytes[base + 102] = section.cal_kind;
        bytes[base + 103] = section.cal_count;
        bytes[base + 104] = u8::from(section.has_period);
        bytes[base + 105..base + 113].copy_from_slice(&section.cal_param_ids);

        bytes[offsets[index]..offsets[index] + section.payload.len()]
            .copy_from_slice(&section.payload);
    }

    // Point every shared-table bank of one body at the first one, which owns
    // the table at `bank + 192`.
    let mut owners: Vec<(u16, u64)> = Vec::new();
    for (index, section) in sorted.iter().enumerate() {
        if read_u64(&section.payload, 8) & BANK_FLAG_SHARED_TABLE == 0 {
            continue;
        }
        let owner = match owners.iter().find(|(body, _)| *body == section.body_id) {
            Some(&(_, offset)) => offset,
            None => {
                let offset = (offsets[index] + BANK_HEADER) as u64;
                owners.push((section.body_id, offset));
                offset
            }
        };
        write_u64(&mut bytes, offsets[index] + 24, owner);
    }

    seal_v5(&mut bytes, total_len);
    bytes
}

fn parse(bytes: &[u8]) -> Container<'_> {
    Container::parse(bytes, Verify::Payload).expect("valid revision-3 container")
}

fn repatch_digest(bytes: &mut [u8]) {
    recompute_v5_digests(bytes);
}

fn linear_view(section: Section<'_>) -> octant_data::LinearView<'_> {
    let TermView::Schema6(bank) = section.terms_view().expect("schema-6 view") else {
        panic!("expected a schema-6 term view");
    };
    assert_eq!(bank.revision(), SCHEMA6_BANK_VERSION);
    match bank.view() {
        octant_data::Schema6View::Linear(view) => view,
        octant_data::Schema6View::MultiArg(_) => panic!("expected a linear view"),
        _ => panic!("unexpected schema-6 bank layout"),
    }
}

fn multi_arg_view(section: Section<'_>) -> octant_data::MultiArgView<'_> {
    let TermView::Schema6(bank) = section.terms_view().expect("schema-6 view") else {
        panic!("expected a schema-6 term view");
    };
    assert_eq!(bank.revision(), SCHEMA6_BANK_VERSION);
    assert!(bank.is_multi_arg());
    match bank.view() {
        octant_data::Schema6View::MultiArg(view) => view,
        octant_data::Schema6View::Linear(_) => panic!("expected a multi-argument view"),
        _ => panic!("unexpected schema-6 bank layout"),
    }
}

// ---------------------------------------------------------------------------
// Linear per-term (VSOP87-like)
// ---------------------------------------------------------------------------

const VSOP_TERMS: [(f64, f64, f64, f64); 3] = [
    // (phi0, phi1, S, C)
    (-1.5, 0.5, 0.0, -1.0),
    (0.25, -0.125, 0.0, 0.5),
    (2.0, 1.0, 0.0, 0.25),
];

#[test]
fn parses_vsop87_like_per_term_bank() {
    let mut section = SectionSpec::linear(BODY_MERCURY, 1, 2, TimeUnit::Millennium, true)
        .with_payload(linear_per_term_bank(&VSOP_TERMS));
    section.arg_count = 2;
    section.arg_ids = arg_ids([argument_id::MERCURY, argument_id::MU]);
    let bytes = build(&[section]);
    let container = parse(&bytes);
    let parsed = container.section(0).expect("section");

    assert_eq!(parsed.term_schema, TermSchema::UniversalV6.id());
    assert_eq!(
        parsed.bank_kind,
        octant_data::ids::BankKind::Analytical.id()
    );
    assert_eq!(parsed.time_unit(), Some(TimeUnit::Millennium));
    assert_eq!(parsed.time_unit_id(), 1);
    assert_eq!(parsed.bank_mode(), Some(BankMode::LinearPerTerm));
    assert_eq!(parsed.bank_mode_id(), 2);
    assert!(parsed.shared_args.is_empty());

    let view = linear_view(parsed);
    assert_eq!(view.len(), 3);
    assert!(view.has_per_term_phases());
    assert!(!view.has_shared_table());
    assert_eq!(view.argument_count(), 0);
    assert_eq!(view.table_offset(), 0);
    assert!(view.index_plane().is_none());
    assert_eq!(view.sine(0), Some(0.0));
    assert_eq!(view.cosine(0), Some(-1.0));
    assert_eq!(view.phase0(0), Some(-1.5));
    assert_eq!(view.phase1(0), Some(0.5));
    assert_eq!(view.argument(1), Some((0.25, -0.125)));
    assert_eq!(view.phase0(3), None);

    let term = view.term(2).expect("term");
    assert_eq!(
        (term.s, term.c, term.phase0, term.phase1),
        (0.0, 0.25, 2.0, 1.0)
    );
    let collected: Vec<_> = view.iter().collect();
    assert_eq!(collected.len(), 3);
    assert_eq!(collected[1].c, 0.5);
    assert_eq!(view.iter().len(), 3);

    assert_eq!(view.phase0_plane().len(), 3);
    assert_eq!(view.sine_plane().get(1), Some(0.0));
    assert_eq!(view.cosine_plane().get(2), Some(0.25));

    // Zero-copy: every plane is a subslice of the container bytes.
    let start = bytes.as_ptr() as usize;
    let end = start + bytes.len();
    let plane = view.cosine_plane().as_bytes();
    assert!((start..end).contains(&(plane.as_ptr() as usize)));
    assert!(F64Array::new(plane).len() >= 3);
}

#[test]
fn per_term_and_shared_views_resolve_the_same_phases() {
    let per_term = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
        .with_payload(linear_per_term_bank(&VSOP_TERMS));
    let arguments = [(-1.5, 0.5), (0.25, -0.125), (2.0, 1.0)];
    let shared = SectionSpec::linear(BODY_MERCURY, 2, 0, TimeUnit::Millennium, false).with_payload(
        linear_shared_bank(
            &arguments,
            &[(0, 0.0, -1.0), (1, 0.0, 0.5), (2, 0.0, 0.25)],
            true,
        ),
    );
    let bytes = build(&[shared, per_term]);
    let container = parse(&bytes);
    let per_term = linear_view(container.section(0).expect("section"));
    let shared = linear_view(container.section(1).expect("section"));
    for index in 0..3 {
        assert_eq!(per_term.argument(index), shared.argument(index));
    }
}

// ---------------------------------------------------------------------------
// Linear shared (planetary-like)
// ---------------------------------------------------------------------------

#[test]
fn parses_planetary_shared_bank() {
    let arguments = [(0.0, 0.0), (0.5, 2.0)];
    let sections = [
        SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false).with_payload(
            linear_shared_bank(&arguments, &[(0, 1.5, -0.25), (1, -2.0, 3.0)], true),
        ),
        SectionSpec::linear(BODY_MERCURY, 2, 0, TimeUnit::Millennium, false).with_payload(
            linear_shared_bank(&arguments, &[(1, 0.5, 0.75), (0, -1.0, 4.0)], false),
        ),
    ];
    let bytes = build(&sections);
    let container = parse(&bytes);
    let first = container.section(0).expect("section");
    let second = container.section(1).expect("section");

    assert_eq!(first.shared_args.len(), arguments.len() * 16);
    assert_eq!(second.shared_args, first.shared_args);

    let view = linear_view(first);
    assert!(view.has_shared_table());
    assert!(!view.has_per_term_phases());
    assert_eq!(view.argument_count(), 2);
    assert_eq!(view.shared_argument(1), Some((0.5, 2.0)));
    assert_eq!(view.shared_argument(2), None);
    assert_eq!(view.argument_index(0), Some(0));
    assert_eq!(view.argument_index(1), Some(1));
    assert_eq!(view.argument(1), Some((0.5, 2.0)));
    assert_eq!(view.phase0(1), Some(0.5));
    assert_eq!(view.phase1(1), Some(2.0));
    assert_eq!(view.table_offset(), first.term_offset + BANK_HEADER as u64);
    assert_eq!(view.phase0_plane().len(), 2);
    assert_eq!(view.phase1_plane().get(1), Some(2.0));
    assert_eq!(view.index_plane().expect("index").get(1), Some(1));
    assert_eq!(view.index_plane().expect("index").len(), 2);
    assert_eq!(view.argument_index(0), Some(0));
    assert_eq!(view.argument_index(2), None);

    let other = linear_view(second);
    assert_eq!(other.table_offset(), view.table_offset());
    assert_eq!(other.argument_index(0), Some(1));
    assert_eq!(other.argument(0), Some((0.5, 2.0)));
    assert_eq!(other.cosine(0), Some(0.75));
}

#[test]
fn shared_and_per_term_banks_may_coexist_in_one_body() {
    let arguments = [(1.0, 2.0)];
    let sections = [
        SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false)
            .with_payload(linear_shared_bank(&arguments, &[(0, 1.0, 2.0)], true)),
        SectionSpec::linear(BODY_MERCURY, 2, 0, TimeUnit::Millennium, true)
            .with_payload(linear_per_term_bank(&[(3.0, 4.0, 5.0, 6.0)])),
    ];
    let bytes = build(&sections);
    let container = parse(&bytes);
    assert_eq!(container.section_count(), 2);
    assert!(linear_view(container.section(0).expect("section")).has_shared_table());
    assert!(linear_view(container.section(1).expect("section")).has_per_term_phases());
}

// ---------------------------------------------------------------------------
// Multi-argument (ELP82B-like)
// ---------------------------------------------------------------------------

#[test]
fn parses_elp_multi_arg_bank() {
    let spec = elp_multi_arg();
    let mut section =
        SectionSpec::multi_arg(BODY_MOON, 1, 7).with_payload(multi_arg_bank(&spec, 0));
    section.alpha = 2;
    let bytes = build(&[section]);
    let container = parse(&bytes);
    let parsed = container.section(0).expect("section");

    assert_eq!(parsed.time_unit(), Some(TimeUnit::Century));
    assert_eq!(parsed.bank_mode(), Some(BankMode::MultiArg));
    assert_eq!(parsed.series_id, 7);
    assert_eq!(parsed.term_count, 3);
    assert!(parsed.shared_args.is_empty());

    let view = multi_arg_view(parsed);
    assert_eq!(view.len(), 3);
    assert_eq!(view.arg_count(), 4);
    assert_eq!(view.coefficient_count(), 6);
    assert_eq!(view.calibration_count(), 5);
    assert!(view.has_period());
    assert_eq!(view.amplitude(0), Some(22_639.55));
    assert_eq!(view.phase(1), Some(std::f64::consts::PI));
    assert_eq!(view.multiplier(0, 0), Some(1));
    assert_eq!(view.multiplier(1, 0), Some(2));
    assert_eq!(view.multiplier(2, 1), Some(1));
    assert_eq!(view.multiplier(0, 4), None);
    assert_eq!(view.coefficient(0, 0), Some(10.0));
    assert_eq!(view.coefficient(2, 5), Some(35.0));
    assert_eq!(view.coefficient(0, 6), None);
    assert_eq!(view.calibration_bias(1), Some(0.5));
    assert_eq!(view.calibration_partial(1, 3), Some(1.1));
    assert_eq!(view.calibration_partial(1, 5), None);
    assert_eq!(view.period(2), Some(1_234.5));

    let term = view.term(1).expect("term");
    assert_eq!(term.amplitude, 7_693.0);
    assert_eq!(term.multipliers(), &[2, 0, 0, 1]);
    let collected: Vec<_> = view.iter().collect();
    assert_eq!(collected.len(), 3);
    assert_eq!(collected[2].phase, 0.5);
    assert_eq!(view.iter().len(), 3);

    assert_eq!(view.amplitude_plane().len(), 3);
    assert_eq!(view.multiplier_plane().len(), 12);
    assert_eq!(view.coefficient_plane().expect("coefs").len(), 18);
    assert_eq!(view.calibration_bias_plane().expect("cal.b").len(), 3);
    assert_eq!(
        view.calibration_partial_plane().expect("partials").len(),
        15
    );
    assert_eq!(view.period_plane().expect("periods").len(), 3);
}

#[test]
fn accepts_multi_arg_cosine_kind() {
    let mut section =
        SectionSpec::multi_arg(BODY_MOON, 1, 1).with_payload(multi_arg_bank(&elp_multi_arg(), 0));
    section.kind = SeriesKind::MultiArgCosine.id();
    let bytes = build(&[section]);
    let container = parse(&bytes);
    let parsed = container.section(0).expect("section");
    assert_eq!(parsed.kind, SeriesKind::MultiArgCosine.id());
    assert_eq!(multi_arg_view(parsed).len(), 3);
}

#[test]
fn multi_arg_without_optional_planes() {
    let spec = MultiArg {
        arg_count: 2,
        coef_count: 0,
        cal_count: 0,
        period: false,
        amplitude: vec![1.0, 2.0],
        phase: vec![0.0, 0.5],
        multipliers: vec![1, -1, 0, 2],
        coefficients: Vec::new(),
        calibration_bias: Vec::new(),
        calibration_partials: Vec::new(),
        periods: Vec::new(),
    };
    let mut section =
        SectionSpec::multi_arg(BODY_MOON, 1, 1).with_payload(multi_arg_bank(&spec, 0));
    section.arg_count = 2;
    section.arg_ids = arg_ids([argument_id::D, argument_id::F]);
    section.coef_count = 0;
    section.cal_kind = 0;
    section.cal_count = 0;
    section.has_period = false;
    let bytes = build(&[section]);
    let container = parse(&bytes);
    let view = multi_arg_view(container.section(0).expect("section"));
    assert_eq!(view.coefficient_plane(), None);
    assert_eq!(view.calibration_bias_plane(), None);
    assert_eq!(view.period_plane(), None);
    assert_eq!(view.multiplier(1, 1), Some(2));
    assert_eq!(view.period(0), None);
}

// ---------------------------------------------------------------------------
// Section metadata
// ---------------------------------------------------------------------------

#[test]
fn revision_three_requires_time_unit_and_bank_mode() {
    for (time_unit, bank_mode, expected) in [
        (0_u8, 1_u8, DataError::BadTimeUnit { found: 0 }),
        (1, 0, DataError::BadBankMode { found: 0 }),
        (9, 1, DataError::BadTimeUnit { found: 9 }),
        (1, 9, DataError::BadBankMode { found: 9 }),
    ] {
        let mut section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
            .with_payload(linear_per_term_bank(&VSOP_TERMS));
        section.time_unit = time_unit;
        section.bank_mode = bank_mode;
        let bytes = build(&[section]);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            expected
        );
    }
}

#[test]
fn revision_three_tail_stays_reserved() {
    let mut bytes = build(&[
        SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
            .with_payload(linear_per_term_bank(&VSOP_TERMS)),
    ]);
    bytes[HEADER_LEN + 120] = 1;
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn revision_three_reserved_fields_stay_zero() {
    let base = build(&[
        SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
            .with_payload(linear_per_term_bank(&VSOP_TERMS)),
    ]);
    for offset in [
        76_usize, 77, 78, 79, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126,
        127,
    ] {
        let mut bytes = base.clone();
        bytes[HEADER_LEN + offset] = 1;
        repatch_digest(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::CorruptSection,
            "reserved section byte at offset {offset} must be rejected"
        );
    }
}

// ---------------------------------------------------------------------------
// Corrupt banks
// ---------------------------------------------------------------------------

fn patch_bank(bytes: &mut [u8], offset: usize, value: u64) {
    let term_offset = parse(bytes).section(0).expect("section").term_offset as usize;
    write_u64(bytes, term_offset + offset, value);
    repatch_digest(bytes);
}

#[test]
fn rejects_old_and_unknown_bank_versions() {
    for version in [1_u16, 2, 3, 4, 99] {
        let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
            .with_payload(linear_per_term_bank(&VSOP_TERMS));
        let mut bytes = build(&[section]);
        let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
        write_u16(&mut bytes, term_offset + 144, version);
        repatch_digest(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::UnsupportedBankVersion { found: version }
        );
    }
}

#[test]
fn rejects_unknown_flag_bits() {
    for bit in [13_u32, 32, 63] {
        let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
            .with_payload(linear_per_term_bank(&VSOP_TERMS));
        let mut bytes = build(&[section]);
        patch_bank(
            &mut bytes,
            8,
            (BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI) | (1_u64 << bit),
        );
        assert!(
            matches!(
                Container::parse(&bytes, Verify::Payload),
                Err(DataError::BadBankFlags { .. })
            ),
            "bit {bit} must be rejected as unknown"
        );
    }
}

#[test]
fn rejects_conflicting_mode_flags() {
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
        .with_payload(linear_per_term_bank(&VSOP_TERMS));
    let mut bytes = build(&[section]);
    patch_bank(
        &mut bytes,
        8,
        BANK_FLAG_LINEAR | BANK_FLAG_MULTI_ARG | BANK_FLAG_PER_TERM_PHI,
    );
    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::BadBankFlags { .. })
    ));
}

#[test]
fn rejects_shared_and_per_term_together() {
    let arguments = [(0.0, 0.0)];
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false)
        .with_payload(linear_shared_bank(&arguments, &[(0, 1.0, 2.0)], true));
    let mut bytes = build(&[section]);
    patch_bank(
        &mut bytes,
        8,
        BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE | BANK_FLAG_PER_TERM_PHI,
    );
    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::BadBankFlags { .. })
    ));
}

#[test]
fn rejects_bank_mode_that_contradicts_flags() {
    let mut section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false)
        .with_payload(linear_shared_bank(&[(0.0, 0.0)], &[(0, 1.0, 2.0)], true));
    section.bank_mode = BankMode::LinearPerTerm.id();
    let bytes = build(&[section]);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::BadBankMode { found: 2 }
    );
}

#[test]
fn rejects_non_finite_per_term_phase() {
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
        .with_payload(linear_per_term_bank(&[(f64::NAN, 0.0, 0.0, 1.0)]));
    let bytes = build(&[section]);
    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::NonFiniteTerm { .. })
    ));
}

#[test]
fn rejects_non_finite_shared_argument() {
    let section =
        SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false).with_payload(
            linear_shared_bank(&[(f64::INFINITY, 0.0)], &[(0, 1.0, 2.0)], true),
        );
    let bytes = build(&[section]);
    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::NonFiniteTerm { .. })
    ));
}

#[test]
fn rejects_non_finite_multi_arg_amplitude() {
    let mut spec = elp_multi_arg();
    spec.amplitude[1] = f64::NAN;
    let section = SectionSpec::multi_arg(BODY_MOON, 1, 1).with_payload(multi_arg_bank(&spec, 0));
    let bytes = build(&[section]);
    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::NonFiniteTerm { .. })
    ));
}

#[test]
fn rejects_out_of_range_shared_index() {
    let arguments = [(0.0, 0.0), (1.0, 2.0)];
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false)
        .with_payload(linear_shared_bank(&arguments, &[(9, 1.0, 2.0)], true));
    let bytes = build(&[section]);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn rejects_unaligned_and_overlapping_planes() {
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
        .with_payload(linear_per_term_bank(&VSOP_TERMS));
    let source = build(&[section]);

    let mut bytes = source.clone();
    let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
    let s_off = read_u64(&bytes, term_offset + 40);
    write_u64(&mut bytes, term_offset + 40, s_off + 4);
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );

    let mut bytes = source;
    let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
    let s_off = read_u64(&bytes, term_offset + 40);
    write_u64(&mut bytes, term_offset + 48, s_off);
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn rejects_plane_outside_the_bank() {
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
        .with_payload(linear_per_term_bank(&VSOP_TERMS));
    let mut bytes = build(&[section]);
    let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
    let term_len = read_u64(&bytes, HEADER_LEN + 40);
    write_u64(&mut bytes, term_offset + 40, term_len - 4);
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn rejects_non_zero_bank_trailing_padding() {
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
        .with_payload(linear_per_term_bank(&VSOP_TERMS));
    let mut bytes = build(&[section]);
    let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
    let term_len = read_u64(&bytes, HEADER_LEN + 40) as usize;
    let padding_start = term_offset + term_len - 1;
    assert_eq!(bytes[padding_start], 0, "fixture needs trailing padding");
    bytes[padding_start] = 1;
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn rejects_shared_table_outside_the_owner_bank() {
    let arguments = [(0.0, 0.0)];
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false)
        .with_payload(linear_shared_bank(&arguments, &[(0, 1.0, 2.0)], true));
    let mut bytes = build(&[section]);
    let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
    write_u64(&mut bytes, term_offset + 24, (term_offset + 64) as u64);
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn rejects_shared_table_overlapping_s_c_or_index_planes() {
    let arguments = [(0.0, 0.0)];
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false)
        .with_payload(linear_shared_bank(&arguments, &[(0, 1.0, 2.0)], true));
    let source = build(&[section]);
    let term_offset = parse(&source).section(0).expect("section").term_offset as usize;

    // The table starts at `bank + 192`; point every plane at that same
    // relative offset. The table bytes are zero, so each aliased plane would
    // decode to finite values (and index 0) without the overlap check.
    for plane_offset in [40_usize, 48, 56] {
        let mut bytes = source.clone();
        write_u64(&mut bytes, term_offset + plane_offset, BANK_HEADER as u64);
        repatch_digest(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::CorruptSection,
            "plane at header offset {plane_offset} must not overlap the table"
        );
    }
}

#[test]
fn rejects_a_different_table_per_section() {
    let arguments = [(0.0, 0.0), (1.0, 2.0)];
    let sections = [
        SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false)
            .with_payload(linear_shared_bank(&arguments, &[(0, 1.0, 2.0)], true)),
        SectionSpec::linear(BODY_MERCURY, 2, 0, TimeUnit::Millennium, false)
            .with_payload(linear_shared_bank(&arguments, &[(1, 3.0, 4.0)], false)),
    ];
    let mut bytes = build(&sections);
    let second_offset = parse(&bytes).section(1).expect("section").term_offset as usize;
    let stored = read_u64(&bytes, second_offset + 24);
    write_u64(&mut bytes, second_offset + 24, stored + 8);
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn rejects_shared_flag_without_table() {
    let arguments = [(0.0, 0.0)];
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false)
        .with_payload(linear_shared_bank(&arguments, &[(0, 1.0, 2.0)], true));
    let mut bytes = build(&[section]);
    let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
    write_u64(&mut bytes, term_offset + 32, 0);
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn rejects_multi_arg_without_arguments() {
    let spec = MultiArg {
        arg_count: 0,
        coef_count: 0,
        cal_count: 0,
        period: false,
        amplitude: vec![1.0],
        phase: vec![0.0],
        multipliers: Vec::new(),
        coefficients: Vec::new(),
        calibration_bias: Vec::new(),
        calibration_partials: Vec::new(),
        periods: Vec::new(),
    };
    let mut section =
        SectionSpec::multi_arg(BODY_MOON, 1, 1).with_payload(multi_arg_bank(&spec, 0));
    section.arg_count = 0;
    section.arg_max_power = 0;
    section.arg_ids = [0; MAX_ARGUMENTS];
    section.coef_count = 0;
    section.cal_kind = 0;
    section.cal_count = 0;
    section.has_period = false;
    let bytes = build(&[section]);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::BadArgumentCount { found: 0 }
    );
}

#[test]
fn rejects_duplicate_argument_ids() {
    let mut section =
        SectionSpec::multi_arg(BODY_MOON, 1, 1).with_payload(multi_arg_bank(&elp_multi_arg(), 0));
    section.arg_ids = arg_ids([
        argument_id::D,
        argument_id::D,
        argument_id::L,
        argument_id::F,
    ]);
    let bytes = build(&[section]);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::DuplicateArgument { id: argument_id::D }
    );
}

#[test]
fn rejects_missing_period_plane() {
    let mut spec = elp_multi_arg();
    spec.period = true;
    let section = SectionSpec::multi_arg(BODY_MOON, 1, 1).with_payload(multi_arg_bank(&spec, 0));
    let mut bytes = build(&[section]);
    let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
    write_u64(&mut bytes, term_offset + 128, 0);
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );
}

// ---------------------------------------------------------------------------
// Robustness
// ---------------------------------------------------------------------------

/// Copies `bytes` into a buffer whose start is deliberately not 8-byte aligned,
/// forcing the scalar iterator fallback in every plane check.
fn unaligned_copy(bytes: &[u8]) -> (Vec<u8>, usize) {
    let mut storage = vec![0_u8; bytes.len() + 8];
    let base = storage.as_ptr() as usize;
    let offset = (1 + 8 - base % 8) % 8;
    storage[offset..offset + bytes.len()].copy_from_slice(bytes);
    (storage, offset)
}

#[test]
fn unaligned_fallback_agrees_on_non_finite_planes() {
    let linear = |terms: &[(f64, f64, f64, f64)]| {
        build(&[
            SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
                .with_payload(linear_per_term_bank(terms)),
        ])
    };
    let shared = |arguments: &[(f64, f64)]| {
        build(&[
            SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false)
                .with_payload(linear_shared_bank(arguments, &[(0, 1.0, 2.0)], true)),
        ])
    };
    let multi_arg = |mutate: &dyn Fn(&mut MultiArg)| {
        let mut spec = elp_multi_arg();
        mutate(&mut spec);
        build(&[SectionSpec::multi_arg(BODY_MOON, 1, 1).with_payload(multi_arg_bank(&spec, 0))])
    };

    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("per-term phase NaN", linear(&[(f64::NAN, 0.0, 0.0, 1.0)])),
        (
            "per-term sine +inf",
            linear(&[(0.0, 1.0, f64::INFINITY, 1.0)]),
        ),
        (
            "per-term cosine -inf",
            linear(&[(0.0, 1.0, 0.0, f64::NEG_INFINITY)]),
        ),
        ("shared argument NaN", shared(&[(f64::NAN, 0.0)])),
        ("shared argument +inf rate", shared(&[(0.0, f64::INFINITY)])),
        (
            "multi-arg amplitude NaN",
            multi_arg(&|spec| spec.amplitude[1] = f64::NAN),
        ),
        (
            "multi-arg phase +inf",
            multi_arg(&|spec| spec.phase[0] = f64::INFINITY),
        ),
        (
            "multi-arg coefficient NaN",
            multi_arg(&|spec| spec.coefficients[2] = f64::NAN),
        ),
        (
            "multi-arg calibration bias -inf",
            multi_arg(&|spec| spec.calibration_bias[1] = f64::NEG_INFINITY),
        ),
        (
            "multi-arg calibration partial NaN",
            multi_arg(&|spec| spec.calibration_partials[3] = f64::NAN),
        ),
        (
            "multi-arg period +inf",
            multi_arg(&|spec| spec.periods[2] = f64::INFINITY),
        ),
    ];

    for (name, bytes) in cases {
        let aligned = Container::parse(&bytes, Verify::Payload).unwrap_err();
        assert!(
            matches!(aligned, DataError::NonFiniteTerm { .. }),
            "{name}: unexpected aligned error {aligned:?}"
        );
        let (storage, offset) = unaligned_copy(&bytes);
        assert_ne!((storage.as_ptr() as usize + offset) % 8, 0);
        let unaligned =
            Container::parse(&storage[offset..offset + bytes.len()], Verify::Payload).unwrap_err();
        assert_eq!(aligned, unaligned, "{name}: fallback error differs");
    }
}

#[test]
fn unaligned_fallback_agrees_on_out_of_range_indices() {
    let arguments = [(0.0, 0.0), (1.0, 2.0)];
    let bytes = build(&[
        SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false)
            .with_payload(linear_shared_bank(&arguments, &[(9, 1.0, 2.0)], true)),
    ]);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );

    let (storage, offset) = unaligned_copy(&bytes);
    assert_ne!((storage.as_ptr() as usize + offset) % 8, 0);
    assert_eq!(
        Container::parse(&storage[offset..offset + bytes.len()], Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );

    // The same valid container parses identically when unaligned.
    let arguments = [(0.5, 0.25), (-0.5, 0.75)];
    let valid = build(&[
        SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false)
            .with_payload(linear_shared_bank(&arguments, &[(1, 1.0, 2.0)], true)),
    ]);
    let (storage, offset) = unaligned_copy(&valid);
    assert_eq!(
        parse(&storage[offset..offset + valid.len()])
            .section(0)
            .expect("section")
            .term_count,
        1
    );
}

#[cfg(target_endian = "big")]
#[test]
fn big_endian_hosts_parse_through_the_scalar_fallback() {
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
        .with_payload(linear_per_term_bank(&VSOP_TERMS));
    let bytes = build(&[section]);
    let container = Container::parse(&bytes, Verify::Payload).expect("valid container");
    if let TermView::Schema6(bank) = container
        .section(0)
        .expect("section")
        .terms_view()
        .expect("view")
    {
        let octant_data::Schema6View::Linear(view) = bank.view() else {
            panic!("expected linear view");
        };
        assert!(view.sine_plane().as_slice().is_none());
        assert!(view.cosine_plane().as_slice().is_none());
    }

    let non_finite = build(&[
        SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
            .with_payload(linear_per_term_bank(&[(f64::NAN, 0.0, 0.0, 1.0)])),
    ]);
    assert!(matches!(
        Container::parse(&non_finite, Verify::Payload),
        Err(DataError::NonFiniteTerm { .. })
    ));
}

#[test]
fn prefixes_never_panic() {
    let sections = [
        SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
            .with_payload(linear_per_term_bank(&VSOP_TERMS)),
        SectionSpec::linear(BODY_MERCURY, 2, 0, TimeUnit::Millennium, false)
            .with_payload(linear_shared_bank(&[(0.0, 0.0)], &[(0, 1.0, 2.0)], true)),
        SectionSpec::multi_arg(BODY_MOON, 1, 1).with_payload(multi_arg_bank(&elp_multi_arg(), 0)),
    ];
    let bytes = build(&sections);
    for end in 0..=bytes.len() {
        let _ = Container::parse(&bytes[..end], Verify::Payload);
    }
}

// ---------------------------------------------------------------------------
// Revision 3: zero planes
// ---------------------------------------------------------------------------

#[test]
fn per_term_zero_planes_are_logical_zeros() {
    let terms = [(-1.5, 0.5, 7.0, 8.0), (0.25, -0.125, -3.0, 4.0)];
    for (zero_s, zero_c) in [(true, false), (false, true), (true, true)] {
        let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
            .with_payload(linear_per_term_bank_with_zero(&terms, zero_s, zero_c));
        let bytes = build(&[section]);
        let container = parse(&bytes);
        let view = linear_view(container.section(0).expect("section"));

        assert_eq!(view.len(), 2);
        assert_eq!(view.has_sine_plane(), !zero_s);
        assert_eq!(view.has_cosine_plane(), !zero_c);
        assert!(!view.is_interleaved_sc());
        assert!(view.pair_plane().is_none());

        let sine = view.sine_plane();
        let cosine = view.cosine_plane();
        assert_eq!(sine.is_zero(), zero_s);
        assert_eq!(cosine.is_zero(), zero_c);
        assert_eq!(sine.len(), 2);
        assert_eq!(cosine.len(), 2);
        if zero_s {
            assert!(sine.as_bytes().is_empty());
            assert!(sine.as_slice().is_none());
            assert_eq!(sine.get(0), Some(0.0));
            assert_eq!(sine.get(2), None);
            assert_eq!(sine.iter().collect::<Vec<_>>(), vec![0.0, 0.0]);
        } else {
            assert!(!sine.as_bytes().is_empty());
        }
        if zero_c {
            assert!(cosine.as_bytes().is_empty());
            assert!(cosine.as_slice().is_none());
            assert_eq!(cosine.get(1), Some(0.0));
            assert_eq!(cosine.get(2), None);
            assert_eq!(cosine.iter().collect::<Vec<_>>(), vec![0.0, 0.0]);
        } else {
            assert!(!cosine.as_bytes().is_empty());
        }

        for (index, term) in terms.iter().enumerate() {
            let expected_s = if zero_s { 0.0 } else { term.2 };
            let expected_c = if zero_c { 0.0 } else { term.3 };
            assert_eq!(view.sine(index), Some(expected_s));
            assert_eq!(view.cosine(index), Some(expected_c));
            let decoded = view.term(index).expect("term");
            assert_eq!(decoded.s, expected_s);
            assert_eq!(decoded.c, expected_c);
            assert_eq!(decoded.phase0, term.0);
            assert_eq!(decoded.phase1, term.1);
        }
        let collected: Vec<_> = view.iter().collect();
        assert_eq!(collected.len(), 2);
    }
}

#[test]
fn fully_zero_section_is_structurally_valid() {
    let zeroed = [(0.25, -0.125, 0.0, 0.0), (1.5, 0.5, 0.0, 0.0)];
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
        .with_payload(linear_per_term_bank_with_zero(&zeroed, true, true));
    let bytes = build(&[section]);
    let container = parse(&bytes);
    let view = linear_view(container.section(0).expect("section"));
    assert_eq!(view.sine_plane().len(), 2);
    assert_eq!(view.cosine_plane().len(), 2);
    assert!(view.sine_plane().is_zero());
    assert!(view.cosine_plane().is_zero());
    assert_eq!(view.term(0).expect("term").s, 0.0);
    assert_eq!(view.term(1).expect("term").c, 0.0);
}

// ---------------------------------------------------------------------------
// Revision 3: interleaved S/C pair plane
// ---------------------------------------------------------------------------

#[test]
fn interleaved_shared_pair_plane_is_strided() {
    let arguments = [(0.25, 1.5)];
    let terms = [(0_usize, 1.5, -2.5), (0, 3.0, 4.5)];
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false)
        .with_payload(linear_shared_interleaved_bank(&arguments, &terms, true));
    let bytes = build(&[section]);
    let container = parse(&bytes);
    let view = linear_view(container.section(0).expect("section"));

    assert!(view.is_interleaved_sc());
    assert!(view.has_shared_table());
    assert!(view.has_sine_plane());
    assert!(view.has_cosine_plane());

    let pair = view.pair_plane().expect("pair plane");
    assert!(!pair.is_zero());
    assert_eq!(pair.len(), 4);
    assert_eq!(pair.get(0), Some(1.5));
    assert_eq!(pair.get(1), Some(-2.5));
    assert_eq!(pair.get(2), Some(3.0));
    assert_eq!(pair.get(3), Some(4.5));
    assert_eq!(pair.get(4), None);
    assert_eq!(pair.iter().collect::<Vec<_>>(), vec![1.5, -2.5, 3.0, 4.5]);
    if cfg!(target_endian = "little") && bytes.as_ptr() as usize % 8 == 0 {
        assert_eq!(
            pair.as_slice().expect("aligned little-endian pair plane"),
            &[1.5, -2.5, 3.0, 4.5]
        );
    }

    let sine = view.sine_plane();
    let cosine = view.cosine_plane();
    assert!(!sine.is_zero());
    assert!(!cosine.is_zero());
    assert_eq!(sine.len(), 2);
    assert_eq!(cosine.len(), 2);
    assert!(sine.as_slice().is_none());
    assert!(cosine.as_slice().is_none());
    assert_eq!(sine.as_bytes().len(), 2 * 16);
    assert_eq!(cosine.as_bytes().len(), 2 * 16);
    assert_eq!(sine.iter().collect::<Vec<_>>(), vec![1.5, 3.0]);
    assert_eq!(cosine.iter().collect::<Vec<_>>(), vec![-2.5, 4.5]);
    assert_eq!(sine.get(1), Some(3.0));
    assert_eq!(cosine.get(1), Some(4.5));
    assert_eq!(view.term(1).expect("term").s, 3.0);
    assert_eq!(view.term(1).expect("term").c, 4.5);
    assert_eq!(view.term(1).expect("term").phase0, 0.25);
    assert_eq!(view.argument_index(1), Some(0));
    assert_eq!(view.index_plane().expect("idx").get(1), Some(0));
}

#[test]
fn rejects_invalid_interleaved_flag_and_offset_combinations() {
    // Per-term linear banks may not use INTERLEAVED_SC.
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
        .with_payload(linear_per_term_bank(&VSOP_TERMS));
    let mut bytes = build(&[section]);
    patch_bank(
        &mut bytes,
        8,
        BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI | BANK_FLAG_INTERLEAVED_SC,
    );
    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::BadBankFlags { .. })
    ));

    let interleaved = || {
        build(&[
            SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false).with_payload(
                linear_shared_interleaved_bank(&[(0.0, 0.0)], &[(0, 1.0, 2.0)], true),
            ),
        ])
    };

    // INTERLEAVED_SC with a zero S or C flag is a flag conflict.
    for zero_flag in [BANK_FLAG_ZERO_S, BANK_FLAG_ZERO_C] {
        let mut bytes = interleaved();
        let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
        let flags = read_u64(&bytes, term_offset + 8);
        write_u64(&mut bytes, term_offset + 8, flags | zero_flag);
        repatch_digest(&mut bytes);
        assert!(matches!(
            Container::parse(&bytes, Verify::Payload),
            Err(DataError::BadBankFlags { .. })
        ));
    }

    // `c_off` must be zero for an interleaved bank.
    let mut bytes = interleaved();
    let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
    let s_off = read_u64(&bytes, term_offset + 40);
    write_u64(&mut bytes, term_offset + 48, s_off);
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );

    // `s_off` must be non-zero and inside the bank.
    let mut bytes = interleaved();
    let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
    write_u64(&mut bytes, term_offset + 40, 0);
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );

    // The separate u16 index plane must not overlap the pair plane.
    let mut bytes = interleaved();
    let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
    let s_off = read_u64(&bytes, term_offset + 40);
    write_u64(&mut bytes, term_offset + 56, s_off);
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );

    // Multi-argument banks may not set INTERLEAVED_SC.
    let section =
        SectionSpec::multi_arg(BODY_MOON, 1, 1).with_payload(multi_arg_bank(&elp_multi_arg(), 0));
    let mut bytes = build(&[section]);
    patch_bank(
        &mut bytes,
        8,
        BANK_FLAG_MULTI_ARG | BANK_FLAG_INTERLEAVED_SC,
    );
    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::BadBankFlags { .. })
    ));
}

// ---------------------------------------------------------------------------
// Revision 3: multi-argument zero planes
// ---------------------------------------------------------------------------

#[test]
fn multi_arg_zero_a_b_and_calibration_bias_planes() {
    let spec = elp_multi_arg();
    for (zero_a, zero_b) in [(true, false), (false, true), (true, true)] {
        let section = SectionSpec::multi_arg(BODY_MOON, 1, 1)
            .with_payload(multi_arg_bank_custom(&spec, 0, zero_a, zero_b, false));
        let bytes = build(&[section]);
        let container = parse(&bytes);
        let view = multi_arg_view(container.section(0).expect("section"));

        assert_eq!(view.len(), 3);
        let amplitude = view.amplitude_plane();
        let phase = view.phase_plane();
        assert_eq!(amplitude.is_zero(), zero_a);
        assert_eq!(phase.is_zero(), zero_b);
        assert_eq!(amplitude.len(), 3);
        assert_eq!(phase.len(), 3);
        if zero_a {
            assert!(amplitude.as_bytes().is_empty());
            assert!(amplitude.as_slice().is_none());
            assert_eq!(amplitude.get(1), Some(0.0));
            assert_eq!(amplitude.iter().collect::<Vec<_>>(), vec![0.0; 3]);
            assert_eq!(view.amplitude(1), Some(0.0));
        } else {
            assert_eq!(view.amplitude(1), Some(spec.amplitude[1]));
        }
        if zero_b {
            assert!(phase.as_bytes().is_empty());
            assert!(phase.as_slice().is_none());
            assert_eq!(phase.get(0), Some(0.0));
            assert_eq!(phase.iter().collect::<Vec<_>>(), vec![0.0; 3]);
            assert_eq!(view.phase(0), Some(0.0));
        } else {
            assert_eq!(view.phase(1), Some(spec.phase[1]));
        }
        let term = view.term(2).expect("term");
        assert_eq!(term.amplitude, if zero_a { 0.0 } else { spec.amplitude[2] });
        assert_eq!(term.phase, if zero_b { 0.0 } else { spec.phase[2] });
        assert_eq!(view.calibration_bias(1), Some(spec.calibration_bias[1]));
    }

    // ZERO_CAL_B is allowed only with HAS_CAL and still yields a logical zero
    // calibration bias plane for the evaluator.
    let section = SectionSpec::multi_arg(BODY_MOON, 1, 1)
        .with_payload(multi_arg_bank_custom(&spec, 0, true, true, true));
    let bytes = build(&[section]);
    let container = parse(&bytes);
    let view = multi_arg_view(container.section(0).expect("section"));
    let bias = view
        .calibration_bias_plane()
        .expect("calibrated bank exposes a bias plane");
    assert!(bias.is_zero());
    assert_eq!(bias.len(), 3);
    assert!(bias.as_bytes().is_empty());
    assert!(bias.as_slice().is_none());
    assert_eq!(bias.get(2), Some(0.0));
    assert_eq!(bias.iter().collect::<Vec<_>>(), vec![0.0; 3]);
    assert_eq!(view.calibration_bias(2), Some(0.0));
    assert_eq!(view.calibration_partial(1, 3), Some(1.1));
}

#[test]
fn rejects_invalid_zero_flag_and_offset_combinations() {
    // Linear per-term: ZERO_S/ZERO_C must agree with their offsets.
    for (offset_field, zero_flag) in [(40_usize, BANK_FLAG_ZERO_S), (48, BANK_FLAG_ZERO_C)] {
        let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
            .with_payload(linear_per_term_bank(&VSOP_TERMS));

        // Zero flag set but non-zero offset.
        let mut bytes = build(std::slice::from_ref(&section));
        let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
        let flags = read_u64(&bytes, term_offset + 8);
        write_u64(&mut bytes, term_offset + 8, flags | zero_flag);
        repatch_digest(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::CorruptSection
        );

        // Zero flag clear but zero offset.
        let mut bytes = build(&[section]);
        patch_bank(&mut bytes, offset_field, 0);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::CorruptSection
        );
    }

    // Multi-argument: ZERO_A/ZERO_B must agree with their offsets.
    for (bank_offset, zero_flag) in [(80_usize, BANK_FLAG_ZERO_A), (88, BANK_FLAG_ZERO_B)] {
        let section = SectionSpec::multi_arg(BODY_MOON, 1, 1)
            .with_payload(multi_arg_bank(&elp_multi_arg(), 0));

        let mut bytes = build(std::slice::from_ref(&section));
        let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
        let flags = read_u64(&bytes, term_offset + 8);
        write_u64(&mut bytes, term_offset + 8, flags | zero_flag);
        repatch_digest(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::CorruptSection
        );

        let mut bytes = build(&[section]);
        patch_bank(&mut bytes, bank_offset, 0);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::CorruptSection
        );
    }

    // ZERO_CAL_B must agree with cal_b_off when HAS_CAL is set.
    let section =
        SectionSpec::multi_arg(BODY_MOON, 1, 1).with_payload(multi_arg_bank(&elp_multi_arg(), 0));
    let mut bytes = build(std::slice::from_ref(&section));
    let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
    let flags = read_u64(&bytes, term_offset + 8);
    write_u64(&mut bytes, term_offset + 8, flags | BANK_FLAG_ZERO_CAL_B);
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );
    let mut bytes = build(&[section]);
    patch_bank(&mut bytes, 112, 0);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn rejects_mode_specific_flag_violations() {
    let linear = || {
        let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
            .with_payload(linear_per_term_bank(&VSOP_TERMS));
        build(&[section])
    };
    for flag in [
        BANK_FLAG_ZERO_A,
        BANK_FLAG_ZERO_B,
        BANK_FLAG_ZERO_CAL_B,
        BANK_FLAG_HAS_COEFS,
        BANK_FLAG_HAS_CAL,
        BANK_FLAG_HAS_PERIOD,
    ] {
        let mut bytes = linear();
        let flags = read_u64(&bytes, {
            let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
            term_offset + 8
        });
        let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
        write_u64(&mut bytes, term_offset + 8, flags | flag);
        repatch_digest(&mut bytes);
        assert!(matches!(
            Container::parse(&bytes, Verify::Payload),
            Err(DataError::BadBankFlags { .. })
        ));
    }

    let multi = || {
        let section = SectionSpec::multi_arg(BODY_MOON, 1, 1)
            .with_payload(multi_arg_bank(&elp_multi_arg(), 0));
        build(&[section])
    };
    for flag in [
        BANK_FLAG_ZERO_S,
        BANK_FLAG_ZERO_C,
        BANK_FLAG_SHARED_TABLE,
        BANK_FLAG_PER_TERM_PHI,
    ] {
        let mut bytes = multi();
        let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
        let flags = read_u64(&bytes, term_offset + 8);
        write_u64(&mut bytes, term_offset + 8, flags | flag);
        repatch_digest(&mut bytes);
        assert!(matches!(
            Container::parse(&bytes, Verify::Payload),
            Err(DataError::BadBankFlags { .. })
        ));
    }

    // ZERO_CAL_B requires HAS_CAL.
    let spec = MultiArg {
        arg_count: 2,
        coef_count: 0,
        cal_count: 0,
        period: false,
        amplitude: vec![1.0, 2.0],
        phase: vec![0.0, 0.5],
        multipliers: vec![1, -1, 0, 2],
        coefficients: Vec::new(),
        calibration_bias: Vec::new(),
        calibration_partials: Vec::new(),
        periods: Vec::new(),
    };
    let mut section = SectionSpec::multi_arg(BODY_MOON, 1, 1)
        .with_payload(multi_arg_bank(&spec, BANK_FLAG_ZERO_CAL_B));
    section.arg_count = 2;
    section.arg_ids = arg_ids([argument_id::D, argument_id::F]);
    section.coef_count = 0;
    section.cal_kind = 0;
    section.cal_count = 0;
    section.has_period = false;
    let bytes = build(&[section]);
    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::BadBankFlags { .. })
    ));
}

// ---------------------------------------------------------------------------
// Revision 3: u16 shared-table indices and argument-count bounds
// ---------------------------------------------------------------------------

#[test]
fn accepts_maximum_shared_argument_count_with_u16_indices() {
    let mut arguments = vec![(0.0, 0.0); MAX_SHARED_ARGUMENTS];
    arguments[MAX_SHARED_ARGUMENTS - 1] = (0.5, -0.25);
    let terms = [(0_usize, 1.0, 2.0), (MAX_SHARED_ARGUMENTS - 1, 3.0, 4.0)];
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false)
        .with_payload(linear_shared_bank(&arguments, &terms, true));
    let bytes = build(&[section]);
    let container = parse(&bytes);
    let view = linear_view(container.section(0).expect("section"));

    assert_eq!(MAX_SHARED_ARGUMENTS, 65_536);
    assert_eq!(view.argument_count(), MAX_SHARED_ARGUMENTS);
    let indices = view.index_plane().expect("index plane");
    assert_eq!(indices.get(0), Some(0));
    assert_eq!(indices.get(1), Some(u16::MAX));
    assert_eq!(view.argument_index(0), Some(0));
    assert_eq!(view.argument_index(1), Some(65_535));
    assert_eq!(view.argument(1), Some((0.5, -0.25)));
    assert_eq!(view.phase0_plane().get(65_535), Some(0.5));
    if cfg!(target_endian = "little") && bytes.as_ptr() as usize % 2 == 0 {
        let slice = indices.as_slice().expect("aligned little-endian u16 slice");
        assert_eq!(slice, &[0, u16::MAX]);
    }
}

#[test]
fn rejects_too_many_shared_arguments_and_out_of_range_u16_index() {
    let arguments = [(0.0, 0.0), (1.0, 2.0)];
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false)
        .with_payload(linear_shared_bank(&arguments, &[(0, 1.0, 2.0)], true));
    let source = build(&[section]);

    for count in [MAX_SHARED_ARGUMENTS as u64 + 1, u64::MAX] {
        let mut bytes = source.clone();
        let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
        write_u64(&mut bytes, term_offset + 32, count);
        repatch_digest(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::BadSharedArgumentCount { found: count }
        );
    }

    // An index equal to `u16::MAX` is out of range for a 2-entry table.
    let mut bytes = source;
    let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
    let index_off = read_u64(&bytes, term_offset + 56) as usize;
    write_u16(&mut bytes, term_offset + index_off, u16::MAX);
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );

    // With 65_535 arguments the largest valid index is 65_534, so `u16::MAX`
    // is exactly out of range.
    let arguments = vec![(0.0, 0.0); MAX_SHARED_ARGUMENTS - 1];
    let section =
        SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false).with_payload(
            linear_shared_bank(&arguments, &[(u16::MAX as usize, 1.0, 2.0)], true),
        );
    let bytes = build(&[section]);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );
}

// ---------------------------------------------------------------------------
// Revision 3: reserved bytes, padding and alignment fallback
// ---------------------------------------------------------------------------

#[test]
fn bank_header_reserved_bytes_stay_zero() {
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
        .with_payload(linear_per_term_bank(&VSOP_TERMS));
    let base = build(&[section]);
    let term_offset = parse(&base).section(0).expect("section").term_offset as usize;
    for offset in [146_usize, 147, 151, 176, 183, 191] {
        let mut bytes = base.clone();
        bytes[term_offset + offset] = 1;
        repatch_digest(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::CorruptSection,
            "reserved bank byte at offset {offset} must be rejected"
        );
    }
}

#[test]
fn header_reserved_words_stay_zero() {
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
        .with_payload(linear_per_term_bank(&VSOP_TERMS));
    let base = build(&[section]);
    for offset in [104_usize, 112] {
        let mut bytes = base.clone();
        bytes[offset] = 1;
        repatch_digest(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::InvalidHeader,
            "reserved header byte at offset {offset} must be rejected"
        );
    }
    // Offset 120 is the v5 chunk_table_offset; corrupting its low byte makes
    // the offset unaligned.
    let mut bytes = base;
    bytes[120] = 1;
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::Unaligned
    );
}

#[test]
fn unaligned_fallback_agrees_on_zero_and_interleaved_banks() {
    let zero_section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
        .with_payload(linear_per_term_bank_with_zero(&VSOP_TERMS, true, false));
    let zero_bytes = build(&[zero_section]);
    let (storage, offset) = unaligned_copy(&zero_bytes);
    let unaligned = &storage[offset..offset + zero_bytes.len()];
    let container =
        Container::parse(unaligned, Verify::Payload).expect("valid unaligned zero bank");
    let view = linear_view(container.section(0).expect("section"));
    assert!(view.sine_plane().is_zero());
    assert_eq!(
        view.sine_plane().iter().collect::<Vec<_>>(),
        vec![0.0, 0.0, 0.0]
    );
    assert_eq!(view.cosine(0), Some(-1.0));

    let interleaved =
        build(&[
            SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false).with_payload(
                linear_shared_interleaved_bank(&[(0.0, 0.0)], &[(0, 1.5, -2.5)], true),
            ),
        ]);
    let (storage, offset) = unaligned_copy(&interleaved);
    let unaligned = &storage[offset..offset + interleaved.len()];
    let container =
        Container::parse(unaligned, Verify::Payload).expect("valid unaligned interleaved bank");
    let view = linear_view(container.section(0).expect("section"));
    assert!(view.is_interleaved_sc());
    assert!(view.sine_plane().as_slice().is_none());
    assert!(view.cosine_plane().as_slice().is_none());
    assert_eq!(view.sine(0), Some(1.5));
    assert_eq!(view.cosine(0), Some(-2.5));
    assert_eq!(
        view.pair_plane().expect("pair").iter().collect::<Vec<_>>(),
        vec![1.5, -2.5]
    );

    let mut non_finite = linear_shared_interleaved_bank(&[(0.0, 0.0)], &[(0, 1.5, -2.5)], true);
    let pair_off = read_u64(&non_finite, 40) as usize;
    write_f64(&mut non_finite, pair_off + 8, f64::NAN);
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, false)
        .with_payload(non_finite);
    let bytes = build(&[section]);
    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::NonFiniteTerm { .. })
    ));
    let (storage, offset) = unaligned_copy(&bytes);
    assert!(matches!(
        Container::parse(&storage[offset..offset + bytes.len()], Verify::Payload),
        Err(DataError::NonFiniteTerm { .. })
    ));
}
