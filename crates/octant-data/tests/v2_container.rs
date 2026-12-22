//! Container-level tests for the unified `.octant` format v5.
//!
//! Fixtures are built byte by byte with `format_version = 5`,
//! `term_schema = 8`, 128-byte sections, analytical `OCTBANK4` banks and the
//! chunked SHA-256 table/root. Legacy versions v1..v4, old term schemas and
//! old bank revisions are rejected. Optional metadata and `OCTIDX1` index
//! validation is covered.

use std::path::{Path, PathBuf};

use octant_data::ids::{BankKind, BankMode, SeriesKind, TermSchema, TimeUnit, theory_id};
use octant_data::{
    BANK_FLAG_LINEAR, BANK_FLAG_PER_TERM_PHI, CHUNK_SIZE, Container, DataError, FORMAT_VERSION_V6,
    HEADER_FLAG_CHUNKED_SHA256, HEADER_LEN, INDEX_EDGE_LEN, INDEX_HEADER_LEN, INDEX_MAGIC,
    INDEX_PAIR_LEN, INDEX_VERSION, ROOT_DOMAIN, SCHEMA6_BANK_HEADER_LEN, SCHEMA6_BANK_VERSION,
    SECTION_LEN, SHARED_BANK_MAGIC, Schema6View, TermView, Verify,
};

const BODY_MERCURY: u16 = 1;
const VALIDITY: (f64, f64) = (2_400_000.0, 2_500_000.0);
const TERMS: [(f64, f64, f64, f64); 2] = [
    // (phi0, phi1, S, C)
    (-1.5, 0.5, 0.0, -1.0),
    (0.25, -0.125, 0.0, 0.5),
];

fn require_data() -> bool {
    std::env::var("OCTANT_REQUIRE_DATA").is_ok_and(|value| !value.is_empty() && value != "0")
}

fn skip_or_fail(message: impl AsRef<str>) {
    let message = message.as_ref();
    assert!(
        !require_data(),
        "required test data is missing: {message} (OCTANT_REQUIRE_DATA=1)"
    );
    eprintln!("skipping: {message}");
}

fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn write_i32(bytes: &mut [u8], offset: usize, value: i32) {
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

#[derive(Clone)]
struct SectionSpec {
    body_id: u16,
    frame_scheme: u8,
    frame_id: i32,
    target: i32,
    center: i32,
    coordinate_system: u8,
    units: u16,
    coordinate: u8,
    series_id: u32,
    alpha: u8,
    kind: u8,
    bank_kind: u8,
    term_schema: u16,
    time_unit: u8,
    bank_mode: u16,
    validity: (f64, f64),
    terms: Vec<(f64, f64, f64, f64)>,
    payload: Option<Vec<u8>>,
}

impl SectionSpec {
    fn linear(body_id: u16, coordinate: u8, alpha: u8) -> Self {
        Self {
            body_id,
            frame_scheme: 0,
            frame_id: 1,
            target: 0,
            center: 0,
            coordinate_system: 1,
            units: 1,
            coordinate,
            series_id: 0,
            alpha,
            kind: SeriesKind::Sine.id(),
            bank_kind: BankKind::Analytical.id(),
            term_schema: TermSchema::UniversalV6.id(),
            time_unit: TimeUnit::Millennium.id(),
            bank_mode: u16::from(BankMode::LinearPerTerm.id()),
            validity: VALIDITY,
            terms: TERMS.to_vec(),
            payload: None,
        }
    }

    fn bank(&self) -> Vec<u8> {
        self.payload
            .clone()
            .unwrap_or_else(|| linear_per_term_bank(&self.terms))
    }

    fn term_count(&self) -> u64 {
        match &self.payload {
            Some(payload) => u64::from_le_bytes(payload[16..24].try_into().expect("count")),
            None => self.terms.len() as u64,
        }
    }
}

fn linear_per_term_bank(terms: &[(f64, f64, f64, f64)]) -> Vec<u8> {
    let count = terms.len();
    let mut bytes = vec![0_u8; SCHEMA6_BANK_HEADER_LEN];
    let plane = |bytes: &mut Vec<u8>, values: &[f64]| -> usize {
        let start = align(bytes.len(), 64);
        bytes.resize(start, 0);
        for value in values {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        start
    };
    let s = plane(&mut bytes, &terms.iter().map(|t| t.2).collect::<Vec<_>>());
    let c = plane(&mut bytes, &terms.iter().map(|t| t.3).collect::<Vec<_>>());
    let phi0 = plane(&mut bytes, &terms.iter().map(|t| t.0).collect::<Vec<_>>());
    let phi1 = plane(&mut bytes, &terms.iter().map(|t| t.1).collect::<Vec<_>>());
    let bank_len = align(bytes.len(), 64);
    bytes.resize(bank_len, 0);

    bytes[..8].copy_from_slice(&SHARED_BANK_MAGIC);
    write_u64(&mut bytes, 8, BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI);
    write_u64(&mut bytes, 16, count as u64);
    write_u64(&mut bytes, 40, s as u64);
    write_u64(&mut bytes, 48, c as u64);
    write_u64(&mut bytes, 64, phi0 as u64);
    write_u64(&mut bytes, 72, phi1 as u64);
    write_u64(&mut bytes, 136, bank_len as u64);
    write_u16(&mut bytes, 144, SCHEMA6_BANK_VERSION);
    bytes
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
    let table_len = digests.len() * 32;
    let total_len = align(chunk_table_offset + table_len, 64);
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
    let chunk_table_offset = u64::from_le_bytes(bytes[120..128].try_into().expect("chunk offset"));
    let chunk_table_offset = usize::try_from(chunk_table_offset).expect("chunk offset fits");
    let digests = chunk_digests(bytes, chunk_table_offset);
    for (index, digest) in digests.iter().enumerate() {
        let base = chunk_table_offset + index * 32;
        bytes[base..base + 32].copy_from_slice(digest);
    }
    let root = root_digest(chunk_table_offset as u64 - HEADER_LEN as u64, &digests);
    bytes[56..88].copy_from_slice(&root);
}

fn build_with_order(sections: &[SectionSpec], metadata: &[u8], sort: bool) -> Vec<u8> {
    let mut sorted = sections.to_vec();
    if sort {
        sorted.sort_by_key(|s| {
            (
                s.body_id,
                s.target,
                s.center,
                s.frame_scheme,
                s.frame_id,
                s.coordinate,
                s.series_id,
                s.alpha,
            )
        });
    }

    let table_len = SECTION_LEN * sorted.len();
    let mut cursor = HEADER_LEN + table_len;
    let mut offsets = Vec::with_capacity(sorted.len());
    for section in &sorted {
        cursor = align(cursor, 64);
        offsets.push(cursor);
        cursor += section.bank().len();
    }
    let terms_end = cursor;
    let (metadata_offset, metadata_len, total_len) = if metadata.is_empty() {
        (0, 0, align(terms_end, 64))
    } else {
        let offset = align(terms_end, 8);
        (offset, metadata.len(), align(offset + metadata.len(), 64))
    };

    let content_len = total_len;
    let mut bytes = vec![0_u8; content_len];
    bytes[..8].copy_from_slice(&octant_data::MAGIC);
    write_u16(&mut bytes, 8, FORMAT_VERSION_V6);
    write_u16(&mut bytes, 10, HEADER_LEN as u16);
    write_u32(&mut bytes, 12, octant_data::ENDIANNESS_MARKER);
    write_u32(&mut bytes, 16, u32::from(!metadata.is_empty()));
    write_u16(&mut bytes, 20, theory_id::ELP2000_82B);
    write_u64(&mut bytes, 24, total_len as u64);
    write_u64(&mut bytes, 32, HEADER_LEN as u64);
    write_u64(&mut bytes, 40, table_len as u64);
    write_u32(&mut bytes, 48, sorted.len() as u32);

    for (index, section) in sorted.iter().enumerate() {
        let bank = section.bank();
        let base = HEADER_LEN + index * SECTION_LEN;
        write_u16(&mut bytes, base, section.body_id);
        bytes[base + 2] = section.frame_scheme;
        bytes[base + 3] = section.coordinate_system;
        write_u16(&mut bytes, base + 4, section.units);
        bytes[base + 6] = 1;
        bytes[base + 7] = section.kind;
        write_u16(&mut bytes, base + 8, section.term_schema);
        bytes[base + 10] = section.bank_kind;
        bytes[base + 11] = section.coordinate;
        write_i32(&mut bytes, base + 12, section.frame_id);
        write_f64(&mut bytes, base + 16, section.validity.0);
        write_f64(&mut bytes, base + 24, section.validity.1);
        write_u64(&mut bytes, base + 32, offsets[index] as u64);
        write_u64(&mut bytes, base + 40, bank.len() as u64);
        write_u64(&mut bytes, base + 48, section.term_count());
        write_i32(&mut bytes, base + 56, section.target);
        write_i32(&mut bytes, base + 60, section.center);
        write_u32(&mut bytes, base + 64, section.series_id);
        write_u16(&mut bytes, base + 68, section.bank_mode);
        bytes[base + 70] = section.alpha;
        bytes[base + 71] = section.time_unit;
        bytes[offsets[index]..offsets[index] + bank.len()].copy_from_slice(&bank);
    }

    if !metadata.is_empty() {
        write_u64(&mut bytes, 88, metadata_offset as u64);
        write_u64(&mut bytes, 96, metadata_len as u64);
        bytes[metadata_offset..metadata_offset + metadata.len()].copy_from_slice(metadata);
    }

    seal_v5(&mut bytes, content_len);
    bytes
}

fn build(sections: &[SectionSpec], metadata: &[u8]) -> Vec<u8> {
    build_with_order(sections, metadata, true)
}

fn repatch_digest(bytes: &mut [u8]) {
    recompute_v5_digests(bytes);
}

fn attach_index(
    bytes: &mut Vec<u8>,
    pairs: &[(i32, i32, u32, u32, u32, u32)],
    edges: &[(i32, i32, u32)],
) {
    let pairs_offset = if pairs.is_empty() {
        0
    } else {
        align(INDEX_HEADER_LEN, 8)
    };
    let pairs_len = pairs.len() * INDEX_PAIR_LEN;
    let edges_offset = if edges.is_empty() {
        0
    } else {
        align(INDEX_HEADER_LEN + pairs_len, 8)
    };
    let edges_len = edges.len() * INDEX_EDGE_LEN;
    let content_end = INDEX_HEADER_LEN + pairs_len + edges_len;
    let index_len = align(content_end, 8);
    let edges_offset_storage = align(INDEX_HEADER_LEN + pairs_len, 8);
    let mut index = vec![0_u8; index_len];
    index[..8].copy_from_slice(&INDEX_MAGIC);
    write_u16(&mut index, 8, INDEX_VERSION);
    write_u16(&mut index, 10, INDEX_HEADER_LEN as u16);
    write_u32(&mut index, 16, pairs.len() as u32);
    write_u32(&mut index, 20, edges.len() as u32);
    write_u64(&mut index, 24, pairs_offset as u64);
    write_u64(&mut index, 32, pairs_len as u64);
    write_u64(&mut index, 40, edges_offset as u64);
    write_u64(&mut index, 48, edges_len as u64);
    for (i, &(target, center, section_start, section_count, edge_start, edge_count)) in
        pairs.iter().enumerate()
    {
        let base = pairs_offset + i * INDEX_PAIR_LEN;
        write_i32(&mut index, base, target);
        write_i32(&mut index, base + 4, center);
        write_u32(&mut index, base + 8, section_start);
        write_u32(&mut index, base + 12, section_count);
        write_u32(&mut index, base + 16, edge_start);
        write_u32(&mut index, base + 20, edge_count);
    }
    for (i, &(target, center, pair_index)) in edges.iter().enumerate() {
        let base = edges_offset_storage + i * INDEX_EDGE_LEN;
        write_i32(&mut index, base, target);
        write_i32(&mut index, base + 4, center);
        write_u32(&mut index, base + 8, pair_index);
    }
    let old_chunk_offset =
        u64::from_le_bytes(bytes[120..128].try_into().expect("chunk offset")) as usize;
    let index_offset = align(old_chunk_offset, 8);
    let content_len = align(index_offset + index.len(), 64);
    bytes.truncate(old_chunk_offset);
    bytes.resize(content_len, 0);
    bytes[index_offset..index_offset + index.len()].copy_from_slice(&index);
    write_u64(bytes, 104, index_offset as u64);
    write_u64(bytes, 112, index.len() as u64);
    let flags = u32::from_le_bytes(bytes[16..20].try_into().expect("flags"));
    write_u32(bytes, 16, flags | 2);
    seal_v5(bytes, content_len);
}

#[test]
fn header_dispatches_on_version() {
    let bytes = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("v5 container");
    assert_eq!(container.header().format_version, FORMAT_VERSION_V6);
    assert_eq!(container.header().section_len, SECTION_LEN);
    assert_eq!(container.header().theory_id, theory_id::ELP2000_82B);
    assert!(container.find_series(BODY_MERCURY, 1, 0, 0).is_some());
}

#[test]
fn parses_analytical_v5_bank() {
    let bytes = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("v4 container");
    let section = container.section(0).expect("section");

    assert_eq!(section.body_id, BODY_MERCURY);
    assert_eq!(section.term_schema, TermSchema::UniversalV6.id());
    assert_eq!(section.bank_kind, BankKind::Analytical.id());
    assert_eq!(section.term_count, TERMS.len() as u64);
    assert_eq!(section.key(), (BODY_MERCURY, 0, 0, 0, 1, 1, 0, 0));

    let TermView::Schema6(bank) = section.terms_view().expect("analytical view") else {
        panic!("expected an analytical term view");
    };
    assert_eq!(bank.revision(), SCHEMA6_BANK_VERSION);
    let Schema6View::Linear(view) = bank.view() else {
        panic!("expected a linear bank");
    };
    assert_eq!(view.len(), TERMS.len());
    assert!(view.has_per_term_phases());
    assert_eq!(view.phase0(0), Some(TERMS[0].0));
    assert_eq!(view.phase1(1), Some(TERMS[1].1));
}

#[test]
fn metadata_roundtrips() {
    let bytes = build(
        &[SectionSpec::linear(BODY_MERCURY, 1, 0)],
        b"{\"citation\":\"ELP\"}",
    );
    let container = Container::parse(&bytes, Verify::Payload).expect("v4 container");
    assert!(container.header().has_metadata());
    assert_eq!(
        container.metadata(),
        Some(b"{\"citation\":\"ELP\"}".as_slice())
    );
}

#[test]
fn checksum_is_enforced() {
    let mut bytes = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
    let term_offset = Container::parse(&bytes, Verify::HeaderOnly)
        .expect("v4 container")
        .section(0)
        .expect("section")
        .term_offset as usize;
    let s_offset = u64::from_le_bytes(
        bytes[term_offset + 40..term_offset + 48]
            .try_into()
            .expect("s_off bytes"),
    ) as usize;
    bytes[term_offset + s_offset] ^= 0x01;
    let error = Container::parse(&bytes, Verify::Payload).expect_err("checksum");
    assert!(matches!(error, DataError::ChecksumMismatch { .. }));
    assert!(Container::parse(&bytes, Verify::HeaderOnly).is_ok());
}

#[test]
fn unsupported_versions_are_rejected() {
    for version in [1_u16, 2, 3, 4, 5, 99] {
        let mut bytes = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
        write_u16(&mut bytes, 8, version);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::UnsupportedVersion { found, supported })
                if found == version && supported == FORMAT_VERSION_V6
        ));
    }
}

