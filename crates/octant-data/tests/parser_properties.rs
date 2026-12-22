//! Deterministic property and mutation tests for [`Container::parse`].
//!
//! The parser is the trust boundary for `.octant` files: it must return `Ok`
//! or a typed `Err` for every byte sequence, never panic, never walk an
//! unchecked offset, and never allocate or loop without a bound. These tests
//! use a small, self-contained synthetic schema-6 revision-3 container and a
//! fixed xorshift64* generator, so failures are reproducible without external
//! crates or a clock.

use std::panic::{AssertUnwindSafe, catch_unwind};

use octant_data::ids::{BankKind, BankMode, SeriesKind, TermSchema, TimeUnit, theory_id};
use octant_data::{
    AUX_BANK_HEADER_LEN, AUX_BANK_MAGIC, AUX_BANK_VERSION, BANK_FLAG_INTERLEAVED_SC,
    BANK_FLAG_LINEAR, BANK_FLAG_PER_TERM_PHI, BANK_FLAG_SHARED_TABLE, BANK_FLAG_ZERO_C,
    BANK_FLAG_ZERO_S, CHUNK_SIZE, Container, ENDIANNESS_MARKER, FORMAT_VERSION_V6,
    HEADER_FLAG_CHUNKED_SHA256, HEADER_LEN, MAGIC, ROOT_DOMAIN, SCHEMA6_BANK_HEADER_LEN,
    SCHEMA6_BANK_VERSION, SECTION_LEN_V2, SHARED_BANK_MAGIC, STAR_PAYLOAD_MAGIC,
    STAR_PAYLOAD_VERSION, Schema6View, StarCatalogBank, TermView, Verify,
};

const VALIDITY: (f64, f64) = (2_400_000.0, 2_500_000.0);
const TERMS: [(f64, f64, f64, f64); 2] = [
    // (phi0, phi1, S, C)
    (-1.5, 0.5, 0.0, -1.0),
    (0.25, -0.125, 0.0, 0.5),
];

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

fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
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
    let total_len = align(chunk_table_offset + digests.len() * 32, 64);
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

