//! Structural tests for v2 containers and the v1 parity guarantee.
//!
//! The fixtures are built byte by byte so that every invariant of the v2
//! section extension, the SoA term bank and the linear-phase schema can be
//! exercised, including deliberately corrupt inputs.

use std::path::{Path, PathBuf};

use octant_data::ids::{
    SeriesKind, TermSchema, arg_set, argument_id, calibration_kind, calibration_param_id, param_set,
};
use octant_data::{
    BANK_HEADER_LEN, BANK_MAGIC, Container, DataError, FORMAT_VERSION, FORMAT_VERSION_V2,
    HEADER_LEN, LINEAR_PHASE_BANK_HEADER_LEN, LINEAR_PHASE_BANK_MAGIC, SECTION_LEN, SECTION_LEN_V2,
    SHARED_ARGUMENT_LEN, SHARED_BANK_HEADER_LEN, SHARED_BANK_MAGIC, TERM_SIZE, TermView, Verify,
    multi_arg_term_size,
};

const BODY_MOON: u16 = 12;
const FRAME_GEOCENTRIC: u8 = 4;
const UNITS_ARCSEC_KM: u16 = 4;
const VALIDITY: (f64, f64) = (2_400_000.0, 2_500_000.0);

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

fn align8(value: usize) -> usize {
    (value + 7) & !7
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    let mut raw = [0_u8; 8];
    raw.copy_from_slice(&bytes[offset..offset + 8]);
    u64::from_le_bytes(raw)
}

// ---------------------------------------------------------------------------
// Synthetic v2 container builder
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct SectionSpec {
    body_id: u16,
    coordinate_system: u8,
    units: u16,
    coordinate: u8,
    series_id: u16,
    alpha: u8,
    kind: u8,
    term_schema: u16,
    arg_set: u8,
    param_set: u8,
    arg_count: u8,
    arg_max_power: u8,
    arg_ids: [u8; 17],
    coef_count: u8,
    cal_kind: u8,
    cal_count: u8,
    cal_param_ids: [u8; 8],
    has_period: bool,
    term_size: u16,
    term_count: u64,
    payload: Vec<u8>,
}

impl SectionSpec {
    fn bank(schema_payload: BankPayload) -> Self {
        Self {
            body_id: BODY_MOON,
            coordinate_system: 2,
            units: UNITS_ARCSEC_KM,
            coordinate: 1,
            series_id: 1,
            alpha: 0,
            kind: SeriesKind::Sine.id(),
            term_schema: TermSchema::Bank.id(),
            arg_set: schema_payload.arg_set,
            param_set: schema_payload.param_set,
            arg_count: schema_payload.arg_count,
            arg_max_power: schema_payload.arg_max_power,
            arg_ids: schema_payload.arg_ids,
            coef_count: schema_payload.coef_count,
            cal_kind: schema_payload.cal_kind,
            cal_count: schema_payload.cal_count,
            cal_param_ids: schema_payload.cal_param_ids,
            has_period: schema_payload.has_period,
            term_size: 0,
            term_count: schema_payload.term_count,
            payload: schema_payload.bytes,
        }
    }

    fn with_coordinate(mut self, coordinate: u8, series_id: u16) -> Self {
        self.coordinate = coordinate;
        self.series_id = series_id;
        self
    }
}

fn build_v2(sections: &[SectionSpec], metadata: &[u8]) -> Vec<u8> {
    build_v2_with_order(sections, metadata, true)
}

fn build_v2_with_order(sections: &[SectionSpec], metadata: &[u8], sort: bool) -> Vec<u8> {
    let mut sorted = sections.to_vec();
    if sort {
        sorted.sort_by_key(|s| (s.body_id, s.coordinate, s.series_id, s.alpha));
    }

    let table_len = SECTION_LEN_V2 * sorted.len();
    let mut cursor = HEADER_LEN + table_len;
    let mut offsets = Vec::with_capacity(sorted.len());
    for section in &sorted {
        offsets.push(cursor);
        cursor = align8(cursor + section.payload.len());
    }
    let terms_end = cursor;
    let (metadata_offset, metadata_len, total_len) = if metadata.is_empty() {
        (0, 0, terms_end)
    } else {
        let offset = align8(terms_end);
        (offset, metadata.len(), align8(offset + metadata.len()))
    };

    let mut bytes = vec![0_u8; total_len];
    bytes[..8].copy_from_slice(&octant_data::MAGIC);
    write_u16(&mut bytes, 8, FORMAT_VERSION_V2);
    write_u16(&mut bytes, 10, HEADER_LEN as u16);
    write_u32(&mut bytes, 12, octant_data::ENDIANNESS_MARKER);
    write_u32(&mut bytes, 16, u32::from(!metadata.is_empty()));
    write_u16(&mut bytes, 20, octant_data::ids::theory_id::ELP2000_82B);
    write_u64(&mut bytes, 24, total_len as u64);
    write_u64(&mut bytes, 32, HEADER_LEN as u64);
    write_u64(&mut bytes, 40, table_len as u64);
    write_u32(&mut bytes, 48, sorted.len() as u32);

    for (index, section) in sorted.iter().enumerate() {
        let base = HEADER_LEN + index * SECTION_LEN_V2;
        write_u16(&mut bytes, base, section.body_id);
        bytes[base + 2] = FRAME_GEOCENTRIC;
        bytes[base + 3] = section.coordinate_system;
        write_u16(&mut bytes, base + 4, section.units);
        bytes[base + 6] = 1;
        bytes[base + 7] = section.kind;
        write_u16(&mut bytes, base + 8, section.term_schema);
        bytes[base + 10] = section.alpha;
        bytes[base + 11] = section.coordinate;
        write_u16(&mut bytes, base + 12, section.term_size);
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

        bytes[offsets[index]..offsets[index] + section.payload.len()]
            .copy_from_slice(&section.payload);
    }

    // A schema-6 argument table is addressed by absolute offset: the first
    // such section of a body owns the table at `bank + 128`, and every other
    // section of the body repeats that offset.
    let mut owners: Vec<(u16, usize)> = Vec::new();
    for (index, section) in sorted.iter().enumerate() {
        if section.term_schema != TermSchema::SharedLinearPhase.id() {
            continue;
        }
        let owner = match owners.iter().find(|(body, _)| *body == section.body_id) {
            Some(&(_, offset)) => offset,
            None => {
                let offset = offsets[index] + SHARED_BANK_HEADER_LEN;
                owners.push((section.body_id, offset));
                offset
            }
        };
        write_u64(&mut bytes, offsets[index] + 16, owner as u64);
    }

    if !metadata.is_empty() {
        write_u64(&mut bytes, 88, metadata_offset as u64);
        write_u64(&mut bytes, 96, metadata_len as u64);
        bytes[metadata_offset..metadata_offset + metadata.len()].copy_from_slice(metadata);
    }

    let digest = octant_data::sha256(&bytes[HEADER_LEN..]);
    bytes[56..88].copy_from_slice(&digest);
    bytes
}

fn arg_ids<const N: usize>(ids: [u8; N]) -> [u8; 17] {
    let mut out = [0_u8; 17];
    out[..N].copy_from_slice(&ids);
    out
}

