//! Contract, validation, mutation and property tests for `OCTAUX1` auxiliary
//! banks and PCK orientation schema 1 (`OCTPCK1`).

use std::panic::{AssertUnwindSafe, catch_unwind};

use octant_data::ids::{BankKind, TermSchema};
use octant_data::{
    AUX_BANK_HEADER_LEN, AUX_BANK_MAGIC, AUX_BANK_VERSION, AUX_FIELD_PCK_COEFF_PHI,
    AUX_FIELD_PCK_COEFF_PSI, AUX_FIELD_PCK_COEFF_THETA, AUX_FIELD_PCK_COVERAGE_END,
    AUX_FIELD_PCK_COVERAGE_START, AUX_FIELD_PCK_SEGMENT_END, AUX_FIELD_PCK_SEGMENT_INTERVAL,
    AUX_FIELD_PCK_SEGMENT_START, AUX_FLAGS_KNOWN, AUX_KIND_EOP, AUX_KIND_LEAP,
    AUX_KIND_PCK_ORIENTATION, AUX_KIND_STAR_CATALOG, AUX_SCHEMA_PCK_ORIENTATION_V1, AuxBank,
    AuxKind, CHUNK_SIZE, Container, DataError, ENDIANNESS_MARKER, EXTENSION_ENTRY_HEADER_LEN,
    EXTENSION_FLAG_CRITICAL, EXTENSION_HEADER_LEN, EXTENSION_MAGIC, EXTENSION_VERSION,
    FORMAT_VERSION_V5, FORMAT_VERSION_V6, HEADER_FLAG_CHUNKED_SHA256, HEADER_LEN, MAGIC,
    MAX_ABS_EPOCH_ET, MAX_PCK_DEGREE, MAX_PCK_SEGMENTS, MAX_RECORDS_PER_BANK,
    PCK_ANGLE_CONVENTION_SPICE_313, PCK_ANGLE_UNIT_RAD, PCK_BASE_FRAME_SCHEME_NAIF,
    PCK_DESCRIPTOR_LEN, PCK_PAYLOAD_HEADER_LEN, PCK_PAYLOAD_MAGIC, PCK_PAYLOAD_VERSION,
    PCK_REPRESENTATION_CHEBYSHEV_EULER, PCK_TIME_SCALE_TDB, PckBank, ROOT_DOMAIN, SECTION_LEN,
    TermView, Verify,
};

const BANK_OFFSET: usize = HEADER_LEN + SECTION_LEN;
const BANK_HEADER_LEN: usize = AUX_BANK_HEADER_LEN;
const PCK_OFFSET: usize = BANK_OFFSET + BANK_HEADER_LEN;
const DESC0_OFFSET: usize = PCK_OFFSET + PCK_PAYLOAD_HEADER_LEN;
const MINIMAL_RECORDS_OFFSET: usize = DESC0_OFFSET + PCK_DESCRIPTOR_LEN;

// ---------------------------------------------------------------------------
// Byte helpers
// ---------------------------------------------------------------------------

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

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().expect("u16"))
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("u32"))
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("u64"))
}

fn read_f64(bytes: &[u8], offset: usize) -> f64 {
    f64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("f64"))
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

fn seal_v6(bytes: &mut Vec<u8>, chunk_table_offset: usize) {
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
    let flags = read_u32(bytes, 16);
    write_u32(bytes, 16, flags | HEADER_FLAG_CHUNKED_SHA256);
}

fn reseal(bytes: &mut Vec<u8>) {
    let chunk_table_offset = read_u64(bytes, 120) as usize;
    seal_v6(bytes, chunk_table_offset);
}

fn tlv_with_entries(entries: &[(u16, u16, &[u8])]) -> Vec<u8> {
    let mut out = vec![0_u8; EXTENSION_HEADER_LEN];
    out[..EXTENSION_MAGIC.len()].copy_from_slice(&EXTENSION_MAGIC);
    write_u16(&mut out, 8, EXTENSION_VERSION);
    write_u16(&mut out, 10, entries.len() as u16);
    write_u32(&mut out, 12, 0);
    for &(tag, flags, value) in entries {
        let start = out.len();
        out.extend_from_slice(&[0_u8; EXTENSION_ENTRY_HEADER_LEN]);
        write_u16(&mut out, start, tag);
        write_u16(&mut out, start + 2, flags);
        write_u32(&mut out, start + 4, value.len() as u32);
        out.extend_from_slice(value);
        let padded = align(out.len(), 8);
        out.resize(padded, 0);
    }
    out
}

// ---------------------------------------------------------------------------
// Synthetic builders
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct SegmentSpec {
    body_id: i32,
    frame_class_id: i32,
    base_frame_id: i32,
    base_frame_scheme: u8,
    start_et: f64,
    interval_et: f64,
    record_count: u32,
    degree: u16,
    records: Vec<Vec<f64>>,
}

impl SegmentSpec {
    fn new(
        body_id: i32,
        frame_class_id: i32,
        base_frame_id: i32,
        start_et: f64,
        interval_et: f64,
        record_count: u32,
        degree: u16,
    ) -> Self {
        let values_per_record = 3 * (usize::from(degree) + 1);
        let records = (0..record_count as usize)
            .map(|record| {
                (0..values_per_record)
                    .map(|k| 0.5 + 0.001 * ((record * values_per_record + k) as f64))
                    .collect()
            })
            .collect();
        Self {
            body_id,
            frame_class_id,
            base_frame_id,
            base_frame_scheme: PCK_BASE_FRAME_SCHEME_NAIF,
            start_et,
            interval_et,
            record_count,
            degree,
            records,
        }
    }

    fn end_et(&self) -> f64 {
        self.start_et + self.interval_et * f64::from(self.record_count)
    }

    fn with_scheme(mut self, scheme: u8) -> Self {
        self.base_frame_scheme = scheme;
        self
    }
}

fn build_pck_payload(segments: &[SegmentSpec]) -> Vec<u8> {
    assert!(!segments.is_empty());
    let descriptors_off = PCK_PAYLOAD_HEADER_LEN;
    let descriptors_len = segments.len() * PCK_DESCRIPTOR_LEN;
    let records_off = descriptors_off + descriptors_len;
    let mut offsets = Vec::with_capacity(segments.len());
    let mut cursor = records_off;
    for segment in segments {
        let offset = align(cursor, 64);
        offsets.push(offset);
        let stride = 24 * (usize::from(segment.degree) + 1);
        cursor = offset + segment.record_count as usize * stride;
    }
    let data_len = cursor;
    let mut data = vec![0_u8; data_len];

    data[..8].copy_from_slice(&PCK_PAYLOAD_MAGIC);
    write_u16(&mut data, 8, PCK_PAYLOAD_VERSION);
    write_u16(&mut data, 10, PCK_PAYLOAD_HEADER_LEN as u16);
    write_u32(&mut data, 12, 0);
    write_u16(&mut data, 16, PCK_REPRESENTATION_CHEBYSHEV_EULER);
    write_u16(&mut data, 18, PCK_ANGLE_CONVENTION_SPICE_313);
    write_u16(&mut data, 20, PCK_TIME_SCALE_TDB);
    write_u16(&mut data, 22, PCK_ANGLE_UNIT_RAD);
    write_u32(&mut data, 24, segments.len() as u32);
    let total_records: u64 = segments
        .iter()
        .map(|segment| u64::from(segment.record_count))
        .sum();
    write_u32(&mut data, 28, total_records as u32);
    let min_start = segments
        .iter()
        .map(|segment| segment.start_et)
        .fold(f64::INFINITY, f64::min);
    let max_end = segments
        .iter()
        .map(SegmentSpec::end_et)
        .fold(f64::NEG_INFINITY, f64::max);
    write_f64(&mut data, 32, min_start);
    write_f64(&mut data, 40, max_end);
    write_u64(&mut data, 48, descriptors_off as u64);
    write_u64(&mut data, 56, descriptors_len as u64);
    write_u64(&mut data, 64, records_off as u64);
    write_u64(&mut data, 72, (data_len - records_off) as u64);

    for (index, segment) in segments.iter().enumerate() {
        let desk = descriptors_off + index * PCK_DESCRIPTOR_LEN;
        write_i32(&mut data, desk, segment.body_id);
        write_i32(&mut data, desk + 4, segment.frame_class_id);
        write_i32(&mut data, desk + 8, segment.base_frame_id);
        data[desk + 12] = segment.base_frame_scheme;
        data[desk + 13] = 0;
        write_u16(&mut data, desk + 14, 0);
        write_f64(&mut data, desk + 16, segment.start_et);
        write_f64(&mut data, desk + 24, segment.end_et());
        write_f64(&mut data, desk + 32, segment.interval_et);
        write_u64(&mut data, desk + 40, offsets[index] as u64);
        write_u32(&mut data, desk + 48, segment.record_count);
        write_u16(&mut data, desk + 52, segment.degree);
        write_u16(&mut data, desk + 54, 0);
        write_u64(&mut data, desk + 56, 0);

        let stride = 24 * (usize::from(segment.degree) + 1);
        let values_per_record = 3 * (usize::from(segment.degree) + 1);
        assert_eq!(segment.records.len(), segment.record_count as usize);
        for (record_index, record) in segment.records.iter().enumerate() {
            assert_eq!(record.len(), values_per_record);
            let base = offsets[index] + record_index * stride;
            for (value_index, value) in record.iter().enumerate() {
                write_f64(&mut data, base + value_index * 8, *value);
            }
        }
    }
    data
}

