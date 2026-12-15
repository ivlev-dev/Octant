//! Container-level tests for the unified `.octant` format.
//!
//! The fixtures are built byte by byte and use only `format_version = 3` with
//! `term_schema = 6` and the 192-byte `bank_version = 3` bank. Legacy
//! container versions (including format 2), term schemas and older bank
//! revisions (including bank version 2) must be rejected.

use std::path::{Path, PathBuf};

use octant_data::ids::{SeriesKind, TermSchema, TimeUnit};
use octant_data::{
    BANK_FLAG_LINEAR, BANK_FLAG_PER_TERM_PHI, Container, DataError, FORMAT_VERSION_V3, HEADER_LEN,
    SCHEMA6_BANK_HEADER_LEN, SCHEMA6_BANK_VERSION, SECTION_LEN_V2, SHARED_BANK_MAGIC, Schema6View,
    TermView, Verify,
};

const BODY_MERCURY: u16 = 1;
const VALIDITY: (f64, f64) = (2_400_000.0, 2_500_000.0);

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

const TERMS: [(f64, f64, f64, f64); 2] = [
    // (phi0, phi1, S, C)
    (-1.5, 0.5, 0.0, -1.0),
    (0.25, -0.125, 0.0, 0.5),
];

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

fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

// ---------------------------------------------------------------------------
// Synthetic container builder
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
    term_size: u16,
    time_unit: u8,
    bank_mode: u8,
    terms: Vec<(f64, f64, f64, f64)>,
}

impl SectionSpec {
    fn linear(body_id: u16, coordinate: u8, alpha: u8) -> Self {
        Self {
            body_id,
            coordinate_system: 1,
            units: 1,
            coordinate,
            series_id: 0,
            alpha,
            kind: SeriesKind::Sine.id(),
            term_schema: TermSchema::Schema6.id(),
            term_size: 0,
            time_unit: TimeUnit::Millennium.id(),
            bank_mode: octant_data::ids::BankMode::LinearPerTerm.id(),
            terms: TERMS.to_vec(),
        }
    }