fn cal_ids<const N: usize>(ids: [u8; N]) -> [u8; 8] {
    let mut out = [0_u8; 8];
    out[..N].copy_from_slice(&ids);
    out
}

// ---------------------------------------------------------------------------
// SoA bank builder
// ---------------------------------------------------------------------------

struct BankPayload {
    arg_set: u8,
    param_set: u8,
    arg_count: u8,
    arg_max_power: u8,
    arg_ids: [u8; 17],
    coef_count: u8,
    cal_kind: u8,
    cal_count: u8,
    cal_param_ids: [u8; 8],
    has_period: bool,
    term_count: u64,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct BankParts<'a> {
    amplitudes: &'a [f64],
    phases: &'a [f64],
    linear: &'a [f64],
    multipliers: &'a [i16],
    coefficients: &'a [f64],
    calibration_biases: &'a [f64],
    calibration_partials: &'a [f64],
    periods: &'a [f64],
}

fn push_f64(out: &mut Vec<u8>, values: &[f64]) -> u64 {
    if values.is_empty() {
        return 0;
    }
    let offset = out.len();
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
    while out.len() % 8 != 0 {
        out.push(0);
    }
    offset as u64
}

fn push_i16(out: &mut Vec<u8>, values: &[i16]) -> u64 {
    if values.is_empty() {
        return 0;
    }
    let offset = out.len();
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
    while out.len() % 8 != 0 {
        out.push(0);
    }
    offset as u64
}

/// Builds an ELP-style bank: 4 arguments, 6 source coefficients, 5 calibration
/// partials and an optional period.
fn elp_bank(term_count: u64) -> BankPayload {
    const A: [f64; 2] = [22_639.55, 7_693.0];
    const B: [f64; 2] = [0.0, std::f64::consts::PI];
    const M: [i16; 8] = [1, 2, 0, 0, -1, 0, 0, 1];
    const COEF: [f64; 12] = [
        10.0, 20.0, 11.0, 21.0, 12.0, 22.0, 13.0, 23.0, 14.0, 24.0, 15.0, 25.0,
    ];
    const BIAS: [f64; 2] = [0.0, 0.0];
    const PARTIALS: [f64; 10] = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0];
    const PERIOD: [f64; 2] = [6_798.383, 3_399.191];

    let count = term_count as usize;
    let parts = BankParts {
        amplitudes: &A[..count],
        phases: &B[..count],
        multipliers: &M[..4 * count],
        coefficients: &COEF[..6 * count],
        calibration_biases: &BIAS[..count],
        calibration_partials: &PARTIALS[..5 * count],
        periods: &PERIOD[..count],
        ..BankParts::default()
    };
    let mut bytes = vec![0_u8; BANK_HEADER_LEN];
    bytes[..8].copy_from_slice(&BANK_MAGIC);
    let offsets = [
        push_f64(&mut bytes, parts.amplitudes),
        push_f64(&mut bytes, parts.phases),
        push_f64(&mut bytes, parts.linear),
        push_i16(&mut bytes, parts.multipliers),
        push_f64(&mut bytes, parts.coefficients),
        push_f64(&mut bytes, parts.calibration_biases),
        push_f64(&mut bytes, parts.calibration_partials),
        push_f64(&mut bytes, parts.periods),
    ];
    for (index, offset) in offsets.iter().enumerate() {
        write_u64(&mut bytes, 8 + index * 8, *offset);
    }

    BankPayload {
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
        term_count,
        bytes,
    }
}

/// Builds a VSOP-style bank: `A`, `B`, `C` only, no arguments or calibration.
fn vsop_bank() -> BankPayload {
    const A: [f64; 3] = [-1.0, 0.5, 0.25];
    const B: [f64; 3] = [0.0, 1.0, 2.0];
    const C: [f64; 3] = [0.1, 0.2, 0.3];

    let mut bytes = vec![0_u8; BANK_HEADER_LEN];
    bytes[..8].copy_from_slice(&BANK_MAGIC);
    let a = push_f64(&mut bytes, &A);
    let b = push_f64(&mut bytes, &B);
    let c = push_f64(&mut bytes, &C);
    write_u64(&mut bytes, 8, a);
    write_u64(&mut bytes, 16, b);
    write_u64(&mut bytes, 24, c);

    BankPayload {
        arg_set: arg_set::CUSTOM,
        param_set: param_set::THEORY,
        arg_count: 0,
        arg_max_power: 0,
        arg_ids: [0; 17],
        coef_count: 0,
        cal_kind: 0,
        cal_count: 0,
        cal_param_ids: [0; 8],
        has_period: false,
        term_count: 3,
        bytes,
    }
}

// ---------------------------------------------------------------------------
// Linear-phase bank and multi-arg builders
// ---------------------------------------------------------------------------

fn align64(value: usize) -> usize {
    (value + 63) & !63
}