#[test]
fn rejects_removed_term_schemas() {
    for schema in [1_u16, 2, 3, 5, 6, 7, 8] {
        let mut section = SectionSpec::linear(BODY_MERCURY, 1, 0);
        section.term_schema = schema;
        let bytes = build(&[section], &[]);
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
            DataError::UnsupportedTermSchema { found: schema }
        );
    }
}

#[test]
fn rejects_old_and_unknown_bank_versions() {
    for version in [1_u16, 2, 3, 4, 99] {
        let mut bytes = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
        let term_offset = Container::parse(&bytes, Verify::Payload)
            .expect("v4 container")
            .section(0)
            .expect("section")
            .term_offset as usize;
        write_u16(&mut bytes, term_offset + 144, version);
        repatch_digest(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::UnsupportedBankVersion { found: version }
        );
    }
}

#[test]
fn rejects_corrupt_bank_magic() {
    let mut bytes = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
    let term_offset = Container::parse(&bytes, Verify::Payload)
        .expect("v4 container")
        .section(0)
        .expect("section")
        .term_offset as usize;
    bytes[term_offset..term_offset + 8].copy_from_slice(b"OCTBANK3");
    repatch_digest(&mut bytes);
    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::CorruptSection)
    ));
}

#[test]
fn rejects_duplicate_series_key() {
    let first = SectionSpec::linear(BODY_MERCURY, 1, 0);
    let second = SectionSpec::linear(BODY_MERCURY, 1, 0);
    let bytes = build(&[first, second], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::InvalidIndex)
    ));
}

