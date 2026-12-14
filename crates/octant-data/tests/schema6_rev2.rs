//! Structural tests for the unified schema-6 bank.
//!
//! Fixtures are byte-built so that every layout of the `bank_version = 2` bank
//! can be exercised: VSOP87-like linear per-term phases, planetary linear terms
//! with a shared body table, and ELP82B multi-argument terms with coefficients,
//! calibration and period planes. Legacy schemas and the revision-1 layout are
//! rejected and are covered by `tests/v2_container.rs`.

use octant_data::ids::{
    BankMode, SeriesKind, TermSchema, TimeUnit, arg_set, argument_id, calibration_kind,
    calibration_param_id, param_set,
};
use octant_data::{
    BANK_FLAG_HAS_CAL, BANK_FLAG_HAS_COEFS, BANK_FLAG_HAS_PERIOD, BANK_FLAG_LINEAR,
    BANK_FLAG_MULTI_ARG, BANK_FLAG_PER_TERM_PHI, BANK_FLAG_SHARED_TABLE, Container, DataError,
    F64Array, FORMAT_VERSION_V2, HEADER_LEN, MAX_ARGUMENTS, SCHEMA6_BANK_HEADER_LEN,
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

fn push_u32(out: &mut Vec<u8>, values: &[u32]) -> u64 {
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

/// Writes the revision-2 header fields shared by every layout.
fn finish_bank(mut out: Vec<u8>, count: usize, flags: u64) -> Vec<u8> {
    while out.len() % 64 != 0 {
        out.push(0);
    }
    let bank_len = out.len() as u64;
    out[..8].copy_from_slice(b"OCTBANK3");
    write_u64(&mut out, 8, flags);
    write_u64(&mut out, 16, count as u64);
    write_u64(&mut out, 136, bank_len);
    write_u16(&mut out, 144, SCHEMA6_BANK_VERSION);
    out
}

/// Linear bank with per-term `(phi0, phi1)` planes (VSOP87-like).
fn linear_per_term_bank(terms: &[(f64, f64, f64, f64)]) -> Vec<u8> {
    let mut out = new_bank();
    let s = push_f64(&mut out, &terms.iter().map(|t| t.2).collect::<Vec<_>>());
    let c = push_f64(&mut out, &terms.iter().map(|t| t.3).collect::<Vec<_>>());
    let p0 = push_f64(&mut out, &terms.iter().map(|t| t.0).collect::<Vec<_>>());
    let p1 = push_f64(&mut out, &terms.iter().map(|t| t.1).collect::<Vec<_>>());
    write_u64(&mut out, 40, s);
    write_u64(&mut out, 48, c);
    write_u64(&mut out, 64, p0);
    write_u64(&mut out, 72, p1);
    finish_bank(out, terms.len(), BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI)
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
    let idx = push_u32(
        &mut out,
        &terms.iter().map(|t| t.0 as u32).collect::<Vec<_>>(),
    );
    write_u64(&mut out, 32, arguments.len() as u64);
    write_u64(&mut out, 40, s);
    write_u64(&mut out, 48, c);
    write_u64(&mut out, 56, idx);
    finish_bank(out, terms.len(), BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE)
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
    let count = spec.amplitude.len();
    let mut out = new_bank();
    let a = push_f64(&mut out, &spec.amplitude);
    let b = push_f64(&mut out, &spec.phase);
    let m = if spec.arg_count == 0 {
        0
    } else {
        push_i16(&mut out, &spec.multipliers)
    };
    write_u64(&mut out, 80, a);
    write_u64(&mut out, 88, b);
    write_u64(&mut out, 96, m);

    let mut flags = BANK_FLAG_MULTI_ARG | flags_extra;
    if spec.coef_count > 0 {
        let coef = push_f64(&mut out, &spec.coefficients);
        write_u64(&mut out, 104, coef);
        flags |= BANK_FLAG_HAS_COEFS;
    }
    if spec.cal_count > 0 {
        let bias = push_f64(&mut out, &spec.calibration_bias);
        let partials = push_f64(&mut out, &spec.calibration_partials);
        write_u64(&mut out, 112, bias);
        write_u64(&mut out, 120, partials);
        flags |= BANK_FLAG_HAS_CAL;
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
    series_id: u16,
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

    fn multi_arg(body_id: u16, coordinate: u8, series_id: u16) -> Self {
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
    sorted.sort_by_key(|s| (s.body_id, s.coordinate, s.series_id, s.alpha));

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
    write_u16(&mut bytes, 8, FORMAT_VERSION_V2);
    write_u16(&mut bytes, 10, HEADER_LEN as u16);
    write_u32(&mut bytes, 12, octant_data::ENDIANNESS_MARKER);
    write_u16(&mut bytes, 20, 3);
    write_u64(&mut bytes, 24, total_len as u64);
    write_u64(&mut bytes, 32, HEADER_LEN as u64);
    write_u64(&mut bytes, 40, table_len as u64);
    write_u32(&mut bytes, 48, sorted.len() as u32);

    for (index, section) in sorted.iter().enumerate() {
        let base = HEADER_LEN + index * SECTION_LEN_V2;
        write_u16(&mut bytes, base, section.body_id);
        bytes[base + 2] = section.frame;
        bytes[base + 3] = section.coordinate_system;
        write_u16(&mut bytes, base + 4, section.units);
        bytes[base + 6] = 1;
        bytes[base + 7] = section.kind;
        write_u16(&mut bytes, base + 8, TermSchema::Schema6.id());
        bytes[base + 10] = section.alpha;
        bytes[base + 11] = section.coordinate;
        write_u16(&mut bytes, base + 12, 0);
        write_f64(&mut bytes, base + 16, VALIDITY.0);
        write_f64(&mut bytes, base + 24, VALIDITY.1);
        write_u64(&mut bytes, base + 32, offsets[index] as u64);
        write_u64(&mut bytes, base + 40, section.payload.len() as u64);
        write_u64(&mut bytes, base + 48, section.term_count);

        bytes[base + 64] = section.arg_count;
        bytes[base + 65] = section.coef_count;
        bytes[base + 66] = section.arg_set;
        bytes[base + 67] = section.param_set;
        bytes[base + 68..base + 85].copy_from_slice(&section.arg_ids);
        bytes[base + 85] = section.arg_max_power;
        bytes[base + 86] = section.cal_kind;
        bytes[base + 87] = section.cal_count;
        bytes[base + 88] = u8::from(section.has_period);
        bytes[base + 89..base + 97].copy_from_slice(&section.cal_param_ids);
        write_u16(&mut bytes, base + 97, section.series_id);
        bytes[base + 99] = section.time_unit;
        bytes[base + 100] = section.bank_mode;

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

    let digest = octant_data::sha256(&bytes[HEADER_LEN..]);
    bytes[56..88].copy_from_slice(&digest);
    bytes
}

fn parse(bytes: &[u8]) -> Container<'_> {
    Container::parse(bytes, Verify::Payload).expect("valid revision-2 container")
}

fn repatch_digest(bytes: &mut [u8]) {
    let digest = octant_data::sha256(&bytes[HEADER_LEN..]);
    bytes[56..88].copy_from_slice(&digest);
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

    assert_eq!(parsed.term_schema, TermSchema::Schema6.id());
    assert_eq!(parsed.term_size, 0);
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
fn revision_two_requires_time_unit_and_bank_mode() {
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
fn revision_two_tail_stays_reserved() {
    let mut bytes = build(&[
        SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
            .with_payload(linear_per_term_bank(&VSOP_TERMS)),
    ]);
    bytes[HEADER_LEN + 101] = 1;
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn revision_two_reserved_fields_stay_zero() {
    let base = build(&[
        SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
            .with_payload(linear_per_term_bank(&VSOP_TERMS)),
    ]);
    for offset in [14_usize, 15, 56, 57, 58, 59, 60, 61, 62, 63] {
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
fn rejects_unknown_bank_version() {
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
        .with_payload(linear_per_term_bank(&VSOP_TERMS));
    let mut bytes = build(&[section]);
    let term_offset = parse(&bytes).section(0).expect("section").term_offset as usize;
    write_u16(&mut bytes, term_offset + 144, 3);
    repatch_digest(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::UnsupportedBankVersion { found: 3 }
    );
}

#[test]
fn rejects_unknown_flag_bits() {
    let section = SectionSpec::linear(BODY_MERCURY, 1, 0, TimeUnit::Millennium, true)
        .with_payload(linear_per_term_bank(&VSOP_TERMS));
    let mut bytes = build(&[section]);
    patch_bank(
        &mut bytes,
        8,
        (BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI) | (1 << 7),
    );
    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::BadBankFlags { .. })
    ));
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