/// Builds a prototype-compatible `OCTBANK2` bank with four 64-byte aligned
/// `f64` planes and an optional `i32` multiplier plane (`17 * count` values).
fn linear_bank(terms: &[(f64, f64, f64, f64)], multipliers: Option<&[[i32; 17]]>) -> Vec<u8> {
    let count = terms.len();
    let mut cursor = LINEAR_PHASE_BANK_HEADER_LEN;
    let mut offsets = [0_usize; 4];
    for offset in &mut offsets {
        cursor = align64(cursor);
        *offset = cursor;
        cursor += count * 8;
    }
    let multiplier_offset = if multipliers.is_some() {
        cursor = align64(cursor);
        let here = cursor;
        cursor += count * 17 * 4;
        here
    } else {
        0
    };
    let bank_len = align64(cursor);

    let mut bytes = vec![0_u8; bank_len];
    bytes[..8].copy_from_slice(&LINEAR_PHASE_BANK_MAGIC);
    write_u64(&mut bytes, 8, count as u64);
    for (index, offset) in offsets.iter().enumerate() {
        write_u64(&mut bytes, 16 + index * 8, *offset as u64);
    }
    write_u64(&mut bytes, 48, multiplier_offset as u64);
    write_u64(&mut bytes, 56, u64::from(multipliers.is_some()));
    write_u64(&mut bytes, 64, bank_len as u64);

    for (index, (phase0, phase1, s, c)) in terms.iter().enumerate() {
        write_f64(&mut bytes, offsets[0] + index * 8, *phase0);
        write_f64(&mut bytes, offsets[1] + index * 8, *phase1);
        write_f64(&mut bytes, offsets[2] + index * 8, *s);
        write_f64(&mut bytes, offsets[3] + index * 8, *c);
    }
    if let Some(rows) = multipliers {
        for (index, row) in rows.iter().enumerate() {
            for (argument, value) in row.iter().enumerate() {
                let at = multiplier_offset + (argument * count + index) * 4;
                bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
    }
    bytes
}

fn linear_section(
    terms: &[(f64, f64, f64, f64)],
    multipliers: Option<&[[i32; 17]]>,
    coordinate: u8,
    alpha: u8,
) -> SectionSpec {
    SectionSpec {
        body_id: 1,
        coordinate_system: 3,
        units: 2,
        coordinate,
        series_id: 0,
        alpha,
        kind: SeriesKind::Sine.id(),
        term_schema: TermSchema::LinearPhase.id(),
        arg_set: arg_set::VSOP2013,
        param_set: param_set::INPOP10A,
        arg_count: 2,
        arg_max_power: 1,
        arg_ids: arg_ids([argument_id::MERCURY, argument_id::MU]),
        coef_count: 0,
        cal_kind: 0,
        cal_count: 0,
        cal_param_ids: [0; 8],
        has_period: false,
        term_size: 0,
        term_count: terms.len() as u64,
        payload: linear_bank(terms, multipliers),
    }
}

/// Builds an `OCTBANK3` shared-argument bank.
///
/// `own_table` writes the `arguments` table at bank offset 128; the absolute
/// `args_off` field is patched by [`build_v2_with_order`] once the bank
/// offsets are known.
fn shared_bank(arguments: &[(f64, f64)], terms: &[(usize, f64, f64)], own_table: bool) -> Vec<u8> {
    let count = terms.len();
    let mut cursor = SHARED_BANK_HEADER_LEN;
    if own_table {
        cursor += arguments.len() * SHARED_ARGUMENT_LEN;
    }
    let mut planes = [0_usize; 3];
    for (offset, size) in planes.iter_mut().zip([8_usize, 8, 4]) {
        cursor = align64(cursor);
        *offset = cursor;
        cursor += count * size;
    }
    let bank_len = align64(cursor);

    let mut bytes = vec![0_u8; bank_len];
    bytes[..8].copy_from_slice(&SHARED_BANK_MAGIC);
    write_u64(&mut bytes, 8, count as u64);
    write_u32(&mut bytes, 24, arguments.len() as u32);
    for (index, offset) in planes.iter().enumerate() {
        write_u64(&mut bytes, 32 + index * 8, *offset as u64);
    }
    write_u64(&mut bytes, 64, bank_len as u64);
    if own_table {
        for (slot, (phase0, phase1)) in arguments.iter().enumerate() {
            write_f64(&mut bytes, SHARED_BANK_HEADER_LEN + slot * 8, *phase0);
            write_f64(
                &mut bytes,
                SHARED_BANK_HEADER_LEN + arguments.len() * 8 + slot * 8,
                *phase1,
            );
        }
    }
    for (slot, (argument, s, c)) in terms.iter().enumerate() {
        write_f64(&mut bytes, planes[0] + slot * 8, *s);
        write_f64(&mut bytes, planes[1] + slot * 8, *c);
        let at = planes[2] + slot * 4;
        bytes[at..at + 4].copy_from_slice(&(*argument as u32).to_le_bytes());
    }
    bytes
}

fn shared_section(
    arguments: &[(f64, f64)],
    terms: &[(usize, f64, f64)],
    own_table: bool,
    body_id: u16,
    coordinate: u8,
    alpha: u8,
) -> SectionSpec {
    SectionSpec {
        body_id,
        coordinate_system: 3,
        units: 2,
        coordinate,
        series_id: 0,
        alpha,
        kind: SeriesKind::Sine.id(),
        term_schema: TermSchema::SharedLinearPhase.id(),
        arg_set: arg_set::VSOP2013,
        param_set: param_set::INPOP10A,
        arg_count: 2,
        arg_max_power: 1,
        arg_ids: arg_ids([argument_id::MERCURY, argument_id::MU]),
        coef_count: 0,
        cal_kind: 0,
        cal_count: 0,
        cal_param_ids: [0; 8],
        has_period: false,
        term_size: 0,
        term_count: terms.len() as u64,
        payload: shared_bank(arguments, terms, own_table),
    }
}

struct MultiTerm {
    multipliers: [i16; 3],
    amplitude: f64,
    phase: f64,
    coefficients: [f64; 2],
    calibration_bias: f64,
    calibration_partials: [f64; 2],
    period: f64,
}

fn multi_arg_payload(terms: &[MultiTerm], term_size: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(terms.len() * term_size);
    for term in terms {
        let mut record = vec![0_u8; term_size];
        for (index, value) in term.multipliers.iter().enumerate() {
            record[index * 2..index * 2 + 2].copy_from_slice(&value.to_le_bytes());
        }
        write_f64(&mut record, 6, term.amplitude);
        write_f64(&mut record, 14, term.phase);
        write_f64(&mut record, 22, term.coefficients[0]);
        write_f64(&mut record, 30, term.coefficients[1]);
        write_f64(&mut record, 38, term.calibration_bias);
        write_f64(&mut record, 46, term.calibration_partials[0]);
        write_f64(&mut record, 54, term.calibration_partials[1]);
        write_f64(&mut record, 62, term.period);
        bytes.extend_from_slice(&record);
    }
    bytes
}

fn multi_arg_section() -> (SectionSpec, usize) {
    let arg_count = 3_u8;
    let coef_count = 2_u8;
    let cal_count = 2_u8;
    let term_size = multi_arg_term_size(arg_count, coef_count, cal_count, true).expect("size");
    let terms = [
        MultiTerm {
            multipliers: [1, -1, 2],
            amplitude: 12.5,
            phase: 0.25,
            coefficients: [1.0, 2.0],
            calibration_bias: 0.5,
            calibration_partials: [0.01, 0.02],
            period: 6_798.383,
        },
        MultiTerm {
            multipliers: [0, 1, 0],
            amplitude: -3.5,
            phase: -0.5,
            coefficients: [3.0, 4.0],
            calibration_bias: -0.5,
            calibration_partials: [-0.01, -0.02],
            period: 3_399.191,
        },
    ];
    let payload = multi_arg_payload(&terms, term_size);
    let spec = SectionSpec {
        body_id: BODY_MOON,
        coordinate_system: 2,
        units: UNITS_ARCSEC_KM,
        coordinate: 1,
        series_id: 3,
        alpha: 1,
        kind: SeriesKind::Sine.id(),
        term_schema: TermSchema::MultiArg.id(),
        arg_set: arg_set::ELP2000_82B,
        param_set: param_set::ELP82B_DE200,
        arg_count,
        arg_max_power: 1,
        arg_ids: arg_ids([argument_id::D, argument_id::LP, argument_id::F]),
        coef_count,
        cal_kind: calibration_kind::ELP82B_MAIN,
        cal_count,
        cal_param_ids: cal_ids([calibration_param_id::DELNU, calibration_param_id::DELNP]),
        has_period: true,
        term_size: term_size as u16,
        term_count: terms.len() as u64,
        payload,
    };
    (spec, term_size)
}

// ---------------------------------------------------------------------------
// v2 parsing
// ---------------------------------------------------------------------------

#[test]
fn header_dispatches_on_version() {
    let bytes = build_v2(&[SectionSpec::bank(elp_bank(2))], &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("v2 container");
    assert_eq!(container.header().format_version, FORMAT_VERSION_V2);
    assert_eq!(container.header().section_len, SECTION_LEN_V2);
    assert_eq!(container.header().theory_id, 10);
    assert!(container.find_series(12, 1, 1, 0).is_some());
}

#[test]
fn parses_elp_style_term_bank() {
    let bytes = build_v2(&[SectionSpec::bank(elp_bank(2))], &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("v2 container");
    let section = container.section(0).expect("section");

    assert_eq!(section.body_id, BODY_MOON);
    assert_eq!(section.frame, FRAME_GEOCENTRIC);
    assert_eq!(section.coordinate_system, 2);
    assert_eq!(section.units, UNITS_ARCSEC_KM);
    assert_eq!(section.series_id, 1);
    assert_eq!(section.term_schema, TermSchema::Bank.id());
    assert_eq!(section.term_size, 0);
    assert_eq!(section.term_count, 2);
    assert_eq!(section.arg_set, arg_set::ELP2000_82B);
    assert_eq!(section.param_set, param_set::ELP82B_DE200);
    assert_eq!(section.arg_count, 4);
    assert_eq!(section.arg_max_power, 4);
    assert_eq!(
        &section.arg_ids[..4],
        [
            argument_id::D,
            argument_id::LP,
            argument_id::L,
            argument_id::F
        ]
    );
    assert_eq!(section.arg_ids[4..], [0; 13]);
    assert_eq!(section.coef_count, 6);
    assert_eq!(section.cal.kind, calibration_kind::ELP82B_MAIN);
    assert_eq!(section.cal.count, 5);
    assert_eq!(section.cal.parameter_ids().len(), 5);
    assert_eq!(section.cal.parameter_ids()[4], calibration_param_id::DELEP);
    assert!(section.has_period);
    assert_eq!(section.key(), (BODY_MOON, 1, 1, 0));

    let bank = section.term_bank().expect("bank");
    assert_eq!(bank.len(), 2);
    assert_eq!(bank.arg_count(), 4);
    assert_eq!(bank.coefficient_count(), 6);
    assert_eq!(bank.calibration_count(), 5);
    assert!(bank.has_period());
    assert!(bank.linear_coefficients().is_none());

    assert_eq!(bank.amplitude(0), Some(22_639.55));
    assert_eq!(bank.amplitude(1), Some(7_693.0));
    assert_eq!(bank.phase(1), Some(std::f64::consts::PI));
    assert_eq!(bank.multiplier(0, 0), Some(1));
    assert_eq!(bank.multiplier(1, 0), Some(2));
    assert_eq!(bank.multiplier(0, 2), Some(-1));
    assert_eq!(bank.multiplier(1, 3), Some(1));
    assert_eq!(bank.multiplier(0, 4), None);
    assert_eq!(bank.coefficient(0, 0), Some(10.0));
    assert_eq!(bank.coefficient(0, 5), Some(15.0));
    assert_eq!(bank.coefficient(1, 5), Some(25.0));
    assert_eq!(bank.calibration_bias(0), Some(0.0));
    assert_eq!(bank.calibration_partial(0, 4), Some(0.9));
    assert_eq!(bank.calibration_partial(1, 4), Some(1.0));
    assert_eq!(bank.calibration_partial(0, 5), None);
    assert_eq!(bank.period(1), Some(3_399.191));

    assert_eq!(bank.amplitudes().expect("a").len(), 2);
    assert_eq!(bank.multipliers().expect("m").len(), 8);
    assert_eq!(bank.periods().expect("period").len(), 2);
    let amplitudes: Vec<f64> = bank.amplitudes().expect("a").iter().collect();
    assert_eq!(amplitudes, vec![22_639.55, 7_693.0]);

    assert!(matches!(
        section.terms_view().expect("view"),
        TermView::Bank(_)
    ));
}

#[test]
fn parses_vsop_style_term_bank() {
    let bytes = build_v2(&[SectionSpec::bank(vsop_bank())], &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("v2 container");
    let section = container.section(0).expect("section");
    assert_eq!(section.term_schema, TermSchema::Bank.id());
    assert_eq!(section.term_size, 0);
    assert_eq!(section.arg_count, 0);
    assert_eq!(section.coef_count, 0);
    assert_eq!(section.cal.count, 0);
    assert!(!section.has_period);

    let bank = section.term_bank().expect("bank");
    assert_eq!(bank.len(), 3);
    assert!(bank.multipliers().is_none());
    assert!(bank.coefficients().is_none());
    assert!(bank.calibration_biases().is_none());
    assert!(bank.periods().is_none());
    assert_eq!(bank.amplitude(0), Some(-1.0));
    assert_eq!(bank.phase(1), Some(1.0));
    assert_eq!(bank.linear_coefficient(2), Some(0.3));
}

#[test]
fn parses_linear_phase_bank() {
    // (phi0, phi1, S, C)
    let terms = [(0.0, 0.5, 1.5, -0.25), (1.0, -0.25, -2.0, 3.0)];
    let mut rows = [[0_i32; 17]; 2];
    rows[0][0] = 1;
    rows[0][1] = -1;
    rows[1][0] = 0;
    rows[1][1] = 2;
    let section = linear_section(&terms, Some(&rows), 6, 2);
    let bytes = build_v2(&[section], &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("v2 container");
    let parsed = container.section(0).expect("section");
    assert_eq!(parsed.coordinate_system, 3);
    assert_eq!(parsed.units, 2);
    assert_eq!(parsed.coordinate, 6);
    assert_eq!(parsed.coordinate_system, 3);
    assert_eq!(parsed.term_size, 0);
    assert_eq!(parsed.term_schema, TermSchema::LinearPhase.id());
    assert_eq!(parsed.series_id, 0);
    assert_eq!(parsed.key(), (1, 6, 0, 2));

    let TermView::LinearPhase(bank) = parsed.terms_view().expect("view") else {
        panic!("expected linear-phase view");
    };
    assert_eq!(bank.len(), 2);
    assert!(bank.has_multipliers());
    assert_eq!(bank.bank_len(), 576);
    assert_eq!(bank.phase0(0), Some(0.0));
    assert_eq!(bank.phase1(0), Some(0.5));
    assert_eq!(bank.sine(0), Some(1.5));
    assert_eq!(bank.cosine(0), Some(-0.25));
    assert_eq!(bank.multiplier(0, 0), Some(1));
    assert_eq!(bank.multiplier(0, 1), Some(-1));
    assert_eq!(bank.multiplier(1, 1), Some(2));
    assert_eq!(bank.multiplier(1, 2), Some(0));
    assert_eq!(bank.multiplier(0, 17), None);
    assert_eq!(bank.phase0_plane().len(), 2);
    assert_eq!(bank.sine_plane().get(1), Some(-2.0));

    let first = bank.term(0).expect("term");
    assert_eq!(first.s, 1.5);
    assert_eq!(first.c, -0.25);
    assert_eq!(first.phase0, 0.0);
    assert_eq!(first.phase1, 0.5);
    let collected: Vec<_> = bank.iter().collect();
    assert_eq!(collected.len(), 2);
    assert_eq!(collected[1].s, -2.0);
    assert_eq!(collected[1].phase1, -0.25);
    assert!(bank.term(2).is_none());
}

#[test]
fn linear_phase_bank_without_multipliers() {
    let terms = [(0.0, 1.0, 2.0, 3.0)];
    let section = linear_section(&terms, None, 1, 0);
    let bytes = build_v2(&[section], &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("v2 container");
    let parsed = container.section(0).expect("section");
    let TermView::LinearPhase(bank) = parsed.terms_view().expect("view") else {
        panic!("expected linear-phase view");
    };
    assert!(!bank.has_multipliers());
    assert_eq!(bank.multiplier(0, 0), None);
    assert_eq!(bank.sine(0), Some(2.0));
    assert_eq!(bank.bank_len(), 384);
}

#[test]
fn parses_shared_linear_phase_bank() {
    // Four terms over two distinct arguments; the table is stored once.
    let arguments = [(0.0, 0.0), (0.5, 2.0)];
    let first = [(0, 1.5, -0.25), (1, -2.0, 3.0)];
    let second = [(1, 0.5, 0.75), (0, -1.0, 4.0)];
    let sections = [
        shared_section(&arguments, &first, true, 1, 1, 0),
        shared_section(&arguments, &second, false, 1, 2, 0),
    ];
    let bytes = build_v2(&sections, &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("v2 container");
    let parsed = container.section(0).expect("section");
    assert_eq!(parsed.term_schema, TermSchema::SharedLinearPhase.id());
    assert_eq!(parsed.term_size, 0);
    assert_eq!(
        parsed.shared_args.len(),
        arguments.len() * SHARED_ARGUMENT_LEN
    );

    let TermView::SharedLinearPhase(bank) = parsed.terms_view().expect("view") else {
        panic!("expected shared linear-phase view");
    };
    assert_eq!(bank.len(), 2);
    assert_eq!(bank.argument_count(), 2);
    assert_eq!(bank.argument(0), Some((0.0, 0.0)));
    assert_eq!(bank.argument(1), Some((0.5, 2.0)));
    assert_eq!(bank.argument(2), None);
    assert_eq!(bank.argument_index(0), Some(0));
    assert_eq!(bank.argument_index(1), Some(1));
    assert_eq!(bank.sine(0), Some(1.5));
    assert_eq!(bank.cosine(1), Some(3.0));
    assert_eq!(bank.sine_plane().len(), 2);
    assert_eq!(bank.index_plane().get(1), Some(1));
    assert_eq!(
        bank.args_offset(),
        parsed.term_offset + SHARED_BANK_HEADER_LEN as u64
    );
    let collected: Vec<_> = bank.iter().collect();
    assert_eq!(collected.len(), 2);
    assert_eq!(collected[1].argument, 1);

    // The second section repeats the first section's table offset.
    let second_section = container.section(1).expect("section");
    assert_eq!(second_section.shared_args, parsed.shared_args);
    let TermView::SharedLinearPhase(other) = second_section.terms_view().expect("view") else {
        panic!("expected shared linear-phase view");
    };
    assert_eq!(other.args_offset(), bank.args_offset());
    assert_eq!(other.argument_count(), 2);
    assert_eq!(other.argument_index(0), Some(1));
}

#[test]
fn shared_linear_phase_rejects_an_out_of_range_index() {
    let arguments = [(0.0, 0.0)];
    let terms = [(0, 1.0, 2.0)];
    let section = shared_section(&arguments, &terms, true, 1, 1, 0);
    let mut bytes = build_v2(&[section], &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("v2 container");
    let parsed = container.section(0).expect("section");
    // The `idx_off` field of the bank header tells where the index plane is.
    let idx = read_u64(&bytes, parsed.term_offset as usize + 48) as usize;
    let at = parsed.term_offset as usize + idx;
    bytes[at..at + 4].copy_from_slice(&9_u32.to_le_bytes());
    // Repatch the payload digest so the structural error is the one reported.
    let digest = octant_data::sha256(&bytes[HEADER_LEN..]);
    bytes[56..88].copy_from_slice(&digest);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn shared_linear_phase_rejects_a_different_table_per_section() {
    let arguments = [(0.0, 0.0), (1.0, 2.0)];
    let first = [(0, 1.0, 2.0)];
    let second = [(1, 3.0, 4.0)];
    let sections = [
        shared_section(&arguments, &first, true, 1, 1, 0),
        shared_section(&arguments, &second, false, 1, 2, 0),
    ];
    let mut bytes = build_v2(&sections, &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("v2 container");
    let second_offset = container.section(1).expect("section").term_offset as usize;
    let stored = read_u64(&bytes, second_offset + 16);
    write_u64(&mut bytes, second_offset + 16, stored + 8);
    let digest = octant_data::sha256(&bytes[HEADER_LEN..]);
    bytes[56..88].copy_from_slice(&digest);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn shared_linear_phase_rejects_non_finite_arguments() {
    let arguments = [(f64::NAN, 0.0)];
    let terms = [(0, 1.0, 2.0)];
    let section = shared_section(&arguments, &terms, true, 1, 1, 0);
    let bytes = build_v2(&[section], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::NonFiniteTerm { .. })
    ));
}

#[test]
fn shared_linear_phase_rejects_a_table_outside_the_owner_bank() {
    let arguments = [(0.0, 0.0)];
    let terms = [(0, 1.0, 2.0)];
    let sections = [
        shared_section(&arguments, &terms, true, 1, 1, 0),
        shared_section(&arguments, &terms, false, 1, 2, 0),
    ];
    let mut bytes = build_v2(&sections, &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("v2 container");
    let second_offset = container.section(1).expect("section").term_offset as usize;
    // Point at a different location inside the first bank's header.
    write_u64(&mut bytes, second_offset + 16, 0);
    let digest = octant_data::sha256(&bytes[HEADER_LEN..]);
    bytes[56..88].copy_from_slice(&digest);
    assert!(Container::parse(&bytes, Verify::Payload).is_err());
}

#[test]
fn parses_multi_arg_schema() {
    let (section, term_size) = multi_arg_section();
    assert_eq!(term_size, 72);
    let bytes = build_v2(&[section], &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("v2 container");
    let parsed = container.section(0).expect("section");
    assert_eq!(parsed.term_schema, TermSchema::MultiArg.id());
    assert_eq!(parsed.term_size as usize, term_size);
    assert_eq!(parsed.alpha, 1);

    let TermView::MultiArg(view) = parsed.terms_view().expect("view") else {
        panic!("expected multi-arg view");
    };
    assert_eq!(view.len(), 2);
    assert_eq!(view.term_size(), 72);
    assert!(view.has_period());
    assert_eq!(view.multiplier(0, 0), Some(1));
    assert_eq!(view.multiplier(0, 1), Some(-1));
    assert_eq!(view.multiplier(0, 2), Some(2));
    assert_eq!(view.multiplier(0, 3), None);
    assert_eq!(view.amplitude(0), Some(12.5));
    assert_eq!(view.phase(0), Some(0.25));
    assert_eq!(view.coefficient(0, 1), Some(2.0));
    assert_eq!(view.calibration_bias(1), Some(-0.5));
    assert_eq!(view.calibration_partial(0, 1), Some(0.02));
    assert_eq!(view.period(1), Some(3_399.191));
}

#[test]
fn v2_metadata_roundtrips() {
    let bytes = build_v2(&[SectionSpec::bank(vsop_bank())], b"{\"citation\":\"ELP\"}");
    let container = Container::parse(&bytes, Verify::Payload).expect("v2 container");
    assert_eq!(
        container.metadata(),
        Some(b"{\"citation\":\"ELP\"}".as_slice())
    );
}

#[test]
fn v2_checksum_is_enforced() {
    let mut bytes = build_v2(&[SectionSpec::bank(elp_bank(2))], &[]);
    let last = bytes.len() - 8;
    bytes[last] ^= 0x01;
    let error = Container::parse(&bytes, Verify::Payload).expect_err("checksum");
    assert!(matches!(error, DataError::ChecksumMismatch { .. }));
}

#[test]
fn v2_sections_of_one_body_may_use_different_schemas() {
    let mut sine = SectionSpec::bank(elp_bank(2));
    sine.coordinate = 1;
    sine.series_id = 1;
    sine.kind = SeriesKind::Sine.id();
    let mut cosine = SectionSpec::bank(elp_bank(2));
    cosine.coordinate = 3;
    cosine.series_id = 1;
    cosine.kind = SeriesKind::MultiArgCosine.id();

    let bytes = build_v2(&[sine, cosine], &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("v2 container");
    assert_eq!(container.section_count(), 2);
    assert_eq!(container.sections_for_body(BODY_MOON).count(), 2);
    assert_eq!(
        container
            .find_series(BODY_MOON, 1, 1, 0)
            .expect("L")
            .coordinate,
        1
    );
    assert_eq!(
        container
            .find_series(BODY_MOON, 3, 1, 0)
            .expect("R")
            .coordinate,
        3
    );
}

#[test]
fn v2_rejects_duplicate_series_key() {
    let first = SectionSpec::bank(elp_bank(2));
    let mut second = SectionSpec::bank(elp_bank(2));
    second.kind = SeriesKind::MultiArgCosine.id();
    // Same (body, coordinate, series, alpha) key: different kind is not enough.
    let bytes = build_v2(&[first, second], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::InvalidIndex)
    ));
}

#[test]
fn v2_rejects_unsorted_series() {
    let first = SectionSpec::bank(elp_bank(2)).with_coordinate(1, 2);
    let second = SectionSpec::bank(elp_bank(2)).with_coordinate(1, 1);
    let bytes = build_v2_with_order(&[first, second], &[], false);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::InvalidIndex)
    ));
}

#[test]
fn v2_rejects_inconsistent_body_validity() {
    let first = SectionSpec::bank(elp_bank(2));
    let second = SectionSpec::bank(elp_bank(2)).with_coordinate(2, 1);
    let mut bytes = build_v2(&[first, second], &[]);
    let second_start = HEADER_LEN + SECTION_LEN_V2 + 16;
    write_f64(&mut bytes, second_start, VALIDITY.0 + 1.0);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::InconsistentValidity { .. })
    ));
}

#[test]
fn v2_rejects_corrupt_bank_magic() {
    let mut bank = elp_bank(2);
    bank.bytes[..8].copy_from_slice(b"BADBANK\0");
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::CorruptSection)
    ));
}

#[test]
fn v2_rejects_missing_required_bank_arrays() {
    let mut bank = elp_bank(2);
    write_u64(&mut bank.bytes, 8, 0);
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::CorruptSection)
    ));
}

