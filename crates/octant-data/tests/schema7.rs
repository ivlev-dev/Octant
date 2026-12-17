//! Structural tests for schema-7 Chebyshev banks (`OCTCHEB1`).

use octant_data::ids::{BankMode, SeriesKind, TermSchema, TimeUnit};
use octant_data::{
    CHEBYSHEV_BANK_HEADER_LEN, CHEBYSHEV_BANK_MAGIC, CHEBYSHEV_BANK_VERSION, CHEBYSHEV_RECORD_LEN,
    Container, DataError, F64Array, TermView, Verify,
};

const BANK_OFFSET: usize = 256; // 128 header + 112 one section, aligned to 64 bytes.
const RECORD_COUNT: usize = 2;
const POS_COUNT: usize = 3;

fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

fn w16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn w32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn w64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn wf64(bytes: &mut [u8], offset: usize, value: f64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn et_to_jd(seconds: f64) -> f64 {
    2_451_545.0 + seconds / 86_400.0
}

const RECORD_LEN: usize = CHEBYSHEV_RECORD_LEN;

/// Builds one schema-7 section with two type-2-style records.
fn fixture() -> (Vec<u8>, Vec<usize>) {
    let bank = BANK_OFFSET;
    let records_off = bank + CHEBYSHEV_BANK_HEADER_LEN;
    let records_len = RECORD_COUNT * RECORD_LEN;
    let mut positions = Vec::new();
    let mut cursor = align(records_off + records_len, 64);
    // Two position planes of 3 * POS_COUNT values each.
    for _ in 0..RECORD_COUNT {
        positions.push(cursor);
        cursor += align(3 * POS_COUNT * 8, 64);
    }
    let bank_len = cursor - bank;
    let mut out = vec![0_u8; bank + bank_len];
    let bank_bytes = &mut out[bank..];

    bank_bytes[..8].copy_from_slice(&CHEBYSHEV_BANK_MAGIC);
    w16(bank_bytes, 8, CHEBYSHEV_BANK_VERSION);
    w16(bank_bytes, 10, CHEBYSHEV_BANK_HEADER_LEN as u16);
    w32(bank_bytes, 12, 0);
    bank_bytes[16..20].copy_from_slice(&1_i32.to_le_bytes());
    bank_bytes[20..24].copy_from_slice(&0_i32.to_le_bytes());
    w64(bank_bytes, 24, RECORD_COUNT as u64);
    w64(bank_bytes, 32, CHEBYSHEV_BANK_HEADER_LEN as u64);
    w64(bank_bytes, 40, records_len as u64);
    w64(bank_bytes, 48, bank_len as u64);

    for (index, &plane) in positions.iter().enumerate() {
        let descriptor = CHEBYSHEV_BANK_HEADER_LEN + index * RECORD_LEN;
        let midpoint = index as f64 * 200.0;
        wf64(bank_bytes, descriptor, midpoint);
        wf64(bank_bytes, descriptor + 8, 100.0);
        w64(bank_bytes, descriptor + 16, (plane - bank) as u64);
        w64(bank_bytes, descriptor + 24, 0);
        w32(bank_bytes, descriptor + 32, POS_COUNT as u32);
        w32(bank_bytes, descriptor + 36, 0);
        let relative = plane - bank;
        for component in 0..3 {
            for k in 0..POS_COUNT {
                let value = (index * 100 + component * 10 + k) as f64;
                wf64(
                    bank_bytes,
                    relative + (component * POS_COUNT + k) * 8,
                    value,
                );
            }
        }
    }

    // Section record at offset 128.
    w16(&mut out, 128, 1);
    out[130] = 5;
    out[131] = 1;
    w16(&mut out, 132, 3);
    out[134] = 1;
    out[135] = SeriesKind::Chebyshev.id();
    w16(&mut out, 136, TermSchema::Chebyshev.id());
    out[138] = 0;
    out[139] = 1;
    wf64(&mut out, 144, et_to_jd(-100.0));
    wf64(&mut out, 152, et_to_jd(300.0));
    w64(&mut out, 160, bank as u64);
    w64(&mut out, 168, bank_len as u64);
    w64(&mut out, 176, RECORD_COUNT as u64);
    w16(&mut out, 225, 7);
    out[227] = TimeUnit::TdbSecond.id();
    out[228] = BankMode::Chebyshev.id();

    let total_len = align(out.len(), 8);
    out.resize(total_len, 0);
    let payload = octant_data::sha256(&out[128..]);
    out[..8].copy_from_slice(b"OCTANT\0\0");
    w16(&mut out, 8, 3);
    w16(&mut out, 10, 128);
    w32(&mut out, 12, 0x0102_0304);
    w16(&mut out, 20, 12);
    w64(&mut out, 24, total_len as u64);
    w64(&mut out, 32, 128);
    w64(&mut out, 40, 112);
    w32(&mut out, 48, 1);
    out[56..88].copy_from_slice(&payload);
    (out, positions)
}

#[test]
fn valid_schema7_bank_is_zero_copy_and_finite() {
    let (bytes, positions) = fixture();
    let container = Container::parse(&bytes, Verify::Payload).unwrap();
    let section = container.section(0).unwrap();
    assert_eq!(section.term_schema, 7);
    assert_eq!(section.kind, SeriesKind::Chebyshev.id());
    assert_eq!(section.time_unit(), Some(TimeUnit::TdbSecond));
    assert_eq!(section.bank_mode(), Some(BankMode::Chebyshev));
    let view = section.terms_view().unwrap();
    let TermView::Chebyshev(bank) = view else {
        panic!("expected Chebyshev view");
    };
    assert_eq!(bank.len(), 2);
    assert_eq!(bank.target(), 1);
    assert_eq!(bank.center(), 0);
    let record = bank.record(1).unwrap();
    assert_eq!(record.midpoint(), 200.0);
    assert_eq!(record.radius(), 100.0);
    assert_eq!(record.position_coefficients(), 3);
    assert_eq!(record.velocity_coefficients(), 0);
    assert!(!record.has_stored_velocity());
    assert_eq!(record.position().get(0), Some(100.0));
    assert_eq!(record.position().get(8), Some(122.0));
    assert_eq!(record.position().as_bytes().as_ptr() as usize % 8, 0);
    // The plane is 64-aligned inside the fixture, so the native LE fast path
    // is available (or None on non-LE targets).
    if cfg!(target_endian = "little") {
        assert!(record.position().as_slice().is_some());
        assert!(
            F64Array::new(record.position().as_bytes())
                .as_slice()
                .is_some()
        );
    }
    let found = bank.find(200.0).unwrap();
    assert_eq!(found.midpoint(), 200.0);
    assert!(bank.find(301.0).is_none());
    let planes: Vec<_> = bank
        .records()
        .map(|record| record.position().as_bytes().as_ptr() as usize - bytes.as_ptr() as usize)
        .collect();
    assert_eq!(planes, positions);
    assert_eq!(
        container.body_validity(1),
        Some((et_to_jd(-100.0), et_to_jd(300.0)))
    );
}

fn floor_error(bytes: &[u8], verify: Verify) -> DataError {
    Container::parse(bytes, verify).unwrap_err()
}

#[test]
fn schema7_rejects_misaligned_and_bad_headers() {
    let (bytes, _) = fixture();
    // term_offset % 64 != 0 -> Unaligned even though both it and term_len are
    // 8-aligned and the shifted terms slice is still inside the file.
    let mut bad = bytes.clone();
    let stored_bank_len = u64::from_le_bytes(bad[168..176].try_into().unwrap());
    w64(&mut bad, 160, BANK_OFFSET as u64 + 8);
    w64(&mut bad, 168, stored_bank_len - 8);
    assert_eq!(floor_error(&bad, Verify::HeaderOnly), DataError::Unaligned);

    let mut bad = bytes.clone();
    bad[BANK_OFFSET] = b'X';
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );

    let mut bad = bytes.clone();
    w16(&mut bad, BANK_OFFSET + 8, 2);
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::UnsupportedBankVersion { found: 2 }
    );

    let mut bad = bytes.clone();
    w32(&mut bad, BANK_OFFSET + 12, 1);
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );

    let mut bad = bytes.clone();
    bad[BANK_OFFSET + 16..BANK_OFFSET + 20].copy_from_slice(&0_i32.to_le_bytes());
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );
    bad[BANK_OFFSET + 16..BANK_OFFSET + 20].copy_from_slice(&1_i32.to_le_bytes());
    bad[BANK_OFFSET + 20..BANK_OFFSET + 24].copy_from_slice(&1_i32.to_le_bytes());
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );

    let mut bad = bytes.clone();
    w64(&mut bad, BANK_OFFSET + 32, 200);
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );

    let mut bad = bytes.clone();
    w64(&mut bad, BANK_OFFSET + 40, 1);
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );

    let mut bad = bytes.clone();
    w64(&mut bad, BANK_OFFSET + 56, 1);
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );

    let mut bad = bytes.clone();
    bad[BANK_OFFSET + 64] = 1;
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );
}

