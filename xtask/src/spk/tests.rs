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

fn mda_line(maxdim: usize, tl: f64, offset: f64) -> Vec<f64> {
    let dlsize = 4 * maxdim + 11;
    let mut record = vec![0.0; dlsize];
    record[0] = tl;
    for (j, slot) in record.iter_mut().enumerate().take(maxdim + 1).skip(1) {
        *slot = 10.0 + j as f64;
    }
    let ref_base = maxdim + 1;
    record[ref_base] = offset;
    record[ref_base + 1] = 1.0;
    record[ref_base + 2] = 2.0 * offset + 10.0;
    record[ref_base + 3] = -2.0;
    record[ref_base + 4] = 3.0 * offset - 5.0;
    record[ref_base + 5] = 0.5;
    let dt_base = maxdim + 7;
    record[dt_base] = 0.01;
    record[dt_base + maxdim] = -0.02;
    record[dt_base + 2 * maxdim] = 0.03;
    let kqmax1_base = 4 * maxdim + 7;
    record[kqmax1_base] = 2.0;
    record[kqmax1_base + 1] = 1.0;
    record[kqmax1_base + 2] = 1.0;
    record[kqmax1_base + 3] = 1.0;
    record
}

fn type21_words(maxdim: usize, n: usize, start_sec: f64, step_sec: f64) -> (Vec<f64>, Vec<f64>) {
    let mut words = Vec::new();
    let mut epochs = Vec::with_capacity(n);
    for index in 0..n {
        let tl = start_sec + index as f64 * step_sec;
        words.extend(mda_line(maxdim, tl, index as f64));
        epochs.push(start_sec + (index + 1) as f64 * step_sec);
    }
    words.extend_from_slice(&epochs);
    for k in 0..n / 100 {
        words.push(epochs[(k + 1) * 100 - 1]);
    }
    words.push(maxdim as f64);
    words.push(n as f64);
    (words, epochs)
}

fn type21_segment(
    target: i32,
    center: i32,
    frame: i32,
    maxdim: usize,
    n: usize,
    start_sec: f64,
    step_sec: f64,
) -> (SyntheticSegment, Vec<f64>) {
    let (words, epochs) = type21_words(maxdim, n, start_sec, step_sec);
    let end_sec = epochs.last().copied().unwrap_or(start_sec);
    (
        SyntheticSegment::new(target, center, frame, 21, start_sec, end_sec, words),
        epochs,
    )
}

fn parse_type21_words(
    words: &[f64],
    start_sec: f64,
    end_sec: f64,
) -> Result<daf::MdaLayout, daf::MdaError> {
    let segment = SyntheticSegment::new(20002060, 10, 1, 21, start_sec, end_sec, words.to_vec());
    let bytes = build_daf(Order::Little, &[segment]);
    let info = daf::parse(&bytes).unwrap();
    daf::parse_type21(&bytes, info.endian, &info.summaries[0])
}