#[test]
fn v2_rejects_unaligned_bank_array() {
    let mut bank = elp_bank(2);
    let amplitudes = {
        let mut raw = [0_u8; 8];
        raw.copy_from_slice(&bank.bytes[8..16]);
        u64::from_le_bytes(raw)
    };
    write_u64(&mut bank.bytes, 8, amplitudes + 4);
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::CorruptSection)
    ));
}

#[test]
fn v2_rejects_overlapping_bank_arrays() {
    let mut bank = elp_bank(2);
    let amplitudes = {
        let mut raw = [0_u8; 8];
        raw.copy_from_slice(&bank.bytes[8..16]);
        u64::from_le_bytes(raw)
    };
    write_u64(&mut bank.bytes, 16, amplitudes);
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::CorruptSection)
    ));
}

#[test]
fn v2_rejects_out_of_bounds_bank_array() {
    let mut bank = elp_bank(2);
    let length = bank.bytes.len() as u64;
    write_u64(&mut bank.bytes, 8, length);
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::CorruptSection)
    ));
}

#[test]
fn v2_rejects_bank_trailing_padding() {
    let mut bank = elp_bank(2);
    bank.bytes.extend_from_slice(&[0_u8; 8]);
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::CorruptSection)
    ));
}

#[test]
fn v2_accepts_small_bank_trailing_padding() {
    let mut bank = elp_bank(2);
    bank.bytes.extend_from_slice(&[0_u8; 7]);
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("valid container");
    assert_eq!(container.section(0).expect("section").term_count, 2);
}