fn build_aux_bank(
    payload: &[u8],
    kind: u16,
    schema: u16,
    flags: u16,
    extension: Option<&[u8]>,
    required_features: u64,
) -> Vec<u8> {
    let data_off = BANK_HEADER_LEN;
    let mut out = vec![0_u8; data_off + payload.len()];
    out[data_off..].copy_from_slice(payload);
    let (ext_off, ext_len) = if let Some(extension) = extension {
        let offset = align(out.len(), 8);
        out.resize(offset, 0);
        out.extend_from_slice(extension);
        (offset as u64, extension.len() as u64)
    } else {
        (0, 0)
    };
    let bank_len = align(out.len(), 64);
    out.resize(bank_len, 0);

    out[..8].copy_from_slice(&AUX_BANK_MAGIC);
    write_u16(&mut out, 8, AUX_BANK_VERSION);
    write_u16(&mut out, 10, AUX_BANK_HEADER_LEN as u16);
    write_u16(&mut out, 12, BankKind::AuxTable.id() as u16);
    write_u16(&mut out, 14, kind);
    write_u16(&mut out, 16, schema);
    write_u16(&mut out, 18, flags);
    let row_count = if payload.len() >= PCK_PAYLOAD_HEADER_LEN {
        read_u32(payload, 28)
    } else {
        0
    };
    write_u32(&mut out, 20, row_count);
    write_u64(&mut out, 24, bank_len as u64);
    write_u64(&mut out, 32, data_off as u64);
    write_u64(&mut out, 40, payload.len() as u64);
    write_u64(&mut out, 48, 0);
    write_u64(&mut out, 56, 0);
    write_u64(&mut out, 64, ext_off);
    write_u64(&mut out, 72, ext_len);
    write_u64(&mut out, 80, required_features);
    out
}

fn build_container(
    bank: &[u8],
    validity: Option<(f64, f64)>,
    series_id: Option<u32>,
    bank_mode: Option<u16>,
    term_count: Option<u64>,
) -> Vec<u8> {
    let kind = read_u16(bank, 14);
    let row_count = read_u32(bank, 20);
    let data_off = read_u64(bank, 32) as usize;
    let payload = &bank[data_off..];
    let coverage_start = read_f64(payload, 32);
    let coverage_end = read_f64(payload, 40);
    let validity = validity.unwrap_or((
        2_451_545.0 + coverage_start / 86_400.0,
        2_451_545.0 + coverage_end / 86_400.0,
    ));
    let series_id =
        series_id.unwrap_or_else(|| AuxKind::from_id(kind).map(AuxKind::service_id).unwrap_or(4));
    let bank_mode = bank_mode.unwrap_or(kind);
    let term_count = term_count.unwrap_or(u64::from(row_count));
    let bank_len = bank.len();
    let chunk_table_offset = align(BANK_OFFSET + bank_len, 64);
    let mut bytes = vec![0_u8; chunk_table_offset];

    bytes[..8].copy_from_slice(&MAGIC);
    write_u16(&mut bytes, 8, FORMAT_VERSION_V6);
    write_u16(&mut bytes, 10, HEADER_LEN as u16);
    write_u32(&mut bytes, 12, ENDIANNESS_MARKER);
    write_u32(&mut bytes, 16, HEADER_FLAG_CHUNKED_SHA256);
    write_u16(&mut bytes, 20, 1);
    write_u64(&mut bytes, 32, HEADER_LEN as u64);
    write_u64(&mut bytes, 40, SECTION_LEN as u64);
    write_u32(&mut bytes, 48, 1);

    let section = HEADER_LEN;
    write_u16(&mut bytes, section + 8, TermSchema::UniversalV6.id());
    bytes[section + 10] = BankKind::AuxTable.id();
    write_f64(&mut bytes, section + 16, validity.0);
    write_f64(&mut bytes, section + 24, validity.1);
    write_u64(&mut bytes, section + 32, BANK_OFFSET as u64);
    write_u64(&mut bytes, section + 40, bank_len as u64);
    write_u64(&mut bytes, section + 48, term_count);
    write_u32(&mut bytes, section + 64, series_id);
    write_u16(&mut bytes, section + 68, bank_mode);

    bytes[BANK_OFFSET..BANK_OFFSET + bank_len].copy_from_slice(bank);
    seal_v6(&mut bytes, chunk_table_offset);
    bytes
}

fn minimal_segment() -> SegmentSpec {
    SegmentSpec::new(301, 1_800_304, 1, 0.0, 86_400.0, 2, 0)
}

fn minimal_payload() -> Vec<u8> {
    build_pck_payload(&[minimal_segment()])
}

fn minimal_bank() -> Vec<u8> {
    build_aux_bank(&minimal_payload(), AUX_KIND_PCK_ORIENTATION, 1, 0, None, 0)
}

fn minimal_container() -> Vec<u8> {
    build_container(&minimal_bank(), None, None, None, None)
}

fn expect_header_err(patch: impl FnOnce(&mut Vec<u8>), expected: DataError) {
    let mut bytes = minimal_container();
    patch(&mut bytes);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        expected
    );
}

// ---------------------------------------------------------------------------
// Registry and valid roundtrips
// ---------------------------------------------------------------------------

