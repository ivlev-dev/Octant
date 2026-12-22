//! Shared helpers for the ELP2000 integration tests.
//!
//! Provides the v6 synthetic container builder used by the kernel-selection
//! and zero-plane tests, plus the data-path resolver that honours
//! `OCTANT_ELP82B_FILE` and `OCTANT_DATA_DIR`.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use octant_data::ids::{
    BankMode, SeriesKind, TermSchema, TimeUnit, arg_set, argument_id, body_id, calibration_kind,
    calibration_param_id, param_set, theory_id,
};
use octant_data::{
    ANALYTICAL_BANK_MAGIC, BANK_FLAG_HAS_CAL, BANK_FLAG_HAS_COEFS, BANK_FLAG_LINEAR,
    BANK_FLAG_MULTI_ARG, BANK_FLAG_PER_TERM_PHI, BANK_FLAG_ZERO_A, BANK_FLAG_ZERO_B,
    BANK_FLAG_ZERO_C, BANK_FLAG_ZERO_CAL_B, BANK_FLAG_ZERO_S, CHUNK_SIZE, ENDIANNESS_MARKER,
    FORMAT_VERSION_V6, HEADER_FLAG_CHUNKED_SHA256, HEADER_LEN, MAGIC, ROOT_DOMAIN,
    SCHEMA6_BANK_HEADER_LEN, SCHEMA6_BANK_VERSION, SECTION_LEN, sha256,
};
use octant_elp2000::FRAME;

