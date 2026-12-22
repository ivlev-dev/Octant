//! Format v6 contract tests: header/section evolution, legacy rejection,
//! service-bank shells and `OCTEXT1` extension validation.

use std::panic::{AssertUnwindSafe, catch_unwind};

use octant_data::ids::{
    BankKind, BankMode, CoordinateSystem, SeriesKind, TermSchema, TimeUnit, Units,
};
use octant_data::{
    ANALYTICAL_BANK_MAGIC, ANALYTICAL_BANK_VERSION, AUX_BANK_HEADER_LEN, AUX_BANK_MAGIC,
    AUX_BANK_VERSION, BANK_FLAG_LINEAR, BANK_FLAG_PER_TERM_PHI, BANK_KIND_ANALYTICAL,
    BANK_KIND_AUX_TABLE, BANK_KIND_CATALOG, BANK_KIND_NUMERICAL, CATALOG_BANK_HEADER_LEN,
    CATALOG_BANK_MAGIC, CATALOG_BANK_VERSION, CHUNK_SIZE, Container, DataError, ENDIANNESS_MARKER,
    EXTENSION_ENTRY_HEADER_LEN, EXTENSION_FLAG_CRITICAL, EXTENSION_HEADER_LEN, EXTENSION_MAGIC,
    EXTENSION_VERSION, FORMAT_VERSION_V3, FORMAT_VERSION_V4, FORMAT_VERSION_V5, FORMAT_VERSION_V6,
    HEADER_FLAG_CHUNKED_SHA256, HEADER_LEN, LATEST_FORMAT_VERSION, MAGIC, MAX_SECTIONS,
    NUMERIC_BANK_MAGIC, NUMERIC_BANK_VERSION, ROOT_DOMAIN, SCHEMA6_BANK_HEADER_LEN,
    SCHEMA6_BANK_VERSION, SECTION_LEN, SHARED_BANK_MAGIC, SUPPORTED_BANK_FEATURES_V6,
    SUPPORTED_FEATURES_V6, SUPPORTED_VERSION, TERM_SCHEMA_V6, TlvEntryHeader, TlvHeader, Verify,
};

const BANK_OFFSET: usize = HEADER_LEN + SECTION_LEN;
const VALIDITY: (f64, f64) = (2_400_000.0, 2_500_000.0);
const TERMS: [(f64, f64, f64, f64); 1] = [(0.25, -0.125, 1.5, -2.5)];