/// Builds a linear per-term schema-6 revision-3 bank.
fn linear_per_term_bank(terms: &[(f64, f64, f64, f64)]) -> Vec<u8> {
    let count = terms.len();
    let mut bytes = vec![0_u8; SCHEMA6_BANK_HEADER_LEN];
    let mut plane = |values: Vec<f64>| -> usize {
        let start = align(bytes.len(), 64);
        bytes.resize(start, 0);
        for value in values {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        start
    };
    let s = plane(terms.iter().map(|term| term.2).collect());
    let c = plane(terms.iter().map(|term| term.3).collect());
    let phi0 = plane(terms.iter().map(|term| term.0).collect());
    let phi1 = plane(terms.iter().map(|term| term.1).collect());
    let bank_len = align(bytes.len(), 64);
    bytes.resize(bank_len, 0);

    bytes[..8].copy_from_slice(&SHARED_BANK_MAGIC);
    write_u64(
        &mut bytes,
        8,
        octant_data::BANK_FLAG_LINEAR | octant_data::BANK_FLAG_PER_TERM_PHI,
    );
    write_u64(&mut bytes, 16, count as u64);
    write_u64(&mut bytes, 40, s as u64);
    write_u64(&mut bytes, 48, c as u64);
    write_u64(&mut bytes, 64, phi0 as u64);
    write_u64(&mut bytes, 72, phi1 as u64);
    write_u64(&mut bytes, 136, bank_len as u64);
    write_u16(&mut bytes, 144, SCHEMA6_BANK_VERSION);
    bytes
}

/// Builds one valid v2 container with a single linear section and metadata.
fn valid_container(metadata: &[u8]) -> Vec<u8> {
    let bank = linear_per_term_bank(&TERMS);
    let bank_offset = align(HEADER_LEN + SECTION_LEN_V2, 64);
    let terms_end = bank_offset + bank.len();
    let (metadata_offset, total_len) = if metadata.is_empty() {
        (0, terms_end)
    } else {
        let offset = align(terms_end, 8);
        (offset, align(offset + metadata.len(), 64))
    };

    let mut bytes = vec![0_u8; total_len];
    bytes[..8].copy_from_slice(&MAGIC);
    write_u16(&mut bytes, 8, FORMAT_VERSION_V6);
    write_u16(&mut bytes, 10, HEADER_LEN as u16);
    write_u32(&mut bytes, 12, ENDIANNESS_MARKER);
    write_u32(
        &mut bytes,
        16,
        u32::from(!metadata.is_empty()) | HEADER_FLAG_CHUNKED_SHA256,
    );
    write_u16(&mut bytes, 20, theory_id::ELP2000_82B);
    write_u64(&mut bytes, 24, total_len as u64);
    write_u64(&mut bytes, 32, HEADER_LEN as u64);
    write_u64(&mut bytes, 40, SECTION_LEN_V2 as u64);
    write_u32(&mut bytes, 48, 1);

    let base = HEADER_LEN;
    write_u16(&mut bytes, base, 12);
    bytes[base + 2] = 0;
    bytes[base + 3] = 1;
    write_u16(&mut bytes, base + 4, 1);
    bytes[base + 6] = 1;
    bytes[base + 7] = SeriesKind::Sine.id();
    write_u16(&mut bytes, base + 8, TermSchema::UniversalV6.id());
    bytes[base + 10] = octant_data::ids::BankKind::Analytical.id();
    bytes[base + 11] = 1;
    bytes[base + 12..base + 16].copy_from_slice(&1_i32.to_le_bytes());
    write_f64(&mut bytes, base + 16, VALIDITY.0);
    write_f64(&mut bytes, base + 24, VALIDITY.1);
    write_u64(&mut bytes, base + 32, bank_offset as u64);
    write_u64(&mut bytes, base + 40, bank.len() as u64);
    write_u64(&mut bytes, base + 48, TERMS.len() as u64);
    write_u16(
        &mut bytes,
        base + 68,
        u16::from(BankMode::LinearPerTerm.id()),
    );
    bytes[base + 71] = TimeUnit::Millennium.id();

    bytes[bank_offset..bank_offset + bank.len()].copy_from_slice(&bank);
    if !metadata.is_empty() {
        write_u64(&mut bytes, 88, metadata_offset as u64);
        write_u64(&mut bytes, 96, metadata.len() as u64);
        bytes[metadata_offset..metadata_offset + metadata.len()].copy_from_slice(metadata);
    }
    seal_v5(&mut bytes, total_len);
    bytes
}

/// Builds a per-term linear bank with both amplitude planes logically zero.
fn rev3_zero_per_term_bank() -> Vec<u8> {
    let mut bytes = vec![0_u8; SCHEMA6_BANK_HEADER_LEN];
    let mut push_plane = |values: &[f64]| -> usize {
        let start = align(bytes.len(), 64);
        bytes.resize(start, 0);
        for value in values {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        start
    };
    let phi0 = push_plane(&[0.25]);
    let phi1 = push_plane(&[0.5]);
    let bank_len = align(bytes.len(), 64);
    bytes.resize(bank_len, 0);
    bytes[..8].copy_from_slice(&SHARED_BANK_MAGIC);
    write_u64(
        &mut bytes,
        8,
        BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI | BANK_FLAG_ZERO_S | BANK_FLAG_ZERO_C,
    );
    write_u64(&mut bytes, 16, 1);
    write_u64(&mut bytes, 64, phi0 as u64);
    write_u64(&mut bytes, 72, phi1 as u64);
    write_u64(&mut bytes, 136, bank_len as u64);
    write_u16(&mut bytes, 144, SCHEMA6_BANK_VERSION);
    bytes
}

/// Builds a shared linear bank with an interleaved pair plane and a `u16`
/// index plane. `args_absolute` is the absolute file offset of the table.
fn rev3_interleaved_shared_bank(args_absolute: u64) -> Vec<u8> {
    let mut bytes = vec![0_u8; SCHEMA6_BANK_HEADER_LEN];
    // Body-level table: one `(phi0, phi1)` pair directly after the header.
    bytes.resize(SCHEMA6_BANK_HEADER_LEN + 16, 0);
    write_f64(&mut bytes, SCHEMA6_BANK_HEADER_LEN, 0.25);
    write_f64(&mut bytes, SCHEMA6_BANK_HEADER_LEN + 8, 1.5);
    let pair = align(bytes.len(), 64);
    bytes.resize(pair, 0);
    bytes.extend_from_slice(&1.5_f64.to_le_bytes());
    bytes.extend_from_slice(&(-2.5_f64).to_le_bytes());
    let index = align(bytes.len(), 64);
    bytes.resize(index, 0);
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    let bank_len = align(bytes.len(), 64);
    bytes.resize(bank_len, 0);
    bytes[..8].copy_from_slice(&SHARED_BANK_MAGIC);
    write_u64(
        &mut bytes,
        8,
        BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE | BANK_FLAG_INTERLEAVED_SC,
    );
    write_u64(&mut bytes, 16, 1);
    write_u64(&mut bytes, 24, args_absolute);
    write_u64(&mut bytes, 32, 1);
    write_u64(&mut bytes, 40, pair as u64);
    write_u64(&mut bytes, 48, 0);
    write_u64(&mut bytes, 56, index as u64);
    write_u64(&mut bytes, 136, bank_len as u64);
    write_u16(&mut bytes, 144, SCHEMA6_BANK_VERSION);
    bytes
}

/// Builds a rev3 container with a zero-plane per-term section and an
/// interleaved shared-table section, exercising the new layouts during
/// mutation tests.
fn rev3_feature_container() -> Vec<u8> {
    let table_len = 2 * SECTION_LEN_V2;
    let first_offset = align(HEADER_LEN + table_len, 64);
    let first_bank = rev3_zero_per_term_bank();
    let second_offset = align(first_offset + first_bank.len(), 64);
    let second_bank =
        rev3_interleaved_shared_bank((second_offset + SCHEMA6_BANK_HEADER_LEN) as u64);
    let total_len = align(second_offset + second_bank.len(), 64);
    let mut bytes = vec![0_u8; total_len];
    bytes[..8].copy_from_slice(&MAGIC);
    write_u16(&mut bytes, 8, FORMAT_VERSION_V6);
    write_u16(&mut bytes, 10, HEADER_LEN as u16);
    write_u32(&mut bytes, 12, ENDIANNESS_MARKER);
    write_u32(&mut bytes, 16, HEADER_FLAG_CHUNKED_SHA256);
    write_u16(&mut bytes, 20, theory_id::ELP2000_82B);
    write_u64(&mut bytes, 24, total_len as u64);
    write_u64(&mut bytes, 32, HEADER_LEN as u64);
    write_u64(&mut bytes, 40, table_len as u64);
    write_u32(&mut bytes, 48, 2);

    let sections = [
        (
            10_u16,
            1_u8,
            first_offset,
            first_bank.len(),
            BankMode::LinearPerTerm,
        ),
        (
            11,
            2,
            second_offset,
            second_bank.len(),
            BankMode::LinearShared,
        ),
    ];
    for (index, (body, coordinate, offset, bank_len, bank_mode)) in sections.into_iter().enumerate()
    {
        let base = HEADER_LEN + index * SECTION_LEN_V2;
        write_u16(&mut bytes, base, body);
        bytes[base + 2] = 0;
        bytes[base + 3] = 1;
        write_u16(&mut bytes, base + 4, 1);
        bytes[base + 6] = 1;
        bytes[base + 7] = SeriesKind::Sine.id();
        write_u16(&mut bytes, base + 8, TermSchema::UniversalV6.id());
        bytes[base + 10] = octant_data::ids::BankKind::Analytical.id();
        bytes[base + 11] = coordinate;
        bytes[base + 12..base + 16].copy_from_slice(&1_i32.to_le_bytes());
        write_f64(&mut bytes, base + 16, VALIDITY.0);
        write_f64(&mut bytes, base + 24, VALIDITY.1);
        write_u64(&mut bytes, base + 32, offset as u64);
        write_u64(&mut bytes, base + 40, bank_len as u64);
        write_u64(&mut bytes, base + 48, 1);
        write_u16(&mut bytes, base + 68, u16::from(bank_mode.id()));
        bytes[base + 71] = TimeUnit::Millennium.id();
    }
    bytes[first_offset..first_offset + first_bank.len()].copy_from_slice(&first_bank);
    bytes[second_offset..second_offset + second_bank.len()].copy_from_slice(&second_bank);
    seal_v5(&mut bytes, total_len);
    bytes
}

/// Builds a valid v6 container with one `OCTAUX1` star catalog section
/// (`aux_kind = 4`, `aux_schema = 1`, payload `OCTSTR1`, one record at J2000).
fn star_seed() -> Vec<u8> {
    let bank_offset = HEADER_LEN + SECTION_LEN_V2;
    let payload_offset = bank_offset + AUX_BANK_HEADER_LEN;
    let payload_len = 256_usize;
    let bank_len = AUX_BANK_HEADER_LEN + payload_len;
    let chunk_table_offset = align(bank_offset + bank_len, 64);
    let mut bytes = vec![0_u8; chunk_table_offset];

    bytes[..8].copy_from_slice(&MAGIC);
    write_u16(&mut bytes, 8, FORMAT_VERSION_V6);
    write_u16(&mut bytes, 10, HEADER_LEN as u16);
    write_u32(&mut bytes, 12, ENDIANNESS_MARKER);
    write_u32(&mut bytes, 16, HEADER_FLAG_CHUNKED_SHA256);
    write_u16(&mut bytes, 20, 1);
    write_u64(&mut bytes, 24, chunk_table_offset as u64);
    write_u64(&mut bytes, 32, HEADER_LEN as u64);
    write_u64(&mut bytes, 40, SECTION_LEN_V2 as u64);
    write_u32(&mut bytes, 48, 1);

    let section = HEADER_LEN;
    write_u16(&mut bytes, section + 8, TermSchema::UniversalV6.id());
    bytes[section + 10] = BankKind::AuxTable.id();
    write_f64(&mut bytes, section + 16, 2_451_545.0);
    write_f64(&mut bytes, section + 24, 2_451_545.0);
    write_u64(&mut bytes, section + 32, bank_offset as u64);
    write_u64(&mut bytes, section + 40, bank_len as u64);
    write_u64(&mut bytes, section + 48, 1);
    write_u32(&mut bytes, section + 64, 5);
    write_u16(&mut bytes, section + 68, 4);

    let bank = &mut bytes[bank_offset..];
    bank[..8].copy_from_slice(&AUX_BANK_MAGIC);
    write_u16(bank, 8, AUX_BANK_VERSION);
    write_u16(bank, 10, AUX_BANK_HEADER_LEN as u16);
    write_u16(bank, 12, u16::from(BankKind::AuxTable.id()));
    write_u16(bank, 14, 4);
    write_u16(bank, 16, 1);
    write_u32(bank, 20, 1);
    write_u64(bank, 24, bank_len as u64);
    write_u64(bank, 32, AUX_BANK_HEADER_LEN as u64);
    write_u64(bank, 40, payload_len as u64);

    let payload = &mut bytes[payload_offset..payload_offset + payload_len];
    payload[..8].copy_from_slice(&STAR_PAYLOAD_MAGIC);
    write_u16(payload, 8, STAR_PAYLOAD_VERSION);
    write_u16(payload, 10, 128);
    write_u16(payload, 16, 1);
    write_u16(payload, 18, 1);
    write_u16(payload, 20, 1);
    write_u16(payload, 22, 1);
    write_u32(payload, 24, 1);
    write_u64(payload, 32, 128);
    write_u64(payload, 40, 128);
    write_f64(payload, 72, 43_200.0);
    write_f64(payload, 80, 43_200.0);
    write_u64(payload, 128, 32_349);
    write_f64(payload, 136, 1.0);
    write_f64(payload, 144, 0.5);
    write_f64(payload, 168, 0.1);
    write_f64(payload, 192, 43_200.0);

    seal_v5(&mut bytes, chunk_table_offset);
    bytes
}

/// Small deterministic xorshift64* generator: no clock, no OS entropy.
struct XorShift {
    state: u64,
}

impl XorShift {
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 1 } else { seed },
        }
    }

    fn next(&mut self) -> u64 {
        let mut value = self.state;
        value ^= value >> 12;
        value ^= value << 25;
        value ^= value >> 27;
        self.state = value;
        value.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
}