#[test]
fn aux_registry_constants_and_service_ids() {
    assert_eq!(AUX_KIND_EOP, 1);
    assert_eq!(AUX_KIND_LEAP, 2);
    assert_eq!(AUX_KIND_PCK_ORIENTATION, 3);
    assert_eq!(AUX_KIND_STAR_CATALOG, 4);
    assert_eq!(AUX_FLAGS_KNOWN, 0);
    assert_eq!(AUX_SCHEMA_PCK_ORIENTATION_V1, 1);
    assert_eq!(AUX_BANK_MAGIC, *b"OCTAUX1\0");
    assert_eq!(AUX_BANK_VERSION, 1);
    assert_eq!(AUX_BANK_HEADER_LEN, 128);
    assert_eq!(PCK_PAYLOAD_MAGIC, *b"OCTPCK1\0");
    assert_eq!(PCK_PAYLOAD_VERSION, 1);
    assert_eq!(PCK_PAYLOAD_HEADER_LEN, 128);
    assert_eq!(PCK_DESCRIPTOR_LEN, 64);
    assert_eq!(MAX_PCK_SEGMENTS, 65_536);
    assert_eq!(MAX_PCK_DEGREE, 32);
    assert_eq!(MAX_ABS_EPOCH_ET, 1.0e14);

    let cases = [
        (1_u16, AuxKind::Eop, 2_u32),
        (2, AuxKind::LeapSeconds, 3),
        (3, AuxKind::PckOrientation, 4),
        (4, AuxKind::StarCatalog, 5),
    ];
    for (id, kind, service) in cases {
        assert_eq!(kind.id(), id);
        assert_eq!(AuxKind::from_id(id), Some(kind));
        assert_eq!(kind.service_id(), service);
    }
    assert_eq!(AuxKind::from_id(0), None);
    assert_eq!(AuxKind::from_id(5), None);
    assert_eq!(AuxKind::from_id(u16::MAX), None);

    let errors = [
        DataError::UnsupportedAuxKind { found: 9 },
        DataError::UnsupportedAuxSchema {
            aux_kind: 3,
            found: 2,
        },
        DataError::CorruptAuxBank,
        DataError::NonFiniteAuxValue {
            aux_kind: 3,
            row: 4,
            field: 5,
        },
    ];
    for error in errors {
        assert!(!error.to_string().is_empty());
    }
}

#[test]
fn valid_minimal_pck_bank_roundtrip() {
    let payload = minimal_payload();
    let bank = build_aux_bank(&payload, AUX_KIND_PCK_ORIENTATION, 1, 0, None, 0);
    let bytes = build_container(&bank, None, None, None, None);

    for verify in [Verify::HeaderOnly, Verify::Payload] {
        let container = Container::parse(&bytes, verify).expect("valid minimal aux container");
        assert_eq!(container.section_count(), 1);
        let section = container.section(0).expect("section");
        assert_eq!(section.body_id, 0);
        assert_eq!(section.series_id, 4);
        assert_eq!(section.bank_mode_id(), 3);
        assert_eq!(read_u16(&bytes, HEADER_LEN + 68), 3);
        assert_eq!(section.term_count, 2);
        assert_eq!(section.validity_start.to_bits(), 2_451_545.0_f64.to_bits());
        assert_eq!(section.validity_end.to_bits(), 2_451_547.0_f64.to_bits());

        let aux = section.aux_bank().expect("aux bank");
        assert_eq!(aux, container.aux_bank(0).expect("aux by index"));
        assert_eq!(aux, AuxBank::from_section(&section).expect("from section"));
        assert_eq!(aux.kind(), 3);
        assert_eq!(aux.aux_kind(), Some(AuxKind::PckOrientation));
        assert_eq!(aux.schema(), 1);
        assert_eq!(aux.flags(), 0);
        assert_eq!(aux.row_count(), 2);
        assert_eq!(aux.bank_len(), bank.len() as u64);
        assert_eq!(aux.data(), payload.as_slice());
        assert_eq!(aux.raw_bytes(), bank.as_slice());
        assert_eq!(aux.aux_index(), None);
        assert_eq!(aux.extension(), None);
        assert_eq!(
            aux.star_catalog().unwrap_err(),
            DataError::UnsupportedAuxSchema {
                aux_kind: AUX_KIND_PCK_ORIENTATION,
                found: AUX_SCHEMA_PCK_ORIENTATION_V1,
            }
        );
        assert_eq!(
            section.star_catalog().unwrap_err(),
            DataError::UnsupportedAuxSchema {
                aux_kind: AUX_KIND_PCK_ORIENTATION,
                found: AUX_SCHEMA_PCK_ORIENTATION_V1,
            }
        );
        assert_eq!(
            container.star_catalog().unwrap_err(),
            DataError::InvalidSection
        );

        match section.terms_view().expect("term view") {
            TermView::Aux(view) => assert_eq!(view, aux),
            other => panic!("unexpected term view {other:?}"),
        }

        let pck = aux.pck_orientation().expect("pck from aux");
        assert_eq!(pck, section.pck_bank().expect("pck from section"));
        assert_eq!(pck, container.pck_bank(0).expect("pck by index"));
        assert_eq!(pck, PckBank::parse(&payload).expect("direct pck parse"));
        assert_eq!(pck.raw_bytes(), payload.as_slice());
        assert_eq!(pck.segment_count(), 1);
        assert_eq!(pck.total_records(), 2);
        assert_eq!(pck.coverage_et(), (0.0, 2.0 * 86_400.0));

        let segment = pck.segment(0).expect("segment 0");
        assert_eq!(segment.body_id(), 301);
        assert_eq!(segment.frame_class_id(), 1_800_304);
        assert_eq!(segment.base_frame_id(), 1);
        assert_eq!(segment.base_frame_scheme(), 1);
        assert_eq!(segment.start_et(), 0.0);
        assert_eq!(segment.end_et(), 2.0 * 86_400.0);
        assert_eq!(segment.interval_et(), 86_400.0);
        assert_eq!(segment.record_count(), 2);
        assert_eq!(segment.degree(), 0);
        assert_eq!(segment.coefficient(0, 0, 0), Some(0.5));
        assert_eq!(segment.coefficient(0, 1, 0), Some(0.501));
        assert_eq!(segment.coefficient(1, 2, 0), Some(0.505));
        assert_eq!(segment.coefficient(2, 0, 0), None);
        assert_eq!(segment.coefficient(0, 3, 0), None);
        assert_eq!(segment.coefficient(0, 0, 1), None);
        let phi = segment.coefficients(0, 0).expect("phi bytes");
        assert_eq!(phi.len(), 8);
        assert_eq!(f64::from_le_bytes(phi.try_into().expect("f64")), 0.5);
        let theta = segment.coefficients(1, 1).expect("theta bytes");
        assert_eq!(theta.len(), 8);
        assert_eq!(f64::from_le_bytes(theta.try_into().expect("f64")), 0.504);
        assert_eq!(segment.coefficients(0, 3), None);
        assert_eq!(segment.coefficients(2, 0), None);
        assert_eq!(segment.records_bytes().len(), 2 * 24);

        let segments: Vec<_> = pck.segments().collect();
        assert_eq!(segments, vec![segment]);
        assert_eq!(pck.segments().len(), 1);
        assert_eq!(pck.segment(1), None);

        assert_eq!(container.service(4), Some(section));
        assert_eq!(container.service(2), None);
        assert_eq!(container.services().count(), 1);
        assert_eq!(
            container.aux_bank(1).unwrap_err(),
            DataError::InvalidSection
        );
        assert_eq!(
            container.pck_bank(1).unwrap_err(),
            DataError::InvalidSection
        );
        assert_eq!(
            container.catalog_bank(0).unwrap_err(),
            DataError::UnsupportedBankKind { found: 4 }
        );
    }
}