fn w16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn w32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn wi32(bytes: &mut [u8], offset: usize, value: i32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn w64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn wf64(bytes: &mut [u8], offset: usize, value: f64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn r64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(
        bytes[offset..offset + 8]
            .try_into()
            .expect("u64 field bytes"),
    )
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

fn root_digest(domain: &[u8], hashed_len: u64, digests: &[[u8; 32]]) -> [u8; 32] {
    let mut data = Vec::new();
    data.extend_from_slice(domain);
    data.extend_from_slice(&(CHUNK_SIZE as u64).to_le_bytes());
    data.extend_from_slice(&hashed_len.to_le_bytes());
    data.extend_from_slice(&(digests.len() as u64).to_le_bytes());
    for digest in digests {
        data.extend_from_slice(digest);
    }
    octant_data::sha256(&data)
}

fn seal_v6_with_domain(bytes: &mut Vec<u8>, chunk_table_offset: usize, domain: &[u8]) {
    let hashed_len = chunk_table_offset as u64 - HEADER_LEN as u64;
    let digests = chunk_digests(bytes, chunk_table_offset);
    let total_len = align(chunk_table_offset + digests.len() * 32, 64);
    bytes.resize(total_len, 0);
    for (index, digest) in digests.iter().enumerate() {
        let base = chunk_table_offset + index * 32;
        bytes[base..base + 32].copy_from_slice(digest);
    }
    let root = root_digest(domain, hashed_len, &digests);
    bytes[56..88].copy_from_slice(&root);
    w64(bytes, 24, total_len as u64);
    w64(bytes, 120, chunk_table_offset as u64);
    let flags = u32::from_le_bytes(bytes[16..20].try_into().expect("flags"));
    w32(bytes, 16, flags | HEADER_FLAG_CHUNKED_SHA256);
}

fn seal_v6(bytes: &mut Vec<u8>, chunk_table_offset: usize) {
    seal_v6_with_domain(bytes, chunk_table_offset, ROOT_DOMAIN);
}

fn reseal(bytes: &mut Vec<u8>) {
    let chunk_table_offset = r64(bytes, 120) as usize;
    seal_v6(bytes, chunk_table_offset);
}

fn build_analytical(bank: Vec<u8>) -> Vec<u8> {
    let table_len = SECTION_LEN;
    let bank_offset = align(HEADER_LEN + table_len, 64);
    let content_len = align(bank_offset + bank.len(), 64);
    let mut bytes = vec![0_u8; content_len];
    bytes[..8].copy_from_slice(&MAGIC);
    w16(&mut bytes, 8, FORMAT_VERSION_V6);
    w16(&mut bytes, 10, HEADER_LEN as u16);
    w32(&mut bytes, 12, ENDIANNESS_MARKER);
    w32(&mut bytes, 16, HEADER_FLAG_CHUNKED_SHA256);
    w16(&mut bytes, 20, 1);
    w64(&mut bytes, 24, content_len as u64);
    w64(&mut bytes, 32, HEADER_LEN as u64);
    w64(&mut bytes, 40, table_len as u64);
    w32(&mut bytes, 48, 1);

    let base = HEADER_LEN;
    w16(&mut bytes, base, 1);
    bytes[base + 2] = 0;
    bytes[base + 3] = CoordinateSystem::Xyz.id();
    w16(&mut bytes, base + 4, Units::AuRad.id());
    bytes[base + 6] = 1;
    bytes[base + 7] = SeriesKind::Sine.id();
    w16(&mut bytes, base + 8, TermSchema::UniversalV6.id());
    bytes[base + 10] = BankKind::Analytical.id();
    bytes[base + 11] = 1;
    wi32(&mut bytes, base + 12, 1);
    wf64(&mut bytes, base + 16, VALIDITY.0);
    wf64(&mut bytes, base + 24, VALIDITY.1);
    w64(&mut bytes, base + 32, bank_offset as u64);
    w64(&mut bytes, base + 40, bank.len() as u64);
    w64(&mut bytes, base + 48, TERMS.len() as u64);
    w16(
        &mut bytes,
        base + 68,
        u16::from(BankMode::LinearPerTerm.id()),
    );
    bytes[base + 71] = TimeUnit::Millennium.id();
    bytes[bank_offset..bank_offset + bank.len()].copy_from_slice(&bank);
    seal_v6(&mut bytes, content_len);
    bytes
}

fn push_plane(out: &mut Vec<u8>, values: &[f64]) -> u64 {
    let start = align(out.len(), 64);
    out.resize(start, 0);
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
    start as u64
}

fn analytical_bank_with_extension(extension: Option<&[u8]>, required_features: u64) -> Vec<u8> {
    let mut out = vec![0_u8; SCHEMA6_BANK_HEADER_LEN];
    let s = push_plane(
        &mut out,
        &TERMS.iter().map(|term| term.2).collect::<Vec<_>>(),
    );
    let c = push_plane(
        &mut out,
        &TERMS.iter().map(|term| term.3).collect::<Vec<_>>(),
    );
    let p0 = push_plane(
        &mut out,
        &TERMS.iter().map(|term| term.0).collect::<Vec<_>>(),
    );
    let p1 = push_plane(
        &mut out,
        &TERMS.iter().map(|term| term.1).collect::<Vec<_>>(),
    );
    let (ext_off, ext_len) = if let Some(extension) = extension {
        out.resize(align(out.len(), 64), 0);
        let offset = out.len();
        out.extend_from_slice(extension);
        (offset as u64, extension.len() as u64)
    } else {
        (0, 0)
    };
    let bank_len = align(out.len(), 64);
    out.resize(bank_len, 0);

    out[..8].copy_from_slice(&ANALYTICAL_BANK_MAGIC);
    w64(&mut out, 8, BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI);
    w64(&mut out, 16, TERMS.len() as u64);
    w64(&mut out, 40, s);
    w64(&mut out, 48, c);
    w64(&mut out, 64, p0);
    w64(&mut out, 72, p1);
    w64(&mut out, 136, bank_len as u64);
    w16(&mut out, 144, ANALYTICAL_BANK_VERSION);
    w64(&mut out, 152, ext_off);
    w64(&mut out, 160, ext_len);
    w64(&mut out, 168, required_features);
    out
}

fn tlv_with_entries(entries: &[(u16, u16, &[u8])]) -> Vec<u8> {
    let mut out = vec![0_u8; EXTENSION_HEADER_LEN];
    out[..EXTENSION_MAGIC.len()].copy_from_slice(&EXTENSION_MAGIC);
    w16(&mut out, 8, EXTENSION_VERSION);
    w16(&mut out, 10, entries.len() as u16);
    w32(&mut out, 12, 0);
    for &(tag, flags, value) in entries {
        let header_start = out.len();
        out.extend_from_slice(&[0_u8; EXTENSION_ENTRY_HEADER_LEN]);
        w16(&mut out, header_start, tag);
        w16(&mut out, header_start + 2, flags);
        w32(&mut out, header_start + 4, value.len() as u32);
        out.extend_from_slice(value);
        let padded = align(out.len(), 8);
        out.resize(padded, 0);
    }
    out
}

fn build_service(kind: u8) -> Vec<u8> {
    let table_len = SECTION_LEN;
    let bank_offset = align(HEADER_LEN + table_len, 64);
    let bank_len = 64_usize;
    let content_len = align(bank_offset + bank_len, 64);
    let mut bytes = vec![0_u8; content_len];
    bytes[..8].copy_from_slice(&MAGIC);
    w16(&mut bytes, 8, FORMAT_VERSION_V6);
    w16(&mut bytes, 10, HEADER_LEN as u16);
    w32(&mut bytes, 12, ENDIANNESS_MARKER);
    w32(&mut bytes, 16, HEADER_FLAG_CHUNKED_SHA256);
    w64(&mut bytes, 24, content_len as u64);
    w64(&mut bytes, 32, HEADER_LEN as u64);
    w64(&mut bytes, 40, table_len as u64);
    w32(&mut bytes, 48, 1);

    let base = HEADER_LEN;
    w16(&mut bytes, base + 8, TermSchema::UniversalV6.id());
    bytes[base + 10] = kind;
    wf64(&mut bytes, base + 16, VALIDITY.0);
    wf64(&mut bytes, base + 24, VALIDITY.1);
    w64(&mut bytes, base + 32, bank_offset as u64);
    w64(&mut bytes, base + 40, bank_len as u64);
    w64(&mut bytes, base + 48, 1);
    w32(&mut bytes, base + 64, 1);
    w16(&mut bytes, base + 68, 1);
    seal_v6(&mut bytes, content_len);
    bytes
}

/// Builds a one-record `OCTSTR1` payload (J2000, no name, no RV).
fn minimal_star_payload() -> Vec<u8> {
    let mut payload = vec![0_u8; 256];
    payload[..8].copy_from_slice(b"OCTSTR1\0");
    w16(&mut payload, 8, 1);
    w16(&mut payload, 10, 128);
    w16(&mut payload, 16, 1);
    w16(&mut payload, 18, 1);
    w16(&mut payload, 20, 1);
    w16(&mut payload, 22, 1);
    w32(&mut payload, 24, 1);
    w64(&mut payload, 32, 128);
    w64(&mut payload, 40, 128);
    wf64(&mut payload, 72, 43_200.0);
    wf64(&mut payload, 80, 43_200.0);
    w64(&mut payload, 128, 32_349);
    wf64(&mut payload, 136, 1.0);
    wf64(&mut payload, 144, 0.5);
    wf64(&mut payload, 168, 0.1);
    wf64(&mut payload, 192, 43_200.0);
    payload
}

fn build_star_service(schema: u16) -> Vec<u8> {
    let payload = minimal_star_payload();
    let table_len = SECTION_LEN;
    let bank_offset = align(HEADER_LEN + table_len, 64);
    let data_off = AUX_BANK_HEADER_LEN;
    let bank_len = align(data_off + payload.len(), 64);
    let content_len = align(bank_offset + bank_len, 64);
    let mut bytes = vec![0_u8; content_len];
    bytes[..8].copy_from_slice(&MAGIC);
    w16(&mut bytes, 8, FORMAT_VERSION_V6);
    w16(&mut bytes, 10, HEADER_LEN as u16);
    w32(&mut bytes, 12, ENDIANNESS_MARKER);
    w32(&mut bytes, 16, HEADER_FLAG_CHUNKED_SHA256);
    w16(&mut bytes, 20, 1);
    w64(&mut bytes, 24, content_len as u64);
    w64(&mut bytes, 32, HEADER_LEN as u64);
    w64(&mut bytes, 40, table_len as u64);
    w32(&mut bytes, 48, 1);

    let base = HEADER_LEN;
    w16(&mut bytes, base + 8, TermSchema::UniversalV6.id());
    bytes[base + 10] = BankKind::AuxTable.id();
    wf64(&mut bytes, base + 16, 2_451_545.0);
    wf64(&mut bytes, base + 24, 2_451_545.0);
    w64(&mut bytes, base + 32, bank_offset as u64);
    w64(&mut bytes, base + 40, bank_len as u64);
    w64(&mut bytes, base + 48, 1);
    w32(&mut bytes, base + 64, 5);
    w16(&mut bytes, base + 68, 4);

    let bank = &mut bytes[bank_offset..bank_offset + bank_len];
    bank[..8].copy_from_slice(&AUX_BANK_MAGIC);
    w16(bank, 8, AUX_BANK_VERSION);
    w16(bank, 10, AUX_BANK_HEADER_LEN as u16);
    w16(bank, 12, u16::from(BankKind::AuxTable.id()));
    w16(bank, 14, 4);
    w16(bank, 16, schema);
    w32(bank, 20, 1);
    w64(bank, 24, bank_len as u64);
    w64(bank, 32, data_off as u64);
    w64(bank, 40, payload.len() as u64);
    bank[data_off..data_off + payload.len()].copy_from_slice(&payload);
    seal_v6(&mut bytes, content_len);
    bytes
}

#[test]
fn star_catalog_aux_schema_is_accepted_and_broken_ones_rejected() {
    let bytes = build_star_service(1);
    for verify in [Verify::HeaderOnly, Verify::Payload] {
        let container = Container::parse(&bytes, verify).expect("valid star catalog container");
        assert_eq!(container.section_count(), 1);
        let section = container.section(0).expect("section");
        assert_eq!(section.series_id, 5);
        assert_eq!(section.bank_mode_id(), 4);
        let bank = container.star_catalog().expect("star catalog");
        assert_eq!(bank.len(), 1);
        assert_eq!(bank.find_by_source_id(32_349).expect("Sirius").ra_rad, 1.0);
        assert_eq!(bank.epoch_bounds().0.jd_tdb(), 2_451_545.0);
        assert_eq!(section.star_catalog().expect("section star catalog"), bank);
        assert_eq!(
            section
                .aux_bank()
                .expect("aux")
                .star_catalog()
                .expect("aux star"),
            bank
        );
        assert!(matches!(
            section.pck_bank(),
            Err(DataError::UnsupportedAuxSchema {
                aux_kind: 4,
                found: 1
            })
        ));
    }

    // Unsupported star schema.
    let bytes = build_star_service(2);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::UnsupportedAuxSchema {
            aux_kind: 4,
            found: 2
        }
    );

    // Broken star payload magic.
    let mut bytes = build_star_service(1);
    bytes[BANK_OFFSET + AUX_BANK_HEADER_LEN] = b'X';
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptAuxBank
    );

    // Broken service section (series_id does not match aux_kind service).
    let mut bytes = build_star_service(1);
    w32(&mut bytes, HEADER_LEN + 64, 4);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::InvalidSection
    );

    // Header aux_kind and section bank_mode disagree.
    let mut bytes = build_star_service(1);
    w16(&mut bytes, BANK_OFFSET + 14, 3);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptAuxBank
    );
}