/// Parses and, if accepted, walks every public accessor. Returns `false` if a
/// panic escaped either the parser or an accessor.
fn parse_and_walk(bytes: &[u8], verify: Verify) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        if let Ok(container) = Container::parse(bytes, verify) {
            walk_container(&container);
        }
    }))
    .is_ok()
}

fn walk_container(container: &Container<'_>) {
    let _ = container.header();
    let _ = container.metadata();
    let _ = container.has_body(1);
    let _ = container.has_body(u16::MAX);
    let _ = container.body_validity(1);
    for index in 0..=container.section_count() {
        if let Some(section) = container.section(index) {
            let _ = section.key();
            let _ = section.time_unit();
            let _ = section.bank_mode();
            let _ = container.find(section.body_id, section.coordinate, section.alpha);
            let _ = container.find_series(
                section.body_id,
                section.coordinate,
                section.series_id,
                section.alpha,
            );
            if let Ok(view) = section.terms_view() {
                walk_terms(&view);
            }
            let _ = section.schema6_bank();
        }
    }
    for section in container.sections() {
        let _ = section.body_id;
        let _ = container.sections_for_body(section.body_id).count();
        let _ = section.aux_bank();
        let _ = section.star_catalog();
        let _ = section.pck_bank();
        if let Ok(bank) = section.star_catalog() {
            walk_star_bank(&bank);
        }
    }
    let _ = container.star_catalog();
    for index in 0..=container.section_count() {
        let _ = container.aux_bank(index);
        let _ = container.pck_bank(index);
    }
    for section in container.services() {
        let _ = section.aux_bank();
        if let Ok(aux) = section.aux_bank() {
            let _ = aux.star_catalog();
            let _ = aux.pck_orientation();
            let _ = aux.aux_index();
            let _ = aux.extension();
            if let Ok(bank) = aux.star_catalog() {
                walk_star_bank(&bank);
            }
        }
    }
}

