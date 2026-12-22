//! Synthetic SPK type 1/21 MDA (encoding 5) tests for `octant-spk` and
//! `octant-data`: v6 container construction, strict validation, reference
//! evaluation, mutation rejection, batching and workspace caching.

use std::panic::{AssertUnwindSafe, catch_unwind};

use octant_data::ids::{BankKind, NumericEncoding, SeriesKind, TermSchema, TimeUnit};
use octant_data::{
    CHUNK_SIZE, Container, DataError, ENDIANNESS_MARKER, FORMAT_VERSION_V6,
    HEADER_FLAG_CHUNKED_SHA256, HEADER_LEN, MAGIC, MdaLayout, NUMERIC_BANK_HEADER_LEN,
    NUMERIC_BANK_MAGIC, NUMERIC_BANK_VERSION, ROOT_DOMAIN, SECTION_LEN, Verify,
};
use octant_spk::{Center, Ephemeris, EvalError, QueryEt, Target, Workspace};

const JD_J2000: f64 = 2_451_545.0;
const SECONDS_PER_DAY: f64 = 86_400.0;
const SECTION_BASE: usize = HEADER_LEN;
const BANK_BASE: usize = HEADER_LEN + SECTION_LEN;
const DATA_BASE: usize = BANK_BASE + NUMERIC_BANK_HEADER_LEN;

fn jd_from_et(et: f64) -> f64 {
    JD_J2000 + et / SECONDS_PER_DAY
}

fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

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
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("u64"))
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
    w64(bytes, 24, total_len as u64);
    w64(bytes, 120, chunk_table_offset as u64);
    let flags = u32::from_le_bytes(bytes[16..20].try_into().expect("flags"));
    w32(bytes, 16, flags | HEADER_FLAG_CHUNKED_SHA256);
}

fn reseal(bytes: &mut Vec<u8>) {
    let chunk_table_offset = r64(bytes, 120) as usize;
    seal_v6(bytes, chunk_table_offset);
}

#[derive(Clone, Debug)]
struct BuiltMda {
    bytes: Vec<u8>,
    records: Vec<Vec<f64>>,
    epochs: Vec<f64>,
    maxdim: usize,
    stride: usize,
    start_et: f64,
    end_et: f64,
    target: i32,
    center: i32,
}

fn make_record(maxdim: usize, seed: usize, tl: f64, kqmax1: u16, kq: [u16; 3]) -> Vec<f64> {
    let dlsize = 4 * maxdim + 11;
    let mut line = vec![0.0_f64; dlsize];
    let index = seed as f64;
    line[0] = tl;
    for (j, slot) in line.iter_mut().enumerate().take(maxdim + 1).skip(1) {
        *slot = 10_000.0 + 137.0 * j as f64 + 3.0 * index;
    }
    let ref_base = maxdim + 1;
    line[ref_base] = 1.0 + 0.11 * index;
    line[ref_base + 1] = 0.5 - 0.013 * index;
    line[ref_base + 2] = -2.0 + 0.07 * index;
    line[ref_base + 3] = -0.25 + 0.019 * index;
    line[ref_base + 4] = 0.75 + 0.05 * index;
    line[ref_base + 5] = 1.5 - 0.011 * index;
    let dt_base = maxdim + 7;
    for component in 0..3 {
        for j in 0..maxdim {
            let slot = component * maxdim + j;
            let raw = ((seed * 37 + slot * 13 + 5) % 97) as f64 - 48.0;
            line[dt_base + slot] = raw * 0.002;
        }
    }
    line[4 * maxdim + 7] = f64::from(kqmax1);
    line[4 * maxdim + 8] = f64::from(kq[0]);
    line[4 * maxdim + 9] = f64::from(kq[1]);
    line[4 * maxdim + 10] = f64::from(kq[2]);
    line
}

