use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::container4::{self, BankLayout};

use super::convert::{self, FixedFrame, parse_fixed_frame};
use super::daf;

const HEADER_BYTES: usize = 1024;
const DATA_START: usize = 3 * HEADER_BYTES; // file, summary, name records

static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "octant-spk-xtask-{}-{}-{}",
        std::process::id(),
        label,
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Order {
    Little,
    Big,
}

impl Order {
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
    spk_type: i32,
    start: f64,
    end: f64,
    words: Vec<f64>,
    name: String,
}

impl SyntheticSegment {
    fn new(
        target: i32,
        center: i32,
        frame: i32,
        spk_type: i32,
        start: f64,
        end: f64,
        words: Vec<f64>,
    ) -> Self {
        Self {
            target,
            center,
            frame,
            spk_type,
            start,
            end,
            words,
            name: format!("seg-{target}-{spk_type}"),
        }
    }
}

fn build_daf(order: Order, segments: &[SyntheticSegment]) -> Vec<u8> {
    assert!(!segments.is_empty() && segments.len() <= 25);
    let mut data = Vec::new();
    let mut entries = Vec::new();
    for segment in segments {
        assert!(!segment.words.is_empty());
        let start_word = (DATA_START + data.len()) / 8 + 1;
        let end_word = start_word + segment.words.len() - 1;
        for &value in &segment.words {
            let len = data.len();
            data.resize(len + 8, 0);
            order.put_f64(&mut data, len, value);
        }
        entries.push((
            segment.target,
            segment.center,
            segment.frame,
            segment.spk_type,
            segment.start,
            segment.end,
            start_word as i32,
            end_word as i32,
        ));
    }
    let total_records = (DATA_START + data.len()).div_ceil(HEADER_BYTES);
    let mut file = vec![0_u8; total_records * HEADER_BYTES];
    file[..8].copy_from_slice(b"DAF/SPK ");
    order.put_i32(&mut file, 8, 2);
    order.put_i32(&mut file, 12, 6);
    order.put_i32(&mut file, 76, 2);
    order.put_i32(&mut file, 80, 2);
    order.put_i32(&mut file, 84, ((DATA_START + data.len()) / 8) as i32);
    let format = match order {
        Order::Little => b"LTL-IEEE",
        Order::Big => b"BIG-IEEE",
    };
    file[88..96].copy_from_slice(format);
    let summary = HEADER_BYTES;
    order.put_f64(&mut file, summary, 0.0);
    order.put_f64(&mut file, summary + 8, 0.0);
    order.put_f64(&mut file, summary + 16, entries.len() as f64);
    for (index, (target, center, frame, spk_type, start, end, start_addr, end_addr)) in
        entries.iter().enumerate()
    {
        let offset = summary + 24 + index * 40;
        order.put_f64(&mut file, offset, *start);
        order.put_f64(&mut file, offset + 8, *end);
        let ints = [*target, *center, *frame, *spk_type, *start_addr, *end_addr];
        for (pair, slot) in ints.chunks_exact(2).enumerate() {
            order.put_i32(&mut file, offset + 16 + pair * 8, slot[0]);
            order.put_i32(&mut file, offset + 20 + pair * 8, slot[1]);
        }
    }
    let names = HEADER_BYTES * 2;
    for (index, segment) in segments.iter().enumerate() {
        let bytes = segment.name.as_bytes();
        let len = bytes.len().min(40);
        file[names + index * 40..names + index * 40 + len].copy_from_slice(&bytes[..len]);
    }
    file[DATA_START..DATA_START + data.len()].copy_from_slice(&data);
    file
}

type ChebRecord = (f64, f64, [f64; 3], Option<[f64; 3]>);

fn cheb_words(
    spk_type: i32,
    init: f64,
    intlen: f64,
    kp: usize,
    records: &[ChebRecord],
) -> Vec<f64> {
    let sets = if spk_type == 3 { 6 } else { 3 };
    let rsize = 2 + sets * kp;
    let mut words = Vec::new();
    for (mid, radius, pos, vel) in records {
        words.push(*mid);
        words.push(*radius);
        for value in pos {
            words.push(*value);
            words.extend(std::iter::repeat_n(0.0, kp - 1));
        }
        if sets == 6 {
            let vel = vel.expect("type 3 needs velocity");
            for value in vel {
                words.push(value);
                words.extend(std::iter::repeat_n(0.0, kp - 1));
            }
        }
    }
    words.push(init);
    words.push(intlen);
    words.push(rsize as f64);
    words.push(records.len() as f64);
    words
}

fn type2_segment(
    target: i32,
    center: i32,
    frame: i32,
    init: f64,
    intlen: f64,
    kp: usize,
    values: &[(f64, f64, [f64; 3])],
) -> SyntheticSegment {
    let records: Vec<_> = values
        .iter()
        .map(|&(mid, radius, pos)| (mid, radius, pos, None))
        .collect();
    let end = init + intlen * values.len() as f64;
    SyntheticSegment::new(
        target,
        center,
        frame,
        2,
        init,
        end,
        cheb_words(2, init, intlen, kp, &records),
    )
}