#[test]
fn v6_constants_match_the_contract() {
    assert_eq!(FORMAT_VERSION_V3, 3);
    assert_eq!(FORMAT_VERSION_V4, 4);
    assert_eq!(FORMAT_VERSION_V5, 5);
    assert_eq!(FORMAT_VERSION_V6, 6);
    assert_eq!(LATEST_FORMAT_VERSION, 6);
    assert_eq!(SUPPORTED_VERSION, 6);
    assert_eq!(TERM_SCHEMA_V6, 9);
    assert_eq!(TermSchema::UniversalV6.id(), 9);
    assert_eq!(BankKind::Catalog.id(), 3);
    assert_eq!(BankKind::AuxTable.id(), 4);
    assert_eq!(BANK_KIND_ANALYTICAL, 1);
    assert_eq!(BANK_KIND_NUMERICAL, 2);
    assert_eq!(BANK_KIND_CATALOG, 3);
    assert_eq!(BANK_KIND_AUX_TABLE, 4);
    assert_eq!(ANALYTICAL_BANK_MAGIC, *b"OCTBANK5");
    assert_eq!(SHARED_BANK_MAGIC, *b"OCTBANK5");
    assert_eq!(ANALYTICAL_BANK_VERSION, 5);
    assert_eq!(SCHEMA6_BANK_VERSION, 5);
    assert_eq!(NUMERIC_BANK_MAGIC, *b"OCTNUM5\0");
    assert_eq!(NUMERIC_BANK_VERSION, 5);
    assert_eq!(CATALOG_BANK_MAGIC, *b"OCTCAT1\0");
    assert_eq!(CATALOG_BANK_VERSION, 1);
    assert_eq!(CATALOG_BANK_HEADER_LEN, 256);
    assert_eq!(AUX_BANK_MAGIC, *b"OCTAUX1\0");
    assert_eq!(AUX_BANK_VERSION, 1);
    assert_eq!(AUX_BANK_HEADER_LEN, 128);
    assert_eq!(EXTENSION_MAGIC, *b"OCTEXT1\0");
    assert_eq!(EXTENSION_VERSION, 1);
    assert_eq!(EXTENSION_HEADER_LEN, 16);
    assert_eq!(EXTENSION_ENTRY_HEADER_LEN, 8);
    assert_eq!(EXTENSION_FLAG_CRITICAL, 1);
    assert_eq!(SUPPORTED_FEATURES_V6, 0);
    assert_eq!(SUPPORTED_BANK_FEATURES_V6, 0);
    assert_eq!(MAX_SECTIONS, 65_536);
    assert_eq!(ROOT_DOMAIN, b"OCTANT-V6-CHUNKED-SHA256");

    // Public extension header mirrors are standard C-like value types.
    let header = TlvHeader {
        magic: EXTENSION_MAGIC,
        version: EXTENSION_VERSION,
        entry_count: 1,
        reserved: 0,
    };
    let entry = TlvEntryHeader {
        tag: 1,
        flags: 0,
        len: 3,
    };
    assert_eq!(header.magic, EXTENSION_MAGIC);
    assert_eq!(entry.len, 3);
}