#[test]
fn v2_rejects_extension_fields_on_argument_free_schemas() {
    // Schema 1 has no place for arguments, coefficients or periods; a v2
    // section must not advertise them.
    let mut section = SectionSpec {
        body_id: BODY_MOON,
        coordinate_system: 2,
        units: UNITS_ARCSEC_KM,
        coordinate: 1,
        series_id: 1,
        alpha: 0,
        kind: SeriesKind::Cosine.id(),
        term_schema: TermSchema::V1.id(),
        arg_set: arg_set::CUSTOM,
        param_set: param_set::THEORY,
        arg_count: 0,
        arg_max_power: 0,
        arg_ids: [0; 17],
        coef_count: 0,
        cal_kind: 0,
        cal_count: 0,
        cal_param_ids: [0; 8],
        has_period: false,
        term_size: TERM_SIZE as u16,
        term_count: 1,
        payload: vec![0_u8; TERM_SIZE],
    };
    // A plain v1-shaped section inside a v2 container is accepted.
    let bytes = build_v2(&[section.clone()], &[]);
    assert!(Container::parse(&bytes, Verify::Payload).is_ok());

    section.arg_count = 1;
    section.arg_ids = arg_ids([argument_id::D]);
    let bytes = build_v2(&[section], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::CorruptSection)
    ));
}

