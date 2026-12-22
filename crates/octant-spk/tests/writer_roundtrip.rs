//! End-to-end writer/parser/evaluator consistency test.
//!
//! The tests exercise the actual `xtask` SPK converter sources in-process,
//! then parse the resulting container with `octant-data` and evaluate every
//! produced bank with `octant-spk`. Both little- and big-endian DAF inputs are
//! covered for all supported SPK types (1, 2, 3, 5, 8, 9, 12, 13, 14, 15, 17,
//! 18 subtype 0/1, 19 subtype 0/1, 20, 21).
#![allow(
    dead_code,
    unused_imports,
    clippy::all,
    clippy::pedantic,
    clippy::nursery,
    clippy::cargo,
    reason = "xtask converter modules are included verbatim for integration tests"
)]

#[path = "../../../xtask/src/container4.rs"]
mod container4;
#[path = "../../../xtask/src/sha256.rs"]
mod sha256;

mod spk;

// `xtask` declares `crate::catalog` at its crate root; mirror that path here.
use spk::catalog;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use octant_data::ids::NumericEncoding;
use octant_data::{Container, Verify};
use octant_spk::{Center, Ephemeris, Target};

use spk::convert::{self, FixedFrame};
use spk::daf;

const HEADER_BYTES: usize = 1024;
const DATA_START: usize = 3 * HEADER_BYTES;

static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "octant-spk-writer-roundtrip-{}-{}-{}",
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
            name: format!("seg-{target}-{spk_type}-{start}"),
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