#[test]
fn legacy_versions_are_rejected_with_supported_6() {
    let base = build_analytical(analytical_bank_with_extension(None, 0));
    for version in [0_u16, 1, 2, 3, 4, 5, 7, 99] {
        let mut bytes = base.clone();
        w16(&mut bytes, 8, version);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::UnsupportedVersion {
                found: version,
                supported: FORMAT_VERSION_V6,
            }
        );
    }
    let container = Container::parse(&base, Verify::Payload).expect("valid v6 container");
    assert_eq!(container.header().format_version, FORMAT_VERSION_V6);
    assert_eq!(container.header().required_features, 0);
    assert_eq!(container.section(0).expect("section").term_schema, 9);
}

#[test]
fn v5_root_domain_is_not_accepted_for_v6_payload() {
    let mut bytes = build_analytical(analytical_bank_with_extension(None, 0));
    assert!(Container::parse(&bytes, Verify::Payload).is_ok());

    let chunk_table_offset = r64(&bytes, 120) as usize;
    let digests = chunk_digests(&bytes, chunk_table_offset);
    let hashed_len = chunk_table_offset as u64 - HEADER_LEN as u64;
    let stale_root = root_digest(b"OCTANT-V5-CHUNKED-SHA256", hashed_len, &digests);
    bytes[56..88].copy_from_slice(&stale_root);

    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::ChecksumMismatch { .. })
    ));
    let parsed = Container::parse(&bytes, Verify::HeaderOnly).expect("structurally valid");
    assert!(matches!(
        parsed.verify_payload(),
        Err(DataError::ChecksumMismatch { .. })
    ));
}