fn walk_star_bank(bank: &StarCatalogBank<'_>) {
    let _ = bank.len();
    let _ = bank.entry_count();
    let _ = bank.is_empty();
    let _ = bank.epoch_bounds();
    let _ = bank.raw_bytes();
    let _ = bank.name_pool();
    for index in 0..=bank.len() {
        let _ = bank.get(index);
        let _ = bank.source_id(index);
        if let Some(record) = bank.get(index) {
            let _ = record.index;
            let _ = record.source_id;
            let _ = record.ra_rad;
            let _ = record.dec_rad;
            let _ = record.pm_ra_cosdec_rad_per_year;
            let _ = record.pm_dec_rad_per_year;
            let _ = record.parallax_arcsec;
            let _ = record.radial_velocity_km_per_s;
            let _ = record.ref_epoch.day;
            let _ = record.ref_epoch.sec;
            let _ = record.ref_epoch.jd_tdb();
            let _ = record.flags;
            let _ = record.name;
            let _ = record.has_rv();
            let _ = record.has_name();
            let _ = record.catalog_kind();
            let _ = bank.find_index(record.source_id);
            let _ = bank.find_by_source_id(record.source_id);
        }
    }
    let _ = bank.find_index(0);
    let _ = bank.find_index(u64::MAX);
    let _ = bank.find_by_source_id(0);
    let _ = bank.find_by_source_id(u64::MAX);
    for record in bank.iter() {
        let _ = record.source_id;
    }
}