#[test]
fn pck_degrees_and_multiple_segments_frames_and_gaps() {
    let segments = [
        SegmentSpec::new(301, 1_800_304, 1, 0.0, 1_000.0, 2, 1),
        SegmentSpec::new(301, 1_800_304, 1, 5_000.0, 200.0, 3, 9),
        SegmentSpec::new(301, 1_800_304, 1, 5_600.0, 50.0, 1, 14),
        SegmentSpec::new(301, 1_900_301, 1, 0.0, 10_000.0, 1, 32),
        SegmentSpec::new(399, 31_006, 17, -1_000.0, 500.0, 2, 0),
        SegmentSpec::new(399, 31_007, 1, -1_000.0, 500.0, 1, 2).with_scheme(1),
    ];
    // Descriptor order is strictly by frame_class_id; move the two low class
    // ids (31006, 31007) to the front while keeping per-class groups contiguous.
    let ordered = [4, 5, 0, 1, 2, 3];
    let segments: Vec<_> = ordered
        .iter()
        .map(|index| segments[*index].clone())
        .collect();
    let payload = build_pck_payload(&segments);
    let bank = build_aux_bank(&payload, AUX_KIND_PCK_ORIENTATION, 1, 0, None, 0);
    let bytes = build_container(&bank, None, None, None, None);
    let container = Container::parse(&bytes, Verify::Payload).expect("multi-segment container");
    let section = container.section(0).expect("section");
    let aux = section.aux_bank().expect("aux");
    let pck = aux.pck_orientation().expect("pck");
    assert_eq!(pck.segment_count(), segments.len());
    let total: u32 = segments.iter().map(|segment| segment.record_count).sum();
    assert_eq!(total, 10);
    assert_eq!(pck.total_records(), total);
    assert_eq!(aux.row_count(), total);
    assert_eq!(section.term_count, u64::from(total));
    let min_start = segments
        .iter()
        .map(|segment| segment.start_et)
        .fold(f64::INFINITY, f64::min);
    let max_end = segments
        .iter()
        .map(SegmentSpec::end_et)
        .fold(f64::NEG_INFINITY, f64::max);
    assert_eq!(pck.coverage_et(), (min_start, max_end));

    let collected: Vec<_> = pck.segments().collect();
    assert_eq!(collected.len(), segments.len());
    assert_eq!(pck.segments().len(), segments.len());
    for (index, spec) in segments.iter().enumerate() {
        let segment = pck.segment(index).expect("segment");
        assert_eq!(collected[index], segment);
        assert_eq!(segment.body_id(), spec.body_id);
        assert_eq!(segment.frame_class_id(), spec.frame_class_id);
        assert_eq!(segment.base_frame_id(), spec.base_frame_id);
        assert_eq!(segment.base_frame_scheme(), spec.base_frame_scheme);
        assert_eq!(segment.start_et(), spec.start_et);
        assert_eq!(segment.end_et(), spec.end_et());
        assert_eq!(segment.interval_et(), spec.interval_et);
        assert_eq!(segment.record_count(), spec.record_count);
        assert_eq!(segment.degree(), spec.degree);
        the_coefficients_match(&segment, spec);
    }
    assert_eq!(pck.segment(segments.len()), None);
}

fn the_coefficients_match(segment: &octant_data::PckSegment<'_>, spec: &SegmentSpec) {
    let coeffs = usize::from(spec.degree) + 1;
    for record in 0..spec.record_count {
        for angle in 0..3 {
            let bytes = segment.coefficients(record, angle).expect("coeff bytes");
            assert_eq!(bytes.len(), coeffs * 8);
            for k in 0..coeffs {
                let index = angle * coeffs + k;
                let expected = spec.records[record as usize][index];
                let actual = segment.coefficient(record, angle, k).expect("coefficient");
                assert_eq!(actual.to_bits(), expected.to_bits());
                let raw =
                    f64::from_le_bytes(bytes[k * 8..k * 8 + 8].try_into().expect("f64 bytes"));
                assert_eq!(raw.to_bits(), expected.to_bits());
            }
        }
    }
    assert_eq!(segment.coefficient(spec.record_count, 0, 0), None);
    assert_eq!(segment.coefficients(spec.record_count, 0), None);
}

#[test]
fn extension_tlv_and_features_roundtrip() {
    let payload = minimal_payload();
    let extension = tlv_with_entries(&[(1, 0, b"provenance"), (2, 0, b""), (9, 0, b"x")]);
    let bank = build_aux_bank(
        &payload,
        AUX_KIND_PCK_ORIENTATION,
        1,
        0,
        Some(&extension),
        0,
    );
    let bytes = build_container(&bank, None, None, None, None);
    let container = Container::parse(&bytes, Verify::Payload).expect("valid extension aux");
    let aux = container.aux_bank(0).expect("aux");
    assert_eq!(aux.extension(), Some(extension.as_slice()));
    assert!(aux.pck_orientation().is_ok());

    // Non-zero bank tail padding after an extension is rejected.
    let mut mutated = bytes.clone();
    let bank_len = read_u64(&mutated, HEADER_LEN + 40) as usize;
    let ext_off = read_u64(&mutated, BANK_OFFSET + 64) as usize;
    let ext_len = read_u64(&mutated, BANK_OFFSET + 72) as usize;
    let tail_start = ext_off + ext_len;
    assert!(tail_start < bank_len);
    mutated[BANK_OFFSET + tail_start] = 1;
    reseal(&mut mutated);
    assert_eq!(
        Container::parse(&mutated, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptAuxBank
    );
}

#[test]
fn extension_critical_tag_and_corrupt_tlv_are_rejected() {
    let payload = minimal_payload();

    let critical = tlv_with_entries(&[(7, EXTENSION_FLAG_CRITICAL, b"value")]);
    let bank = build_aux_bank(&payload, AUX_KIND_PCK_ORIENTATION, 1, 0, Some(&critical), 0);
    let bytes = build_container(&bank, None, None, None, None);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::UnsupportedExtensionTag { tag: 7 }
    );

    let valid = tlv_with_entries(&[(1, 0, b"abc"), (2, 0, b"")]);
    let invalid: Vec<(&str, Vec<u8>, DataError)> = vec![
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
                write_u16(&mut ext, 8, 2);
                ext
            },
            DataError::UnsupportedBankVersion { found: 2 },
        ),
        (
            "whitespace reserved",
            {
                let mut ext = valid.clone();
                write_u32(&mut ext, 12, 1);
                ext
            },
            DataError::CorruptExtension,
        ),
        (
            "bad entry flags",
            {
                let mut ext = valid.clone();
                write_u16(&mut ext, 16 + 2, 2);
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
                write_u32(&mut ext, 16 + 4, 100);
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
        ("header only", vec![0_u8; 8], DataError::CorruptAuxBank),
    ];
    for (name, extension, expected) in invalid {
        let bank = build_aux_bank(
            &payload,
            AUX_KIND_PCK_ORIENTATION,
            1,
            0,
            Some(&extension),
            0,
        );
        let bytes = build_container(&bank, None, None, None, None);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            expected,
            "{name}"
        );
    }

    // Header ext_len >= 16, multiples of 8, and both fields agree.
    for (off, len) in [
        (0_u64, 16_u64),
        (368, 0),
        (368, 8),
        (368, 24),
        (369, 24),
        (376, 24),
        (u64::MAX, 24),
    ] {
        let mut bytes = minimal_container();
        write_u64(&mut bytes, BANK_OFFSET + 64, off);
        write_u64(&mut bytes, BANK_OFFSET + 72, len);
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
            DataError::CorruptAuxBank,
            "ext_off={off} ext_len={len}"
        );
    }

    // Extension overlapping data is rejected.
    let bank = build_aux_bank(&payload, AUX_KIND_PCK_ORIENTATION, 1, 0, Some(&valid), 0);
    let mut bytes = build_container(&bank, None, None, None, None);
    let ext_off = read_u64(&bytes, BANK_OFFSET + 64);
    let ext_len = read_u64(&bytes, BANK_OFFSET + 72);
    write_u64(&mut bytes, BANK_OFFSET + 64, 128);
    write_u64(&mut bytes, BANK_OFFSET + 72, ext_len);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptAuxBank
    );
    let mut bytes = build_container(&bank, None, None, None, None);
    write_u64(&mut bytes, BANK_OFFSET + 32, ext_off);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptAuxBank
    );

    for feature in [1_u64, 1 << 40, u64::MAX] {
        let bank = build_aux_bank(&payload, AUX_KIND_PCK_ORIENTATION, 1, 0, None, feature);
        let bytes = build_container(&bank, None, None, None, None);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::UnsupportedFeature { feature }
        );
    }

    for flags in [1_u16, 2, u16::MAX] {
        let bank = build_aux_bank(&payload, AUX_KIND_PCK_ORIENTATION, 1, flags, None, 0);
        let bytes = build_container(&bank, None, None, None, None);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            DataError::BadBankFlags {
                found: u64::from(flags)
            }
        );
    }
}