#[test]
fn v2_rejects_multi_arg_schema_without_arguments() {
    let (mut section, _) = multi_arg_section();
    section.arg_count = 0;
    section.arg_ids = [0; 17];
    let bytes = build_v2(&[section], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::BadArgumentCount { found: 0 })
    ));
}

#[test]
fn v2_rejects_corrupt_linear_phase_bank() {
    let terms = [(0.0, 1.0, 2.0, 3.0)];
    let base = || linear_bank(&terms, None);
    let check = |payload: Vec<u8>| {
        let mut section = linear_section(&terms, None, 1, 0);
        section.payload = payload;
        let bytes = build_v2(&[section], &[]);
        matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::CorruptSection)
        )
    };

    let mut payload = base();
    payload[..8].copy_from_slice(b"BADBANK2");
    assert!(check(payload));

    let mut payload = base();
    write_u64(&mut payload, 8, 99);
    assert!(check(payload));

    let mut payload = base();
    write_u64(&mut payload, 56, 2);
    assert!(check(payload));

    let mut payload = base();
    write_u64(&mut payload, 48, 128);
    assert!(check(payload));

    let mut payload = base();
    write_u64(&mut payload, 16, 132);
    assert!(check(payload));

    let mut payload = base();
    let phase0 = read_u64(&payload, 16);
    write_u64(&mut payload, 24, phase0);
    assert!(check(payload));

    let mut payload = base();
    let wrong_len = payload.len() as u64 + 64;
    write_u64(&mut payload, 64, wrong_len);
    assert!(check(payload));

    let mut payload = base();
    let past_end = payload.len() as u64;
    write_u64(&mut payload, 32, past_end);
    assert!(check(payload));

    let mut payload = base();
    payload.extend_from_slice(&[0_u8; 64]);
    let len = payload.len() as u64;
    write_u64(&mut payload, 64, len);
    assert!(check(payload));

    let mut payload = base();
    payload[72] = 1;
    assert!(check(payload));
}

