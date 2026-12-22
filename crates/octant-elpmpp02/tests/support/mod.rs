//! Shared helpers for the ELP/MPP02 integration tests.
//!
//! Provides an independent v6 synthetic container builder (multi-argument
//! `OCTBANK5` sections) and paths to the fetch-only converted containers.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use octant_data::ids::TermSchema;
use octant_data::{
    ANALYTICAL_BANK_MAGIC, BANK_FLAG_MULTI_ARG, BANK_FLAG_ZERO_A, BANK_FLAG_ZERO_B, CHUNK_SIZE,
    ENDIANNESS_MARKER, FORMAT_VERSION_V6, HEADER_FLAG_CHUNKED_SHA256, HEADER_LEN, MAGIC,
    ROOT_DOMAIN, SCHEMA6_BANK_HEADER_LEN, SCHEMA6_BANK_VERSION, SECTION_LEN, sha256,
};
use octant_elpmpp02::Variant;

/// Resolves the converted container for one variant.
///
/// Order: `OCTANT_ELPMPP02_LLR_FILE`/`OCTANT_ELPMPP02_DE405_FILE`,
/// `OCTANT_ELPMPP02_DIR/<variant file>`, then
/// `OCTANT_ELPMPP02_FILE` for the default LLR variant.
pub fn data_path(variant: Variant) -> Option<PathBuf> {
    let specific = match variant {
        Variant::Llr => "OCTANT_ELPMPP02_LLR_FILE",
        Variant::De405 => "OCTANT_ELPMPP02_DE405_FILE",
    };
    if let Some(path) = std::env::var_os(specific) {
        return Some(PathBuf::from(path));
    }
    if let Some(dir) = std::env::var_os("OCTANT_ELPMPP02_DIR") {
        let path = PathBuf::from(dir).join(variant.file_name());
        if path.is_file() {
            return Some(path);
        }
    }
    if variant == Variant::Llr {
        if let Some(path) = std::env::var_os("OCTANT_ELPMPP02_FILE") {
            return Some(PathBuf::from(path));
        }
    }
    None
}

/// Whether required-data mode is enabled.
pub fn require_data() -> bool {
    std::env::var("OCTANT_REQUIRE_DATA").is_ok_and(|value| !value.is_empty() && value != "0")
}

/// Skips when the fetch-only ELP/MPP02 data are absent.
///
/// The coefficients are fetch-only (no explicit licence), so
/// `OCTANT_REQUIRE_DATA=1` (used by CI for committed data) must not turn
/// their absence into a failure. A failure is raised only when the caller
/// explicitly configured an ELP/MPP02 data path via the environment but the
/// file is missing or unreadable.
pub fn skip_or_fail(message: impl AsRef<str>) {
    let message = message.as_ref();
    let configured = [
        "OCTANT_ELPMPP02_FILE",
        "OCTANT_ELPMPP02_LLR_FILE",
        "OCTANT_ELPMPP02_DE405_FILE",
        "OCTANT_ELPMPP02_DIR",
    ]
    .iter()
    .any(|name| std::env::var_os(name).is_some());
    assert!(
        !(configured && require_data()),
        "configured ELP/MPP02 test data is missing: {message}"
    );
    eprintln!("skipping: {message}");
}

/// Loads a synthetic test container from a leaked byte vector.
pub fn parse_synthetic(bytes: Vec<u8>) -> &'static [u8] {
    Box::leak(bytes.into_boxed_slice())
}

/// One synthetic section.
#[derive(Clone, Debug)]
pub struct SectionSpec {
    pub series_id: u16,
    pub coordinate: u8,
    pub alpha: u8,
    pub kind: u8,
    pub arg_count: u8,
    pub amplitudes: Vec<f64>,
    pub phases: Vec<f64>,
    /// Argument-major `i16` multipliers (`arg_count * count`).
    pub multipliers: Vec<i16>,
    pub variant: Variant,
}