fn walk_terms(view: &TermView<'_>) {
    if let TermView::Schema6(bank) = view {
        let _ = bank.revision();
        let _ = bank.is_multi_arg();
        match bank.view() {
            Schema6View::Linear(view) => {
                let _ = view.has_shared_table();
                let _ = view.has_per_term_phases();
                let _ = view.has_sine_plane();
                let _ = view.has_cosine_plane();
                let _ = view.is_interleaved_sc();
                let _ = view.pair_plane();
                if let Some(pair) = view.pair_plane() {
                    for index in 0..=pair.len() {
                        let _ = pair.get(index);
                    }
                    let _ = pair.as_slice();
                    let _ = pair.is_zero();
                    let _ = pair.iter().take(4).count();
                }
                if let Some(indices) = view.index_plane() {
                    for index in 0..=indices.len() {
                        let _ = indices.get(index);
                    }
                    let _ = indices.as_slice();
                    let _ = indices.as_bytes();
                }
                for plane in [
                    view.sine_plane(),
                    view.cosine_plane(),
                    view.phase0_plane(),
                    view.phase1_plane(),
                ] {
                    let _ = plane.is_zero();
                    let _ = plane.as_slice();
                    let _ = plane.as_bytes();
                    let _ = plane.iter().take(4).count();
                    for index in 0..=plane.len() {
                        let _ = plane.get(index);
                    }
                }
                for index in 0..=view.len() {
                    let _ = view.sine(index);
                    let _ = view.cosine(index);
                    let _ = view.argument(index);
                    let _ = view.term(index);
                }
                for argument in 0..=view.argument_count() {
                    let _ = view.shared_argument(argument);
                    let _ = view.argument_index(argument);
                }
            }
            Schema6View::MultiArg(view) => {
                let arg_count = usize::from(view.arg_count());
                let coef_count = usize::from(view.coefficient_count());
                let cal_count = usize::from(view.calibration_count());
                let _ = view.multiplier_plane().as_slice();
                let _ = view.multiplier_plane().as_bytes();
                if let Some(bias) = view.calibration_bias_plane() {
                    let _ = bias.is_zero();
                    let _ = bias.as_slice();
                    let _ = bias.as_bytes();
                    for index in 0..=bias.len() {
                        let _ = bias.get(index);
                    }
                }
                for plane in [
                    Some(view.amplitude_plane()),
                    Some(view.phase_plane()),
                    view.coefficient_plane(),
                    view.calibration_bias_plane(),
                    view.calibration_partial_plane(),
                    view.period_plane(),
                ]
                .into_iter()
                .flatten()
                {
                    let _ = plane.is_zero();
                    let _ = plane.as_slice();
                    let _ = plane.as_bytes();
                    let _ = plane.iter().take(4).count();
                    for index in 0..=plane.len() {
                        let _ = plane.get(index);
                    }
                }
                for index in 0..=view.len() {
                    let _ = view.amplitude(index);
                    let _ = view.phase(index);
                    let _ = view.term(index);
                    let _ = view.period(index);
                    let _ = view.calibration_bias(index);
                    for argument in 0..=arg_count {
                        let _ = view.multiplier(index, argument);
                    }
                    for coef in 0..=coef_count {
                        let _ = view.coefficient(index, coef);
                    }
                    for partial in 0..=cal_count {
                        let _ = view.calibration_partial(index, partial);
                    }
                }
            }
            _ => {}
        }
    }
}