// ---------------------------------------------------------------------------
// OCTAUX1 header and section mutations
// ---------------------------------------------------------------------------

#[test]
fn aux_header_magic_version_length_kind_reserved() {
    expect_header_err(
        |bytes| bytes[BANK_OFFSET..BANK_OFFSET + 8].copy_from_slice(b"OCTAUX0\0"),
        DataError::CorruptAuxBank,
    );
    expect_header_err(
        |bytes| write_u16(bytes, BANK_OFFSET + 8, 2),
        DataError::UnsupportedBankVersion { found: 2 },
    );
    expect_header_err(
        |bytes| write_u16(bytes, BANK_OFFSET + 10, 64),
        DataError::CorruptAuxBank,
    );
    expect_header_err(
        |bytes| write_u16(bytes, BANK_OFFSET + 12, 3),
        DataError::CorruptAuxBank,
    );
    for offset in [88_usize, 89, 100, 127] {
        expect_header_err(
            |bytes| bytes[BANK_OFFSET + offset] = 1,
            DataError::CorruptAuxBank,
        );
    }
}

#[test]
fn aux_kind_and_schema_are_typed() {
    // Unknown aux_kind in the header, even when the section still says 3.
    let mut bytes = minimal_container();
    write_u16(&mut bytes, BANK_OFFSET + 14, 99);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::UnsupportedAuxKind { found: 99 }
    );

    // Header and section bank_mode both unknown -> UnsupportedAuxKind.
    let mut bytes = minimal_container();
    write_u16(&mut bytes, BANK_OFFSET + 14, 99);
    write_u16(&mut bytes, HEADER_LEN + 68, 99);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::UnsupportedAuxKind { found: 99 }
    );

    // Header aux_kind differs from section.bank_mode.
    expect_header_err(
        |bytes| {
            write_u16(bytes, BANK_OFFSET + 14, AUX_KIND_EOP);
        },
        DataError::CorruptAuxBank,
    );
    let mut bytes = minimal_container();
    write_u16(&mut bytes, HEADER_LEN + 68, AUX_KIND_EOP);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptAuxBank
    );

    // Known aux_kinds with unsupported schemas are typed. Star catalog
    // schema 1 is implemented and reaches payload validation instead.
    for (kind, schema) in [
        (AUX_KIND_EOP, 1_u16),
        (AUX_KIND_LEAP, 1),
        (AUX_KIND_STAR_CATALOG, 2),
        (AUX_KIND_STAR_CATALOG, 3),
        (AUX_KIND_STAR_CATALOG, 99),
        (AUX_KIND_PCK_ORIENTATION, 0),
        (AUX_KIND_PCK_ORIENTATION, 2),
        (AUX_KIND_PCK_ORIENTATION, 99),
    ] {
        let payload = minimal_payload();
        let bank = build_aux_bank(&payload, kind, schema, 0, None, 0);
        let bytes = build_container(&bank, None, None, None, None);
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
            DataError::UnsupportedAuxSchema {
                aux_kind: kind,
                found: schema
            },
            "kind={kind} schema={schema}"
        );
    }

    // Star catalog schema 1 is supported: a PCK payload is not a valid
    // OCTSTR1 payload, so validation fails as corrupt data, not unsupported.
    let payload = minimal_payload();
    let bank = build_aux_bank(&payload, AUX_KIND_STAR_CATALOG, 1, 0, None, 0);
    let bytes = build_container(&bank, None, None, None, None);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptAuxBank
    );
}

#[test]
fn aux_section_service_fields_and_mode_are_validated() {
    // bank_mode zero is rejected as BadBankMode.
    let mut bytes = minimal_container();
    write_u16(&mut bytes, HEADER_LEN + 68, 0);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::BadBankMode { found: 0 }
    );

    // bank_mode mismatch (non-zero) is a corrupt aux header relation.
    for mode in [1_u16, 2, 5, 300] {
        let mut bytes = minimal_container();
        write_u16(&mut bytes, HEADER_LEN + 68, mode);
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
            DataError::CorruptAuxBank,
            "mode={mode}"
        );
    }

    // Non-canonical or zero service_id.
    for service in [0_u32, 1, 2, 3, 5, 999] {
        let mut bytes = minimal_container();
        write_u32(&mut bytes, HEADER_LEN + 64, service);
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
            DataError::InvalidSection,
            "service={service}"
        );
    }

    // Service fields must be zero.
    for (offset, value) in [
        (0_usize, 1_u8),
        (2, 1),
        (3, 1),
        (4, 1),
        (6, 1),
        (7, 1),
        (11, 1),
        (70, 1),
        (71, 1),
    ] {
        let mut bytes = minimal_container();
        bytes[HEADER_LEN + offset] = value;
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
            DataError::InvalidSection,
            "section byte {offset}"
        );
    }
    for offset in [76_usize, 77, 80, 100, 112, 113, 127] {
        let mut bytes = minimal_container();
        bytes[HEADER_LEN + offset] = 1;
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
            DataError::CorruptSection,
            "reserved section byte {offset}"
        );
    }
    // frame_id / target / center / flags are nonzero service fields.
    for offset in [12_usize, 56, 60, 72] {
        let mut bytes = minimal_container();
        write_u32(&mut bytes, HEADER_LEN + offset, 1);
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
            DataError::InvalidSection,
            "section u32 offset {offset}"
        );
    }

    // Non-finite section validity is rejected before the bank.
    let mut bytes = minimal_container();
    write_f64(&mut bytes, HEADER_LEN + 16, f64::NAN);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::InvalidSection
    );

    // term_schema must be 9.
    let mut bytes = minimal_container();
    write_u16(&mut bytes, HEADER_LEN + 8, 8);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::UnsupportedTermSchema { found: 8 }
    );
}