#[test]
fn header_required_features_and_reserved_fields() {
    let base = build_analytical(analytical_bank_with_extension(None, 0));
    for feature in [1_u32, 1 << 17, u32::MAX] {
        let mut bytes = base.clone();
        w32(&mut bytes, 52, feature);
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
            DataError::UnsupportedFeature {
                feature: u64::from(feature),
            }
        );
    }

    for offset in [22_usize, 23] {
        let mut bytes = base.clone();
        bytes[offset] = 1;
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
            DataError::InvalidHeader
        );
    }

    let mut bytes = base.clone();
    w32(&mut bytes, 48, 0);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::InvalidHeader
    );

    let mut bytes = base.clone();
    w32(&mut bytes, 48, (MAX_SECTIONS + 1) as u32);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::InvalidHeader
    );

    for flags in [0_u32, 1 << 3, 1 << 31] {
        let mut bytes = base.clone();
        w32(&mut bytes, 16, flags);
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
            DataError::InvalidHeader
        );
    }
}

#[test]
fn term_schema_v6_is_required() {
    let base = build_analytical(analytical_bank_with_extension(None, 0));
    for schema in [0_u16, 8, 10, 99] {
        let mut bytes = base.clone();
        w16(&mut bytes, HEADER_LEN + 8, schema);
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::UnsupportedTermSchema { found: schema }
        );
    }
}