fn write_if_fits(bytes: &mut [u8], offset: usize, value: u64) {
    if offset + 8 <= bytes.len() {
        write_u64(bytes, offset, value);
    }
}

fn mutate(bytes: &mut Vec<u8>, random: &mut XorShift) {
    let operations = 1 + (random.next() as usize) % 6;
    for _ in 0..operations {
        if bytes.is_empty() {
            return;
        }
        let index = (random.next() as usize) % bytes.len();
        match random.next() % 7 {
            0 => bytes[index] ^= 1 << (random.next() % 8),
            1 => bytes[index] = random.next() as u8,
            2 => {
                let length = 1 + (random.next() as usize) % 8;
                let start = index.min(bytes.len().saturating_sub(1));
                for delta in 0..length {
                    let at = start + delta;
                    if at >= bytes.len() {
                        break;
                    }
                    bytes[at] = 0;
                }
            }
            3 => {
                let cut = (random.next() as usize) % (bytes.len() + 1);
                bytes.truncate(cut);
            }
            4 => {
                let source = (random.next() as usize) % bytes.len();
                let length = 1 + (random.next() as usize) % 16;
                for delta in 0..length {
                    let to = index + delta;
                    let from = source + delta;
                    if to >= bytes.len() || from >= bytes.len() {
                        break;
                    }
                    bytes[to] = bytes[from];
                }
            }
            5 => {
                let value = random.next() as u8;
                let length = 1 + (random.next() as usize) % 4;
                for delta in 0..length {
                    let at = index + delta;
                    if at >= bytes.len() {
                        break;
                    }
                    bytes[at] = value;
                }
            }
            _ => {
                let extra = (random.next() as usize) % 33;
                for _ in 0..extra {
                    bytes.push(random.next() as u8);
                }
            }
        }
    }
}

#[test]
fn synthetic_seed_is_valid_and_walkable() {
    let bytes = valid_container(b"{\"citation\":\"property-test\"}");
    let container = Container::parse(&bytes, Verify::Payload).expect("valid synthetic seed");
    assert_eq!(container.section_count(), 1);
    assert_eq!(
        container.metadata(),
        Some(b"{\"citation\":\"property-test\"}".as_slice())
    );
    assert_eq!(container.sections().count(), 1);
    walk_container(&container);
}

#[test]
fn every_prefix_is_accepted_or_a_typed_error() {
    let seed = valid_container(b"{\"citation\":\"prefix-test\"}");
    for end in 0..=seed.len() {
        let bytes = &seed[..end];
        assert!(
            parse_and_walk(bytes, Verify::HeaderOnly),
            "panic at header-only prefix length {end}"
        );
        assert!(
            parse_and_walk(bytes, Verify::Payload),
            "panic at payload prefix length {end}"
        );
    }
}