#[allow(clippy::too_many_arguments)]
fn build_mda_from_parts(
    target: i32,
    center: i32,
    maxdim: usize,
    stride: usize,
    records: &[Vec<f64>],
    epochs: &[f64],
    start_et: f64,
    end_et: f64,
) -> BuiltMda {
    let dlsize = 4 * maxdim + 11;
    let payload = dlsize * 8;
    assert!(stride >= payload && stride % 8 == 0);
    assert_eq!(records.len(), epochs.len());
    assert!(!records.is_empty());
    assert!(records.iter().all(|record| record.len() == dlsize));
    let n = records.len();
    let data_off = NUMERIC_BANK_HEADER_LEN;
    let data_len = n * stride;
    let time_tags_off = align(data_off + data_len, 64);
    let bank_len = align(time_tags_off + n * 8, 64);
    let mut bank = vec![0_u8; bank_len];
    bank[..8].copy_from_slice(&NUMERIC_BANK_MAGIC);
    w16(&mut bank, 8, NUMERIC_BANK_VERSION);
    w16(&mut bank, 10, NUMERIC_BANK_HEADER_LEN as u16);
    w16(&mut bank, 12, 2);
    w16(&mut bank, 14, NumericEncoding::Mda.id());
    w32(&mut bank, 16, 0);
    wi32(&mut bank, 20, target);
    wi32(&mut bank, 24, center);
    w32(&mut bank, 28, 0);
    w64(&mut bank, 32, bank_len as u64);
    w64(&mut bank, 40, n as u64);
    w64(&mut bank, 48, data_off as u64);
    w64(&mut bank, 56, data_len as u64);
    // grid fields, coefficient counts and unused regions stay zero
    w16(&mut bank, 92, 6);
    w16(&mut bank, 94, dlsize as u16);
    w32(&mut bank, 96, stride as u32);
    w64(&mut bank, 112, time_tags_off as u64);
    for (index, record) in records.iter().enumerate() {
        let base = data_off + index * stride;
        for (slot, value) in record.iter().enumerate() {
            wf64(&mut bank, base + slot * 8, *value);
        }
    }
    for (index, epoch) in epochs.iter().enumerate() {
        wf64(&mut bank, time_tags_off + index * 8, *epoch);
    }

    let bank_offset = align(HEADER_LEN + SECTION_LEN, 64);
    let content_len = align(bank_offset + bank_len, 64);
    let mut bytes = vec![0_u8; content_len];
    bytes[..8].copy_from_slice(&MAGIC);
    w16(&mut bytes, 8, FORMAT_VERSION_V6);
    w16(&mut bytes, 10, HEADER_LEN as u16);
    w32(&mut bytes, 12, ENDIANNESS_MARKER);
    w32(&mut bytes, 16, HEADER_FLAG_CHUNKED_SHA256);
    w16(&mut bytes, 20, 12);
    w64(&mut bytes, 24, content_len as u64);
    w64(&mut bytes, 32, HEADER_LEN as u64);
    w64(&mut bytes, 40, SECTION_LEN as u64);
    w32(&mut bytes, 48, 1);

    let section = SECTION_BASE;
    w16(&mut bytes, section, 0);
    bytes[section + 2] = 0; // Octant frame scheme
    bytes[section + 3] = 1; // XYZ
    w16(&mut bytes, section + 4, 3); // KmRad
    bytes[section + 6] = 1; // TDB
    bytes[section + 7] = NumericEncoding::Mda.series_kind().id();
    w16(&mut bytes, section + 8, TermSchema::UniversalV6.id());
    bytes[section + 10] = BankKind::Numerical.id();
    bytes[section + 11] = 1;
    wi32(&mut bytes, section + 12, 5); // ICRF/J2000
    wf64(&mut bytes, section + 16, jd_from_et(start_et));
    wf64(&mut bytes, section + 24, jd_from_et(end_et));
    w64(&mut bytes, section + 32, bank_offset as u64);
    w64(&mut bytes, section + 40, bank_len as u64);
    w64(&mut bytes, section + 48, n as u64);
    wi32(&mut bytes, section + 56, target);
    wi32(&mut bytes, section + 60, center);
    w32(&mut bytes, section + 64, 0); // series_id
    w16(&mut bytes, section + 68, NumericEncoding::Mda.id());
    bytes[section + 71] = TimeUnit::TdbSecond.id();
    w32(&mut bytes, section + 72, 0);
    assert_eq!(SeriesKind::Mda.id(), 6);
    bytes[bank_offset..bank_offset + bank.len()].copy_from_slice(&bank);
    seal_v6(&mut bytes, content_len);
    BuiltMda {
        bytes,
        records: records.to_vec(),
        epochs: epochs.to_vec(),
        maxdim,
        stride,
        start_et,
        end_et,
        target,
        center,
    }
}