fn all_type_segments() -> Vec<SyntheticSegment> {
    let mut segments = Vec::new();

    // Type 2 and type 3 (ChebUniformFixed).
    segments.push(type2_segment(
        2,
        0,
        1,
        0.0,
        200.0,
        2,
        &[(100.0, 100.0, [1.0, 2.0, 3.0])],
    ));
    let words3 = cheb_words(
        3,
        0.0,
        200.0,
        2,
        &[(100.0, 100.0, [10.0, 20.0, 30.0], Some([0.1, 0.2, 0.3]))],
    );
    segments.push(SyntheticSegment::new(3, 0, 1, 3, 0.0, 200.0, words3));

    // Type 5: two states on a circular orbit with GM = 398600.4418 km^3/s^2.
    let gm = 398_600.4418_f64;
    let radius = 7000.0_f64;
    let speed = (gm / radius).sqrt();
    let omega = speed / radius;
    let circular = |t: f64| {
        let angle = omega * (t - 100.0);
        [
            radius * angle.cos(),
            radius * angle.sin(),
            0.0,
            -speed * angle.sin(),
            speed * angle.cos(),
            0.0,
        ]
    };
    let mut t5 = Vec::new();
    t5.extend_from_slice(&circular(100.0));
    t5.extend_from_slice(&circular(250.0));
    t5.extend_from_slice(&[100.0, 250.0, gm, 2.0]);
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
    t14.push(kp as f64);
    for packet in 0..2 {
        let base = packet as f64;
        t14.push(100.0 + 100.0 * base);
        t14.push(150.0 + 100.0 * base);
        t14.push(50.0);
        for set in 0..6 {
            t14.push(base + set as f64 + 0.1);
            t14.push(0.0);
        }
    }
    let ref_addr = 1 + 2 * stride;
    t14.extend_from_slice(&[100.0, 200.0]);
    let meta_start = t14.len();
    t14.extend_from_slice(&[
        0.0,
        1.0,
        meta_start as f64,
        0.0,
        3.0,
        ref_addr as f64,
        2.0,
        0.0,
        0.0,
        0.0,
        1.0,
        2.0,
        0.0,
        0.0,
        rs as f64,
        1.0,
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

    // Type 18 subtype 0 and subtype 1 (even window).
    let mut t18b = Vec::new();
    for _ in 0..4 {
        t18b.extend_from_slice(&[
            1.0, 2.0, 3.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.01, 0.02, 0.03,
        ]);
    }
    t18b.extend_from_slice(&[100.0, 110.0, 120.0, 135.0, 0.0, 2.0, 4.0]);
    segments.push(SyntheticSegment::new(13, 0, 1, 18, 100.0, 135.0, t18b));
    let mut t18c = Vec::new();
    for _ in 0..4 {
        t18c.extend_from_slice(&[1.0, 2.0, 3.0, 0.1, 0.2, 0.3]);
    }
    t18c.extend_from_slice(&[100.0, 110.0, 120.0, 135.0, 1.0, 4.0, 4.0]);
    segments.push(SyntheticSegment::new(14, 0, 1, 18, 100.0, 135.0, t18c));

    // Type 19: two mini-segments (subtype 1 and subtype 0).
    let mut t19 = Vec::new();
    for _ in 0..3 {
        t19.extend_from_slice(&[1.0, 2.0, 3.0, 0.1, 0.2, 0.3]);
    }
    t19.extend_from_slice(&[100.0, 120.0, 145.0, 1.0, 2.0, 3.0]);
    let mini1_len = t19.len();
    for _ in 0..2 {
        t19.extend_from_slice(&[
            1.0, 2.0, 3.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.01, 0.02, 0.03,
        ]);
    }
    t19.extend_from_slice(&[200.0, 250.0, 0.0, 2.0, 2.0]);
    let mini2_len = t19.len() - mini1_len;
    let boundaries = [50.0, 150.0, 250.0];
    t19.extend_from_slice(&boundaries);
    let ptr1 = 1.0;
    let ptr2 = (mini1_len + 1) as f64;
    let stop = (mini1_len + mini2_len + 1) as f64;
    t19.extend_from_slice(&[ptr1, ptr2, stop]);
    t19.extend_from_slice(&[0.0, 2.0]);
    segments.push(SyntheticSegment::new(15, 0, 1, 19, 50.0, 250.0, t19));

    // Type 19 subtype 2 (plain Hermite with SPKR19 window truncation).
    let mut t19h = Vec::new();
    for _ in 0..4 {
        t19h.extend_from_slice(&[1.0, 2.0, 3.0, 0.1, 0.2, 0.3]);
    }
    t19h.extend_from_slice(&[300.0, 310.0, 320.0, 330.0]);
    t19h.extend_from_slice(&[2.0, 4.0, 4.0]);
    let mini_len = t19h.len() as f64;
    t19h.extend_from_slice(&[300.0, 340.0]);
    t19h.extend_from_slice(&[1.0, mini_len + 1.0]);
    t19h.extend_from_slice(&[0.0, 1.0]);
    segments.push(SyntheticSegment::new(19, 0, 1, 19, 300.0, 340.0, t19h));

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
    // maxdim = (71-11)/4 = 15; KQMAX1=2 and KQ=(1,1,1) exercise the minimal
    // SPKE01/SPKE21 record layout.
    let mda_record = |tl: f64| {
        let mut rec = vec![0.0; 71];
        rec[0] = tl;
        rec[16] = 1.0;
        rec[17] = 0.5;
        rec[18] = 2.0;
        rec[19] = -1.0;
        rec[20] = 3.0;
        rec[21] = 2.0;
        rec[22] = 0.01;
        rec[37] = 0.02;
        rec[52] = 0.03;
        rec[67] = 2.0;
        rec[68] = 1.0;
        rec[69] = 1.0;
        rec[70] = 1.0;
        rec
    };
    let mut t1 = mda_record(100.0);
    t1.extend_from_slice(&[100.0, 1.0]);
    segments.push(SyntheticSegment::new(17, 0, 1, 1, 0.0, 100.0, t1));
    let mut t21 = mda_record(200.0);
    t21.extend_from_slice(&[200.0, 15.0, 1.0]);
    segments.push(SyntheticSegment::new(18, 0, 1, 21, 100.0, 200.0, t21));

    segments
}

fn convert_and_check(label: &str, segments: &[SyntheticSegment], order: Order) -> usize {
    let dir = temp_dir(label);
    let file = dir.join("input.bsp");
    let out = dir.join("output.octant");
    std::fs::write(&file, build_daf(order, segments)).unwrap();
    let report = convert::convert(std::slice::from_ref(&file), &out, &[], false, None).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    // Parser contract: full payload verification.
    let container = Container::parse(&bytes, Verify::Payload).unwrap();
    let section_count = container.sections().count();
    assert!(section_count >= segments.len(), "{report}");
    // Evaluator contract: every bank evaluates to a finite state at its
    // midpoint.
    let ephemeris = Ephemeris::from_bytes(&bytes).unwrap();
    let mut evaluated = 0_usize;
    for info in ephemeris.segments() {
        let mid_jd = 0.5 * (info.start_jd + info.end_jd);
        let et = (mid_jd - 2_451_545.0) * 86_400.0;
        let state = ephemeris
            .state_km_et(Target(info.target), Center(info.center), et)
            .unwrap_or_else(|error| {
                panic!(
                    "{label} {order:?} target {} center {} encoding {}: {error}",
                    info.target,
                    info.center,
                    info.encoding.id()
                )
            });
        let values = [
            state.position.x,
            state.position.y,
            state.position.z,
            state.velocity.x,
            state.velocity.y,
            state.velocity.z,
        ];
        assert!(
            values.iter().all(|value| value.is_finite()),
            "{label} {order:?} target {} center {} encoding {} non-finite state at JD {mid_jd}: {values:?}",
            info.target,
            info.center,
            info.encoding.id()
        );
        evaluated += 1;
    }
    assert_eq!(evaluated, section_count);
    std::fs::remove_dir_all(&dir).unwrap();
    evaluated
}

#[test]
fn convert_parse_evaluate_all_spk_types_le_and_be() {
    let segments = all_type_segments();
    for order in [Order::Little, Order::Big] {
        let count = convert_and_check("all-types", &segments, order);
        // Type 19 summaries expand into one section per mini-segment: the
        // two-mini summary adds one section, the single-mini subtype 2
        // summary stays one section.
        assert_eq!(count, segments.len() + 1);
    }
}

fn assert_vec3(actual: [f64; 3], expected: [f64; 3], tol: f64, label: &str) {
    for index in 0..3 {
        assert!(
            (actual[index] - expected[index]).abs() <= tol,
            "{label}[{index}]: expected {}, got {}",
            expected[index],
            actual[index]
        );
    }
}

#[test]
fn converted_states_match_synthetic_source_values() {
    let dir = temp_dir("values");
    let segments = all_type_segments();
    let file = dir.join("input.bsp");
    let out = dir.join("output.octant");
    std::fs::write(&file, build_daf(Order::Little, &segments)).unwrap();
    convert::convert(&[file], &out, &[], false, None).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    Container::parse(&bytes, Verify::Payload).unwrap();
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    let state = |target: i32, et: f64| {
        let value = ep
            .state_km_et(Target(target), Center(0), et)
            .unwrap_or_else(|error| panic!("target {target} et {et}: {error}"));
        (
            [value.position.x, value.position.y, value.position.z],
            [value.velocity.x, value.velocity.y, value.velocity.z],
        )
    };

    // Types 2 and 3.
    let (pos, vel) = state(2, 100.0);
    assert_vec3(pos, [1.0, 2.0, 3.0], 1e-12, "type2 pos");
    assert_vec3(vel, [0.0, 0.0, 0.0], 1e-12, "type2 vel");
    let (pos, vel) = state(3, 100.0);
    assert_vec3(pos, [10.0, 20.0, 30.0], 1e-12, "type3 pos");
    assert_vec3(vel, [0.1, 0.2, 0.3], 1e-12, "type3 vel");

    // Type 5.
    let gm = 398_600.4418_f64;
    let radius = 7000.0_f64;
    let speed = (gm / radius).sqrt();
    let omega = speed / radius;
    let angle = omega * 75.0;
    let (pos, vel) = state(5, 175.0);
    assert_vec3(
        pos,
        [radius * angle.cos(), radius * angle.sin(), 0.0],
        1e-5,
        "type5 pos",
    );
    assert_vec3(
        vel,
        [-speed * angle.sin(), speed * angle.cos(), 0.0],
        1e-8,
        "type5 vel",
    );

    // Types 8, 9, 12, 13.
    let (pos, vel) = state(6, 110.0);
    assert_vec3(pos, [1.0, 2.0, 3.0], 1e-9, "type8 pos");
    assert_vec3(vel, [1.1, 1.2, 1.3], 1e-9, "type8 vel");
    let (pos, vel) = state(7, 120.0);
    assert_vec3(pos, [1.0, 1.0, 1.0], 1e-9, "type9 pos");
    assert_vec3(vel, [0.0, 0.0, 0.0], 1e-9, "type9 vel");
    let (pos, vel) = state(8, 110.0);
    assert_vec3(pos, [1.0, 2.0, 3.0], 1e-9, "type12 pos");
    assert_vec3(vel, [0.1, 0.2, 0.3], 1e-9, "type12 vel");
    let (pos, vel) = state(9, 120.0);
    assert_vec3(pos, [1.0, 2.0, 3.0], 1e-9, "type13 pos");
    assert_vec3(vel, [0.1, 0.2, 0.3], 1e-9, "type13 vel");

    // Type 14 (ChebTable): packet 0 at its midpoint.
    let (pos, vel) = state(10, 150.0);
    assert_vec3(pos, [0.1, 1.1, 2.1], 1e-12, "type14 pos");
    assert_vec3(vel, [3.1, 4.1, 5.1], 1e-12, "type14 vel");

    // Type 15 (precessing conic at dt=0).
    let near = 10_000.0 / 1.1;
    let speed15 = (398_600.0_f64 / 10_000.0).sqrt() * 1.1;
    let (pos, vel) = state(11, 150.0);
    assert_vec3(pos, [near, 0.0, 0.0], 1e-9, "type15 pos");
    assert_vec3(vel, [0.0, speed15, 0.0], 1e-9, "type15 vel");

    // Type 17: just verify a finite, nonzero state (covered by the all-types
    // midpoint test as well).
    let (pos, vel) = state(12, 150.0);
    assert!(pos.iter().chain(vel.iter()).all(|value| value.is_finite()));
    assert!(pos.iter().any(|value| value.abs() > 1.0));

    // Type 18 subtype 0 (split Hermite) and subtype 1 (Lagrange18).
    let (pos, vel) = state(13, 110.0);
    assert_vec3(pos, [1.0, 2.0, 3.0], 1e-9, "type18s0 pos");
    assert_vec3(vel, [0.4, 0.5, 0.6], 1e-9, "type18s0 vel");
    let (pos, vel) = state(14, 110.0);
    assert_vec3(pos, [1.0, 2.0, 3.0], 1e-9, "type18s1 pos");
    assert_vec3(vel, [0.1, 0.2, 0.3], 1e-9, "type18s1 vel");

    // Type 19 expanded into subtype 1 (Lagrange18) and subtype 0 (split).
    let (pos, vel) = state(15, 120.0);
    assert_vec3(pos, [1.0, 2.0, 3.0], 1e-9, "type19s1 pos");
    assert_vec3(vel, [0.1, 0.2, 0.3], 1e-9, "type19s1 vel");
    let (pos, vel) = state(15, 200.0);
    assert_vec3(pos, [1.0, 2.0, 3.0], 1e-9, "type19s0 pos");
    assert_vec3(vel, [0.4, 0.5, 0.6], 1e-9, "type19s0 vel");
    let (pos, vel) = state(19, 320.0);
    assert_vec3(pos, [1.0, 2.0, 3.0], 1e-9, "type19s2 pos");
    assert_vec3(vel, [0.1, 0.2, 0.3], 1e-9, "type19s2 vel");

    // Type 20 (ChebVelocity integral).
    let (pos, vel) = state(16, 100.0);
    assert!((pos[0] - (-83.75)).abs() < 1e-9, "type20 pos.x {}", pos[0]);
    assert!((vel[0] - 1.75).abs() < 1e-9, "type20 vel.x {}", vel[0]);

    // Types 1 and 21 (MDA at delta = -50 s from the record epoch).
    for (target, et) in [(17, 50.0), (18, 150.0)] {
        let (pos, vel) = state(target, et);
        assert_vec3(pos, [-11.5, 77.0, -59.5], 1e-9, "mda pos");
        assert_vec3(vel, [0.0, -2.0, 0.5], 1e-9, "mda vel");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn convert_parse_evaluate_frames_and_elements_roundtrip() {
    let dir = temp_dir("frames-elements");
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
    let report = convert::convert(&[file], &out, &[], false, None).unwrap();
    assert!(report.contains("sections=2"), "{report}");
    let bytes = std::fs::read(&out).unwrap();
    Container::parse(&bytes, Verify::Payload).unwrap();
    let ephemeris = Ephemeris::from_bytes(&bytes).unwrap();
    for target in [1, 2] {
        let state = ephemeris
            .state_km_et(Target(target), Center(0), 100.0)
            .unwrap();
        assert!(state.position.x.is_finite());
    }

    // Custom fixed-frame rotation remains accepted.
    let frame: FixedFrame = convert::parse_fixed_frame("1234:rotz:324000").unwrap();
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
    let bytes = std::fs::read(&custom_out).unwrap();
    Container::parse(&bytes, Verify::Payload).unwrap();
    let ephemeris = Ephemeris::from_bytes(&bytes).unwrap();
    let state = ephemeris.state_km_et(Target(1), Center(0), 100.0).unwrap();
    assert!((state.position.y - 1.0).abs() < 1e-12);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn converter_writes_compact_fixed_record_strides() {
    let dir = temp_dir("compact-strides");
    let file = dir.join("input.bsp");
    let out = dir.join("output.octant");
    std::fs::write(&file, build_daf(Order::Little, &all_type_segments())).unwrap();
    convert::convert(&[file], &out, &[], false, None).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    let container = Container::parse(&bytes, Verify::Payload).unwrap();
    let mut seen = [0_usize; 3];
    for section in container.sections() {
        let Some(bank) = section.numeric_bank() else {
            continue;
        };
        let stride = bank.record_stride() as usize;
        match bank.encoding() {
            NumericEncoding::ChebUniformFixed => {
                let kp = bank.pos_coeffs() as usize;
                let stored = bank.vel_coeffs() as usize == kp && kp != 0;
                let payload = 3 * kp * 8 * if stored { 2 } else { 1 };
                assert_eq!(stride, payload, "ChebUniformFixed stride");
                assert_eq!(bank.bank_bytes().len() % 64, 0);
                seen[0] += 1;
            }
            NumericEncoding::ChebVelocity => {
                let k = bank.pos_coeffs() as usize;
                assert_eq!(stride, 3 * (k + 1) * 8, "ChebVelocity stride");
                seen[1] += 1;
            }
            NumericEncoding::Mda => {
                let dlsize = bank.degree_or_window() as usize;
                assert_eq!(stride, dlsize * 8, "MDA stride");
                let tags = bank.time_tags().expect("MDA tags");
                assert_eq!(tags.len(), bank.record_count());
                assert_eq!(bank.time_tags_offset() % 64, 0);
                seen[2] += 1;
            }
            _ => {}
        }
    }
    assert!(seen.iter().all(|&count| count > 0), "{seen:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn optional_real_kernels_convert_parse_evaluate() {
    let Some(dir_path) = std::env::var_os("OCTANT_SPK_KERNEL_DIR") else {
        eprintln!("skipping: set OCTANT_SPK_KERNEL_DIR to a directory of SPK kernels");
        return;
    };
    let dir_path = PathBuf::from(dir_path);
    for name in [
        "sat393_daphnis.bsp",
        "ison.bsp",
        "sat480.bsp",
        "sat415.bsp",
        "siding_spring_s46.bsp",
        "c2013a1_s105_merged.bsp",
        "codes_300ast_20100725.bsp",
    ] {
        let path = dir_path.join(name);
        if !path.exists() {
            continue;
        }
        let dir = temp_dir(&format!("real-{name}"));
        let out = dir.join("out.octant");
        let start = std::time::Instant::now();
        let report = convert::convert(&[path.clone()], &out, &[], true, None)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let convert_elapsed = start.elapsed();
        let bytes = std::fs::read(&out).unwrap();
        let container = Container::parse(&bytes, Verify::Payload).unwrap();
        let ephemeris = Ephemeris::from_bytes(&bytes).unwrap();
        let mut evaluated = 0_usize;
        for info in ephemeris.segments() {
            let mid_jd = 0.5 * (info.start_jd + info.end_jd);
            let et = (mid_jd - 2_451_545.0) * 86_400.0;
            let state = ephemeris
                .state_km_et(Target(info.target), Center(info.center), et)
                .unwrap_or_else(|error| {
                    panic!(
                        "{name} target {} center {} encoding {}: {error}",
                        info.target,
                        info.center,
                        info.encoding.id()
                    )
                });
            assert!(state.position.x.is_finite() && state.velocity.x.is_finite());
            evaluated += 1;
        }
        assert_eq!(evaluated, container.sections().count());
        eprintln!(
            "{name}: {} bytes -> {} bytes, {} sections, convert {:?}, parse+evaluate OK",
            std::fs::metadata(&path).unwrap().len(),
            bytes.len(),
            evaluated,
            convert_elapsed
        );
        let _ = report;
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