#[test]
fn rejects_unsorted_series() {
    let mut first = SectionSpec::linear(BODY_MERCURY, 1, 0);
    first.series_id = 2;
    let mut second = SectionSpec::linear(BODY_MERCURY, 1, 0);
    second.series_id = 1;
    let bytes = build_with_order(&[first, second], &[], false);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::InvalidIndex)
    ));
}

#[test]
fn rejects_inconsistent_body_validity() {
    let first = SectionSpec::linear(BODY_MERCURY, 1, 0);
    let second = SectionSpec::linear(BODY_MERCURY, 2, 0);
    let mut bytes = build(&[first, second], &[]);
    let second_start = HEADER_LEN + SECTION_LEN + 16;
    write_f64(&mut bytes, second_start, VALIDITY.0 + 1.0);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::InconsistentValidity { .. })
    ));
}

#[test]
fn rejects_coordinate_outside_elements() {
    let mut section = SectionSpec::linear(BODY_MERCURY, 6, 0);
    section.coordinate_system = 3;
    section.units = 2;
    let mut bytes = build(&[section], &[]);
    bytes[HEADER_LEN + 11] = 7;
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::BadCoordinate { found: 7 })
    ));
}

#[test]
fn rejects_misaligned_term_offset() {
    let mut bytes = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
    let term_offset = HEADER_LEN + SECTION_LEN;
    write_u64(&mut bytes, HEADER_LEN + 32, term_offset as u64 - 4);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::Unaligned)
    ));
}