fn build_mda(
    maxdim: usize,
    n: usize,
    kqmax1: u16,
    kq: [u16; 3],
    stride: Option<usize>,
    target: i32,
    center: i32,
) -> BuiltMda {
    let epochs: Vec<f64> = (0..n)
        .map(|index| 1_000.0 + (index as f64 + 1.0) * 100.0)
        .collect();
    let start_et = 0.0;
    let end_et = *epochs.last().expect("epoch");
    let records: Vec<Vec<f64>> = epochs
        .iter()
        .enumerate()
        .map(|(index, epoch)| make_record(maxdim, index + 1, *epoch - 250.0, kqmax1, kq))
        .collect();
    let dlsize = 4 * maxdim + 11;
    let stride = stride.unwrap_or(dlsize * 8);
    build_mda_from_parts(
        target, center, maxdim, stride, &records, &epochs, start_et, end_et,
    )
}

/// Independent reference implementation of the SPICE SPKE01/SPKE21
/// difference-line interpolation (zero-based Rust indexing).
fn reference_mda(record: &[f64], maxdim: usize, et: f64) -> ([f64; 3], [f64; 3]) {
    assert_eq!(record.len(), 4 * maxdim + 11);
    let tl = record[0];
    let g = |j: usize| record[j]; // G is stored 1-based at record[1..=maxdim]
    let ref_base = maxdim + 1;
    let refpos = [record[ref_base], record[ref_base + 2], record[ref_base + 4]];
    let refvel = [
        record[ref_base + 1],
        record[ref_base + 3],
        record[ref_base + 5],
    ];
    let dt_base = maxdim + 7;
    let dt = |component: usize, order: usize| {
        assert!((1..=maxdim).contains(&order));
        record[dt_base + component * maxdim + (order - 1)]
    };
    let kqmax1 = record[4 * maxdim + 7] as usize;
    let kq = [
        record[4 * maxdim + 8] as usize,
        record[4 * maxdim + 9] as usize,
        record[4 * maxdim + 10] as usize,
    ];
    assert!((2..=maxdim + 1).contains(&kqmax1));
    let delta = et - tl;
    let mut fc = vec![0.0_f64; maxdim + 2];
    let mut wc = vec![0.0_f64; maxdim + 2];
    fc[1] = 1.0;
    let mut tp = delta;
    for j in 1..=kqmax1 - 2 {
        fc[j + 1] = tp / g(j);
        wc[j] = delta / g(j);
        tp = delta + g(j);
    }
    let mut w = vec![0.0_f64; 2 * maxdim + 4];
    for (j, slot) in w.iter_mut().enumerate().take(kqmax1 + 1).skip(1) {
        *slot = 1.0 / j as f64;
    }
    let mut ks = kqmax1 - 1;
    let mut jx = 0_usize;
    while ks >= 2 {
        jx += 1;
        let ks1 = ks - 1;
        for j in 1..=jx {
            w[j + ks] = fc[j + 1] * w[j + ks1] - wc[j] * w[j + ks];
        }
        ks = ks1;
    }
    let mut position = [0.0_f64; 3];
    for component in 0..3 {
        let mut sum = 0.0;
        for order in (1..=kq[component]).rev() {
            sum += dt(component, order) * w[order + ks];
        }
        position[component] = refpos[component] + delta * (refvel[component] + delta * sum);
    }
    for j in 1..=jx {
        w[j + ks] = fc[j + 1] * w[j + ks - 1] - wc[j] * w[j + ks];
    }
    ks -= 1;
    let mut velocity = [0.0_f64; 3];
    for component in 0..3 {
        let mut sum = 0.0;
        for order in (1..=kq[component]).rev() {
            sum += dt(component, order) * w[order + ks];
        }
        velocity[component] = refvel[component] + delta * sum;
    }
    (position, velocity)
}

fn selected_record(epochs: &[f64], et: f64) -> usize {
    epochs
        .iter()
        .position(|epoch| *epoch >= et)
        .expect("epoch within coverage")
}

fn assert_close(actual: [f64; 3], expected: [f64; 3], label: &str) {
    for component in 0..3 {
        let scale = expected[component].abs().max(1.0);
        assert!(
            (actual[component] - expected[component]).abs() <= 1e-9 * scale,
            "{label}[{component}]: got {}, expected {}",
            actual[component],
            expected[component]
        );
    }
}