#[test]
fn aux_row_counts_bank_len_and_offsets() {
    // row_count mismatch with section.term_count.
    expect_header_err(
        |bytes| write_u32(bytes, BANK_OFFSET + 20, 3),
        DataError::CorruptAuxBank,
    );
    // row_count zero.
    expect_header_err(
        |bytes| write_u32(bytes, BANK_OFFSET + 20, 0),
        DataError::CorruptAuxBank,
    );
    // row_count over the global limit.
    expect_header_err(
        |bytes| {
            write_u32(bytes, BANK_OFFSET + 20, MAX_RECORDS_PER_BANK as u32 + 1);
        },
        DataError::CorruptAuxBank,
    );
    // section term_count mismatch with header row_count.
    let mut bytes = minimal_container();
    write_u64(&mut bytes, HEADER_LEN + 48, 3);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptAuxBank
    );

    // bank_len mismatches the actual/validated length.
    for value in [0_u64, 384 - 64, 384 + 64, 1 << 40] {
        expect_header_err(
            |bytes| write_u64(bytes, BANK_OFFSET + 24, value),
            DataError::CorruptAuxBank,
        );
    }

    // data_off alignment/bounds and data_len.
    for (off, len) in [
        (64_u64, 240_u64),
        (129, 240),
        (132, 240),
        (136, 240),
        (128, 0),
        (128, 241),
        (128, 1 << 40),
        (u64::MAX, 240),
        (0, 240),
    ] {
        expect_header_err(
            |bytes| {
                write_u64(bytes, BANK_OFFSET + 32, off);
                write_u64(bytes, BANK_OFFSET + 40, len);
            },
            DataError::CorruptAuxBank,
        );
    }

    // data_len shorter leaves a non-zero gap (payload data) -> corrupt.
    expect_header_err(
        |bytes| write_u64(bytes, BANK_OFFSET + 40, 232),
        DataError::CorruptAuxBank,
    );

    // Non-zero zero-padding tail at the end of the bank.
    expect_header_err(
        |bytes| bytes[BANK_OFFSET + 383] = 1,
        DataError::CorruptAuxBank,
    );

    // aux_index offsets/lengths: malformed combinations are corrupt.
    for (off, len) in [
        (0_u64, 8_u64),
        (368, 0),
        (369, 8),
        (128, 8),
        (384, 8),
        (368, 32),
    ] {
        expect_header_err(
            |bytes| {
                write_u64(bytes, BANK_OFFSET + 48, off);
                write_u64(bytes, BANK_OFFSET + 56, len);
            },
            DataError::CorruptAuxBank,
        );
    }
    // Structurally valid aux_index region is still forbidden for PCK schema 1.
    expect_header_err(
        |bytes| {
            write_u64(bytes, BANK_OFFSET + 48, 368);
            write_u64(bytes, BANK_OFFSET + 56, 8);
        },
        DataError::CorruptAuxBank,
    );
}

// ---------------------------------------------------------------------------
// PCK payload mutations
// ---------------------------------------------------------------------------

type Patch = fn(&mut Vec<u8>);
type ErrorCase = (&'static str, DataError, Patch);

fn assert_error_cases(cases: &[ErrorCase]) {
    for (name, expected, patch) in cases {
        let mut bytes = minimal_container();
        patch(&mut bytes);
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
            *expected,
            "{name}"
        );
    }
}

#[test]
fn pck_payload_header_fields_are_validated() {
    assert_error_cases(&[
        (
            "magic",
            DataError::CorruptAuxBank,
            (|bytes| bytes[PCK_OFFSET..PCK_OFFSET + 8].copy_from_slice(b"OCTPCK0\0")) as Patch,
        ),
        ("version", DataError::CorruptAuxBank, |bytes| {
            write_u16(bytes, PCK_OFFSET + 8, 2)
        }),
        ("header len", DataError::CorruptAuxBank, |bytes| {
            write_u16(bytes, PCK_OFFSET + 10, 64)
        }),
        ("flags", DataError::CorruptAuxBank, |bytes| {
            write_u32(bytes, PCK_OFFSET + 12, 1)
        }),
        ("representation", DataError::CorruptAuxBank, |bytes| {
            write_u16(bytes, PCK_OFFSET + 16, 2)
        }),
        ("angle convention", DataError::CorruptAuxBank, |bytes| {
            write_u16(bytes, PCK_OFFSET + 18, 2)
        }),
        ("time scale", DataError::CorruptAuxBank, |bytes| {
            write_u16(bytes, PCK_OFFSET + 20, 2)
        }),
        ("angle unit", DataError::CorruptAuxBank, |bytes| {
            write_u16(bytes, PCK_OFFSET + 22, 2)
        }),
        ("reserved", DataError::CorruptAuxBank, |bytes| {
            bytes[PCK_OFFSET + 80] = 1
        }),
        ("segment count zero", DataError::CorruptAuxBank, |bytes| {
            write_u32(bytes, PCK_OFFSET + 24, 0)
        }),
        (
            "segment count too large",
            DataError::CorruptAuxBank,
            |bytes| write_u32(bytes, PCK_OFFSET + 24, MAX_PCK_SEGMENTS as u32 + 1),
        ),
        ("total records zero", DataError::CorruptAuxBank, |bytes| {
            write_u32(bytes, PCK_OFFSET + 28, 0)
        }),
        (
            "total records mismatch",
            DataError::CorruptAuxBank,
            |bytes| write_u32(bytes, PCK_OFFSET + 28, 3),
        ),
        (
            "coverage start mismatch",
            DataError::CorruptAuxBank,
            |bytes| write_f64(bytes, PCK_OFFSET + 32, -1.0),
        ),
        (
            "coverage end mismatch",
            DataError::CorruptAuxBank,
            |bytes| write_f64(bytes, PCK_OFFSET + 40, 10.0),
        ),
    ]);
    assert_error_cases(&[
        (
            "descriptors off unaligned",
            DataError::CorruptAuxBank,
            |bytes| write_u64(bytes, PCK_OFFSET + 48, 129),
        ),
        ("descriptors off zero", DataError::CorruptAuxBank, |bytes| {
            write_u64(bytes, PCK_OFFSET + 48, 0)
        }),
        ("descriptors len", DataError::CorruptAuxBank, |bytes| {
            write_u64(bytes, PCK_OFFSET + 56, 128)
        }),
        (
            "records off unaligned",
            DataError::CorruptAuxBank,
            |bytes| write_u64(bytes, PCK_OFFSET + 64, 196),
        ),
        ("records len zero", DataError::CorruptAuxBank, |bytes| {
            write_u64(bytes, PCK_OFFSET + 72, 0)
        }),
        ("records len mismatch", DataError::CorruptAuxBank, |bytes| {
            write_u64(bytes, PCK_OFFSET + 72, 40)
        }),
    ]);

    // Header coverage epochs outside the supported magnitude range.
    for patch in [
        (|bytes: &mut Vec<u8>| {
            write_f64(bytes, PCK_OFFSET + 32, -2.0e14);
            write_f64(bytes, PCK_OFFSET + 40, 2.0e14);
        }) as fn(&mut Vec<u8>),
        |bytes: &mut Vec<u8>| write_f64(bytes, PCK_OFFSET + 32, 2.0e14),
        |bytes: &mut Vec<u8>| write_f64(bytes, PCK_OFFSET + 40, 2.0e14),
        |bytes: &mut Vec<u8>| {
            write_f64(bytes, PCK_OFFSET + 32, 100.0);
            write_f64(bytes, PCK_OFFSET + 40, 100.0);
        },
    ] {
        let mut bytes = minimal_container();
        patch(&mut bytes);
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
            DataError::CorruptAuxBank
        );
    }
}

#[test]
fn pck_non_finite_header_descriptor_and_coefficients() {
    for (field, offset) in [
        (AUX_FIELD_PCK_COVERAGE_START, 32_usize),
        (AUX_FIELD_PCK_COVERAGE_END, 40),
    ] {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut bytes = minimal_container();
            write_f64(&mut bytes, PCK_OFFSET + offset, value);
            reseal(&mut bytes);
            assert_eq!(
                Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
                DataError::NonFiniteAuxValue {
                    aux_kind: 3,
                    row: 0,
                    field
                }
            );
        }
    }
    for (field, offset) in [
        (AUX_FIELD_PCK_SEGMENT_START, 16_usize),
        (AUX_FIELD_PCK_SEGMENT_END, 24),
        (AUX_FIELD_PCK_SEGMENT_INTERVAL, 32),
    ] {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut bytes = minimal_container();
            write_f64(&mut bytes, DESC0_OFFSET + offset, value);
            reseal(&mut bytes);
            assert_eq!(
                Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
                DataError::NonFiniteAuxValue {
                    aux_kind: 3,
                    row: 0,
                    field
                },
                "descriptor field {field}"
            );
        }
    }
    for (field, record, angle, value) in [
        (AUX_FIELD_PCK_COEFF_PHI, 0_u32, 0_usize, f64::NAN),
        (AUX_FIELD_PCK_COEFF_THETA, 0, 1, f64::INFINITY),
        (AUX_FIELD_PCK_COEFF_PSI, 1, 2, f64::NEG_INFINITY),
    ] {
        let mut bytes = minimal_container();
        let offset = MINIMAL_RECORDS_OFFSET + record as usize * 24 + angle * 8;
        write_f64(&mut bytes, offset, value);
        reseal(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
            DataError::NonFiniteAuxValue {
                aux_kind: 3,
                row: record,
                field
            }
        );
    }
}