    fn bank(&self) -> Vec<u8> {
        linear_per_term_bank(&self.terms)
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

fn build(sections: &[SectionSpec], metadata: &[u8]) -> Vec<u8> {
    build_with_order(sections, metadata, true)
}

fn build_with_order(sections: &[SectionSpec], metadata: &[u8], sort: bool) -> Vec<u8> {
    let mut sorted = sections.to_vec();
    if sort {
        sorted.sort_by_key(|s| (s.body_id, s.coordinate, s.series_id, s.alpha));
    }

    let table_len = SECTION_LEN_V2 * sorted.len();
    let mut cursor = HEADER_LEN + table_len;
    let mut offsets = Vec::with_capacity(sorted.len());
    for section in &sorted {
        cursor = align(cursor, 64);
        offsets.push(cursor);
        cursor += section.bank().len();
    }
    let terms_end = cursor;
    let (metadata_offset, metadata_len, total_len) = if metadata.is_empty() {
        (0, 0, terms_end)
    } else {
        let offset = align(terms_end, 8);
        (offset, metadata.len(), align(offset + metadata.len(), 8))
    };

    let mut bytes = vec![0_u8; total_len];
    bytes[..8].copy_from_slice(&octant_data::MAGIC);
    write_u16(&mut bytes, 8, FORMAT_VERSION_V3);
    write_u16(&mut bytes, 10, HEADER_LEN as u16);
    write_u32(&mut bytes, 12, octant_data::ENDIANNESS_MARKER);
    write_u32(&mut bytes, 16, u32::from(!metadata.is_empty()));
    write_u16(&mut bytes, 20, octant_data::ids::theory_id::ELP2000_82B);
    write_u64(&mut bytes, 24, total_len as u64);
    write_u64(&mut bytes, 32, HEADER_LEN as u64);
    write_u64(&mut bytes, 40, table_len as u64);
    write_u32(&mut bytes, 48, sorted.len() as u32);

    for (index, section) in sorted.iter().enumerate() {
        let bank = section.bank();
        let base = HEADER_LEN + index * SECTION_LEN_V2;
        write_u16(&mut bytes, base, section.body_id);
        bytes[base + 2] = 1;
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
        write_u64(&mut bytes, base + 40, bank.len() as u64);
        write_u64(&mut bytes, base + 48, section.terms.len() as u64);
        write_u16(&mut bytes, base + 97, section.series_id);
        bytes[base + 99] = section.time_unit;
        bytes[base + 100] = section.bank_mode;
        bytes[offsets[index]..offsets[index] + bank.len()].copy_from_slice(&bank);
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

fn repatch_digest(bytes: &mut [u8]) {
    let digest = octant_data::sha256(&bytes[HEADER_LEN..]);
    bytes[56..88].copy_from_slice(&digest);
}

// ---------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------

#[test]
fn header_dispatches_on_version() {
    let bytes = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("v3 container");
    assert_eq!(container.header().format_version, FORMAT_VERSION_V3);
    assert_eq!(container.header().section_len, SECTION_LEN_V2);
    assert_eq!(
        container.header().theory_id,
        octant_data::ids::theory_id::ELP2000_82B
    );
    assert!(container.find_series(BODY_MERCURY, 1, 0, 0).is_some());
}

#[test]
fn parses_schema6_revision3_bank() {
    let bytes = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
    let container = Container::parse(&bytes, Verify::Payload).expect("v3 container");
    let section = container.section(0).expect("section");

    assert_eq!(section.body_id, BODY_MERCURY);
    assert_eq!(section.term_schema, TermSchema::Schema6.id());
    assert_eq!(section.term_size, 0);
    assert_eq!(section.term_count, TERMS.len() as u64);
    assert_eq!(section.key(), (BODY_MERCURY, 1, 0, 0));

    let TermView::Schema6(bank) = section.terms_view().expect("schema-6 view") else {
        panic!("expected a schema-6 term view");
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
fn v2_metadata_roundtrips() {
    let bytes = build(
        &[SectionSpec::linear(BODY_MERCURY, 1, 0)],
        b"{\"citation\":\"ELP\"}",
    );
    let container = Container::parse(&bytes, Verify::Payload).expect("v3 container");
    assert_eq!(
        container.metadata(),
        Some(b"{\"citation\":\"ELP\"}".as_slice())
    );
}

#[test]
fn v2_checksum_is_enforced() {
    let mut bytes = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
    // Mutate the least significant bit of the first `S` value: the term stays
    // finite, so structural validation passes and only the digest fails.
    // (Trailing padding is now rejected structurally.)
    let term_offset = Container::parse(&bytes, Verify::HeaderOnly)
        .expect("v3 container")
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
}

#[test]
fn unsupported_versions_are_rejected() {
    for version in [1_u16, 2, 4, 99] {
        let mut bytes = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
        write_u16(&mut bytes, 8, version);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::UnsupportedVersion { found, .. }) if found == version
        ));
    }
}

#[test]
fn rejects_removed_term_schemas() {
    for schema in [1_u16, 2, 3, 5] {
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
fn rejects_revision1_markers() {
    for (time_unit, bank_mode) in [(0_u8, 0_u8), (0, 2), (1, 0)] {
        let mut section = SectionSpec::linear(BODY_MERCURY, 1, 0);
        section.time_unit = time_unit;
        section.bank_mode = bank_mode;
        let bytes = build(&[section], &[]);
        assert!(matches!(
            Container::parse(&bytes, Verify::HeaderOnly),
            Err(DataError::BadTimeUnit { .. }) | Err(DataError::BadBankMode { .. })
        ));
    }
}

#[test]
fn rejects_old_and_unknown_bank_versions() {
    for version in [2_u16, 1, 4, 99] {
        let mut bytes = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
        let term_offset = Container::parse(&bytes, Verify::Payload)
            .expect("v3 container")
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
        .expect("v3 container")
        .section(0)
        .expect("section")
        .term_offset as usize;
    bytes[term_offset..term_offset + 8].copy_from_slice(b"BADBANK\0");
    repatch_digest(&mut bytes);
    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::CorruptSection)
    ));
}

#[test]
fn v2_rejects_duplicate_series_key() {
    let first = SectionSpec::linear(BODY_MERCURY, 1, 0);
    let second = SectionSpec::linear(BODY_MERCURY, 1, 0);
    let bytes = build(&[first, second], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::InvalidIndex)
    ));
}

#[test]
fn v2_rejects_unsorted_series() {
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
fn v2_rejects_inconsistent_body_validity() {
    let first = SectionSpec::linear(BODY_MERCURY, 1, 0);
    let second = SectionSpec::linear(BODY_MERCURY, 2, 0);
    let mut bytes = build(&[first, second], &[]);
    let second_start = HEADER_LEN + SECTION_LEN_V2 + 16;
    write_f64(&mut bytes, second_start, VALIDITY.0 + 1.0);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::InconsistentValidity { .. })
    ));
}