/// Independent reference implementation of the SPK MDA evaluation from a
/// difference line and a requested TDB epoch.
fn reference_mda_state(maxdim: usize, record: &[f64], et: f64) -> ([f64; 3], [f64; 3]) {
    assert_eq!(record.len(), 4 * maxdim + 11);
    let tl = record[0];
    let delta = et - tl;
    let kqmax1 = record[4 * maxdim + 7] as usize;
    let mut fc = [0.0_f64; 26];
    let mut wc = [0.0_f64; 26];
    let mut w = [0.0_f64; 32];
    fc[1] = 1.0;
    let mut tp = delta;
    for j in 1..=kqmax1 - 2 {
        let inv = 1.0 / record[j];
        fc[j + 1] = tp * inv;
        wc[j] = delta * inv;
        tp = delta + record[j];
    }
    for (j, slot) in w.iter_mut().enumerate().take(kqmax1 + 1).skip(1) {
        *slot = 1.0 / j as f64;
    }
    let mut jx = 0_usize;
    let mut ks = kqmax1 - 1;
    while ks >= 2 {
        jx += 1;
        for j in 1..=jx {
            w[j + ks] = fc[j + 1] * w[j + ks - 1] - wc[j] * w[j + ks];
        }
        ks -= 1;
    }
    let ref_base = maxdim + 1;
    let refpos = [record[ref_base], record[ref_base + 2], record[ref_base + 4]];
    let refvel = [
        record[ref_base + 1],
        record[ref_base + 3],
        record[ref_base + 5],
    ];
    let kq = [
        record[4 * maxdim + 8] as usize,
        record[4 * maxdim + 9] as usize,
        record[4 * maxdim + 10] as usize,
    ];
    let mut position = [0.0_f64; 3];
    for component in 0..3 {
        let dt_base = maxdim + 7 + component * maxdim;
        let mut sum = 0.0;
        for j in (1..=kq[component]).rev() {
            sum += record[dt_base + j - 1] * w[j + ks];
        }
        position[component] = refpos[component] + delta * (refvel[component] + delta * sum);
    }
    for j in 1..=jx {
        w[j + ks] = fc[j + 1] * w[j + ks - 1] - wc[j] * w[j + ks];
    }
    ks -= 1;
    let mut velocity = [0.0_f64; 3];
    for component in 0..3 {
        let dt_base = maxdim + 7 + component * maxdim;
        let mut sum = 0.0;
        for j in (1..=kq[component]).rev() {
            sum += record[dt_base + j - 1] * w[j + ks];
        }
        velocity[component] = refvel[component] + delta * sum;
    }
    (position, velocity)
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
    convert::convert(inputs, output, &[], false, None)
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
        assert_eq!(container4::read_u16(&data, 8), Some(6));
        assert_eq!(container4::read_u16(&data, 10), Some(128));
        let view = container4::parse(&data).unwrap();
        assert_eq!(view.header.format_version, 6);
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

    // Type 1 MDA (DLSIZE 71, 1 record) and type 21 MDA (MAXDIM 15,
    // DLSIZE 71, 1 record).
    let mut t1 = vec![0.0; 71];
    t1[0] = 1.25;
    t1.extend_from_slice(&[100.0, 1.0]);
    segments.push(SyntheticSegment::new(17, 0, 1, 1, 0.0, 100.0, t1));
    let (t21, _) = type21_segment(18, 0, 1, 15, 1, 100.0, 100.0);
    segments.push(t21);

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
        assert!(dump.contains("format_version: 6"));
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
    let report = convert::convert(&[mixed], &dir.join("skipped.octant"), &[], true, None).unwrap();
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
    convert::convert(&[custom_file], &custom_out, &[frame], false, None).unwrap();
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
    assert!(dump.contains("format_version: 6"));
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
fn converts_type21_difference_lines_all_sizes_and_roundtrips() {
    let dir = temp_dir("type21-roundtrip");
    let mut segments = Vec::new();
    let mut expected = Vec::new();
    let mut index = 0_usize;
    for maxdim in [15_usize, 25] {
        for n in [1_usize, 100, 101, 250] {
            let target = 2000 + i32::try_from(index).unwrap();
            let (segment, epochs) = type21_segment(
                target,
                10,
                1,
                maxdim,
                n,
                1_000.0 + index as f64 * 10_000.0,
                10.0,
            );
            expected.push((target, maxdim, n, segment.words.clone(), epochs));
            segments.push(segment);
            index += 1;
        }
    }
    assert_eq!(segments.len(), 8);
    let file = dir.join("type21.bsp");
    std::fs::write(&file, build_daf(Order::Little, &segments)).unwrap();
    let out = dir.join("type21.octant");
    let report = convert_to(std::slice::from_ref(&file), &out).unwrap();
    assert!(report.contains("sections=8"), "{report}");
    let data = std::fs::read(&out).unwrap();
    let view = container4::parse(&data).unwrap();
    assert_eq!(view.sections.len(), 8);
    for (target, maxdim, n, source_words, epochs) in expected {
        let dlsize = 4 * maxdim + 11;
        let section = view
            .sections
            .iter()
            .find(|section| section.target == target)
            .unwrap_or_else(|| panic!("missing target {target}"));
        assert_eq!(section.center, 10);
        let numeric = section.numeric.unwrap();
        assert_eq!(numeric.encoding, 5);
        assert_eq!(numeric.record_count, n as u64);
        assert_eq!(usize::from(numeric.degree_or_window), dlsize);
        assert_eq!(numeric.record_stride as usize, dlsize * 8);
        assert_eq!(numeric.data_len as usize, n * dlsize * 8);
        let bank = &data[section.term_offset as usize..][..section.term_len as usize];
        let data_off = numeric.data_off as usize;
        for record in 0..n {
            for word in 0..dlsize {
                let got =
                    container4::read_f64(bank, data_off + (record * dlsize + word) * 8).unwrap();
                let want = source_words[record * dlsize + word];
                assert_eq!(
                    got.to_bits(),
                    want.to_bits(),
                    "target {target} record {record} word {word}"
                );
            }
        }
        let tags_off = numeric.time_tags_off as usize;
        for (i, epoch) in epochs.iter().enumerate() {
            let got = container4::read_f64(bank, tags_off + i * 8).unwrap();
            assert_eq!(got.to_bits(), epoch.to_bits(), "target {target} tag {i}");
        }
    }
    let metadata_offset = usize::try_from(view.header.metadata_offset).unwrap();
    let metadata_len = usize::try_from(view.header.metadata_len).unwrap();
    let metadata =
        std::str::from_utf8(&data[metadata_offset..metadata_offset + metadata_len]).unwrap();
    assert!(metadata.contains("\"spk_type\":21"), "{metadata}");
    assert!(metadata.contains("\"dlsize\":71"), "{metadata}");
    assert!(metadata.contains("\"dlsize\":111"), "{metadata}");
    assert!(metadata.contains("\"maxdim\":15"), "{metadata}");
    assert!(metadata.contains("\"maxdim\":25"), "{metadata}");
    assert!(
        metadata.contains("\"coverage\":{\"start_jd\":"),
        "{metadata}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn type21_mda_states_match_reference_and_roundtrip_metadata() {
    let dir = temp_dir("type21-state");
    let (segment, epochs) = type21_segment(20002060, 10, 1, 15, 2, 100.0, 100.0);
    let dlsize = 71_usize;
    let line0 = segment.words[..dlsize].to_vec();
    let line1 = segment.words[dlsize..2 * dlsize].to_vec();
    let (pos, vel) = reference_mda_state(15, &line0, 125.0);
    assert!((pos[0] - 28.125).abs() < 1e-12, "{pos:?}");
    assert!((pos[1] + 46.25).abs() < 1e-12, "{pos:?}");
    assert!((pos[2] - 16.875).abs() < 1e-12, "{pos:?}");
    assert!((vel[0] - 1.25).abs() < 1e-12, "{vel:?}");
    assert!((vel[1] + 2.5).abs() < 1e-12, "{vel:?}");
    assert!((vel[2] - 1.25).abs() < 1e-12, "{vel:?}");
    let source_file = dir.join("state.bsp");
    std::fs::write(
        &source_file,
        build_daf(Order::Little, std::slice::from_ref(&segment)),
    )
    .unwrap();
    let out = dir.join("state.octant");
    convert_to(std::slice::from_ref(&source_file), &out).unwrap();
    let data = std::fs::read(&out).unwrap();
    let view = container4::parse(&data).unwrap();
    assert_eq!(view.sections.len(), 1);
    let section = &view.sections[0];
    let numeric = section.numeric.unwrap();
    assert_eq!(numeric.degree_or_window, 71);
    let bank = &data[section.term_offset as usize..][..section.term_len as usize];
    let data_off = numeric.data_off as usize;
    for (record_index, line) in [&line0, &line1].into_iter().enumerate() {
        for (word, want) in line.iter().enumerate() {
            let got =
                container4::read_f64(bank, data_off + (record_index * dlsize + word) * 8).unwrap();
            assert_eq!(got.to_bits(), want.to_bits());
        }
    }
    let tags_off = numeric.time_tags_off as usize;
    for (i, epoch) in epochs.iter().enumerate() {
        let got = container4::read_f64(bank, tags_off + i * 8).unwrap();
        assert_eq!(got.to_bits(), epoch.to_bits());
    }
    let converted_line1 = (0..dlsize)
        .map(|word| container4::read_f64(bank, data_off + (dlsize + word) * 8).unwrap())
        .collect::<Vec<_>>();
    let expected_line1 = reference_mda_state(15, &line1, 225.0);
    let actual_line1 = reference_mda_state(15, &converted_line1, 225.0);
    assert_eq!(
        actual_line1.0.map(f64::to_bits),
        expected_line1.0.map(f64::to_bits)
    );
    assert_eq!(
        actual_line1.1.map(f64::to_bits),
        expected_line1.1.map(f64::to_bits)
    );
    assert!((expected_line1.0[0] - 29.125).abs() < 1e-12);
    assert!((expected_line1.0[1] + 44.25).abs() < 1e-12);
    assert!((expected_line1.0[2] - 19.875).abs() < 1e-12);

    let metadata_offset = usize::try_from(view.header.metadata_offset).unwrap();
    let metadata_len = usize::try_from(view.header.metadata_len).unwrap();
    let metadata =
        std::str::from_utf8(&data[metadata_offset..metadata_offset + metadata_len]).unwrap();
    assert!(
        metadata
            .contains("\"spk_type\":21,\"dlsize\":71,\"maxdim\":15,\"coverage\":{\"start_jd\":"),
        "{metadata}"
    );
    assert!(metadata.contains("\"validity_start_jd\":"), "{metadata}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn type21_mutations_are_typed_errors_without_panics() {
    let maxdim = 15_usize;
    let dlsize = 4 * maxdim + 11;
    let (base, base_epochs) = type21_words(maxdim, 1, 100.0, 100.0);
    let base_end = base_epochs[0];
    let trailer_maxdim = base.len() - 2;
    let trailer_n = base.len() - 1;
    assert!(parse_type21_words(&base, 100.0, base_end).is_ok());

    let mut words = base.clone();
    words[trailer_maxdim] = 14.0;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::MaxdimOutOfRange { maxdim: 14 })
    ));
    words[trailer_maxdim] = 26.0;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::MaxdimOutOfRange { maxdim: 26 })
    ));
    words[trailer_maxdim] = 15.5;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::NotInteger { .. })
    ));
    // Valid MAXDIM but DLSIZE derived from it no longer matches the words.
    words[trailer_maxdim] = 16.0;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::WordCountMismatch { .. })
    ));
    words[trailer_maxdim] = 15.0;
    words[trailer_maxdim] = f64::NAN;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::NotInteger { .. })
    ));
    words = base.clone();
    words[trailer_n] = 0.0;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::ZeroRecords)
    ));
    words[trailer_n] = 2.0;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::WordCountMismatch { .. })
    ));
    words = base.clone();
    words[trailer_n] = f64::INFINITY;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::NotInteger { .. })
    ));
    // Extra and missing words.
    words = base.clone();
    words.insert(0, 0.0);
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::WordCountMismatch { .. })
    ));
    words = base.clone();
    words.remove(0);
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::WordCountMismatch { .. })
    ));
    // NaN/Inf inside difference lines.
    words = base.clone();
    words[0] = f64::NAN;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::NonFiniteLine {
            record: 0,
            word: 0,
            ..
        })
    ));
    words = base.clone();
    words[2] = f64::INFINITY;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::NonFiniteLine {
            record: 0,
            word: 2,
            ..
        })
    ));
    // KQMAX1 / KQ / G validation.
    let kqmax1_index = 4 * maxdim + 7;
    words = base.clone();
    words[kqmax1_index] = 3.0;
    assert!(parse_type21_words(&words, 100.0, base_end).is_ok());
    words[1] = 0.0;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::GZero {
            record: 0,
            index: 1
        })
    ));
    words = base.clone();
    words[kqmax1_index] = 1.0;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::KqMax1OutOfRange { record: 0, .. })
    ));
    words[kqmax1_index] = 17.0;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::KqMax1OutOfRange { record: 0, .. })
    ));
    words[kqmax1_index] = 2.5;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::KqMax1OutOfRange { record: 0, .. })
    ));
    words = base.clone();
    words[kqmax1_index + 1] = 0.0;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::KqOutOfRange {
            record: 0,
            component: 0,
            ..
        })
    ));
    words[kqmax1_index + 1] = 1.0;
    words[kqmax1_index + 3] = 16.0;
    assert!(matches!(
        parse_type21_words(&words, 100.0, base_end),
        Err(daf::MdaError::KqOutOfRange {
            record: 0,
            component: 2,
            ..
        })
    ));

    // Epoch ordering, non-finite epochs and summary bounds.
    let (mut two, two_epochs) = type21_words(maxdim, 2, 100.0, 100.0);
    let two_end = two_epochs[1];
    let epochs_index = 2 * dlsize;
    assert!(parse_type21_words(&two, 100.0, two_end).is_ok());
    two[epochs_index + 1] = two[epochs_index];
    assert!(matches!(
        parse_type21_words(&two, 100.0, two_end),
        Err(daf::MdaError::EpochsNotIncreasing { index: 1, .. })
    ));
    two[epochs_index + 1] = two[epochs_index] - 50.0;
    assert!(matches!(
        parse_type21_words(&two, 100.0, two_end),
        Err(daf::MdaError::EpochsNotIncreasing { index: 1, .. })
    ));
    two[epochs_index + 1] = two_epochs[1];
    two[epochs_index] = f64::NAN;
    assert!(matches!(
        parse_type21_words(&two, 100.0, two_end),
        Err(daf::MdaError::NonFiniteEpoch { index: 0, .. })
    ));
    assert!(matches!(
        parse_type21_words(&base, 100.0, base_end + 0.5),
        Err(daf::MdaError::EpochOutOfSummary { which: "last", .. })
    ));
    let (fresh_two, fresh_two_epochs) = type21_words(maxdim, 2, 100.0, 100.0);
    assert!(matches!(
        parse_type21_words(&fresh_two, fresh_two_epochs[0] + 50.0, fresh_two_epochs[1]),
        Err(daf::MdaError::EpochOutOfSummary { which: "first", .. })
    ));

    // Directory boundary N = 100 and broken directory entries.
    let (mut hundred, hundred_epochs) = type21_words(maxdim, 100, 100.0, 10.0);
    let hundred_end = hundred_epochs[99];
    let directory_index = 100 * (dlsize + 1);
    assert!(parse_type21_words(&hundred, 100.0, hundred_end).is_ok());
    hundred[directory_index] += 1.0;
    assert!(matches!(
        parse_type21_words(&hundred, 100.0, hundred_end),
        Err(daf::MdaError::DirectoryMismatch { index: 0, .. })
    ));
    hundred[directory_index] = f64::NAN;
    assert!(matches!(
        parse_type21_words(&hundred, 100.0, hundred_end),
        Err(daf::MdaError::NonFiniteDirectory { index: 0, .. })
    ));
    let (mut missing_directory, _) = type21_words(maxdim, 100, 100.0, 10.0);
    missing_directory.remove(directory_index);
    assert!(matches!(
        parse_type21_words(&missing_directory, 100.0, hundred_end),
        Err(daf::MdaError::WordCountMismatch { .. })
    ));

    // target == center is rejected by the DAF summary layer.
    let same = SyntheticSegment::new(10, 10, 1, 21, 100.0, base_end, base.clone());
    let bytes = build_daf(Order::Little, &[same]);
    let error = daf::parse(&bytes).unwrap_err();
    assert!(error.contains("target == center"), "{error}");

    // Random byte mutations never panic in conversion/validation.
    let valid = build_daf(
        Order::Little,
        &[SyntheticSegment::new(
            20002060,
            10,
            1,
            21,
            100.0,
            base_end,
            base.clone(),
        )],
    );
    let mut state = 0x0bad_5eed_1234_5678_u64;
    for _ in 0..100 {
        let mut mutated = valid.clone();
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let at = (state as usize) % mutated.len();
        mutated[at] = (state >> 32) as u8;
        if let Ok(info) = daf::parse(&mutated) {
            if let Some(summary) = info.summaries.first() {
                let _ = daf::parse_type21(&mutated, info.endian, summary);
            }
        }
    }
}