#[test]
fn schema7_rejects_bad_records_and_coefficients() {
    let (bytes, positions) = fixture();
    let desc0 = BANK_OFFSET + CHEBYSHEV_BANK_HEADER_LEN;
    let desc1 = desc0 + RECORD_LEN;

    // Non-positive radius.
    for radius in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let mut bad = bytes.clone();
        wf64(&mut bad, desc0 + 8, radius);
        assert_eq!(
            floor_error(&bad, Verify::HeaderOnly),
            DataError::CorruptSection
        );
    }
    // Inverted/overflowed interval.
    let mut bad = bytes.clone();
    wf64(&mut bad, desc0, f64::MAX);
    wf64(&mut bad, desc0 + 8, f64::MAX);
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );

    // Overlapping records: second midpoint moved before the first end.
    let mut bad = bytes.clone();
    wf64(&mut bad, desc1, 0.0);
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );

    // Descriptor coefficient counts.
    for value in [0_u32, 64 + 1] {
        let mut bad = bytes.clone();
        w32(&mut bad, desc0 + 32, value);
        assert_eq!(
            floor_error(&bad, Verify::HeaderOnly),
            DataError::CorruptSection
        );
    }
    let mut bad = bytes.clone();
    w32(&mut bad, desc0 + 36, 2);
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );
    let mut bad = bytes.clone();
    w32(&mut bad, desc0 + 36, 3);
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );

    // Descriptor reserved tail.
    let mut bad = bytes.clone();
    bad[desc0 + 40] = 1;
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );

    // Misaligned and out-of-order planes.
    let mut bad = bytes.clone();
    let pos_rel = positions[0] - BANK_OFFSET;
    w64(&mut bad, desc0 + 16, pos_rel as u64 + 8);
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );
    let mut bad = bytes.clone();
    w64(&mut bad, desc1 + 16, pos_rel as u64);
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );
    let mut bad = bytes.clone();
    w64(&mut bad, desc0 + 16, u64::MAX - 8);
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );

    // Non-finite coefficient.
    let mut bad = bytes.clone();
    let pos0 = positions[0];
    wf64(&mut bad, pos0, f64::NAN);
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::NonFiniteTerm {
            body_id: 1,
            coordinate: 1,
            alpha: 0
        }
    );
    let mut bad = bytes.clone();
    wf64(&mut bad, positions[1] + 16, f64::INFINITY);
    assert!(matches!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::NonFiniteTerm { .. }
    ));

    // Non-zero padding inside the bank (last byte before total_len).
    let mut bad = bytes.clone();
    let last = bad.len() - 1;
    bad[last] = 0x80;
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );
}