fn assert_state_matches(built: &BuiltMda, ephemeris: &Ephemeris<'_>, et: f64, label: &str) {
    let index = selected_record(&built.epochs, et);
    let (position, velocity) = reference_mda(&built.records[index], built.maxdim, et);
    let state = ephemeris
        .state_km_et(Target(built.target), Center(built.center), et)
        .unwrap_or_else(|error| panic!("{label}: et={et}: {error}"));
    assert_close(
        state.position.to_array(),
        position,
        &format!("{label} position"),
    );
    assert_close(
        state.velocity.to_array(),
        velocity,
        &format!("{label} velocity"),
    );
}

fn sample_ets(built: &BuiltMda) -> Vec<f64> {
    let mut ets = vec![built.start_et, built.end_et];
    if let Some(first) = built.epochs.first() {
        ets.push(*first);
        if *first > built.start_et + 1.0 {
            ets.push(*first - 0.5);
        }
    }
    if let Some(last) = built.epochs.last() {
        ets.push(*last);
        if *last > built.start_et + 1.0 {
            ets.push(*last - 1e-3);
        }
    }
    for (index, epoch) in built.epochs.iter().enumerate() {
        if index % 7 == 0 || index % 37 == 0 || index + 1 == built.epochs.len() {
            ets.push(*epoch);
            if *epoch > built.start_et + 1.0 {
                ets.push(*epoch - 1e-3);
            }
            if index + 1 < built.epochs.len() {
                let mid = 0.5 * (*epoch + built.epochs[index + 1]);
                ets.push(mid);
            }
        }
    }
    ets.sort_by(f64::total_cmp);
    ets.dedup();
    ets.retain(|et| *et >= built.start_et && *et <= built.end_et);
    ets
}

#[test]
fn mda_layout_and_record_roundtrip() {
    for (maxdim, stride) in [(15, None), (25, None), (15, Some(align(71 * 8, 64)))] {
        let built = build_mda(maxdim, 3, maxdim as u16 + 1, [1, 2, 3], stride, 42, -7);
        let container = Container::parse(&built.bytes, Verify::Payload).expect("valid v6 MDA");
        let bank = container
            .section(0)
            .expect("section")
            .numeric_bank()
            .expect("bank");
        assert_eq!(bank.encoding(), NumericEncoding::Mda);
        assert_eq!(bank.target(), 42);
        assert_eq!(bank.center(), -7);
        assert_eq!(bank.record_count(), 3);
        let layout = bank.mda_layout().expect("MDA layout");
        assert_eq!(layout.dlsize(), (4 * maxdim + 11) as u16);
        assert_eq!(layout.maxdim(), maxdim as u8);
        assert_eq!(layout.record_stride() as usize, built.stride);
        assert_eq!(layout.payload_len(), (4 * maxdim + 11) * 8);
        assert_eq!(
            MdaLayout::from_dlsize(layout.dlsize()).expect("layout"),
            MdaLayout::from_dlsize((4 * maxdim + 11) as u16).expect("layout")
        );
        for (index, expected) in built.records.iter().enumerate() {
            let record = bank.mda_record(index).expect("record");
            assert_eq!(record.len(), expected.len());
            for (slot, value) in expected.iter().enumerate() {
                assert_eq!(record.get(slot).expect("value").to_bits(), value.to_bits());
            }
        }
        assert!(bank.mda_record(3).is_none());
        let tags = bank.time_tags().expect("tags");
        for (index, epoch) in built.epochs.iter().enumerate() {
            assert_eq!(tags.get(index).expect("epoch").to_bits(), epoch.to_bits());
            assert_eq!(
                bank.record_epoch(index).expect("record epoch").to_bits(),
                epoch.to_bits()
            );
        }
        assert!(bank.record_epoch(3).is_none());
    }
    assert!(MdaLayout::from_dlsize(67).is_none());
    assert!(MdaLayout::from_dlsize(115).is_none());
    assert!(MdaLayout::from_dlsize(72).is_none());
    assert!(MdaLayout::from_dlsize(71).is_some());
    assert!(MdaLayout::from_dlsize(111).is_some());
}