#[test]
fn old_bank_magic_inside_v6_is_rejected() {
    let mut bytes = build_analytical(analytical_bank_with_extension(None, 0));
    bytes[BANK_OFFSET..BANK_OFFSET + 8].copy_from_slice(b"OCTBANK4");
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn service_bank_shells_are_recognized_and_rejected_typed() {
    // Auxiliary tables are implemented (PCK and star catalog schema 1): a
    // shell-sized zero bank with the aux kind passes service-field validation
    // and then fails OCTAUX1 validation.
    let kind = BankKind::AuxTable.id();
    assert_eq!(u16::from(kind), BANK_KIND_AUX_TABLE);
    let bytes = build_service(kind);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptAuxBank
    );

    // Catalog banks are now implemented: a shell-sized zero bank with the
    // catalog kind passes service-field validation and then fails `OCTCAT1`
    // header validation instead of returning UnsupportedBankKind.
    let kind = BankKind::Catalog.id();
    assert_eq!(u16::from(kind), BANK_KIND_CATALOG);
    let bytes = build_service(kind);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );

    // Unknown bank kinds are rejected with the same typed error.
    let bytes = build_service(5);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::UnsupportedBankKind { found: 5 }
    );

    // Shell field constraints for service sections are still enforced before
    // the typed unsupported-kind error.
    for (offset, value, expected) in [
        (0_usize, 1_u8, DataError::InvalidSection),
        (2, 1, DataError::InvalidSection),
        (3, 1, DataError::InvalidSection),
        (6, 1, DataError::InvalidSection),
        (7, 1, DataError::InvalidSection),
        (11, 1, DataError::InvalidSection),
        (70, 1, DataError::InvalidSection),
        (71, 1, DataError::InvalidSection),
        (76, 1, DataError::CorruptSection),
        (80, 1, DataError::CorruptSection),
        (112, 1, DataError::CorruptSection),
        (113, 1, DataError::CorruptSection),
        (127, 1, DataError::CorruptSection),
    ] {
        let mut bytes = build_service(BankKind::Catalog.id());
        bytes[HEADER_LEN + offset] = value;
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            expected,
            "service offset {offset} must be validated"
        );
    }

    let mut bytes = build_service(BankKind::Catalog.id());
    wi32(&mut bytes, HEADER_LEN, 1);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::InvalidSection
    );

    let mut bytes = build_service(BankKind::Catalog.id());
    w32(&mut bytes, HEADER_LEN + 72, 1);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::InvalidSection
    );

    let mut bytes = build_service(BankKind::Catalog.id());
    w32(&mut bytes, HEADER_LEN + 64, 0);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::InvalidSection
    );

    let mut bytes = build_service(BankKind::Catalog.id());
    w16(&mut bytes, HEADER_LEN + 68, 2);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::BadBankMode { found: 2 }
    );

    // Auxiliary bank_mode must be non-zero; non-zero values reach the typed
    // aux-kind/schema checks after the zero shell fails its OCTAUX1 header.
    {
        let mut bytes = build_service(BankKind::AuxTable.id());
        w16(&mut bytes, HEADER_LEN + 68, 0);
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::BadBankMode { found: 0 }
        );
    }
    {
        let mut bytes = build_service(BankKind::AuxTable.id());
        w16(&mut bytes, HEADER_LEN + 68, 5);
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::CorruptAuxBank
        );
    }

    let mut bytes = build_service(BankKind::Catalog.id());
    wf64(&mut bytes, HEADER_LEN + 16, f64::NAN);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::InvalidSection
    );

    let mut bytes = build_service(BankKind::Catalog.id());
    w64(&mut bytes, HEADER_LEN + 32, BANK_OFFSET as u64 + 4);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::Unaligned
    );

    let mut bytes = build_service(BankKind::Catalog.id());
    w16(&mut bytes, HEADER_LEN + 8, 8);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::UnsupportedTermSchema { found: 8 }
    );
}