fn convert_to(inputs: &[PathBuf], output: &Path) -> Result<String, String> {
    convert::convert(inputs, output, &[], false)
}

#[test]
fn converts_type2_type3_le_be_and_deterministic() {
    for order in [Order::Little, Order::Big] {
        let dir = temp_dir("types23");
        let file = dir.join("test.bsp");
        let out = dir.join("out.octant");
        let seg2 = type2_segment(1, 0, 1, 0.0, 200.0, 2, &[(100.0, 100.0, [1.0, 2.0, 3.0])]);
        let words3 = cheb_words(
            3,
            0.0,
            200.0,
            2,
            &[(100.0, 100.0, [10.0, 20.0, 30.0], Some([0.1, 0.2, 0.3]))],
        );
        let seg3 = SyntheticSegment::new(399, 3, 1, 3, 0.0, 200.0, words3);
        let bytes = build_daf(order, &[seg2, seg3]);
        std::fs::write(&file, &bytes).unwrap();
        let report = convert_to(std::slice::from_ref(&file), &out).unwrap();
        assert!(report.contains("sections=2"));
        let data = std::fs::read(&out).unwrap();
        assert_eq!(&data[..8], b"OCTANT\0\0");
        assert_eq!(container4::read_u16(&data, 8), Some(5));
        assert_eq!(container4::read_u16(&data, 10), Some(128));
        let view = container4::parse(&data).unwrap();
        assert_eq!(view.header.format_version, 5);
        assert_eq!(view.sections.len(), 2);
        assert!(data.len() % 64 == 0);
        assert_eq!(container4::read_u64(&data, 32), Some(128));
        assert_eq!(
            container4::read_u64(&data, 40),
            Some(2 * container4::SECTION_LEN as u64)
        );
        let s0 = &view.sections[0];
        assert_eq!(s0.bank_kind, 2);
        assert_eq!(s0.layout, BankLayout::Numeric);
        let n0 = s0.numeric.unwrap();
        assert_eq!(n0.encoding, 1);
        assert_eq!(n0.target, 1);
        assert_eq!(n0.center, 0);
        assert_eq!(n0.record_count, 1);
        assert_eq!(
            n0.flags,
            container4::NUM_FLAG_UNIFORM_GRID | container4::NUM_FLAG_DERIVED_VELOCITY
        );
        assert_eq!(n0.pos_coeffs, 2);
        assert_eq!(n0.vel_coeffs, 0);
        let s1 = &view.sections[1];
        let n1 = s1.numeric.unwrap();
        assert_eq!(n1.encoding, 1);
        assert_eq!(n1.target, 399);
        assert_eq!(n1.center, 3);
        assert_eq!(
            n1.flags,
            container4::NUM_FLAG_UNIFORM_GRID | container4::NUM_FLAG_STORED_VELOCITY
        );
        assert_eq!(n1.vel_coeffs, 2);
        // Verify stored first coefficients.
        let bank = &data[s1.term_offset as usize..][..s1.term_len as usize];
        let x0 = container4::read_f64(bank, n1.data_off as usize).unwrap();
        assert_eq!(x0, 10.0);
        let stride = n1.record_stride as usize;
        let vx0 = container4::read_f64(bank, n1.data_off as usize + 3 * 2 * 8).unwrap();
        assert_eq!(vx0, 0.1);
        assert_eq!(stride, 96);
        // Deterministic rebuild.
        let out2 = dir.join("out2.octant");
        convert_to(std::slice::from_ref(&file), &out2).unwrap();
        assert_eq!(data, std::fs::read(&out2).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn merges_uniform_inputs_with_priority_and_alignment() {
    let dir = temp_dir("merge");
    let first = dir.join("part1.bsp");
    let second = dir.join("part2.bsp");
    let out = dir.join("merged.octant");
    // Part 1: [0, 400) with 1,2 in the first coefficient.
    let part1 = type2_segment(
        1,
        0,
        1,
        0.0,
        200.0,
        2,
        &[
            (100.0, 100.0, [1.0, 0.0, 0.0]),
            (300.0, 100.0, [2.0, 0.0, 0.0]),
        ],
    );
    // Part 2 replaces [200, 400) with 4 and adds [400, 600).
    let part2 = type2_segment(
        1,
        0,
        1,
        200.0,
        200.0,
        2,
        &[
            (300.0, 100.0, [40.0, 50.0, 60.0]),
            (500.0, 100.0, [7.0, 8.0, 9.0]),
        ],
    );
    std::fs::write(&first, build_daf(Order::Little, &[part1])).unwrap();
    std::fs::write(&second, build_daf(Order::Big, &[part2])).unwrap();
    let report = convert_to(&[first.clone(), second.clone()], &out).unwrap();
    assert!(report.contains("sections=1"));
    let data = std::fs::read(&out).unwrap();
    let view = container4::parse(&data).unwrap();
    assert_eq!(view.sections.len(), 1);
    let section = &view.sections[0];
    let numeric = section.numeric.unwrap();
    assert_eq!(numeric.record_count, 3);
    assert_eq!(numeric.priority, 2);
    let bank = &data[section.term_offset as usize..][..section.term_len as usize];
    let stride = numeric.record_stride as usize;
    assert_eq!(stride, 48);
    let data_off = numeric.data_off as usize;
    let field = |record: usize, component: usize| {
        container4::read_f64(bank, data_off + record * stride + component * 2 * 8).unwrap()
    };
    assert_eq!(field(0, 0), 1.0);
    assert_eq!(field(1, 0), 40.0);
    assert_eq!(field(2, 0), 7.0);
    assert_eq!(field(2, 1), 8.0);

    // Misaligned grid gives separate series/banks, never wrong records.
    let misaligned = dir.join("misaligned.bsp");
    let seg = type2_segment(1, 0, 1, 50.0, 200.0, 2, &[(150.0, 100.0, [9.0, 0.0, 0.0])]);
    std::fs::write(&misaligned, build_daf(Order::Little, &[seg])).unwrap();
    let out2 = dir.join("misaligned.octant");
    convert_to(&[second.clone(), misaligned], &out2).unwrap();
    let view = container4::parse(&std::fs::read(&out2).unwrap()).unwrap();
    assert_eq!(view.sections.len(), 2);
    assert_eq!(view.sections[0].series_id, 0);
    assert_eq!(view.sections[1].series_id, 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn converts_all_supported_spk_types() {
    let dir = temp_dir("alltypes");
    let mut segments = Vec::new();
    // Type 5: two Kepler states.
    let mut t5 = Vec::new();
    for index in 0..2 {
        let base = index as f64;
        t5.extend_from_slice(&[
            100.0 + base,
            200.0 + base,
            300.0 + base,
            0.1 + base,
            0.2 + base,
            0.3 + base,
        ]);
    }
    t5.extend_from_slice(&[100.0, 250.0, 1.0, 2.0]);
    segments.push(SyntheticSegment::new(5, 0, 1, 5, 100.0, 250.0, t5));

    // Type 8: Lagrange uniform, n=3, deg=1.
    let mut t8 = Vec::new();
    for index in 0..3 {
        let base = index as f64;
        t8.extend_from_slice(&[
            base,
            base + 1.0,
            base + 2.0,
            base + 0.1,
            base + 0.2,
            base + 0.3,
        ]);
    }
    t8.extend_from_slice(&[100.0, 10.0, 1.0, 3.0]);
    segments.push(SyntheticSegment::new(6, 0, 1, 8, 100.0, 120.0, t8));

    // Type 9: Lagrange nonuniform.
    let mut t9 = Vec::new();
    for index in 0..3 {
        let base = index as f64;
        t9.extend_from_slice(&[base, base, base, 0.0, 0.0, 0.0]);
    }
    t9.extend_from_slice(&[100.0, 120.0, 145.0, 1.0, 3.0]);
    segments.push(SyntheticSegment::new(7, 0, 1, 9, 100.0, 145.0, t9));

    // Type 12: Hermite uniform, window size 2.
    let mut t12 = Vec::new();
    for _ in 0..3 {
        t12.extend_from_slice(&[1.0, 2.0, 3.0, 0.1, 0.2, 0.3]);
    }
    t12.extend_from_slice(&[100.0, 10.0, 1.0, 3.0]);
    segments.push(SyntheticSegment::new(8, 0, 1, 12, 100.0, 120.0, t12));

    // Type 13: Hermite nonuniform.
    let mut t13 = Vec::new();
    for _ in 0..3 {
        t13.extend_from_slice(&[1.0, 2.0, 3.0, 0.1, 0.2, 0.3]);
    }
    t13.extend_from_slice(&[100.0, 120.0, 145.0, 1.0, 3.0]);
    segments.push(SyntheticSegment::new(9, 0, 1, 13, 100.0, 145.0, t13));

    // Type 14: two Chebyshev packets of degree 1 (kp=2).
    let kp = 2usize;
    let rs = 2 + 6 * kp;
    let stride = rs + 1;
    let mut t14 = Vec::new();
    t14.push(kp as f64); // constants partition
    for packet in 0..2 {
        let base = packet as f64;
        t14.push(100.0 + 100.0 * base); // leading reference epoch
        t14.push(150.0 + 100.0 * base); // midpoint
        t14.push(50.0); // radius
        for set in 0..6 {
            t14.push(base + set as f64 + 0.1);
            t14.push(0.0);
        }
    }
    let ref_addr = 1 + 2 * stride; // 0-based word index of reference epochs
    t14.extend_from_slice(&[100.0, 200.0]);
    let meta_start = t14.len();
    t14.extend_from_slice(&[
        0.0,
        1.0,
        meta_start as f64, // empty epoch directory points at metadata
        0.0,
        3.0,
        ref_addr as f64,
        2.0,
        0.0,
        0.0,
        0.0,
        1.0, // packets address
        2.0, // packet count
        0.0,
        0.0,
        rs as f64,
        1.0, // extra per-packet word
        17.0,
    ]);
    segments.push(SyntheticSegment::new(10, 0, 1, 14, 100.0, 300.0, t14));

    // Type 15 and type 17 elements.
    let t15 = vec![
        150.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 10_000.0, 0.1, 1.0, 0.0, 0.0, 1.0, 398_600.0, 0.001,
        6378.0,
    ];
    segments.push(SyntheticSegment::new(11, 0, 1, 15, 100.0, 500.0, t15));
    let t17 = vec![
        150.0, 10_000.0, 0.001, 0.002, 0.5, 0.0001, 0.0002, 1e-6, 2e-6, 1e-6, 0.9, 0.4,
    ];
    segments.push(SyntheticSegment::new(12, 0, 1, 17, 100.0, 500.0, t17));

    // Type 18 subtype 0 and subtype 1.
    let mut t18b = Vec::new();
    for _ in 0..3 {
        t18b.extend_from_slice(&[
            1.0, 2.0, 3.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.01, 0.02, 0.03,
        ]);
    }
    t18b.extend_from_slice(&[100.0, 120.0, 145.0, 0.0, 2.0, 3.0]);
    segments.push(SyntheticSegment::new(13, 0, 1, 18, 100.0, 145.0, t18b));
    let mut t18c = Vec::new();
    for _ in 0..3 {
        t18c.extend_from_slice(&[1.0, 2.0, 3.0, 0.1, 0.2, 0.3]);
    }
    t18c.extend_from_slice(&[100.0, 120.0, 145.0, 1.0, 2.0, 3.0]);
    segments.push(SyntheticSegment::new(14, 0, 1, 18, 100.0, 145.0, t18c));

    // Type 19: two mini-segments (subtype 1 and subtype 0).
    // Both use the SPKR18/SPKR19 window selection; subtype 1 stores an even
    // window size of 2 (degree 1).
    let mut t19 = Vec::new();
    // mini 1: subtype 1, 3 packets of 6, epochs, subtype/window/count
    for _ in 0..3 {
        t19.extend_from_slice(&[1.0, 2.0, 3.0, 0.1, 0.2, 0.3]);
    }
    t19.extend_from_slice(&[100.0, 120.0, 145.0, 1.0, 2.0, 3.0]);
    let mini1_len = t19.len();
    // mini 2: subtype 0, 2 packets of 12
    for _ in 0..2 {
        t19.extend_from_slice(&[
            1.0, 2.0, 3.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.01, 0.02, 0.03,
        ]);
    }
    t19.extend_from_slice(&[200.0, 250.0, 0.0, 2.0, 2.0]);
    let mini2_len = t19.len() - mini1_len;
    let boundaries = [100.0, 200.0, 300.0];
    t19.extend_from_slice(&boundaries);
    let ptr1 = 1.0;
    let ptr2 = (mini1_len + 1) as f64;
    let stop = (mini1_len + mini2_len + 1) as f64;
    t19.extend_from_slice(&[ptr1, ptr2, stop]);
    t19.extend_from_slice(&[0.0, 2.0]);
    segments.push(SyntheticSegment::new(15, 0, 1, 19, 100.0, 300.0, t19));

    // Type 20: two records, k=2.
    let k = 2usize;
    let rsize = 3 * (k + 1);
    let mut t20 = Vec::new();
    for rec in 0..2 {
        let base = rec as f64;
        for comp in 0..3 {
            t20.push(base + comp as f64 + 1.0);
            t20.push(0.25);
            t20.push(base * 10.0 + comp as f64);
        }
    }
    t20.extend_from_slice(&[
        1.0,
        1.0,
        2_451_545.0,
        0.0,
        100.0 / 86_400.0,
        rsize as f64,
        2.0,
    ]);
    segments.push(SyntheticSegment::new(16, 0, 1, 20, 0.0, 200.0, t20));

    // Type 1 MDA (DLSIZE 71, 1 record) and type 21 MDA (DLSIZE 71).
    let mut t1 = vec![0.0; 71];
    t1[0] = 1.25;
    t1.extend_from_slice(&[100.0, 1.0]);
    segments.push(SyntheticSegment::new(17, 0, 1, 1, 0.0, 100.0, t1));
    let mut t21 = vec![2.5; 71];
    t21.extend_from_slice(&[200.0, 71.0, 1.0]);
    segments.push(SyntheticSegment::new(18, 0, 1, 21, 100.0, 200.0, t21));

    let file = dir.join("all.bsp");
    std::fs::write(&file, build_daf(Order::Little, &segments)).unwrap();
    let out = dir.join("all.octant");
    let report = convert_to(std::slice::from_ref(&file), &out).unwrap();
    assert!(report.contains("sections="), "{report}");
    let data = std::fs::read(&out).unwrap();
    let view = container4::parse(&data).unwrap();
    let mut by_target = std::collections::BTreeMap::new();
    for section in &view.sections {
        let numeric = section.numeric.unwrap();
        by_target.insert(numeric.target, numeric);
    }
    // Type 5 Kepler.
    let n5 = by_target[&5];
    assert_eq!(n5.encoding, 6);
    assert_eq!(n5.record_count, 2);
    assert_eq!(n5.gm_km3_s2, 1.0);
    assert_eq!(n5.component_count, 6);
    assert_eq!(n5.record_count, 2);
    // Type 8/9/12/13 tabular.
    assert_eq!(by_target[&6].encoding, 4);
    assert_eq!(by_target[&6].component_count, 6);
    assert!(by_target[&6].flags & container4::NUM_FLAG_UNIFORM_GRID != 0);
    assert!(by_target[&6].flags & container4::NUM_FLAG_LAGRANGE != 0);
    assert_eq!(by_target[&6].degree_or_window, 1);
    assert_eq!(by_target[&7].encoding, 4);
    assert_eq!(by_target[&7].flags & container4::NUM_FLAG_UNIFORM_GRID, 0);
    assert_ne!(by_target[&7].time_tags_off, 0);
    assert_eq!(by_target[&8].degree_or_window, 2);
    assert_eq!(by_target[&8].component_count, 6);
    assert_eq!(by_target[&8].flags & container4::NUM_FLAG_SPLIT_HERMITE, 0);
    assert_eq!(by_target[&8].flags & container4::NUM_FLAG_LAGRANGE, 0);
    assert_eq!(by_target[&9].degree_or_window, 2);
    assert_eq!(by_target[&9].component_count, 6);
    assert_eq!(by_target[&9].flags & container4::NUM_FLAG_UNIFORM_GRID, 0);
    assert_eq!(
        by_target[&9].flags & (container4::NUM_FLAG_LAGRANGE | container4::NUM_FLAG_SPLIT_HERMITE),
        0
    );
    // Type 14 ChebTable: coefficient data is reached only through the
    // descriptor table, never through data_off/data_len/record_stride.
    let n10 = by_target[&10];
    assert_eq!(n10.encoding, 2);
    assert_eq!(n10.record_count, 2);
    assert_eq!(n10.descriptor_stride, 32);
    assert_eq!(n10.descriptor_off, 256);
    assert_eq!(n10.data_off, 0);
    assert_eq!(n10.data_len, 0);
    assert_eq!(n10.record_stride, 0);
    assert_eq!(n10.pos_coeffs, 2);
    assert_eq!(n10.vel_coeffs, 2);
    // Elements.
    assert_eq!(by_target[&11].encoding, 7);
    assert_eq!(by_target[&11].component_count, 17);
    assert_eq!(by_target[&11].degree_or_window, 0);
    assert_eq!(by_target[&12].encoding, 7);
    assert_eq!(by_target[&12].component_count, 12);
    assert_eq!(by_target[&12].degree_or_window, 0);
    // Type 18.
    assert_eq!(by_target[&13].component_count, 12);
    assert_eq!(by_target[&13].degree_or_window, 2);
    assert_eq!(
        by_target[&13].flags & container4::NUM_FLAG_SPLIT_HERMITE,
        0x10
    );
    assert_eq!(by_target[&14].component_count, 6);
    assert_eq!(by_target[&14].degree_or_window, 1);
    assert_eq!(
        by_target[&14].flags & (container4::NUM_FLAG_LAGRANGE | container4::NUM_FLAG_LAGRANGE18),
        container4::NUM_FLAG_LAGRANGE | container4::NUM_FLAG_LAGRANGE18
    );
    for target in [6, 7, 8, 9] {
        assert_eq!(
            by_target[&target].flags & container4::NUM_FLAG_LAGRANGE18,
            0,
            "target {target} must not use LAGRANGE18"
        );
    }
    // Type 19 expands into two sections.
    let t19_sections: Vec<_> = view
        .sections
        .iter()
        .filter(|section| section.target == 15)
        .collect();
    assert_eq!(t19_sections.len(), 2);
    assert_eq!(t19_sections[0].series_id, 0);
    assert_eq!(t19_sections[1].series_id, 1);
    assert!(t19_sections[0].validity_end <= t19_sections[1].validity_start + 1e-9);
    // Type 20.
    let n16 = by_target[&16];
    assert_eq!(n16.encoding, 3);
    assert_eq!(n16.pos_coeffs, 2);
    assert_eq!(
        n16.flags & container4::NUM_FLAG_VELOCITY_ONLY,
        container4::NUM_FLAG_VELOCITY_ONLY
    );
    assert_eq!(n16.dscale, 1.0);
    assert_eq!(n16.tscale, 1.0);
    assert!(n16.grid_step_sec > 99.9 && n16.grid_step_sec < 100.1);
    // MDA types.
    assert_eq!(by_target[&17].encoding, 5);
    assert_eq!(by_target[&17].degree_or_window, 71);
    assert_eq!(by_target[&18].encoding, 5);
    assert_eq!(by_target[&18].degree_or_window, 71);
    assert_eq!(by_target[&18].record_stride, 568);
    // dump works for every section (all encodings).
    for index in 0..view.sections.len() {
        let dump = crate::dump::run(&out, Some(index)).unwrap();
        assert!(dump.contains("format_version: 5"));
    }
    // Negative spacecraft target is preserved.
    let neg = type2_segment(
        -76_000,
        0,
        1,
        0.0,
        200.0,
        1,
        &[(100.0, 100.0, [1.0, 2.0, 3.0])],
    );
    let neg_file = dir.join("neg.bsp");
    std::fs::write(&neg_file, build_daf(Order::Little, &[neg])).unwrap();
    let neg_out = dir.join("neg.octant");
    convert_to(&[neg_file], &neg_out).unwrap();
    let neg_view = container4::parse(&std::fs::read(&neg_out).unwrap()).unwrap();
    assert_eq!(neg_view.sections[0].target, -76_000);
    assert_eq!(neg_view.sections[0].body_id, 0);
    assert_eq!(neg_view.sections[0].numeric.unwrap().target, -76_000);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rotates_fixed_frames_and_rejects_dynamic_frames() {
    let dir = temp_dir("frames");
    let ecl = type2_segment(1, 0, 17, 0.0, 200.0, 1, &[(100.0, 100.0, [0.0, 0.0, 1.0])]);
    let de405 = type2_segment(
        2,
        0,
        1_900_017,
        0.0,
        200.0,
        1,
        &[(100.0, 100.0, [0.0, 0.0, 1.0])],
    );
    let file = dir.join("frames.bsp");
    std::fs::write(&file, build_daf(Order::Little, &[ecl, de405])).unwrap();
    let out = dir.join("frames.octant");
    convert_to(std::slice::from_ref(&file), &out).unwrap();
    let data = std::fs::read(&out).unwrap();
    let view = container4::parse(&data).unwrap();
    let eps = 84_381.448 * std::f64::consts::PI / (180.0 * 3600.0);
    let eps405 = 84_381.412 * std::f64::consts::PI / (180.0 * 3600.0);
    for (section, expected) in view.sections.iter().zip([eps, eps405]) {
        assert_eq!(section.frame_scheme, 0);
        assert_eq!(section.frame_id, 5);
        let numeric = section.numeric.unwrap();
        let bank = &data[section.term_offset as usize..][..section.term_len as usize];
        let x = container4::read_f64(bank, numeric.data_off as usize).unwrap();
        let y = container4::read_f64(bank, numeric.data_off as usize + 8).unwrap();
        let z = container4::read_f64(bank, numeric.data_off as usize + 16).unwrap();
        assert_eq!(x, 0.0);
        assert!(
            (y + expected.sin()).abs() < 1e-15,
            "{y} vs {}",
            -expected.sin()
        );
        assert!((z - expected.cos()).abs() < 1e-15);
    }
    // Dynamic frame is rejected with a typed error.
    let dynamic = type2_segment(
        399,
        0,
        10_014,
        0.0,
        200.0,
        1,
        &[(100.0, 100.0, [1.0, 2.0, 3.0])],
    );
    let dyn_file = dir.join("dynamic.bsp");
    std::fs::write(&dyn_file, build_daf(Order::Little, &[dynamic])).unwrap();
    let error = convert_to(std::slice::from_ref(&dyn_file), &dir.join("bad.octant")).unwrap_err();
    assert!(
        error.contains("UnsupportedDynamicFrame { target: 399, center: 0, frame_id: 10014 }"),
        "{error}"
    );
    // Skipping the dynamic frame works when another segment is convertible.
    let ok = type2_segment(1, 0, 1, 0.0, 200.0, 1, &[(100.0, 100.0, [1.0, 0.0, 0.0])]);
    let mixed = dir.join("mixed.bsp");
    std::fs::write(
        &mixed,
        build_daf(
            Order::Little,
            &[
                type2_segment(
                    399,
                    0,
                    10_014,
                    0.0,
                    200.0,
                    1,
                    &[(100.0, 100.0, [1.0, 2.0, 3.0])],
                ),
                ok,
            ],
        ),
    )
    .unwrap();
    let report = convert::convert(&[mixed], &dir.join("skipped.octant"), &[], true).unwrap();
    assert!(report.contains("skipped segments"));
    assert_eq!(
        container4::parse(&std::fs::read(dir.join("skipped.octant")).unwrap())
            .unwrap()
            .sections
            .len(),
        1
    );
    // Custom fixed frame.
    let frame: FixedFrame = parse_fixed_frame("1234:rotz:324000").unwrap();
    assert_eq!(frame.id, 1234);
    let custom = type2_segment(
        1,
        0,
        1234,
        0.0,
        200.0,
        1,
        &[(100.0, 100.0, [1.0, 0.0, 0.0])],
    );
    let custom_file = dir.join("custom.bsp");
    std::fs::write(&custom_file, build_daf(Order::Little, &[custom])).unwrap();
    let custom_out = dir.join("custom.octant");
    convert::convert(&[custom_file], &custom_out, &[frame], false).unwrap();
    let data = std::fs::read(&custom_out).unwrap();
    let view = container4::parse(&data).unwrap();
    let numeric = view.sections[0].numeric.unwrap();
    let bank = &data[view.sections[0].term_offset as usize..];
    let x = container4::read_f64(bank, numeric.data_off as usize).unwrap();
    let y = container4::read_f64(bank, numeric.data_off as usize + 8).unwrap();
    assert!(x.abs() < 1e-12);
    assert!((y - 1.0).abs() < 1e-12);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rejects_unsupported_types_and_corrupt_files_without_panicking() {
    let dir = temp_dir("unsupported");
    for spk_type in [4, 6, 7, 10, 16, 99] {
        let seg = SyntheticSegment::new(399, 0, 1, spk_type, 0.0, 100.0, vec![1.0; 8]);
        let file = dir.join(format!("bad-{spk_type}.bsp"));
        std::fs::write(&file, build_daf(Order::Little, &[seg])).unwrap();
        let error = convert_to(std::slice::from_ref(&file), &dir.join("bad.octant")).unwrap_err();
        assert!(
            error.contains(&format!("UnsupportedSpkType {{ spk_type: {spk_type}")),
            "{error}"
        );
    }
    let good = build_daf(
        Order::Little,
        &[type2_segment(
            1,
            0,
            1,
            0.0,
            200.0,
            2,
            &[(100.0, 100.0, [1.0, 2.0, 3.0])],
        )],
    );
    let good_file = dir.join("good.bsp");
    std::fs::write(&good_file, &good).unwrap();
    // Truncations and random byte mutations must return errors, never panic.
    assert!(daf::parse(&[]).is_err());
    assert!(daf::parse(&good[..100]).is_err());
    assert!(daf::parse(&good[..good.len() - 1]).is_err());
    let mut bad_magic = good.clone();
    bad_magic[0] = b'X';
    assert!(daf::parse(&bad_magic).is_err());
    let mut state = 0x1234_5678_9abc_def0_u64;
    for index in 0..400 {
        let mut mutated = good.clone();
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let at = (state as usize) % mutated.len();
        mutated[at] = (state >> 32) as u8;
        let path = dir.join(format!("mut-{index}.bsp"));
        std::fs::write(&path, &mutated).unwrap();
        let _ = daf::parse(&mutated);
        let _ = convert_to(
            std::slice::from_ref(&path),
            &dir.join(format!("mut-{index}.octant")),
        );
        let _ = std::fs::remove_file(path);
    }
    // Truncated segment words.
    let mut truncated = good.clone();
    truncated.truncate(good.len() - 1024);
    std::fs::write(dir.join("trunc.bsp"), &truncated).unwrap();
    assert!(convert_to(&[dir.join("trunc.bsp")], &dir.join("trunc.octant")).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn cli_convert_handles_directories_and_inspect() {
    let dir = temp_dir("cli");
    let raw = dir.join("raw");
    std::fs::create_dir_all(&raw).unwrap();
    std::fs::write(
        raw.join("a.bsp"),
        build_daf(
            Order::Little,
            &[type2_segment(
                1,
                0,
                1,
                0.0,
                200.0,
                2,
                &[(100.0, 100.0, [1.0, 2.0, 3.0])],
            )],
        ),
    )
    .unwrap();
    let out = dir.join("out.octant");
    let report = super::run_cli(&[
        "convert".to_string(),
        "--raw".to_string(),
        raw.to_string_lossy().into_owned(),
        "--out".to_string(),
        out.to_string_lossy().into_owned(),
    ])
    .unwrap();
    assert!(report.contains("sections=1"));
    let inspect = super::run_cli(&[
        "inspect".to_string(),
        raw.join("a.bsp").to_string_lossy().into_owned(),
    ])
    .unwrap();
    assert!(inspect.contains("target"));
    assert!(inspect.contains("seg-1-2"));
    let dump = super::run_cli(&["dump".to_string(), out.to_string_lossy().into_owned()]).unwrap();
    assert!(dump.contains("format_version: 5"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn streaming_large_uniform_bank_is_consistent() {
    // 512 records of type 2: exercises the streaming writer path without
    // collecting coefficients in memory.
    let dir = temp_dir("stream");
    let count = 512usize;
    let records: Vec<_> = (0..count)
        .map(|i| {
            (
                50.0 + i as f64 * 100.0,
                50.0,
                [i as f64, 2.0 * i as f64, 3.0 * i as f64],
            )
        })
        .collect();
    let seg = type2_segment(1, 0, 1, 0.0, 100.0, 2, &records);
    let file = dir.join("big.bsp");
    std::fs::write(&file, build_daf(Order::Little, &[seg])).unwrap();
    let out = dir.join("big.octant");
    convert_to(std::slice::from_ref(&file), &out).unwrap();
    let data = std::fs::read(&out).unwrap();
    let view = container4::parse(&data).unwrap();
    let numeric = view.sections[0].numeric.unwrap();
    assert_eq!(numeric.record_count, count as u64);
    let bank = &data[view.sections[0].term_offset as usize..][..view.sections[0].term_len as usize];
    let stride = numeric.record_stride as usize;
    for record in [0usize, 1, 100, 511] {
        let base = numeric.data_off as usize + record * stride;
        assert_eq!(container4::read_f64(bank, base).unwrap(), record as f64);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn real_de440s_optional_smoke() {
    let path = Path::new("/tmp/jpl-test/de440s.bsp");
    if !path.exists() {
        return;
    }
    let dir = temp_dir("real");
    let out = dir.join("de440s.octant");
    let report = convert_to(&[path.to_path_buf()], &out).unwrap();
    assert!(report.contains("sections=14"));
    let data = std::fs::read(&out).unwrap();
    let view = container4::parse(&data).unwrap();
    assert_eq!(view.sections.len(), 14);
    assert!(data.len() > 30_000_000);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn minimal_v5_container(metadata: &str) -> Vec<u8> {
    use crate::container4::{
        BANK_MODE_LINEAR_PER_TERM, BankData, LinearTerm, SectionInput, SectionSpec,
        TIME_UNIT_MILLENNIUM, build,
    };
    let terms = [LinearTerm {
        s: 1.0,
        c: -2.0,
        phi0: 0.5,
        phi1: 1.5,
    }];
    let spec = SectionSpec {
        body_id: 1,
        frame: 1,
        coordinate_system: 1,
        units: 1,
        time_scale: 1,
        kind: 2,
        alpha: 0,
        coordinate: 1,
        validity_start: 2_400_000.0,
        validity_end: 2_500_000.0,
        series_id: 0,
        time_unit: TIME_UNIT_MILLENNIUM,
        bank_mode: BANK_MODE_LINEAR_PER_TERM,
        arg_count: 0,
        coef_count: 0,
        arg_set: 0,
        param_set: 0,
        arg_ids: [0; 17],
        arg_max_power: 0,
        cal_kind: 0,
        cal_count: 0,
        cal_param_ids: [0; 8],
        has_period: false,
    };
    let input = SectionInput {
        spec: &spec,
        bank: BankData::LinearPerTerm { terms: &terms },
    };
    build(1, metadata, &[input]).expect("build v5").bytes
}

/// Converts a v5 container fixture into the equivalent v4 container (content
/// bytes unchanged) so rewrap-v5 can be tested byte-for-byte.
fn downgrade_v5_to_v4(v5: &[u8]) -> Vec<u8> {
    let chunk_table_offset = container4::read_u64(v5, 120).unwrap() as usize;
    let mut v4 = v5[..chunk_table_offset].to_vec();
    v4[8..10].copy_from_slice(&4_u16.to_le_bytes());
    let flags = container4::read_u32(&v4, 16).unwrap() & !container4::HEADER_FLAG_CHUNKED_SHA256;
    v4[16..20].copy_from_slice(&flags.to_le_bytes());
    v4[24..32].copy_from_slice(&(chunk_table_offset as u64).to_le_bytes());
    v4[120..128].copy_from_slice(&0_u64.to_le_bytes());
    let digest = crate::sha256::hash(&v4[128..]);
    v4[56..88].copy_from_slice(&digest);
    v4
}

#[test]
fn rewrap_v4_to_v5_is_lossless_and_deterministic() {
    let dir = temp_dir("rewrap");
    for metadata in ["", r#"{"citation":"rewrap"}"#] {
        let v5 = minimal_v5_container(metadata);
        let v4 = downgrade_v5_to_v4(&v5);
        let input = dir.join("in-v4.octant");
        let output = dir.join("out-v5.octant");
        std::fs::write(&input, &v4).unwrap();
        let report = convert::rewrap_v4_to_v5(&input, &output).unwrap();
        assert!(report.contains("v4 -> v5"));
        let rewrapped = std::fs::read(&output).unwrap();
        assert_eq!(rewrapped, v5, "rewrap must be byte-identical to v5 build");
        assert_eq!(
            container4::parse(&rewrapped).unwrap().header.format_version,
            5
        );
        // Re-run to the same output: deterministic bytes.
        convert::rewrap_v4_to_v5(&input, &output).unwrap();
        assert_eq!(std::fs::read(&output).unwrap(), v5);
        // CLI path.
        let cli = super::run_cli(&[
            "rewrap-v5".to_string(),
            "--in".to_string(),
            input.to_string_lossy().into_owned(),
            "--out".to_string(),
            output.to_string_lossy().into_owned(),
        ])
        .unwrap();
        assert!(cli.contains("rewrapped v4 -> v5"));
    }
    // Multi-chunk content (> 4 MiB) crosses chunk boundaries losslessly.
    let metadata = "x".repeat(4 * 1024 * 1024 + 123);
    let v5 = minimal_v5_container(&metadata);
    let view = container4::parse(&v5).unwrap();
    assert_eq!(view.header.chunk_count, 2);
    let v4 = downgrade_v5_to_v4(&v5);
    let input = dir.join("big-v4.octant");
    let output = dir.join("big-v5.octant");
    std::fs::write(&input, &v4).unwrap();
    convert::rewrap_v4_to_v5(&input, &output).unwrap();
    assert_eq!(std::fs::read(&output).unwrap(), v5);
    // Corrupt v4 payload is rejected before writing output.
    let mut bad = v4.clone();
    let last = bad.len() - 1;
    bad[last] ^= 0x55;
    std::fs::write(&input, &bad).unwrap();
    let error = convert::rewrap_v4_to_v5(&input, &output).unwrap_err();
    assert!(error.contains("v4 payload SHA-256 mismatch"), "{error}");
    std::fs::remove_dir_all(&dir).unwrap();
}