#[test]
fn mda_matches_independent_reference() {
    let cases = [
        (15_usize, 1_usize, 2_u16, [1_u16, 1, 1], None),
        (15, 100, 16, [15, 8, 1], None),
        (15, 101, 4, [3, 2, 1], Some(align(71 * 8, 64))),
        (25, 101, 26, [25, 17, 9], None),
        (25, 250, 26, [1, 25, 5], None),
    ];
    for (maxdim, n, kqmax1, kq, stride) in cases {
        let built = build_mda(maxdim, n, kqmax1, kq, stride, 13, 0);
        let ephemeris = Ephemeris::from_bytes(&built.bytes).expect("parse ephemeris");
        assert_eq!(ephemeris.segment_count(), 1);
        for et in sample_ets(&built) {
            assert_state_matches(&built, &ephemeris, et, "reference");
        }
        let coverage = ephemeris.coverage(Target(13), Center(0)).expect("coverage");
        assert_eq!(
            coverage,
            (jd_from_et(built.start_et), jd_from_et(built.end_et))
        );
        assert!(matches!(
            ephemeris.state_km_et(Target(13), Center(0), built.end_et + 1000.0),
            Err(EvalError::OutOfRange { .. })
        ));
        assert!(matches!(
            ephemeris.state_km_et(Target(13), Center(0), built.start_et - 1000.0),
            Err(EvalError::OutOfRange { .. })
        ));
    }
}

#[test]
fn mda_analytic_minimal_order() {
    let maxdim = 15_usize;
    let dlsize = 4 * maxdim + 11;
    let mut line = vec![0.0_f64; dlsize];
    line[0] = 500.0; // TL
    line[1..=maxdim].fill(1.0); // G; unused at KQMAX1 = 2
    let ref_base = maxdim + 1;
    let refpos = [10.0, 20.0, 30.0];
    let refvel = [1.0, 2.0, 3.0];
    let accel = [0.4, -0.2, 0.1];
    line[ref_base] = refpos[0];
    line[ref_base + 1] = refvel[0];
    line[ref_base + 2] = refpos[1];
    line[ref_base + 3] = refvel[1];
    line[ref_base + 4] = refpos[2];
    line[ref_base + 5] = refvel[2];
    let dt_base = maxdim + 7;
    line[dt_base] = accel[0];
    line[dt_base + maxdim] = accel[1];
    line[dt_base + 2 * maxdim] = accel[2];
    line[4 * maxdim + 7] = 2.0;
    line[4 * maxdim + 8] = 1.0;
    line[4 * maxdim + 9] = 1.0;
    line[4 * maxdim + 10] = 1.0;
    let built = build_mda_from_parts(7, 3, maxdim, dlsize * 8, &[line], &[600.0], 0.0, 600.0);
    let ephemeris = Ephemeris::from_bytes(&built.bytes).expect("parse");
    for et in [0.0, 450.0, 500.0, 520.0, 599.5, 600.0] {
        let delta = et - 500.0;
        let mut expected_pos = [0.0; 3];
        let mut expected_vel = [0.0; 3];
        for component in 0..3 {
            expected_pos[component] = refpos[component]
                + delta * refvel[component]
                + 0.5 * delta * delta * accel[component];
            expected_vel[component] = refvel[component] + delta * accel[component];
        }
        let state = ephemeris
            .state_km_et(Target(7), Center(3), et)
            .expect("state");
        assert_close(state.position.to_array(), expected_pos, "analytic pos");
        assert_close(state.velocity.to_array(), expected_vel, "analytic vel");
    }
}