#[test]
fn schema7_rejects_wrong_section_contract() {
    let (bytes, _) = fixture();
    let cases: &[(usize, u8, DataError)] = &[
        (
            135,
            SeriesKind::Sine.id(),
            DataError::UnsupportedSeriesKind { found: 2 },
        ),
        (138, 1, DataError::InvalidSection),
        (139, 2, DataError::InvalidSection),
        (227, 1, DataError::BadTimeUnit { found: 1 }),
        (228, 1, DataError::BadBankMode { found: 1 }),
        (128 + 64, 1, DataError::CorruptSection), // arg_count != 0
        (128 + 66, 1, DataError::CorruptSection), // arg_set != 0
        (128 + 88, 1, DataError::CorruptSection), // has_period
    ];
    for &(offset, value, expected) in cases {
        let mut bad = bytes.clone();
        bad[offset] = value;
        assert_eq!(
            floor_error(&bad, Verify::HeaderOnly),
            expected,
            "offset {offset}"
        );
    }
    let mut bad = bytes.clone();
    w16(&mut bad, 144 + 4, 10); // term_size at offset 12 of section = 128+12
    // Wrong location above; set actual term_size field.
    let mut bad2 = bytes.clone();
    w16(&mut bad2, 140, 8);
    assert_eq!(
        floor_error(&bad2, Verify::HeaderOnly),
        DataError::UnsupportedTermSize { found: 8 }
    );
    // Stored validity disagrees with record coverage.
    let mut bad = bytes.clone();
    wf64(&mut bad, 144, et_to_jd(-101.0));
    assert_eq!(
        floor_error(&bad, Verify::HeaderOnly),
        DataError::CorruptSection
    );
    let _ = bad;
}

#[test]
fn mutated_schema7_bytes_never_panic() {
    let (bytes, _) = fixture();
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    for round in 0..300 {
        let mut mutated = bytes.clone();
        let changes = 1 + round % 4;
        for _ in 0..changes {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let index = (state as usize) % mutated.len();
            mutated[index] = (state >> 32) as u8;
        }
        let _ = Container::parse(&mutated, Verify::HeaderOnly);
        let _ = Container::parse(&mutated, Verify::Payload);
    }
    for cut in 0..bytes.len().min(600) {
        let _ = Container::parse(&bytes[..cut], Verify::HeaderOnly);
    }
}