#[test]
fn structural_field_mutations_never_panic() {
    let seed = valid_container(b"{\"citation\":\"mutation-test\"}");
    let seed_len = seed.len() as u64;
    let container = Container::parse(&seed, Verify::HeaderOnly).expect("valid seed");
    let section_base = HEADER_LEN;
    let bank_base = usize::try_from(container.section(0).expect("section").term_offset)
        .expect("offset fits usize");

    let header_offsets = [
        8usize, 10, 12, 16, 20, 24, 32, 40, 48, 52, 56, 88, 96, 104, 112, 120,
    ];
    let section_offsets = [
        0usize, 2, 3, 4, 6, 7, 8, 10, 11, 12, 16, 24, 32, 40, 48, 56, 60, 64, 68, 70, 71, 72, 76,
        80, 81, 82, 83, 101, 102, 103, 104, 113, 120, 127,
    ];
    let bank_offsets = [
        8usize, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 146, 152,
        160, 168, 176, 184,
    ];

    let mut interesting: Vec<usize> = header_offsets.to_vec();
    interesting.extend(section_offsets.iter().map(|offset| section_base + offset));
    interesting.extend(bank_offsets.iter().map(|offset| bank_base + offset));
    let chunk_table_offset =
        u64::from_le_bytes(seed[120..128].try_into().expect("chunk_table_offset")) as usize;
    interesting.push(chunk_table_offset);
    interesting.push(chunk_table_offset + 1);
    interesting.push(seed.len() - 1);

    let edges = [
        0_u64,
        1,
        7,
        8,
        15,
        16,
        63,
        64,
        127,
        128,
        seed_len.saturating_sub(1),
        seed_len,
        seed_len.saturating_add(1),
        seed_len.saturating_mul(2),
        u64::MAX - 7,
        u64::MAX,
        1_u64 << 63,
        0xffff_ffff,
    ];

    let mut random = XorShift::new(0x5eed_0c7a_11ce_0001);
    for case in 0..1024 {
        let mut bytes = seed.clone();
        let offset = interesting[(random.next() as usize) % interesting.len()];
        let edge = edges[(random.next() as usize) % edges.len()];
        match case % 4 {
            0 => write_if_fits(&mut bytes, offset, edge),
            1 if offset + 4 <= bytes.len() => {
                write_u32(&mut bytes, offset, edge as u32);
            }
            2 if offset + 2 <= bytes.len() => {
                write_u16(&mut bytes, offset, edge as u16);
            }
            _ => {
                let at = offset.min(bytes.len() - 1);
                bytes[at] = edge as u8;
            }
        }
        assert!(
            parse_and_walk(&bytes, Verify::HeaderOnly),
            "panic for field mutation case {case} at offset {offset} with {edge:#x}"
        );
        assert!(
            parse_and_walk(&bytes, Verify::Payload),
            "payload panic for field mutation case {case}"
        );
    }
}

#[test]
fn random_mutations_never_panic() {
    let seed = valid_container(b"{\"citation\":\"mutation-test\"}");
    let mut random = XorShift::new(0x0ddc_0ffe_e1e1_5eed);
    for case in 0..512 {
        let mut bytes = seed.clone();
        mutate(&mut bytes, &mut random);
        assert!(
            parse_and_walk(&bytes, Verify::HeaderOnly),
            "panic for mutation case {case}"
        );
        assert!(
            parse_and_walk(&bytes, Verify::Payload),
            "payload panic for mutation case {case}"
        );
    }
}

#[test]
fn random_buffers_never_panic() {
    let mut random = XorShift::new(0x1234_5678_9abc_def0);
    for case in 0..192 {
        let length = (random.next() as usize) % 4097;
        let mut bytes = vec![0_u8; length];
        for byte in &mut bytes {
            *byte = random.next() as u8;
        }
        if case % 4 == 0 && bytes.len() >= HEADER_LEN {
            bytes[..8].copy_from_slice(&MAGIC);
            write_u16(&mut bytes, 8, FORMAT_VERSION_V6);
            write_u16(&mut bytes, 10, HEADER_LEN as u16);
            write_u32(&mut bytes, 12, ENDIANNESS_MARKER);
        }
        assert!(
            parse_and_walk(&bytes, Verify::HeaderOnly),
            "panic for random buffer case {case} (length {length})"
        );
        if length <= 1024 {
            assert!(
                parse_and_walk(&bytes, Verify::Payload),
                "payload panic for random buffer case {case}"
            );
        }
    }
}

#[test]
fn rev3_feature_container_exercises_zero_interleaved_and_u16() {
    let bytes = rev3_feature_container();
    let container = Container::parse(&bytes, Verify::Payload).expect("valid rev3 seed");
    walk_container(&container);
    assert_eq!(container.section_count(), 2);
    let first = container.section(0).expect("zero section");
    let TermView::Schema6(bank) = first.terms_view().expect("schema-6 view") else {
        panic!("expected schema-6 view");
    };
    let Schema6View::Linear(view) = bank.view() else {
        panic!("expected linear view");
    };
    assert!(view.sine_plane().is_zero());
    assert!(view.cosine_plane().is_zero());
    assert_eq!(view.sine(0), Some(0.0));
    assert_eq!(view.cosine(0), Some(0.0));

    let second = container.section(1).expect("interleaved section");
    let TermView::Schema6(bank) = second.terms_view().expect("schema-6 view") else {
        panic!("expected schema-6 view");
    };
    let Schema6View::Linear(view) = bank.view() else {
        panic!("expected linear view");
    };
    assert!(view.is_interleaved_sc());
    assert_eq!(view.sine_plane().len(), 1);
    assert_eq!(view.cosine_plane().len(), 1);
    assert!(view.sine_plane().as_slice().is_none());
    assert_eq!(view.sine(0), Some(1.5));
    assert_eq!(view.cosine(0), Some(-2.5));
    let pair = view.pair_plane().expect("pair plane");
    assert_eq!(pair.len(), 2);
    assert_eq!(view.index_plane().expect("u16 index").get(0), Some(0));
    assert_eq!(view.argument_index(0), Some(0));
}