#[test]
fn mda_batch_workspace_and_states_many() {
    let built = build_mda(15, 101, 16, [15, 8, 1], None, 13, 0);
    let ephemeris = Ephemeris::from_bytes(&built.bytes).expect("parse");
    let mut ets = sample_ets(&built);
    // Exercise the workspace cache with monotone and non-monotone orders.
    let mut descending = ets.clone();
    descending.reverse();
    let tests = [ets.clone(), descending.clone(), ets.clone()];
    let mut workspace = Workspace::new();
    for order in &tests {
        for et in order {
            let index = selected_record(&built.epochs, *et);
            let (position, velocity) = reference_mda(&built.records[index], built.maxdim, *et);
            let state = ephemeris
                .state_km_et_with(Target(13), Center(0), *et, &mut workspace)
                .expect("single with workspace");
            assert_close(
                state.position.to_array(),
                position,
                &format!("workspace pos et={et}"),
            );
            assert_close(
                state.velocity.to_array(),
                velocity,
                &format!("workspace vel et={et}"),
            );
        }
    }

    let mut out = vec![
        octant_core::State::new(
            octant_core::Cartesian::new(0.0, 0.0, 0.0),
            octant_core::Cartesian::new(0.0, 0.0, 0.0),
        );
        ets.len()
    ];
    ephemeris
        .state_km_et_batch_with(Target(13), Center(0), &ets, &mut out, &mut workspace)
        .expect("state batch");
    for (slot, et) in ets.iter().enumerate() {
        assert_state_matches(&built, &ephemeris, *et, "batch");
        let index = selected_record(&built.epochs, *et);
        let (position, velocity) = reference_mda(&built.records[index], built.maxdim, *et);
        assert_close(out[slot].position.to_array(), position, "batch pos");
        assert_close(out[slot].velocity.to_array(), velocity, "batch vel");
    }

    let queries: Vec<QueryEt> = ets
        .iter()
        .map(|et| QueryEt::new(Target(13), Center(0), *et))
        .collect();
    let mut many = out.clone();
    ephemeris
        .states_many_km_et(&queries, &mut many)
        .expect("states many");
    for (slot, et) in ets.iter().enumerate() {
        let index = selected_record(&built.epochs, *et);
        let (position, velocity) = reference_mda(&built.records[index], built.maxdim, *et);
        assert_close(many[slot].position.to_array(), position, "many pos");
        assert_close(many[slot].velocity.to_array(), velocity, "many vel");
    }
    ets.clear();
    let _ = ets;
}

fn parse_error_caught(bytes: &[u8], label: &str) -> DataError {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        Container::parse(bytes, Verify::Payload).map(|_| ())
    }));
    match outcome {
        Ok(Ok(())) => panic!("{label}: invalid container was accepted"),
        Ok(Err(error)) => error,
        Err(_) => panic!("{label}: parser panicked"),
    }
}

fn rejected_after(
    valid: &[u8],
    label: &str,
    mutate: impl FnOnce(&mut Vec<u8>),
    expected: DataError,
) {
    let mut bytes = valid.to_vec();
    mutate(&mut bytes);
    reseal(&mut bytes);
    let error = parse_error_caught(&bytes, label);
    assert_eq!(error, expected, "{label}: unexpected error");
}

fn record_slot(index: usize, stride: usize, slot: usize) -> usize {
    DATA_BASE + index * stride + slot * 8
}

fn reject_record_value(base: &BuiltMda, label: &str, index: usize, slot: usize, value: f64) {
    let offset = record_slot(index, base.stride, slot);
    rejected_after(
        &base.bytes,
        label,
        |bytes| wf64(bytes, offset, value),
        DataError::CorruptSection,
    );
}