#[test]
fn cli_inspect_prints_type21_maxdim_n_and_coverage() {
    let dir = temp_dir("type21-inspect");
    let (segment, _) = type21_segment(20002060, 10, 1, 15, 100, 100.0, 10.0);
    let file = dir.join("type21.bsp");
    std::fs::write(&file, build_daf(Order::Little, &[segment])).unwrap();
    let output =
        super::run_cli(&["inspect".to_string(), file.to_string_lossy().into_owned()]).unwrap();
    assert!(output.contains("spk_type=21"), "{output}");
    assert!(output.contains("maxdim=15"), "{output}");
    assert!(output.contains("dlsize=71"), "{output}");
    assert!(output.contains("n=100"), "{output}");
    assert!(output.contains("coverage_jd="), "{output}");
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

#[test]
fn source_manifest_provenance_is_copied_and_validated() {
    let dir = temp_dir("manifest");
    let (segment, _) = type21_segment(20002060, 10, 1, 15, 1, 100.0, 100.0);
    let source = dir.join("chunk-0001.bsp");
    std::fs::write(&source, build_daf(Order::Little, &[segment])).unwrap();
    let manifest = dir.join("manifest.json");
    let manifest_text = r#"{
  "schema": 1,
  "source": "JPL Horizons",
  "generator": "scripts/fetch-horizons-spk.sh",
  "target": 20002060,
  "center": 10,
  "frame_id": 1,
  "spk_type": 21,
  "name": "Chiron",
  "solution": "JPL#171",
  "model_pars": {"center_source": "DE-0441LE-0441", "small_body_perturbers": "SB441-N16"},
  "license": "NASA/JPL Horizons; fetch-only",
  "coverage": {"start_jd": 2451545.0, "end_jd": 2451550.0},
  "fetched_at": "2026-12-22T11:21:20Z",
  "upstream_sha256": ["aa", "bb"],
  "chunks": [{"file": "chunk-0001.bsp", "bytes": 1, "sha256": "00", "response_sha256": "11"}]
}"#;
    std::fs::write(&manifest, manifest_text).unwrap();
    let out = dir.join("chiron.octant");
    let report = super::run_cli(&[
        "convert".to_string(),
        "--raw".to_string(),
        source.to_string_lossy().into_owned(),
        "--source-manifest".to_string(),
        manifest.to_string_lossy().into_owned(),
        "--out".to_string(),
        out.to_string_lossy().into_owned(),
    ])
    .unwrap();
    assert!(report.contains("sections=1"), "{report}");
    let data = std::fs::read(&out).unwrap();
    let view = container4::parse(&data).unwrap();
    let metadata_offset = usize::try_from(view.header.metadata_offset).unwrap();
    let metadata_len = usize::try_from(view.header.metadata_len).unwrap();
    let metadata =
        std::str::from_utf8(&data[metadata_offset..metadata_offset + metadata_len]).unwrap();
    assert!(metadata.contains("\"provenance\":{"), "{metadata}");
    assert!(
        metadata.contains("\"source\":\"JPL Horizons\""),
        "{metadata}"
    );
    assert!(metadata.contains("\"solution\":\"JPL#171\""), "{metadata}");
    assert!(
        metadata.contains("\"small_body_perturbers\":\"SB441-N16\""),
        "{metadata}"
    );
    assert!(
        metadata.contains("\"license\":\"NASA/JPL Horizons; fetch-only\""),
        "{metadata}"
    );
    assert!(
        metadata.contains("\"fetched_at\":\"2026-12-22T11:21:20Z\""),
        "{metadata}"
    );
    assert!(metadata.contains("\"chunk_count\":1"), "{metadata}");
    assert!(metadata.contains("\"manifest_sha256\":\""), "{metadata}");
    // Canonical provenance fields are also present at the top level of the
    // metadata object (not only nested inside `"provenance"`).
    assert!(
        metadata.contains("\"upstream_sha256\":[\"aa\",\"bb\"]"),
        "{metadata}"
    );
    assert!(metadata.contains("\"solution\":\"JPL#171\""), "{metadata}");
    assert!(
        metadata.contains("\"license\":\"NASA/JPL Horizons; fetch-only\""),
        "{metadata}"
    );
    assert!(
        metadata.contains("\"fetched_at\":\"2026-12-22T11:21:20Z\""),
        "{metadata}"
    );
    assert!(metadata.contains("\"target\":20002060"), "{metadata}");
    assert!(metadata.contains("\"center\":10"), "{metadata}");
    // The source list still carries the auto-collected input digest.
    assert!(
        metadata.contains("\"sources\":[{\"file\":\"chunk-0001.bsp\""),
        "{metadata}"
    );

    // A manifest that disagrees with the segment target is rejected.
    let wrong = dir.join("wrong.json");
    std::fs::write(&wrong, manifest_text.replace("20002060", "2000433")).unwrap();
    let error = convert::convert(
        std::slice::from_ref(&source),
        &dir.join("wrong.octant"),
        &[],
        false,
        Some(&wrong),
    )
    .unwrap_err();
    assert!(error.contains("target"), "{error}");

    // Malformed JSON is rejected without panicking.
    let bad = dir.join("bad.json");
    std::fs::write(&bad, b"{\"schema\":1,\"source\":").unwrap();
    let error = convert::convert(
        std::slice::from_ref(&source),
        &dir.join("bad.octant"),
        &[],
        false,
        Some(&bad),
    )
    .unwrap_err();
    assert!(error.contains("source manifest"), "{error}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn source_manifest_derives_upstream_hashes_in_metadata() {
    let dir = temp_dir("manifest-derived");
    let (segment, _) = type21_segment(20002060, 10, 1, 15, 1, 100.0, 100.0);
    let source = dir.join("chunk-0001.bsp");
    std::fs::write(&source, build_daf(Order::Little, &[segment])).unwrap();
    let manifest = dir.join("manifest.json");
    // Horizons manifests without a top-level upstream_sha256 derive it from
    // chunks[].sha256 (both string and array forms are accepted).
    let manifest_text = r#"{
  "schema": 1,
  "source": "JPL Horizons",
  "target": 20002060,
  "center": 10,
  "frame_id": 1,
  "spk_type": 21,
  "solution": "JPL#171",
  "chunks": [
    {"file": "chunk-0001.bsp", "sha256": "1111"},
    {"file": "chunk-0002.bsp", "sha256": "2222"}
  ]
}"#;
    std::fs::write(&manifest, manifest_text).unwrap();
    let out = dir.join("chiron.octant");
    let report = super::run_cli(&[
        "convert".to_string(),
        "--raw".to_string(),
        source.to_string_lossy().into_owned(),
        "--source-manifest".to_string(),
        manifest.to_string_lossy().into_owned(),
        "--out".to_string(),
        out.to_string_lossy().into_owned(),
    ])
    .unwrap();
    assert!(report.contains("sections=1"), "{report}");
    let data = std::fs::read(&out).unwrap();
    let view = container4::parse(&data).unwrap();
    let metadata_offset = usize::try_from(view.header.metadata_offset).unwrap();
    let metadata_len = usize::try_from(view.header.metadata_len).unwrap();
    let metadata =
        std::str::from_utf8(&data[metadata_offset..metadata_offset + metadata_len]).unwrap();
    assert!(
        metadata.contains("\"upstream_sha256\":[\"1111\",\"2222\"]"),
        "{metadata}"
    );
    assert!(metadata.contains("\"chunk_count\":2"), "{metadata}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn failed_convert_removes_temporary_file() {
    let dir = temp_dir("temp-cleanup");
    let (segment, _) = type21_segment(20002060, 10, 1, 15, 1, 100.0, 100.0);
    let source = dir.join("chunk-0001.bsp");
    std::fs::write(&source, build_daf(Order::Little, &[segment])).unwrap();

    // A directory as output makes the final rename fail after the temporary
    // file has been written and verified. The guard must clean it up.
    let out_dir = dir.join("out-dir");
    std::fs::create_dir_all(&out_dir).unwrap();
    let error =
        convert::convert(std::slice::from_ref(&source), &out_dir, &[], false, None).unwrap_err();
    assert!(error.contains("cannot rename"), "{error}");
    let leftovers: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".tmp"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "temporary files left after failure: {leftovers:?}"
    );

    // A successful conversion also leaves no temporary file behind.
    let output = dir.join("ok.octant");
    convert_to(std::slice::from_ref(&source), &output).unwrap();
    assert!(output.is_file());
    let leftovers: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".tmp"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "temporary files left after success: {leftovers:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