impl SectionSpec {
    /// Main-problem section: four Delaunay arguments, `alpha = 0`.
    pub fn main(
        coordinate: u8,
        amplitudes: Vec<f64>,
        phases: Vec<f64>,
        multipliers: Vec<i16>,
        variant: Variant,
    ) -> Self {
        Self {
            series_id: 1,
            coordinate,
            alpha: 0,
            kind: if coordinate == 3 { 3 } else { 2 },
            arg_count: 4,
            amplitudes,
            phases,
            multipliers,
            variant,
        }
    }

    /// Perturbation section: thirteen arguments plus time power.
    pub fn perturbation(
        coordinate: u8,
        time_power: u8,
        amplitudes: Vec<f64>,
        phases: Vec<f64>,
        multipliers: Vec<i16>,
        variant: Variant,
    ) -> Self {
        Self {
            series_id: 2 + u16::from(time_power),
            coordinate,
            alpha: time_power,
            kind: 2,
            arg_count: 13,
            amplitudes,
            phases,
            multipliers,
            variant,
        }
    }
}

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

fn align64(value: usize) -> usize {
    value.div_ceil(64) * 64
}

/// Builds one multi-argument `OCTBANK5` bank.
pub fn multi_arg_bank(spec: &SectionSpec) -> Vec<u8> {
    let count = spec.amplitudes.len();
    assert_eq!(spec.phases.len(), count);
    assert_eq!(spec.multipliers.len(), count * usize::from(spec.arg_count));
    let mut out = vec![0_u8; SCHEMA6_BANK_HEADER_LEN];
    let mut flags = BANK_FLAG_MULTI_ARG;
    let zero_a = spec.amplitudes.iter().all(|value| *value == 0.0);
    let zero_b = spec.phases.iter().all(|value| *value == 0.0);
    let a_offset = if zero_a {
        flags |= BANK_FLAG_ZERO_A;
        0
    } else {
        let start = align64(out.len());
        out.resize(start, 0);
        for value in &spec.amplitudes {
            out.extend_from_slice(&value.to_le_bytes());
        }
        start as u64
    };
    let b_offset = if zero_b {
        flags |= BANK_FLAG_ZERO_B;
        0
    } else {
        let start = align64(out.len());
        out.resize(start, 0);
        for value in &spec.phases {
            out.extend_from_slice(&value.to_le_bytes());
        }
        start as u64
    };
    let m_offset = {
        let start = align64(out.len());
        out.resize(start, 0);
        for value in &spec.multipliers {
            out.extend_from_slice(&value.to_le_bytes());
        }
        start as u64
    };
    let bank_len = align64(out.len());
    out.resize(bank_len, 0);
    out[..8].copy_from_slice(&ANALYTICAL_BANK_MAGIC);
    write_u64(&mut out, 8, flags);
    write_u64(&mut out, 16, count as u64);
    write_u64(&mut out, 80, a_offset);
    write_u64(&mut out, 88, b_offset);
    write_u64(&mut out, 96, m_offset);
    write_u64(&mut out, 136, bank_len as u64);
    write_u16(&mut out, 144, SCHEMA6_BANK_VERSION);
    out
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

/// Builds a complete v6 container from synthetic sections.
///
/// Sections are sorted by the container key. All sections must use the same
/// variant.
pub fn build(mut sections: Vec<SectionSpec>, validity: (f64, f64)) -> Vec<u8> {
    sections.sort_by_key(|section| (12_u16, section.coordinate, section.series_id, section.alpha));
    let table_len = SECTION_LEN * sections.len();
    let mut cursor = HEADER_LEN + table_len;
    let mut payloads = Vec::with_capacity(sections.len());
    let mut offsets = Vec::with_capacity(sections.len());
    for section in &sections {
        cursor = align64(cursor);
        offsets.push(cursor);
        let bank = multi_arg_bank(section);
        cursor += bank.len();
        payloads.push(bank);
    }
    let content_len = align64(cursor);
    let mut bytes = vec![0_u8; content_len];
    bytes[..8].copy_from_slice(&MAGIC);
    write_u16(&mut bytes, 8, FORMAT_VERSION_V6);
    write_u16(&mut bytes, 10, HEADER_LEN as u16);
    bytes[12..16].copy_from_slice(&ENDIANNESS_MARKER.to_le_bytes());
    write_u16(&mut bytes, 20, 11);
    write_u64(&mut bytes, 24, content_len as u64);
    write_u64(&mut bytes, 32, HEADER_LEN as u64);
    write_u64(&mut bytes, 40, table_len as u64);
    bytes[48..52].copy_from_slice(&(sections.len() as u32).to_le_bytes());

    for (index, section) in sections.iter().enumerate() {
        let base = HEADER_LEN + index * SECTION_LEN;
        write_u16(&mut bytes, base, 12);
        bytes[base + 2] = 0;
        bytes[base + 3] = 2;
        write_u16(&mut bytes, base + 4, 4);
        bytes[base + 6] = 1;
        bytes[base + 7] = section.kind;
        write_u16(&mut bytes, base + 8, TermSchema::UniversalV6.id());
        bytes[base + 10] = 1;
        bytes[base + 11] = section.coordinate;
        write_u32(&mut bytes, base + 12, 4);
        write_f64(&mut bytes, base + 16, validity.0);
        write_f64(&mut bytes, base + 24, validity.1);
        write_u64(&mut bytes, base + 32, offsets[index] as u64);
        write_u64(&mut bytes, base + 40, payloads[index].len() as u64);
        write_u64(&mut bytes, base + 48, section.amplitudes.len() as u64);
        write_u32(&mut bytes, base + 64, u32::from(section.series_id));
        write_u16(&mut bytes, base + 68, 3);
        bytes[base + 70] = section.alpha;
        bytes[base + 71] = 2;
        bytes[base + 80] = section.arg_count;
        bytes[base + 82] = 2;
        bytes[base + 83] = section.variant.param_set();
        for slot in 0..usize::from(section.arg_count) {
            bytes[base + 84 + slot] = slot as u8;
        }
        bytes[base + 101] = 4;
        bytes[offsets[index]..offsets[index] + payloads[index].len()]
            .copy_from_slice(&payloads[index]);
    }
    seal_v6(&mut bytes, content_len);
    bytes
}

/// A minimal valid container: three main sections (longitude term with
/// multiplier `l`, zero latitude, constant distance) and a one-term
/// perturbation per coordinate at `alpha = 0`.
pub fn minimal_sections(variant: Variant) -> Vec<SectionSpec> {
    // Main longitude: 1000" * sin(l).
    let mut lon_mult = vec![0_i16; 4];
    lon_mult[2] = 1; // canonical arg 2 = l
    // Main latitude: constant 0 (all-zero plane).
    let lat_mult = vec![0_i16; 4];
    // Main distance: constant 1 km (cosine section, multiplier 0).
    let dist_mult = vec![0_i16; 4];
    // Perturbation longitude: 10" * sin(B + 2*D), B = 0.25.
    let mut pert_mult = vec![0_i16; 13];
    pert_mult[0] = 2;
    vec![
        SectionSpec::main(1, vec![1000.0], vec![0.0], lon_mult, variant),
        SectionSpec::main(2, vec![0.0], vec![0.0], lat_mult, variant),
        SectionSpec::main(3, vec![1.0], vec![0.0], dist_mult, variant),
        SectionSpec::perturbation(1, 0, vec![10.0], vec![0.25], pert_mult, variant),
        SectionSpec::perturbation(2, 0, vec![0.0], vec![0.5], vec![0; 13], variant),
        SectionSpec::perturbation(3, 0, vec![0.0], vec![0.5], vec![0; 13], variant),
    ]
}

/// File name for tests that need a path; not the real data.
pub fn dummy_path() -> &'static Path {
    Path::new("/nonexistent/elpmpp02.octant")
}