/// Resolves the `elp82b.octant` path used by the tests.
///
/// `OCTANT_ELP82B_FILE` wins, then `OCTANT_DATA_DIR/elp82b.octant`, then the
/// committed data path.
pub fn data_path() -> PathBuf {
    if let Some(path) = std::env::var_os("OCTANT_ELP82B_FILE") {
        return PathBuf::from(path);
    }
    if let Some(dir) = std::env::var_os("OCTANT_DATA_DIR") {
        return PathBuf::from(dir).join("elp82b.octant");
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/elp82b/octant/elp82b.octant")
}

/// Maximum argument count of the container section extension.
pub const ARG_COUNT: usize = 17;

fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn chunk_digests_v6(bytes: &[u8], chunk_table_offset: usize) -> Vec<[u8; 32]> {
    let mut digests = Vec::new();
    let mut start = HEADER_LEN;
    while start < chunk_table_offset {
        let end = (start + CHUNK_SIZE).min(chunk_table_offset);
        digests.push(sha256(&bytes[start..end]));
        start = end;
    }
    digests
}

fn root_digest_v6(hashed_len: u64, digests: &[[u8; 32]]) -> [u8; 32] {
    let mut data = Vec::new();
    data.extend_from_slice(ROOT_DOMAIN);
    data.extend_from_slice(&(CHUNK_SIZE as u64).to_le_bytes());
    data.extend_from_slice(&hashed_len.to_le_bytes());
    data.extend_from_slice(&(digests.len() as u64).to_le_bytes());
    for digest in digests {
        data.extend_from_slice(digest);
    }
    sha256(&data)
}

fn seal_v6(bytes: &mut Vec<u8>, chunk_table_offset: usize) {
    let hashed_len = chunk_table_offset as u64 - HEADER_LEN as u64;
    let digests = chunk_digests_v6(bytes, chunk_table_offset);
    let total_len = (chunk_table_offset + digests.len() * 32).div_ceil(64) * 64;
    bytes.resize(total_len, 0);
    for (index, digest) in digests.iter().enumerate() {
        let base = chunk_table_offset + index * 32;
        bytes[base..base + 32].copy_from_slice(digest);
    }
    let root = root_digest_v6(hashed_len, &digests);
    bytes[56..88].copy_from_slice(&root);
    write_u64(bytes, 24, total_len as u64);
    write_u64(bytes, 120, chunk_table_offset as u64);
    let flags = u32::from_le_bytes(bytes[16..20].try_into().expect("flags"));
    write_u32(bytes, 16, flags | HEADER_FLAG_CHUNKED_SHA256);
}

fn write_f64(bytes: &mut [u8], offset: usize, value: f64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn align64(value: usize) -> usize {
    value.div_ceil(64) * 64
}

fn push_f64(out: &mut Vec<u8>, values: &[f64]) -> u64 {
    let start = align64(out.len());
    out.resize(start, 0);
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
    start as u64
}

fn push_i16(out: &mut Vec<u8>, values: &[i16]) -> u64 {
    let start = align64(out.len());
    out.resize(start, 0);
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
    start as u64
}

fn finish_bank(mut out: Vec<u8>, count: u64, flags: u64) -> Vec<u8> {
    let bank_len = align64(out.len());
    out.resize(bank_len, 0);
    out[..8].copy_from_slice(&ANALYTICAL_BANK_MAGIC);
    write_u64(&mut out, 8, flags);
    write_u64(&mut out, 16, count);
    write_u64(&mut out, 136, bank_len as u64);
    write_u16(&mut out, 144, SCHEMA6_BANK_VERSION);
    out
}

/// One-term linear per-term bank: `S*sin(phi0 + phi1*t) + C*cos(...)`.
///
/// All-zero `S`/`C` columns are emitted as `ZERO_S`/`ZERO_C` with a zero
/// offset, matching the converter's payload layout.
pub fn linear_bank(phi0: f64, phi1: f64, s: f64, c: f64) -> Vec<u8> {
    let mut out = vec![0_u8; SCHEMA6_BANK_HEADER_LEN];
    let mut flags = BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI;
    let s_offset = if s == 0.0 {
        flags |= BANK_FLAG_ZERO_S;
        0
    } else {
        push_f64(&mut out, &[s])
    };
    let c_offset = if c == 0.0 {
        flags |= BANK_FLAG_ZERO_C;
        0
    } else {
        push_f64(&mut out, &[c])
    };
    let phi0_offset = push_f64(&mut out, &[phi0]);
    let phi1_offset = push_f64(&mut out, &[phi1]);
    write_u64(&mut out, 40, s_offset);
    write_u64(&mut out, 48, c_offset);
    write_u64(&mut out, 64, phi0_offset);
    write_u64(&mut out, 72, phi1_offset);
    finish_bank(out, 1, flags)
}

/// One-term multi-argument bank with the ELP82B coefficient/calibration planes.
///
/// All-zero `A`, `B` and `cal.b` columns are emitted with their zero
/// flags and zero offsets.
pub fn multi_arg_bank(
    amplitude: f64,
    phase: f64,
    multipliers: &[i16],
    coefficients: &[f64],
    cal_bias: f64,
    partials: &[f64],
) -> Vec<u8> {
    assert_eq!(multipliers.len(), 4, "four main-problem arguments");
    assert_eq!(coefficients.len(), 6, "six source coefficients");
    assert_eq!(partials.len(), 5, "five calibration partials");
    let mut out = vec![0_u8; SCHEMA6_BANK_HEADER_LEN];
    let mut flags = BANK_FLAG_MULTI_ARG | BANK_FLAG_HAS_COEFS | BANK_FLAG_HAS_CAL;
    let a_offset = if amplitude == 0.0 {
        flags |= BANK_FLAG_ZERO_A;
        0
    } else {
        push_f64(&mut out, &[amplitude])
    };
    let b_offset = if phase == 0.0 {
        flags |= BANK_FLAG_ZERO_B;
        0
    } else {
        push_f64(&mut out, &[phase])
    };
    let m_offset = push_i16(&mut out, multipliers);
    let coef_offset = push_f64(&mut out, coefficients);
    let cal_b_offset = if cal_bias == 0.0 {
        flags |= BANK_FLAG_ZERO_CAL_B;
        0
    } else {
        push_f64(&mut out, &[cal_bias])
    };
    let partials_offset = push_f64(&mut out, partials);
    write_u64(&mut out, 80, a_offset);
    write_u64(&mut out, 88, b_offset);
    write_u64(&mut out, 96, m_offset);
    write_u64(&mut out, 104, coef_offset);
    write_u64(&mut out, 112, cal_b_offset);
    write_u64(&mut out, 120, partials_offset);
    finish_bank(out, 1, flags)
}

/// One synthetic ELP section.
#[derive(Clone)]
pub struct SectionSpec {
    pub series_id: u16,
    pub coordinate: u8,
    pub kind: u8,
    pub arg_count: u8,
    pub arg_max_power: u8,
    pub arg_ids: [u8; ARG_COUNT],
    pub coef_count: u8,
    pub cal_kind: u8,
    pub cal_count: u8,
    pub cal_param_ids: [u8; 8],
    pub has_period: bool,
    pub bank_mode: u8,
    pub payload: Vec<u8>,
}

/// Places up to `ARG_COUNT` argument ids into a zero-padded array.
pub fn arg_ids(ids: &[u8]) -> [u8; ARG_COUNT] {
    let mut out = [0_u8; ARG_COUNT];
    out[..ids.len()].copy_from_slice(ids);
    out
}

/// A main-problem section with zeroed term planes.
pub fn main_section(series_id: u16, coordinate: u8, kind: u8) -> SectionSpec {
    SectionSpec {
        series_id,
        coordinate,
        kind,
        arg_count: 4,
        arg_max_power: 4,
        arg_ids: arg_ids(&[
            argument_id::D,
            argument_id::LP,
            argument_id::L,
            argument_id::F,
        ]),
        coef_count: 6,
        cal_kind: calibration_kind::ELP82B_MAIN,
        cal_count: 5,
        cal_param_ids: [
            calibration_param_id::DELNU,
            calibration_param_id::DELNP,
            calibration_param_id::DELG,
            calibration_param_id::DELE,
            calibration_param_id::DELEP,
            0,
            0,
            0,
        ],
        has_period: false,
        bank_mode: BankMode::MultiArg.id(),
        payload: multi_arg_bank(0.0, 0.0, &[0; 4], &[0.0; 6], 0.0, &[0.0; 5]),
    }
}

/// A one-term perturbation section with a zero cosine plane (`ZERO_C`).
pub fn linear_section(
    series_id: u16,
    coordinate: u8,
    phi0: f64,
    phi1: f64,
    amplitude: f64,
) -> SectionSpec {
    SectionSpec {
        series_id,
        coordinate,
        kind: SeriesKind::Sine.id(),
        arg_count: 1,
        arg_max_power: 1,
        arg_ids: arg_ids(&[argument_id::D]),
        coef_count: 0,
        cal_kind: calibration_kind::NONE,
        cal_count: 0,
        cal_param_ids: [0; 8],
        has_period: false,
        bank_mode: BankMode::LinearPerTerm.id(),
        payload: linear_bank(phi0, phi1, amplitude, 0.0),
    }
}

/// Serialises a v6 ELP container from the given sections.
pub fn build(mut sections: Vec<SectionSpec>, validity: (f64, f64)) -> Vec<u8> {
    sections.sort_by_key(|section| (body_id::MOON, section.coordinate, section.series_id, 0_u8));

    let table_len = SECTION_LEN * sections.len();
    let mut cursor = HEADER_LEN + table_len;
    let mut offsets = Vec::with_capacity(sections.len());
    for section in &sections {
        cursor = align64(cursor);
        offsets.push(cursor);
        cursor += section.payload.len();
    }
    let content_len = align64(cursor);
    let mut bytes = vec![0_u8; content_len];

    bytes[..8].copy_from_slice(&MAGIC);
    write_u16(&mut bytes, 8, FORMAT_VERSION_V6);
    write_u16(&mut bytes, 10, HEADER_LEN as u16);
    bytes[12..16].copy_from_slice(&ENDIANNESS_MARKER.to_le_bytes());
    write_u16(&mut bytes, 20, theory_id::ELP2000_82B);
    write_u64(&mut bytes, 24, content_len as u64);
    write_u64(&mut bytes, 32, HEADER_LEN as u64);
    write_u64(&mut bytes, 40, table_len as u64);
    bytes[48..52].copy_from_slice(&(sections.len() as u32).to_le_bytes());

    for (index, section) in sections.iter().enumerate() {
        let base = HEADER_LEN + index * SECTION_LEN;
        write_u16(&mut bytes, base, body_id::MOON);
        bytes[base + 2] = 0; // frame_scheme: Octant legacy frame id
        bytes[base + 3] = 2; // LBR
        write_u16(&mut bytes, base + 4, 4); // arcsec + km
        bytes[base + 6] = 1; // TDB
        bytes[base + 7] = section.kind;
        write_u16(&mut bytes, base + 8, TermSchema::UniversalV6.id());
        bytes[base + 10] = octant_data::ids::BankKind::Analytical.id();
        bytes[base + 11] = section.coordinate;
        write_u32(&mut bytes, base + 12, u32::from(FRAME.id()));
        write_f64(&mut bytes, base + 16, validity.0);
        write_f64(&mut bytes, base + 24, validity.1);
        write_u64(&mut bytes, base + 32, offsets[index] as u64);
        write_u64(&mut bytes, base + 40, section.payload.len() as u64);
        write_u64(&mut bytes, base + 48, 1);
        write_u32(&mut bytes, base + 64, u32::from(section.series_id));
        write_u16(&mut bytes, base + 68, u16::from(section.bank_mode));
        bytes[base + 71] = TimeUnit::Century.id();
        bytes[base + 80] = section.arg_count;
        bytes[base + 81] = section.coef_count;
        bytes[base + 82] = arg_set::ELP2000_82B;
        bytes[base + 83] = param_set::ELP82B_DE200;
        bytes[base + 84..base + 101].copy_from_slice(&section.arg_ids);
        bytes[base + 101] = section.arg_max_power;
        bytes[base + 102] = section.cal_kind;
        bytes[base + 103] = section.cal_count;
        bytes[base + 104] = u8::from(section.has_period);
        bytes[base + 105..base + 113].copy_from_slice(&section.cal_param_ids);

        bytes[offsets[index]..offsets[index] + section.payload.len()]
            .copy_from_slice(&section.payload);
    }

    seal_v6(&mut bytes, content_len);
    bytes
}