#[test]
fn pck_descriptor_fields_are_validated() {
    assert_error_cases(&[
        ("body_id zero", DataError::CorruptAuxBank, |bytes| {
            write_i32(bytes, DESC0_OFFSET, 0)
        }),
        ("frame_class_id zero", DataError::CorruptAuxBank, |bytes| {
            write_i32(bytes, DESC0_OFFSET + 4, 0)
        }),
        ("base_frame_id zero", DataError::CorruptAuxBank, |bytes| {
            write_i32(bytes, DESC0_OFFSET + 8, 0)
        }),
        ("base_frame_scheme", DataError::CorruptAuxBank, |bytes| {
            bytes[DESC0_OFFSET + 12] = 2
        }),
        ("descriptor flags", DataError::CorruptAuxBank, |bytes| {
            bytes[DESC0_OFFSET + 13] = 1
        }),
        (
            "descriptor reserved u16",
            DataError::CorruptAuxBank,
            |bytes| write_u16(bytes, DESC0_OFFSET + 14, 1),
        ),
        (
            "descriptor reserved u16 tail",
            DataError::CorruptAuxBank,
            |bytes| write_u16(bytes, DESC0_OFFSET + 54, 1),
        ),
        (
            "descriptor reserved u64",
            DataError::CorruptAuxBank,
            |bytes| write_u64(bytes, DESC0_OFFSET + 56, 1),
        ),
        ("start >= end", DataError::CorruptAuxBank, |bytes| {
            write_f64(bytes, DESC0_OFFSET + 16, 2.0 * 86_400.0)
        }),
        ("interval zero", DataError::CorruptAuxBank, |bytes| {
            write_f64(bytes, DESC0_OFFSET + 32, 0.0)
        }),
        ("interval negative", DataError::CorruptAuxBank, |bytes| {
            write_f64(bytes, DESC0_OFFSET + 32, -86_400.0)
        }),
        ("degree 33", DataError::CorruptAuxBank, |bytes| {
            write_u16(bytes, DESC0_OFFSET + 52, 33)
        }),
    ]);
    assert_error_cases(&[
        ("record_count zero", DataError::CorruptAuxBank, |bytes| {
            write_u32(bytes, DESC0_OFFSET + 48, 0)
        }),
        (
            "records_off unaligned",
            DataError::CorruptAuxBank,
            |bytes| write_u64(bytes, DESC0_OFFSET + 40, 193),
        ),
        (
            "records_off wrong start",
            DataError::CorruptAuxBank,
            |bytes| write_u64(bytes, DESC0_OFFSET + 40, 256),
        ),
        (
            "end does not match grid",
            DataError::CorruptAuxBank,
            |bytes| {
                let end = read_f64(bytes, DESC0_OFFSET + 24);
                write_f64(bytes, DESC0_OFFSET + 24, end + 1.0);
            },
        ),
        ("record_count grows", DataError::CorruptAuxBank, |bytes| {
            write_u32(bytes, DESC0_OFFSET + 48, 3)
        }),
        ("epoch too large", DataError::CorruptAuxBank, |bytes| {
            write_f64(bytes, DESC0_OFFSET + 16, 1.5e14);
            write_f64(bytes, DESC0_OFFSET + 24, 1.5e14 + 86_400.0);
        }),
    ]);
}

#[test]
fn pck_segment_ordering_overlap_and_group_consistency() {
    // Overlapping segments in one frame are rejected.
    let payload = build_pck_payload(&[
        SegmentSpec::new(301, 1_800_304, 1, 0.0, 100.0, 2, 0),
        SegmentSpec::new(301, 1_800_304, 1, 150.0, 100.0, 2, 0),
    ]);
    let bank = build_aux_bank(&payload, AUX_KIND_PCK_ORIENTATION, 1, 0, None, 0);
    let bytes = build_container(&bank, None, None, None, None);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptAuxBank
    );

    // Gaps and touched boundaries inside one frame are allowed.
    let payload = build_pck_payload(&[
        SegmentSpec::new(301, 1_800_304, 1, 0.0, 100.0, 2, 0),
        SegmentSpec::new(301, 1_800_304, 1, 200.0, 100.0, 2, 0),
        SegmentSpec::new(301, 1_800_304, 1, 500.0, 100.0, 1, 0),
    ]);
    let bank = build_aux_bank(&payload, AUX_KIND_PCK_ORIENTATION, 1, 0, None, 0);
    let bytes = build_container(&bank, None, None, None, None);
    let container = Container::parse(&bytes, Verify::HeaderOnly).expect("gaps and touch valid");
    assert_eq!(container.pck_bank(0).expect("pck").segment_count(), 3);

    // Descending frame_class_id is rejected.
    let payload = build_pck_payload(&[
        SegmentSpec::new(301, 20, 1, 0.0, 100.0, 1, 0),
        SegmentSpec::new(301, 10, 1, 0.0, 100.0, 1, 0),
    ]);
    let bank = build_aux_bank(&payload, AUX_KIND_PCK_ORIENTATION, 1, 0, None, 0);
    let bytes = build_container(&bank, None, None, None, None);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptAuxBank
    );

    // Same class with a different body or base frame is rejected.
    for second in [
        SegmentSpec::new(399, 1_800_304, 1, 500.0, 100.0, 1, 0),
        SegmentSpec::new(301, 1_800_304, 17, 500.0, 100.0, 1, 0),
        SegmentSpec::new(301, 1_800_304, 1, 500.0, 100.0, 1, 0).with_scheme(2),
    ] {
        let payload = build_pck_payload(&[
            SegmentSpec::new(301, 1_800_304, 1, 0.0, 100.0, 1, 0),
            second,
        ]);
        let bank = build_aux_bank(&payload, AUX_KIND_PCK_ORIENTATION, 1, 0, None, 0);
        let bytes = build_container(&bank, None, None, None, None);
        let error = Container::parse(&bytes, Verify::HeaderOnly).unwrap_err();
        assert!(
            matches!(error, DataError::CorruptAuxBank),
            "unexpected error {error:?}"
        );
    }

    // Different classes may overlap in time; same class may be unsorted in time
    // only if non-overlapping and strictly increasing.
    let payload = build_pck_payload(&[
        SegmentSpec::new(301, 1, 1, 0.0, 100.0, 1, 0),
        SegmentSpec::new(301, 2, 1, 0.0, 100.0, 1, 0),
    ]);
    let bank = build_aux_bank(&payload, AUX_KIND_PCK_ORIENTATION, 1, 0, None, 0);
    let bytes = build_container(&bank, None, None, None, None);
    assert!(Container::parse(&bytes, Verify::HeaderOnly).is_ok());

    // Reverse-time segments in one frame are rejected as unsorted/overlapping.
    let payload = build_pck_payload(&[
        SegmentSpec::new(301, 1, 1, 500.0, 100.0, 1, 0),
        SegmentSpec::new(301, 1, 1, 0.0, 100.0, 1, 0),
    ]);
    let bank = build_aux_bank(&payload, AUX_KIND_PCK_ORIENTATION, 1, 0, None, 0);
    let bytes = build_container(&bank, None, None, None, None);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptAuxBank
    );
}