#[test]
fn rejects_bad_flags_and_reserved_header_words() {
    let base = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);

    let mut bytes = base.clone();
    write_u32(&mut bytes, 16, 0x80);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::InvalidHeader
    );

    let mut bytes = base.clone();
    write_u32(&mut bytes, 16, 1);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::InvalidHeader
    );

    // Missing the required chunked-SHA-256 flag bit.
    let mut bytes = base.clone();
    write_u32(&mut bytes, 16, 0);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::InvalidHeader
    );

    let mut bytes = base.clone();
    write_u32(&mut bytes, 16, 4 | (1 << 7));
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::InvalidHeader
    );

    // Metadata flag set without metadata, index flag set without index.
    let mut bytes = base.clone();
    write_u32(&mut bytes, 16, 4 | 1);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::InvalidHeader
    );
    let mut bytes = base.clone();
    write_u32(&mut bytes, 16, 4 | 2);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::InvalidHeader
    );

    let mut bytes = base;
    write_u16(&mut bytes, 22, 1);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::InvalidHeader
    );
}

#[test]
fn index_roundtrips_and_rejects_bad_references() {
    let mut section = SectionSpec::linear(BODY_MERCURY, 1, 0);
    section.target = 1;
    section.center = 0;
    section.bank_kind = BankKind::Numerical.id();
    // Not a numeric section: use an analytical section with target/center 0
    // and build the index pair for (0, 0) instead.
    let pair_section = SectionSpec::linear(BODY_MERCURY, 1, 0);
    let mut bytes = build(&[pair_section], &[]);
    attach_index(&mut bytes, &[(0, 0, 0, 1, 0, 1)], &[(0, 0, 0)]);
    let container = Container::parse(&bytes, Verify::Payload).expect("indexed container");
    assert!(container.header().has_index());
    let index = container.index().expect("index");
    assert_eq!(index.pair_count(), 1);
    assert_eq!(index.edge_count(), 1);
    let pair = index.find_pair(0, 0).expect("pair");
    assert_eq!(pair.section_start, 0);
    assert_eq!(pair.section_count, 1);
    assert_eq!(index.sections(pair).count(), 1);
    assert_eq!(index.edge(0).expect("edge").pair_index, 0);
    let _ = section;

    // Pair referencing a section with a different (target, center).
    let mut bad = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
    attach_index(&mut bad, &[(7, 0, 0, 1, 0, 0)], &[]);
    assert_eq!(
        Container::parse(&bad, Verify::Payload).unwrap_err(),
        DataError::CorruptIndex
    );

    // Edge referencing an out-of-range pair.
    let mut bad = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
    attach_index(&mut bad, &[(0, 0, 0, 1, 0, 1)], &[(0, 0, 5)]);
    assert_eq!(
        Container::parse(&bad, Verify::Payload).unwrap_err(),
        DataError::CorruptIndex
    );

    // Corrupt magic.
    let mut bad = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
    attach_index(&mut bad, &[(0, 0, 0, 1, 0, 0)], &[]);
    let index_offset = u64::from_le_bytes(bad[104..112].try_into().expect("index off")) as usize;
    bad[index_offset] = b'X';
    repatch_digest(&mut bad);
    assert_eq!(
        Container::parse(&bad, Verify::Payload).unwrap_err(),
        DataError::CorruptIndex
    );

    // Corrupt version.
    let mut bad = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
    attach_index(&mut bad, &[(0, 0, 0, 1, 0, 0)], &[]);
    let index_offset = u64::from_le_bytes(bad[104..112].try_into().expect("index off")) as usize;
    write_u16(&mut bad, index_offset + 8, 99);
    repatch_digest(&mut bad);
    assert!(matches!(
        Container::parse(&bad, Verify::Payload),
        Err(DataError::UnsupportedBankVersion { found: 99 })
    ));

    // Pairs out of order.
    let mut two = build(
        &[
            {
                let mut s = SectionSpec::linear(2, 1, 0);
                s.frame_id = 1;
                s
            },
            SectionSpec::linear(1, 1, 0),
        ],
        &[],
    );
    attach_index(&mut two, &[(0, 0, 0, 1, 0, 0)], &[]);
    assert!(Container::parse(&two, Verify::Payload).is_ok());
    // Sanity: corrupt pair ordering is rejected.
    let mut bad = build(&[SectionSpec::linear(1, 1, 0)], &[]);
    attach_index(&mut bad, &[(0, 0, 0, 1, 0, 0), (0, 0, 0, 1, 0, 0)], &[]);
    assert!(matches!(
        Container::parse(&bad, Verify::Payload),
        Err(DataError::InvalidIndex)
    ));
}