#[test]
fn rev3_feature_prefixes_and_mutations_never_panic() {
    let seed = rev3_feature_container();
    for end in 0..=seed.len() {
        assert!(
            parse_and_walk(&seed[..end], Verify::HeaderOnly),
            "panic at rev3 prefix length {end}"
        );
    }
    let mut random = XorShift::new(0x7e30_0000_0000_0001);
    for case in 0..128 {
        let mut bytes = seed.clone();
        mutate(&mut bytes, &mut random);
        assert!(
            parse_and_walk(&bytes, Verify::HeaderOnly),
            "panic for rev3 mutation case {case}"
        );
    }
}

#[test]
fn star_catalog_prefixes_mutations_and_random_bytes_never_panic() {
    let seed = star_seed();
    let container = Container::parse(&seed, Verify::Payload).expect("valid star seed");
    assert_eq!(container.section_count(), 1);
    let bank = container.star_catalog().expect("star catalog");
    assert_eq!(bank.len(), 1);
    assert_eq!(bank.get(0).expect("record").source_id, 32_349);
    assert_eq!(bank.epoch_bounds().0.jd_tdb(), 2_451_545.0);
    walk_container(&container);

    for end in 0..=seed.len() {
        assert!(
            parse_and_walk(&seed[..end], Verify::HeaderOnly),
            "panic at star container prefix {end}"
        );
        assert!(
            parse_and_walk(&seed[..end], Verify::Payload),
            "panic at star payload prefix {end}"
        );
    }

    let payload_offset = HEADER_LEN + SECTION_LEN_V2 + AUX_BANK_HEADER_LEN;
    let payload = &seed[payload_offset..payload_offset + 256];
    for end in 0..=payload.len() {
        let result = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(bank) = StarCatalogBank::parse(&payload[..end]) {
                walk_star_bank(&bank);
            }
        }));
        assert!(result.is_ok(), "panic at star bank payload prefix {end}");
    }

    let mut random = XorShift::new(0x57a2_0000_0000_0001);
    for case in 0..256 {
        let mut bytes = seed.clone();
        mutate(&mut bytes, &mut random);
        assert!(
            parse_and_walk(&bytes, Verify::HeaderOnly),
            "panic for star mutation case {case}"
        );
        assert!(
            parse_and_walk(&bytes, Verify::Payload),
            "panic for star payload mutation case {case}"
        );
    }
    for case in 0..128 {
        let mut bytes = payload.to_vec();
        mutate(&mut bytes, &mut random);
        let result = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(bank) = StarCatalogBank::parse(&bytes) {
                walk_star_bank(&bank);
            }
        }));
        assert!(
            result.is_ok(),
            "panic for star payload mutation case {case}"
        );
    }
}

#[test]
fn huge_declared_sizes_are_rejected_without_allocating() {
    let seed = valid_container(b"");
    let container = Container::parse(&seed, Verify::HeaderOnly).expect("valid seed");
    let bank_base = usize::try_from(container.section(0).expect("section").term_offset)
        .expect("offset fits usize");

    let cases: Vec<(&str, usize, u64)> = vec![
        ("total_len", 24, u64::MAX),
        ("section_table_offset", 32, u64::MAX),
        ("section_table_len", 40, u64::MAX),
        ("metadata_offset", 88, u64::MAX),
        ("metadata_len", 96, u64::MAX),
        ("index_offset", 104, u64::MAX),
        ("index_len", 112, u64::MAX),
        ("section_count", 48, u64::from(u32::MAX)),
        ("section.term_offset", HEADER_LEN + 32, u64::MAX),
        ("section.term_len", HEADER_LEN + 40, u64::MAX),
        ("section.term_count", HEADER_LEN + 48, u64::MAX),
        ("bank.term_count", bank_base + 16, u64::MAX),
        ("bank.shared_offset", bank_base + 24, u64::MAX),
        ("bank.shared_count", bank_base + 32, u64::MAX),
        ("bank.ext_off", bank_base + 152, u64::MAX),
        ("bank.ext_len", bank_base + 160, u64::MAX),
        ("bank.required_features", bank_base + 168, u64::MAX),
    ];
    for (name, offset, value) in cases {
        let mut bytes = seed.clone();
        write_u64(&mut bytes, offset, value);
        assert!(
            Container::parse(&bytes, Verify::HeaderOnly).is_err(),
            "huge {name} must be rejected before any allocation or traversal"
        );
        assert!(
            Container::parse(&bytes, Verify::Payload).is_err(),
            "huge {name} must also be rejected with payload verification"
        );
    }
}