#[test]
fn section_validity_must_match_pck_coverage() {
    let payload = minimal_payload();
    let bank = build_aux_bank(&payload, AUX_KIND_PCK_ORIENTATION, 1, 0, None, 0);

    // Tolerance accepts a tiny difference around the coverage-derived JD.
    let start = 2_451_545.0;
    let end = 2_451_547.0;
    let near = build_container(
        &bank,
        Some((start + 1.0e-9, end - 1.0e-9)),
        None,
        None,
        None,
    );
    assert!(Container::parse(&near, Verify::HeaderOnly).is_ok());

    for (invalid_start, invalid_end) in [
        (start + 1.0e-4, end),
        (start, end + 1.0e-4),
        (start - 1.0, end),
        (start, end - 1.0),
    ] {
        let bytes = build_container(&bank, Some((invalid_start, invalid_end)), None, None, None);
        assert_eq!(
            Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
            DataError::CorruptAuxBank
        );
    }
}

// ---------------------------------------------------------------------------
// Versions, integrity and property tests
// ---------------------------------------------------------------------------

#[test]
fn old_container_version_and_old_magic_are_rejected() {
    let mut bytes = minimal_container();
    write_u16(&mut bytes, 8, FORMAT_VERSION_V5);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::UnsupportedVersion {
            found: FORMAT_VERSION_V5,
            supported: FORMAT_VERSION_V6
        }
    );

    let mut bytes = minimal_container();
    bytes[..8].copy_from_slice(b"OCTANT5\0");
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::InvalidMagic
    );
}

#[test]
fn verify_modes_and_chunked_sha256() {
    let mut bytes = minimal_container();
    assert!(Container::parse(&bytes, Verify::HeaderOnly).is_ok());
    assert!(Container::parse(&bytes, Verify::Payload).is_ok());

    // Flip one payload coefficient bit without resealing: structure stays
    // valid, payload verification reports ChecksumMismatch.
    let offset = MINIMAL_RECORDS_OFFSET;
    bytes[offset] ^= 1;
    let header_only =
        Container::parse(&bytes, Verify::HeaderOnly).expect("still structurally valid");
    assert!(header_only.aux_bank(0).is_ok());
    match Container::parse(&bytes, Verify::Payload) {
        Err(DataError::ChecksumMismatch { expected, actual }) => assert_ne!(expected, actual),
        other => panic!("unexpected result {other:?}"),
    }
    assert!(matches!(
        header_only.verify_payload(),
        Err(DataError::ChecksumMismatch { .. })
    ));

    // Tampered chunk table digest and root digest are both detected.
    let mut bytes = minimal_container();
    let chunk_table_offset = read_u64(&bytes, 120) as usize;
    bytes[chunk_table_offset] ^= 1;
    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::ChecksumMismatch { .. })
    ));

    let mut bytes = minimal_container();
    bytes[56] ^= 1;
    assert!(matches!(
        Container::parse(&bytes, Verify::Payload),
        Err(DataError::ChecksumMismatch { .. })
    ));
}

#[test]
fn aux_and_pck_mutations_never_panic() {
    let seeds = vec![
        minimal_container(),
        {
            let payload = build_pck_payload(&[
                SegmentSpec::new(301, 1_800_304, 1, 0.0, 100.0, 2, 1),
                SegmentSpec::new(301, 1_900_301, 1, 0.0, 50.0, 1, 14),
            ]);
            let bank = build_aux_bank(&payload, AUX_KIND_PCK_ORIENTATION, 1, 0, None, 0);
            build_container(&bank, None, None, None, None)
        },
        {
            let extension = tlv_with_entries(&[(1, 0, b"abc")]);
            let bank = build_aux_bank(
                &minimal_payload(),
                AUX_KIND_PCK_ORIENTATION,
                1,
                0,
                Some(&extension),
                0,
            );
            build_container(&bank, None, None, None, None)
        },
    ];

    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    for seed in &seeds {
        for end in 0..=seed.len() {
            let result = catch_unwind(AssertUnwindSafe(|| {
                if let Ok(container) = Container::parse(&seed[..end], Verify::HeaderOnly) {
                    walk_container(&container);
                }
                let _ = Container::parse(&seed[..end], Verify::Payload);
            }));
            assert!(
                result.is_ok(),
                "panic on truncated container ending at {end}"
            );
        }
        for case in 0..256 {
            let mut bytes = seed.clone();
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let index = (state as usize) % bytes.len();
            bytes[index] ^= 1 << ((state >> 8) % 8);
            let result = catch_unwind(AssertUnwindSafe(|| {
                if let Ok(container) = Container::parse(&bytes, Verify::HeaderOnly) {
                    walk_container(&container);
                }
                let _ = Container::parse(&bytes, Verify::Payload);
            }));
            assert!(result.is_ok(), "panic in container mutation case {case}");
        }
        let bank_offset = BANK_OFFSET;
        let bank_len = read_u64(seed, HEADER_LEN + 40) as usize;
        let bank = &seed[bank_offset..bank_offset + bank_len];
        let data_off = read_u64(bank, 32) as usize;
        let data_len = read_u64(bank, 40) as usize;
        if data_off
            .checked_add(data_len)
            .is_some_and(|end| end <= bank.len())
        {
            let payload = &bank[data_off..data_off + data_len];
            for end in 0..=payload.len().min(512) {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    if let Ok(pck) = PckBank::parse(&payload[..end]) {
                        walk_pck(&pck);
                    }
                }));
                assert!(result.is_ok(), "panic on payload prefix {end}");
            }
            for case in 0..256 {
                let mut mutated = payload.to_vec();
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let index = (state as usize) % mutated.len();
                mutated[index] ^= 1 << ((state >> 8) % 8);
                let result = catch_unwind(AssertUnwindSafe(|| {
                    if let Ok(pck) = PckBank::parse(&mutated) {
                        walk_pck(&pck);
                    }
                }));
                assert!(result.is_ok(), "panic in payload mutation case {case}");
            }
        }
    }

    // Arbitrary small byte strings also never panic.
    for len in 0..=512_usize {
        let mut bytes = vec![0_u8; len];
        for byte in &mut bytes {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *byte = (state >> 24) as u8;
        }
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ = PckBank::parse(&bytes);
            let _ = Container::parse(&bytes, Verify::HeaderOnly);
            let _ = Container::parse(&bytes, Verify::Payload);
        }));
        assert!(result.is_ok(), "panic on arbitrary bytes of length {len}");
    }
}

fn walk_container(container: &Container<'_>) {
    for section in container.sections() {
        let _ = section.aux_bank();
        let _ = section.pck_bank();
        let _ = section.terms_view();
        let _ = container.service(section.series_id);
    }
    for section in container.services() {
        if let Ok(aux) = section.aux_bank() {
            let _ = aux.raw_bytes();
            let _ = aux.data();
            let _ = aux.aux_index();
            let _ = aux.extension();
            let _ = aux.star_catalog();
            if let Ok(pck) = aux.pck_orientation() {
                walk_pck(&pck);
            }
        }
    }
}

fn walk_pck(pck: &PckBank<'_>) {
    let _ = pck.raw_bytes();
    let _ = pck.coverage_et();
    for index in 0..pck.segment_count() {
        if let Some(segment) = pck.segment(index) {
            let _ = segment.records_bytes();
            for record in 0..segment.record_count().min(4) {
                for angle in 0..3 {
                    let _ = segment.coefficients(record, angle);
                    for k in 0..=usize::from(segment.degree()) {
                        let _ = segment.coefficient(record, angle, k);
                    }
                }
            }
        }
    }
    for _ in pck.segments() {}
}