#[test]
fn mda_validation_rejects_mutations_without_panics() {
    let base = build_mda(15, 4, 4, [3, 2, 1], None, 13, 0);
    let dlsize = 4 * 15 + 11;
    let stride = base.stride;
    let maxdim = base.maxdim;

    // DLSIZE / MAXDIM shapes.
    for (value, label) in [(67_u16, "maxdim14"), (115, "maxdim26"), (72, "dlsize72")] {
        rejected_after(
            &base.bytes,
            label,
            |bytes| w16(bytes, BANK_BASE + 94, value),
            DataError::CorruptSection,
        );
    }

    // Record stride variations.
    rejected_after(
        &base.bytes,
        "stride-short",
        |bytes| w32(bytes, BANK_BASE + 96, (dlsize * 8 - 8) as u32),
        DataError::CorruptSection,
    );
    rejected_after(
        &base.bytes,
        "stride-unaligned",
        |bytes| w32(bytes, BANK_BASE + 96, (dlsize * 8 + 4) as u32),
        DataError::CorruptSection,
    );
    let padded = build_mda(15, 4, 4, [3, 2, 1], Some(align(dlsize * 8, 64)), 13, 0);
    let padded_tail = DATA_BASE + dlsize * 8;
    rejected_after(
        &padded.bytes,
        "nonzero-record-tail",
        |bytes| bytes[padded_tail] = 1,
        DataError::CorruptSection,
    );

    // KQMAX1 / KQ / G invariants.
    for value in [1.0, (maxdim + 2) as f64, 2.5, f64::NAN, f64::INFINITY] {
        reject_record_value(&base, "kqmax1", 0, 4 * maxdim + 7, value);
    }
    for value in [0.0, (maxdim + 1) as f64, 1.5, f64::NAN, f64::INFINITY] {
        reject_record_value(&base, "kq0", 1, 4 * maxdim + 8, value);
    }
    reject_record_value(&base, "g-used-zero", 0, 1, 0.0);
    reject_record_value(&base, "g-used-zero-2", 0, 2, 0.0);
    let mut unused_g_zero = base.bytes.clone();
    wf64(&mut unused_g_zero, record_slot(0, stride, 3), 0.0);
    reseal(&mut unused_g_zero);
    Container::parse(&unused_g_zero, Verify::Payload).expect("zero G beyond KQMAX1-2 is allowed");

    // Non-finite record fields.
    for (slot, label) in [
        (0_usize, "tl-nan"),
        (1, "g-nan"),
        (maxdim + 1, "refpos-inf"),
        (maxdim + 2, "refvel-nan"),
        (maxdim + 7, "dt-inf"),
    ] {
        let value = if label.contains("nan") {
            f64::NAN
        } else {
            f64::INFINITY
        };
        reject_record_value(&base, label, 0, slot, value);
    }

    // Epoch ordering, finiteness and section-window bounds.
    let tags_off = r64(&base.bytes, BANK_BASE + 112) as usize;
    let tag_offset = |index: usize| BANK_BASE + tags_off + index * 8;
    rejected_after(
        &base.bytes,
        "duplicate-epoch",
        |bytes| {
            let first = f64::from_le_bytes(
                bytes[tag_offset(0)..tag_offset(0) + 8]
                    .try_into()
                    .expect("f64"),
            );
            wf64(bytes, tag_offset(1), first);
        },
        DataError::CorruptSection,
    );
    rejected_after(
        &base.bytes,
        "descending-epoch",
        |bytes| wf64(bytes, tag_offset(2), 500.0),
        DataError::CorruptSection,
    );
    rejected_after(
        &base.bytes,
        "epoch-nan",
        |bytes| wf64(bytes, tag_offset(1), f64::NAN),
        DataError::CorruptSection,
    );
    rejected_after(
        &base.bytes,
        "epoch-inf",
        |bytes| wf64(bytes, tag_offset(1), f64::INFINITY),
        DataError::CorruptSection,
    );
    rejected_after(
        &base.bytes,
        "first-epoch-before-start",
        |bytes| wf64(bytes, tag_offset(0), -1.0),
        DataError::CorruptSection,
    );
    rejected_after(
        &base.bytes,
        "last-epoch-before-end",
        |bytes| {
            let last = f64::from_le_bytes(
                bytes[tag_offset(3)..tag_offset(3) + 8]
                    .try_into()
                    .expect("f64"),
            );
            wf64(bytes, tag_offset(3), last - 1.0);
        },
        DataError::CorruptSection,
    );
    rejected_after(
        &base.bytes,
        "section-start-after-first-epoch",
        |bytes| wf64(bytes, SECTION_BASE + 16, jd_from_et(1_400.0)),
        DataError::CorruptSection,
    );
    rejected_after(
        &base.bytes,
        "section-end-after-last-epoch",
        |bytes| wf64(bytes, SECTION_BASE + 24, jd_from_et(2_000.0)),
        DataError::CorruptSection,
    );

    // Structural offsets, counts and flag checks.
    rejected_after(
        &base.bytes,
        "flags-nonzero",
        |bytes| w32(bytes, BANK_BASE + 16, 1),
        DataError::BadBankFlags { found: 1 },
    );
    rejected_after(
        &base.bytes,
        "component-count",
        |bytes| w16(bytes, BANK_BASE + 92, 5),
        DataError::CorruptSection,
    );
    rejected_after(
        &base.bytes,
        "record-count-zero",
        |bytes| w64(bytes, BANK_BASE + 40, 0),
        DataError::CorruptSection,
    );
    rejected_after(
        &base.bytes,
        "record-count-mismatch",
        |bytes| w64(bytes, BANK_BASE + 40, 5),
        DataError::CorruptSection,
    );
    rejected_after(
        &base.bytes,
        "data-offset-zero",
        |bytes| w64(bytes, BANK_BASE + 48, 0),
        DataError::CorruptSection,
    );
    rejected_after(
        &base.bytes,
        "data-length-mismatch",
        |bytes| w64(bytes, BANK_BASE + 56, (4 * stride + 8) as u64),
        DataError::CorruptSection,
    );
    rejected_after(
        &base.bytes,
        "time-tags-offset-zero",
        |bytes| w64(bytes, BANK_BASE + 112, 0),
        DataError::CorruptSection,
    );
    rejected_after(
        &base.bytes,
        "time-tags-offset-unaligned",
        |bytes| w64(bytes, BANK_BASE + 112, 257),
        DataError::Unaligned,
    );
    rejected_after(
        &base.bytes,
        "time-tags-overlap-data",
        |bytes| w64(bytes, BANK_BASE + 112, 256),
        DataError::CorruptSection,
    );
    rejected_after(
        &base.bytes,
        "descriptor-offset",
        |bytes| w64(bytes, BANK_BASE + 104, 512),
        DataError::CorruptSection,
    );

    // target == center (section and bank header agree, so the explicit
    // target != center invariant is what rejects the bank).
    rejected_after(
        &base.bytes,
        "target-equals-center",
        |bytes| {
            wi32(bytes, SECTION_BASE + 56, 7);
            wi32(bytes, SECTION_BASE + 60, 7);
            wi32(bytes, BANK_BASE + 20, 7);
            wi32(bytes, BANK_BASE + 24, 7);
        },
        DataError::CorruptSection,
    );

    // Truncations and short buffers never panic.
    for cut in [
        0_usize,
        127,
        128,
        BANK_BASE,
        BANK_BASE + 100,
        base.bytes.len() - 1,
    ] {
        let bytes = &base.bytes[..cut.min(base.bytes.len())];
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            Container::parse(bytes, Verify::Payload).map(|_| ())
        }));
        assert!(outcome.is_ok(), "truncation at {cut} panicked");
        assert!(
            outcome.expect("no panic").is_err(),
            "truncation at {cut} accepted"
        );
    }
    let mut short_tags = base.bytes.clone();
    w64(&mut short_tags, BANK_BASE + 40, 4);
    w64(&mut short_tags, BANK_BASE + 56, 4 * stride as u64);
    // Move the time-tag region beyond the bank; the checked region check must
    // reject it without panicking.
    let bank_len = r64(&short_tags, BANK_BASE + 32);
    w64(&mut short_tags, BANK_BASE + 112, bank_len + 64);
    reseal(&mut short_tags);
    assert_eq!(
        parse_error_caught(&short_tags, "tags-outside-bank"),
        DataError::CorruptSection
    );
}