#[test]
fn prefixes_never_panic() {
    let bytes = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
    for end in 0..=bytes.len() {
        let _ = Container::parse(&bytes[..end], Verify::Payload);
    }
}

// ---------------------------------------------------------------------------
// Real containers
// ---------------------------------------------------------------------------

fn data_path(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .join(relative)
}

#[test]
fn real_vsop87_v5_containers_parse_when_present() {
    let dir = data_path("vsop87/octant");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        skip_or_fail(format!("{} is absent", dir.display()));
        return;
    };
    let mut v4 = 0;
    let mut legacy = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("octant") {
            continue;
        }
        let bytes = std::fs::read(&path).expect("read container");
        let version = u16::from_le_bytes(
            bytes
                .get(8..10)
                .expect("format version bytes")
                .try_into()
                .expect("version slice"),
        );
        if version != FORMAT_VERSION_V6 {
            assert!(matches!(
                Container::parse(&bytes, Verify::Payload),
                Err(DataError::UnsupportedVersion { found, supported })
                    if found == version && supported == FORMAT_VERSION_V6
            ));
            legacy += 1;
            continue;
        }
        let container = Container::parse(&bytes, Verify::Payload).expect("valid v5 container");
        assert_eq!(container.header().format_version, FORMAT_VERSION_V6);
        for section in container.sections() {
            assert_eq!(section.term_schema, TermSchema::UniversalV6.id());
            assert_eq!(section.bank_kind, BankKind::Analytical.id());
            let bank = section.schema6_bank().expect("analytical bank");
            assert_eq!(bank.revision(), SCHEMA6_BANK_VERSION);
            assert!(matches!(bank.view(), Schema6View::Linear(_)));
        }
        v4 += 1;
    }
    let _ = (v4, legacy);
}

#[test]
fn real_elp_container_parses_when_present() {
    let path = data_path("elp82b/octant/elp82b.octant");
    if !path.is_file() {
        skip_or_fail(format!("{} is absent", path.display()));
        return;
    }
    let bytes = std::fs::read(&path).expect("read container");
    let version = u16::from_le_bytes(
        bytes
            .get(8..10)
            .expect("format version bytes")
            .try_into()
            .expect("version slice"),
    );
    if version != FORMAT_VERSION_V6 {
        return;
    }
    let container = Container::parse(&bytes, Verify::Payload).expect("valid v5 container");
    assert_eq!(container.header().format_version, FORMAT_VERSION_V6);
    for section in container.sections() {
        let bank = section.schema6_bank().expect("analytical bank");
        assert_eq!(bank.revision(), SCHEMA6_BANK_VERSION);
        match bank.view() {
            Schema6View::MultiArg(view) => assert_eq!(view.len() as u64, section.term_count),
            Schema6View::Linear(view) => assert_eq!(view.len() as u64, section.term_count),
            _ => panic!("unexpected bank layout"),
        }
    }
}