#[test]
fn octbank5_accepts_octext1_and_skips_optional_tags() {
    let extension = tlv_with_entries(&[(1, 0, b"provenance"), (2, 0, &[])]);
    let bank = analytical_bank_with_extension(Some(&extension), 0);
    let bytes = build_analytical(bank);
    let container = Container::parse(&bytes, Verify::Payload).expect("valid extension bank");
    let section = container.section(0).expect("section");
    assert!(section.terms_view().is_ok());
}

#[test]
fn octbank5_rejects_critical_unknown_extension_tags() {
    let extension = tlv_with_entries(&[(7, EXTENSION_FLAG_CRITICAL, b"value")]);
    let bank = analytical_bank_with_extension(Some(&extension), 0);
    let bytes = build_analytical(bank);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::UnsupportedExtensionTag { tag: 7 }
    );
}

#[test]
fn octbank5_extension_structure_is_strictly_validated() {
    let valid = tlv_with_entries(&[(1, 0, b"abc"), (2, 0, b"")]);
    assert_eq!(valid.len() % 8, 0);

    let invalid_extensions: Vec<(&str, Vec<u8>, DataError)> = vec![
        (
            "wrong magic",
            {
                let mut ext = valid.clone();
                ext[0] = b'X';
                ext
            },
            DataError::CorruptExtension,
        ),
        (
            "wrong version",
            {
                let mut ext = valid.clone();
                w16(&mut ext, 8, 2);
                ext
            },
            DataError::UnsupportedBankVersion { found: 2 },
        ),
        (
            "nonzero reserved",
            {
                let mut ext = valid.clone();
                w32(&mut ext, 12, 1);
                ext
            },
            DataError::CorruptExtension,
        ),
        (
            "bad entry flags",
            {
                let mut ext = valid.clone();
                w16(&mut ext, 16 + 2, 2);
                ext
            },
            DataError::CorruptExtension,
        ),
        (
            "duplicate tags",
            tlv_with_entries(&[(1, 0, b"a"), (1, 0, b"b")]),
            DataError::CorruptExtension,
        ),
        (
            "descending tags",
            tlv_with_entries(&[(2, 0, b"a"), (1, 0, b"b")]),
            DataError::CorruptExtension,
        ),
        (
            "entry length out of bounds",
            {
                let mut ext = valid.clone();
                w32(&mut ext, 16 + 4, 100);
                ext
            },
            DataError::CorruptExtension,
        ),
        (
            "nonzero padding",
            {
                let mut ext = valid.clone();
                ext[16 + 8 + 3] = 1;
                ext
            },
            DataError::CorruptExtension,
        ),
        (
            "trailing bytes",
            {
                let mut ext = valid.clone();
                ext.extend_from_slice(&[0_u8; 8]);
                ext
            },
            DataError::CorruptExtension,
        ),
        (
            "header only too short",
            vec![0_u8; 8],
            DataError::CorruptExtension,
        ),
    ];
    for (name, extension, expected) in invalid_extensions {
        let bank = analytical_bank_with_extension(Some(&extension), 0);
        let bytes = build_analytical(bank);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            expected,
            "{name}"
        );
    }

    // Pathological entry counts and lengths never allocate or panic.
    let mut too_many = valid.clone();
    w16(&mut too_many, 10, u16::MAX);
    let bytes = build_analytical(analytical_bank_with_extension(Some(&too_many), 0));
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptExtension
    );
}