#[test]
fn v2_rejects_coordinate_outside_elements() {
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
fn v2_rejects_bank_with_non_zero_term_size() {
    let mut section = SectionSpec::linear(BODY_MERCURY, 1, 0);
    section.term_size = 24;
    let bytes = build(&[section], &[]);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::UnsupportedTermSize { .. })
    ));
}

#[test]
fn v2_rejects_misaligned_term_offset() {
    let mut bytes = build(&[SectionSpec::linear(BODY_MERCURY, 1, 0)], &[]);
    let term_offset = HEADER_LEN + SECTION_LEN_V2;
    write_u64(&mut bytes, HEADER_LEN + 32, term_offset as u64 - 4);
    assert!(matches!(
        Container::parse(&bytes, Verify::HeaderOnly),
        Err(DataError::Unaligned)
    ));
}

#[test]
fn v2_prefixes_never_panic() {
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
fn real_vsop87_schema6_containers_parse() {
    let dir = data_path("vsop87/octant");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        skip_or_fail(format!("{} is absent", dir.display()));
        return;
    };
    let mut parsed = 0;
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
        if version == 2 {
            // Pre-rev3 data files on disk remain rejected until regenerated.
            assert!(matches!(
                Container::parse(&bytes, Verify::Payload),
                Err(DataError::UnsupportedVersion {
                    found: 2,
                    supported: 3
                })
            ));
            legacy += 1;
            continue;
        }
        let container = Container::parse(&bytes, Verify::Payload).expect("valid container");
        assert_eq!(container.header().format_version, FORMAT_VERSION_V3);
        for section in container.sections() {
            assert_eq!(section.term_schema, TermSchema::Schema6.id());
            assert_eq!(section.term_size, 0);
            let bank = section.schema6_bank().expect("schema-6 bank");
            assert_eq!(bank.revision(), SCHEMA6_BANK_VERSION);
            assert!(matches!(bank.view(), Schema6View::Linear(_)));
        }
        parsed += 1;
    }
    assert!(
        parsed + legacy >= 1,
        "no VSOP87 containers found in {}",
        dir.display()
    );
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
    if version == 2 {
        // Pre-rev3 data files on disk remain rejected until regenerated.
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::UnsupportedVersion {
                found: 2,
                supported: 3,
            }
        );
        return;
    }
    let container = Container::parse(&bytes, Verify::Payload).expect("valid v3 container");
    assert_eq!(container.header().format_version, FORMAT_VERSION_V3);
    assert_eq!(
        container.header().theory_id,
        octant_data::ids::theory_id::ELP2000_82B
    );

    let mut terms = 0_u64;
    let mut multi = 0_usize;
    let mut linear = 0_usize;
    for section in container.sections() {
        assert_eq!(section.body_id, 12);
        assert_eq!(section.term_schema, TermSchema::Schema6.id());
        terms += section.term_count;
        let bank = section.schema6_bank().expect("schema-6 bank");
        assert_eq!(
            bank.revision(),
            SCHEMA6_BANK_VERSION,
            "ELP{}",
            section.series_id
        );
        match bank.view() {
            Schema6View::MultiArg(view) => {
                multi += 1;
                assert_eq!(view.len() as u64, section.term_count);
                assert!(!view.is_empty());
            }
            Schema6View::Linear(view) => {
                linear += 1;
                assert_eq!(view.len() as u64, section.term_count);
                assert!(view.has_per_term_phases());
            }
            _ => panic!("unexpected schema-6 bank layout"),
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
    assert_eq!((multi, linear), (3, 33), "ELP82B bank split");
    eprintln!(
        "elp82b.octant: {} sections, {terms} terms",
        container.section_count()
    );
}
