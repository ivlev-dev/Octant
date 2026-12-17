use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::convert;
use super::spk;

const HEADER_BYTES: usize = 1024;
const DATA_START: usize = 3 * 1024; // file record, summary record, name record

static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "octant-jpl-xtask-{}-{}-{}",
        std::process::id(),
        label,
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[derive(Clone, Copy)]
enum ByteOrder {
    Little,
    Big,
}

impl ByteOrder {
    fn put_i32(self, bytes: &mut [u8], offset: usize, value: i32) {
        let raw = match self {
            Self::Little => value.to_le_bytes(),
            Self::Big => value.to_be_bytes(),
        };
        bytes[offset..offset + 4].copy_from_slice(&raw);
    }

    fn put_f64(self, bytes: &mut [u8], offset: usize, value: f64) {
        let raw = match self {
            Self::Little => value.to_le_bytes(),
            Self::Big => value.to_be_bytes(),
        };
        bytes[offset..offset + 8].copy_from_slice(&raw);
    }
}

struct SyntheticSegment {
    target: i32,
    center: i32,
    frame: i32,
    data_type: i32,
    init: f64,
    intlen: f64,
    coefficients: usize,
    /// Flat list of coefficient sets (3 per record for type 2, 6 for type 3).
    records: Vec<Vec<f64>>,
}

/// Builds a minimal valid binary DAF/SPK file with one summary record.
fn build_spk(order: ByteOrder, segments: &[SyntheticSegment]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut entries = Vec::new();
    for segment in segments {
        let sets = if segment.data_type == 3 { 6 } else { 3 };
        assert_eq!(segment.records.len() % sets, 0);
        let records_count = segment.records.len() / sets;
        let rsize = 2 + sets * segment.coefficients;
        let start_word = ((DATA_START + data.len()) / 8 + 1) as i32;
        let start = segment.init;
        let end = segment.init + segment.intlen * records_count as f64;
        for index in 0..records_count {
            let record_start = data.len();
            data.resize(record_start + rsize * 8, 0);
            let midpoint = segment.init + segment.intlen * (index as f64 + 0.5);
            order.put_f64(&mut data, record_start, midpoint);
            order.put_f64(&mut data, record_start + 8, segment.intlen * 0.5);
            for set in 0..sets {
                let values = &segment.records[index * sets + set];
                assert_eq!(values.len(), segment.coefficients);
                for (k, value) in values.iter().enumerate() {
                    order.put_f64(
                        &mut data,
                        record_start + 16 + (set * segment.coefficients + k) * 8,
                        *value,
                    );
                }
            }
        }
        let directory = data.len();
        data.resize(directory + 32, 0);
        order.put_f64(&mut data, directory, segment.init);
        order.put_f64(&mut data, directory + 8, segment.intlen);
        order.put_f64(&mut data, directory + 16, rsize as f64);
        order.put_f64(&mut data, directory + 24, records_count as f64);
        let end_word = ((DATA_START + data.len()) / 8) as i32;
        entries.push((
            segment.target,
            segment.center,
            segment.frame,
            segment.data_type,
            start,
            end,
            start_word,
            end_word,
        ));
    }

    let total_records = (DATA_START + data.len()).div_ceil(HEADER_BYTES);
    let mut file = vec![0_u8; total_records * HEADER_BYTES];
    file[..8].copy_from_slice(b"DAF/SPK ");
    order.put_i32(&mut file, 8, 2);
    order.put_i32(&mut file, 12, 6);
    order.put_i32(&mut file, 76, 2); // FWARD
    order.put_i32(&mut file, 80, 2); // BWARD
    order.put_i32(&mut file, 84, ((DATA_START + data.len()) / 8) as i32); // FREE
    let format = match order {
        ByteOrder::Little => b"LTL-IEEE",
        ByteOrder::Big => b"BIG-IEEE",
    };
    file[88..96].copy_from_slice(format);

    // Summary record (record 2, offset 1024).
    let summary = HEADER_BYTES;
    order.put_f64(&mut file, summary, 0.0); // next summary
    order.put_f64(&mut file, summary + 8, 0.0); // previous summary
    order.put_f64(&mut file, summary + 16, entries.len() as f64);
    for (index, (target, center, frame, data_type, start, end, start_addr, end_addr)) in
        entries.iter().enumerate()
    {
        let offset = summary + 24 + index * 40;
        order.put_f64(&mut file, offset, *start);
        order.put_f64(&mut file, offset + 8, *end);
        // Six integer components packed into three double words as pairs.
        let ints = [*target, *center, *frame, *data_type, *start_addr, *end_addr];
        for (pair, slot) in ints.chunks_exact(2).enumerate() {
            order.put_i32(&mut file, offset + 16 + pair * 8, slot[0]);
            order.put_i32(&mut file, offset + 20 + pair * 8, slot[1]);
        }
    }

    file[DATA_START..DATA_START + data.len()].copy_from_slice(&data);
    file
}