#[test]
fn octbank5_extension_bounds_alignment_and_overlap() {
    let valid = tlv_with_entries(&[(1, 0, b"abc")]);
    let base_bank = analytical_bank_with_extension(Some(&valid), 0);
    let base = build_analytical(base_bank);
    let bank_offset = BANK_OFFSET;

    // ext_off/ext_len field inconsistencies and alignment.
    for (off_delta, len_delta, expected) in [
        (-1_i64, 0_i64, DataError::CorruptExtension),
        (1, 0, DataError::CorruptExtension),
        (0, 1, DataError::CorruptExtension),
    ] {
        let mut bytes = base.clone();
        let ext_off = r64(&bytes, bank_offset + 152) as i64;
        let ext_len = r64(&bytes, bank_offset + 160) as i64;
        w64(&mut bytes, bank_offset + 152, (ext_off + off_delta) as u64);
        w64(&mut bytes, bank_offset + 160, (ext_len + len_delta) as u64);
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            expected
        );
    }

    for (ext_off, ext_len) in [
        (0_u64, 0_u64),
        (0, r64(&base, bank_offset + 160)),
        (r64(&base, bank_offset + 152), 0),
        (
            r64(&base, bank_offset + 152),
            r64(&base, bank_offset + 160) + 8,
        ),
        (r64(&base, bank_offset + 152), 8),
        (r64(&base, bank_offset + 152), 1 << 40),
        (128, r64(&base, bank_offset + 160)),
        (192, r64(&base, bank_offset + 160)),
        (
            r64(&base, bank_offset + 152) + 8,
            r64(&base, bank_offset + 160),
        ),
    ] {
        let mut bytes = base.clone();
        w64(&mut bytes, bank_offset + 152, ext_off);
        w64(&mut bytes, bank_offset + 160, ext_len);
        let error = Container::parse(&bytes, Verify::Payload).unwrap_err();
        assert!(
            matches!(
                error,
                DataError::CorruptExtension | DataError::CorruptSection
            ),
            "unexpected error for ext_off={ext_off}, ext_len={ext_len}: {error:?}"
        );
    }

    // The extension range must not overlap the payload planes: placing it at
    // the first plane offset is rejected.
    let mut bytes = base.clone();
    let payload_plane_off = r64(&bytes, bank_offset + 40);
    let ext_len = r64(&bytes, bank_offset + 160);
    w64(&mut bytes, bank_offset + 152, payload_plane_off);
    w64(&mut bytes, bank_offset + 160, ext_len);
    let error = Container::parse(&bytes, Verify::Payload).unwrap_err();
    assert!(matches!(
        error,
        DataError::CorruptExtension | DataError::CorruptSection
    ));
}

#[test]
fn octbank5_required_features_and_reserved_tail() {
    let bank = analytical_bank_with_extension(None, 0);
    let base = build_analytical(bank);
    for feature in [1_u64, 1 << 40, u64::MAX] {
        let mut bytes = base.clone();
        w64(&mut bytes, BANK_OFFSET + 168, feature);
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::UnsupportedFeature { feature }
        );
    }

    for offset in [146_usize, 147, 151, 176, 184, 191] {
        let mut bytes = base.clone();
        bytes[BANK_OFFSET + offset] = 1;
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::CorruptSection,
            "reserved bank byte {offset} must be zero"
        );
    }
}

#[test]
fn service_and_extension_mutations_never_panic() {
    let mut seeds = vec![
        build_analytical(analytical_bank_with_extension(
            Some(&tlv_with_entries(&[(1, 0, b"abc")])),
            0,
        )),
        build_service(BankKind::Catalog.id()),
        build_service(BankKind::AuxTable.id()),
    ];
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    for seed in &mut seeds {
        for end in 0..=seed.len() {
            let _ = Container::parse(&seed[..end], Verify::Payload);
        }
        for case in 0..128 {
            let mut bytes = seed.clone();
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let index = (state as usize) % bytes.len();
            bytes[index] ^= 1 << ((state >> 8) % 8);
            let result = catch_unwind(AssertUnwindSafe(|| {
                let _ = Container::parse(&bytes, Verify::HeaderOnly);
                let _ = Container::parse(&bytes, Verify::Payload);
            }));
            assert!(result.is_ok(), "panic in v6 mutation case {case}");
        }
    }
}