#[test]
fn v2_rejects_coordinate_outside_elements() {
    let terms = [(0.0, 1.0, 2.0, 3.0)];
    let section = linear_section(&terms, None, 6, 0);
    let mut bytes = build_v2(&[section], &[]);
    // Elliptic elements have six components; seven is invalid.
    bytes[HEADER_LEN + 11] = 7;
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::BadCoordinate { found: 7 })
    ));
}

#[test]
fn v2_rejects_nan_in_bank() {
    let mut bank = elp_bank(2);
    let amplitudes = {
        let mut raw = [0_u8; 8];
        raw.copy_from_slice(&bank.bytes[8..16]);
        u64::from_le_bytes(raw) as usize
    };
    write_f64(&mut bank.bytes, amplitudes, f64::NAN);
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::NonFiniteTerm { .. })
    ));
}

#[test]
fn v2_rejects_non_finite_linear_phase() {
    // (phi0, phi1, S, C): an infinite cosine amplitude.
    let terms = [(0.0, 1.0, 2.0, f64::INFINITY)];
    let section = linear_section(&terms, None, 1, 0);
    let bytes = build_v2(&[section], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::NonFiniteTerm { .. })
    ));
}

#[test]
fn v2_rejects_non_finite_multi_arg_term() {
    let (mut section, _) = multi_arg_section();
    write_f64(&mut section.payload, 6, f64::NAN);
    let bytes = build_v2(&[section], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::NonFiniteTerm { .. })
    ));
}

#[test]
fn v2_rejects_wrong_multi_arg_term_size() {
    let (mut section, term_size) = multi_arg_section();
    section.term_size = (term_size + 8) as u16;
    let bytes = build_v2(&[section], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::UnsupportedTermSize { .. })
    ));
}

#[test]
fn v2_rejects_bank_with_non_zero_term_size() {
    let mut section = SectionSpec::bank(elp_bank(2));
    section.term_size = 24;
    let bytes = build_v2(&[section], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::UnsupportedTermSize { .. })
    ));
}

#[test]
fn v2_rejects_duplicate_argument_ids() {
    let mut bank = elp_bank(2);
    bank.arg_ids[1] = argument_id::D;
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::DuplicateArgument { .. })
    ));
}

#[test]
fn v2_rejects_unknown_argument_id() {
    let mut bank = elp_bank(2);
    bank.arg_ids[0] = argument_id::COUNT as u8;
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::BadArgumentId { .. })
    ));
}

#[test]
fn v2_rejects_arguments_past_arg_count() {
    let mut bank = elp_bank(2);
    bank.arg_ids[4] = argument_id::ZETA;
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::CorruptSection)
    ));
}

#[test]
fn v2_rejects_bad_argument_count() {
    let mut bank = elp_bank(2);
    bank.arg_count = 18;
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::BadArgumentCount { found: 18 })
    ));
}

#[test]
fn v2_rejects_bad_argument_power() {
    let mut bank = elp_bank(2);
    bank.arg_max_power = 5;
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::BadArgumentPower { found: 5 })
    ));
}

#[test]
fn v2_rejects_calibration_without_kind() {
    let mut bank = elp_bank(2);
    bank.cal_kind = 0;
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::CorruptSection)
    ));
}

#[test]
fn v2_rejects_unknown_calibration_parameter() {
    let mut bank = elp_bank(2);
    bank.cal_param_ids[0] = calibration_param_id::COUNT as u8;
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::BadCalibrationParameter { .. })
    ));
}

#[test]
fn v2_rejects_bad_arg_set_and_param_set() {
    let mut bank = elp_bank(2);
    bank.arg_set = 7;
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::UnsupportedArgSet { found: 7 })
    ));

    let mut bank = elp_bank(2);
    bank.param_set = 7;
    let bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::UnsupportedParamSet { found: 7 })
    ));
}

#[test]
fn v2_rejects_bad_period_flag_and_reserved_tail() {
    let mut bank = elp_bank(2);
    bank.has_period = true;
    let mut bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    bytes[HEADER_LEN + 88] = 2;
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::CorruptSection)
    ));

    let mut bank = elp_bank(2);
    bank.has_period = true;
    let mut bytes = build_v2(&[SectionSpec::bank(bank)], &[]);
    bytes[HEADER_LEN + 99] = 1;
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::CorruptSection)
    ));
}

#[test]
fn v2_rejects_bad_frame_units_and_coordinate() {
    let bytes = build_v2(&[SectionSpec::bank(elp_bank(2))], &[]);
    for (offset, value) in [(2_usize, 9_u8), (3, 9), (7, 9), (11, 0)] {
        let mut corrupt = bytes.clone();
        corrupt[HEADER_LEN + offset] = value;
        if offset == 11 {
            corrupt[HEADER_LEN + 15] = 0;
        }
        assert!(Container::parse(&corrupt, Verify::HeaderOnly).is_err());
    }
}

#[test]
fn v2_rejects_misaligned_term_offset() {
    let mut bytes = build_v2(&[SectionSpec::bank(elp_bank(2))], &[]);
    let term_offset = HEADER_LEN + SECTION_LEN_V2;
    write_u64(&mut bytes, HEADER_LEN + 32, term_offset as u64 - 4);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::Unaligned)
    ));
}

#[test]
fn v2_rejects_truncated_bank() {
    let bytes = build_v2(&[SectionSpec::bank(elp_bank(2))], &[]);
    for end in [0_usize, 1, 127, 128, 200, bytes.len() - 1] {
        let _ = Container::parse(&bytes[..end], Verify::Payload);
    }
    let mut truncated = bytes.clone();
    truncated.truncate(bytes.len() - 8);
    assert!(Container::parse(&truncated, Verify::HeaderOnly).is_err());
}

#[test]
fn v2_prefixes_never_panic() {
    let bytes = build_v2(&[SectionSpec::bank(elp_bank(2))], &[]);
    for end in 0..=bytes.len() {
        let _ = Container::parse(&bytes[..end], Verify::Payload);
    }
}