fn segment(
    target: i32,
    center: i32,
    data_type: i32,
    init: f64,
    intlen: f64,
    coefficients: usize,
    constants: &[f64],
) -> SyntheticSegment {
    let sets = if data_type == 2 { 3 } else { 6 };
    let records_count = constants.len() / sets;
    let mut sets_vec = Vec::new();
    for &constant in constants.iter().take(sets) {
        let mut values = vec![0.0; coefficients];
        values[0] = constant;
        sets_vec.push(values);
    }
    let mut records = Vec::new();
    for _ in 0..records_count {
        records.extend(sets_vec.iter().cloned());
    }
    SyntheticSegment {
        target,
        center,
        frame: 1,
        data_type,
        init,
        intlen,
        coefficients,
        records,
    }
}

#[test]
fn parses_type2_and_type3_in_both_endians() {
    let type2 = segment(1, 0, 2, 0.0, 200.0, 2, &[10.0, 20.0, 30.0]);
    let type3 = segment(399, 3, 3, 1000.0, 400.0, 3, &[1.0, 2.0, 3.0, 0.1, 0.2, 0.3]);
    let little = build_spk(ByteOrder::Little, &[type2, type3]);
    // Rebuild the same description in big-endian: `segment` values were moved;
    // construct fresh ones.
    let type2b = segment(1, 0, 2, 0.0, 200.0, 2, &[10.0, 20.0, 30.0]);
    let type3b = segment(399, 3, 3, 1000.0, 400.0, 3, &[1.0, 2.0, 3.0, 0.1, 0.2, 0.3]);
    let big = build_spk(ByteOrder::Big, &[type2b, type3b]);
    for bytes in [&little, &big] {
        let segments = spk::parse(bytes).expect("valid synthetic SPK");
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].target, 1);
        assert_eq!(segments[0].center, 0);
        assert_eq!(segments[0].records.len(), 1);
        assert!(segments[0].records[0].velocity.is_none());
        assert_eq!(segments[0].records[0].position[0][0], 10.0);
        assert_eq!(segments[0].records[0].position[2][0], 30.0);
        assert_eq!(segments[1].target, 399);
        assert_eq!(segments[1].center, 3);
        assert_eq!(segments[1].records.len(), 1);
        let velocity = segments[1].records[0]
            .velocity
            .as_ref()
            .expect("type 3 velocity");
        assert_eq!(velocity[0][0], 0.1);
        assert_eq!(velocity[2][0], 0.3);
        assert_eq!(segments[1].records[0].midpoint, 1200.0);
    }
}

#[test]
fn rejects_truncated_corrupt_and_unsupported_spk_without_panicking() {
    let good = build_spk(
        ByteOrder::Little,
        &[segment(1, 0, 2, 0.0, 200.0, 2, &[10.0, 20.0, 30.0])],
    );
    assert!(spk::parse(&[]).is_err());
    assert!(spk::parse(&good[..100]).is_err());
    assert!(spk::parse(&good[..good.len() - 1]).is_err());
    let mut bad_magic = good.clone();
    bad_magic[0] = b'X';
    assert!(spk::parse(&bad_magic).is_err());

    let bad_frame = build_spk(
        ByteOrder::Little,
        &[SyntheticSegment {
            frame: 2,
            ..segment(1, 0, 2, 0.0, 200.0, 2, &[10.0, 20.0, 30.0])
        }],
    );
    assert!(spk::parse(&bad_frame).unwrap_err().contains("frame 2"));

    let bad_type = build_spk(
        ByteOrder::Little,
        &[SyntheticSegment {
            data_type: 5,
            ..segment(1, 0, 2, 0.0, 200.0, 2, &[10.0, 20.0, 30.0])
        }],
    );
    assert!(spk::parse(&bad_type).unwrap_err().contains("data type 5"));

    let mut state = 0x1234_5678_9abc_def0_u64;
    for _ in 0..300 {
        let mut mutated = good.clone();
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let index = (state as usize) % mutated.len();
        mutated[index] = (state >> 32) as u8;
        let _ = spk::parse(&mutated);
    }
}