#[test]
#[ignore = "requires OCTANT_CHIRON_SPK pointing to a converted v6 Chiron container"]
fn mda_chiron_v6_env_gated() {
    let path = std::env::var("OCTANT_CHIRON_SPK")
        .expect("set OCTANT_CHIRON_SPK to a v6 Chiron .octant file");
    let bytes = std::fs::read(&path).expect("read Chiron container");
    let container = Container::parse(&bytes, Verify::Payload).expect("parse Chiron v6");
    let mut mda_sections = 0_usize;
    for section in container.sections() {
        if section.bank_kind() == Some(BankKind::Numerical)
            && section.numeric_encoding() == Some(NumericEncoding::Mda)
        {
            let bank = section.numeric_bank().expect("validated MDA bank");
            let layout = bank.mda_layout().expect("MDA layout");
            assert!((15..=25).contains(&layout.maxdim()));
            mda_sections += 1;
        }
    }
    assert!(mda_sections > 0, "no MDA sections in Chiron container");
    let ephemeris = Ephemeris::from_bytes(&bytes).expect("ephemeris");
    let target = Target(20_002_060);
    let center = Center(10);
    let (start_jd, end_jd) = ephemeris
        .coverage(target, center)
        .expect("Chiron<-Sun coverage");
    let mut workspace = Workspace::new();
    for index in 0..17 {
        let fraction = index as f64 / 16.0;
        let jd = start_jd + fraction * (end_jd - start_jd);
        let et = (jd - JD_J2000) * SECONDS_PER_DAY;
        let state = ephemeris
            .state_km_et_with(target, center, et, &mut workspace)
            .expect("Chiron state");
        let position = state.position.to_array();
        let velocity = state.velocity.to_array();
        assert!(
            position
                .iter()
                .chain(velocity.iter())
                .all(|value| value.is_finite()),
            "non-finite Chiron state at et={et}"
        );
        assert!(
            position.iter().any(|value| value.abs() > 0.0),
            "zero Chiron position at et={et}"
        );
    }
}