#[test]
fn unsupported_versions_are_rejected() {
    let mut bytes = build_v2(&[SectionSpec::bank(elp_bank(2))], &[]);
    write_u16(&mut bytes, 8, 3);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::UnsupportedVersion { found: 3, .. })
    ));

    let v1 = build_minimal_v1();
    write_u16(&mut bytes, 8, FORMAT_VERSION);
    assert!(Container::parse(&bytes, Verify::HeaderOnly).is_err());
    assert!(Container::parse(&v1, Verify::Payload).is_ok());
}

// ---------------------------------------------------------------------------
// v1 parity and real data
// ---------------------------------------------------------------------------

fn build_minimal_v1() -> Vec<u8> {
    let table_len = SECTION_LEN;
    let terms_start = HEADER_LEN + table_len;
    let total_len = terms_start + TERM_SIZE;
    let mut bytes = vec![0_u8; total_len];
    bytes[..8].copy_from_slice(&octant_data::MAGIC);
    write_u16(&mut bytes, 8, FORMAT_VERSION);
    write_u16(&mut bytes, 10, HEADER_LEN as u16);
    write_u32(&mut bytes, 12, octant_data::ENDIANNESS_MARKER);
    write_u16(&mut bytes, 20, 1);
    write_u64(&mut bytes, 24, total_len as u64);
    write_u64(&mut bytes, 32, HEADER_LEN as u64);
    write_u64(&mut bytes, 40, table_len as u64);
    write_u32(&mut bytes, 48, 1);
    write_u16(&mut bytes, HEADER_LEN, 1);
    bytes[HEADER_LEN + 2] = 1;
    bytes[HEADER_LEN + 3] = 1;
    write_u16(&mut bytes, HEADER_LEN + 4, 1);
    bytes[HEADER_LEN + 6] = 1;
    bytes[HEADER_LEN + 7] = 1;
    write_u16(&mut bytes, HEADER_LEN + 8, 1);
    bytes[HEADER_LEN + 11] = 1;
    write_u16(&mut bytes, HEADER_LEN + 12, TERM_SIZE as u16);
    write_f64(&mut bytes, HEADER_LEN + 16, VALIDITY.0);
    write_f64(&mut bytes, HEADER_LEN + 24, VALIDITY.1);
    write_u64(&mut bytes, HEADER_LEN + 32, terms_start as u64);
    write_u64(&mut bytes, HEADER_LEN + 40, TERM_SIZE as u64);
    write_u64(&mut bytes, HEADER_LEN + 48, 1);
    write_f64(&mut bytes, terms_start, 1.0);
    write_f64(&mut bytes, terms_start + 8, 2.0);
    write_f64(&mut bytes, terms_start + 16, 3.0);
    let digest = octant_data::sha256(&bytes[HEADER_LEN..]);
    bytes[56..88].copy_from_slice(&digest);
    bytes
}

#[test]
fn v1_container_still_parses() {
    let bytes = build_minimal_v1();
    let container = Container::parse(&bytes, Verify::Payload).expect("v1 container");
    assert_eq!(container.header().format_version, FORMAT_VERSION);
    assert_eq!(container.header().section_len, SECTION_LEN);
    let section = container.section(0).expect("section");
    assert_eq!(section.series_id, 0);
    assert_eq!(section.term_size as usize, TERM_SIZE);
    assert_eq!(section.terms.len(), TERM_SIZE);
    assert!(section.cal.is_empty());
    assert!(matches!(
        section.terms_view().expect("view"),
        TermView::Aos(_)
    ));
}

fn data_path(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .join(relative)
}

#[test]
fn real_v1_containers_still_parse() {
    let dir = data_path("vsop87/octant");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipping: {} is absent", dir.display());
        return;
    };
    let mut parsed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("octant") {
            continue;
        }
        let bytes = std::fs::read(&path).expect("read container");
        let container = Container::parse(&bytes, Verify::Payload).expect("valid v1 container");
        assert_eq!(container.header().format_version, FORMAT_VERSION);
        for section in container.sections() {
            assert_eq!(section.term_schema, TermSchema::V1.id());
            assert_eq!(
                section.terms.len() as u64,
                section.term_count * TERM_SIZE as u64
            );
        }
        parsed += 1;
    }
    assert!(
        parsed >= 1,
        "no VSOP87 containers found in {}",
        dir.display()
    );
}

#[test]
fn prototype_planetary_containers_parse_when_available() {
    let Ok(dir) = std::env::var("OCTANT_PROTO_DATA") else {
        eprintln!("skipping: OCTANT_PROTO_DATA is not set");
        return;
    };
    let entries = std::fs::read_dir(&dir).expect("prototype directory");
    let mut parsed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if !name.starts_with("out-") || !name.ends_with(".octant") {
            continue;
        }
        let bytes = std::fs::read(&path).expect("read prototype container");
        let container = Container::parse(&bytes, Verify::Payload).expect("valid container");
        assert_eq!(container.header().format_version, FORMAT_VERSION_V2);
        assert!(container.section_count() > 0);
        for section in container.sections() {
            assert_eq!(section.term_schema, TermSchema::LinearPhase.id());
            assert_eq!(section.term_size, 0);
            assert_eq!(section.coordinate_system, 3);
            assert_eq!(section.units, 2);
            let TermView::LinearPhase(bank) = section.terms_view().expect("term view") else {
                panic!("unexpected layout in {}", path.display());
            };
            assert_eq!(bank.len() as u64, section.term_count);
            assert!(bank.sine(0).is_some());
            assert!(bank.phase1(0).is_some());
            assert_eq!(bank.bank_len() as u64, section.term_len);
        }
        parsed += 1;
    }
    assert!(parsed > 0, "no prototype containers in {dir}");
}

#[test]
fn real_elp_container_parses_when_present() {
    let path = data_path("elp82b/octant/elp82b.octant");
    if !path.is_file() {
        eprintln!("skipping: {} is absent", path.display());
        return;
    }
    let bytes = std::fs::read(&path).expect("read container");
    let container = Container::parse(&bytes, Verify::Payload).expect("valid v2 container");
    assert_eq!(container.header().format_version, FORMAT_VERSION_V2);
    assert_eq!(
        container.header().theory_id,
        octant_data::ids::theory_id::ELP2000_82B
    );

    let mut terms = 0_u64;
    for section in container.sections() {
        assert_eq!(section.body_id, BODY_MOON);
        assert_eq!(section.frame, FRAME_GEOCENTRIC);
        assert_eq!(section.units, UNITS_ARCSEC_KM);
        terms += section.term_count;
        match section.terms_view().expect("term view") {
            TermView::Bank(bank) => {
                assert_eq!(bank.len() as u64, section.term_count);
                assert!(bank.amplitude(0).is_some());
            }
            TermView::MultiArg(view) => {
                assert_eq!(view.len() as u64, section.term_count);
                assert!(view.amplitude(0).is_some());
            }
            other => panic!("unexpected ELP layout: {other:?}"),
        }
    }
    assert!(container.section_count() > 0);
    assert!(
        terms > 0,
        "container has {} sections but no terms",
        container.section_count()
    );
    assert_eq!(container.section_count(), 36, "ELP82B has 36 series");
    assert_eq!(terms, 37_872, "ELP82B has 37 872 terms");
    eprintln!(
        "elp82b.octant: {} sections, {terms} terms",
        container.section_count()
    );
}