#[test]
fn converter_merges_inputs_later_wins_and_is_deterministic() {
    let dir = temp_dir("convert");
    let first = dir.join("part-1.bsp");
    let second = dir.join("part-2.bsp");
    let out = dir.join("merged.octant");
    let out_again = dir.join("merged-again.octant");
    // Part 1 covers [0, 400] in two 200 s records; part 2 repeats the second
    // record's interval [200, 400] with different coefficients. Later input
    // wins, so the merged bank holds two records: [0, 200] and [200, 400].
    let part1 = build_spk(
        ByteOrder::Little,
        &[SyntheticSegment {
            target: 1,
            center: 0,
            frame: 1,
            data_type: 2,
            init: 0.0,
            intlen: 200.0,
            coefficients: 2,
            records: vec![
                vec![1.0, 0.0],
                vec![2.0, 0.0],
                vec![3.0, 0.0],
                vec![4.0, 0.0],
                vec![5.0, 0.0],
                vec![6.0, 0.0],
            ],
        }],
    );
    let part2 = build_spk(
        ByteOrder::Little,
        &[segment(1, 0, 2, 200.0, 200.0, 2, &[40.0, 50.0, 60.0])],
    );
    std::fs::write(&first, &part1).unwrap();
    std::fs::write(&second, &part2).unwrap();

    let report = convert::convert(&[first.clone(), second.clone()], &out).unwrap();
    assert!(report.contains("term_schema=7"));
    assert!(report.contains("records: 2"));
    convert::convert(&[first.clone(), second.clone()], &out_again).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(bytes, std::fs::read(&out_again).unwrap());
    assert_eq!(&bytes[..8], b"OCTANT\0\0");
    assert_eq!(u16::from_le_bytes(bytes[8..10].try_into().unwrap()), 3);
    assert_eq!(u16::from_le_bytes(bytes[20..22].try_into().unwrap()), 12);
    assert_eq!(u32::from_le_bytes(bytes[48..52].try_into().unwrap()), 1);
    let bank = u64::from_le_bytes(bytes[160..168].try_into().unwrap()) as usize;
    let bank_len = u64::from_le_bytes(bytes[168..176].try_into().unwrap()) as usize;
    assert_eq!(bank % 64, 0);
    assert_eq!(&bytes[bank..bank + 8], b"OCTCHEB1");
    assert_eq!(
        u64::from_le_bytes(bytes[bank + 24..bank + 32].try_into().unwrap()),
        2
    );
    let descriptors = bank + 192;
    // First record [0, 200]: midpoint 100, radius 100, coefficients 1,2,3.
    assert_eq!(
        f64::from_le_bytes(bytes[descriptors..descriptors + 8].try_into().unwrap()),
        100.0
    );
    assert_eq!(
        f64::from_le_bytes(bytes[descriptors + 8..descriptors + 16].try_into().unwrap()),
        100.0
    );
    // Second record [200, 400] must be the later input's 40,50,60.
    let second_desc = descriptors + 64;
    assert_eq!(
        f64::from_le_bytes(bytes[second_desc..second_desc + 8].try_into().unwrap()),
        300.0
    );
    let pos_rel = u64::from_le_bytes(
        bytes[second_desc + 16..second_desc + 24]
            .try_into()
            .unwrap(),
    ) as usize;
    assert_eq!(
        f64::from_le_bytes(
            bytes[bank + pos_rel..bank + pos_rel + 8]
                .try_into()
                .unwrap()
        ),
        40.0
    );
    assert!(bank_len >= 192 + 2 * 64 + 2 * 64);

    // Directory expansion from an input directory and rejection of unknown target.
    let from_dir = dir.join("dir.octant");
    let report = super::run_cli(&[
        "convert".to_string(),
        "--raw".to_string(),
        dir.to_string_lossy().into_owned(),
        "--out".to_string(),
        from_dir.to_string_lossy().into_owned(),
    ])
    .unwrap();
    assert!(report.contains("sections=1"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn converter_rejects_unknown_targets() {
    let dir = temp_dir("reject");
    let input = dir.join("unknown.bsp");
    let out = dir.join("out.octant");
    let spk = build_spk(
        ByteOrder::Little,
        &[segment(12345, 0, 2, 0.0, 200.0, 2, &[1.0, 2.0, 3.0])],
    );
    std::fs::write(&input, spk).unwrap();
    let error = convert::convert(&[input], &out).unwrap_err();
    assert!(error.contains("target 12345"));
    assert!(!out.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
