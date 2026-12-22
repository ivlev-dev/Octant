//! Synthetic and env-gated tests for DAF/PCK parsing, conversion and
//! verification. No real `.bpc`/`.tf` data is embedded; env-gated tests read
//! paths supplied by the caller and skip silently when unset.

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::pck::check::{verify_container, verify_raw_bytes};
use crate::pck::convert::{convert_raw, parse_manifest};
use crate::pck::daf::{Endian, parse as parse_daf};
use crate::pck::error::{CheckError, PckConvertError};
use crate::pck::tf::{self, TfValue};
use crate::pck::{SECONDS_PER_DAY, evaluate_segment, parse_pck};
use crate::sha256;

// ---------------------------------------------------------------------------
// Test helpers: independent math.
// ---------------------------------------------------------------------------

const GL16_POS: [(f64, f64); 8] = [
    (0.09501250983763744, 0.18945061045506847),
    (0.2816035507792589, 0.1826034150449236),
    (0.45801677765722737, 0.16915651939500256),
    (0.6178762444026438, 0.14959598881657682),
    (0.755404408355003, 0.12462897125553395),
    (0.8656312023878318, 0.0951585116824929),
    (0.9445750230732326, 0.062253523938647776),
    (0.9894009349916499, 0.027152459411754058),
];

/// 16-point Gauss-Legendre integral (exact for polynomials up to degree 31).
fn gauss_integral<F: Fn(f64) -> f64>(f: F, a: f64, b: f64) -> f64 {
    let mid = (a + b) / 2.0;
    let half = (b - a) / 2.0;
    let mut sum = 0.0_f64;
    for (node, weight) in GL16_POS {
        sum += weight * (f(mid + half * node) + f(mid - half * node));
    }
    half * sum
}

/// Independent Chebyshev series evaluation (simple three-term recurrence).
fn eval_cheb_ref(coeffs: &[f64], u: f64) -> f64 {
    let Some(&c0) = coeffs.first() else {
        return 0.0;
    };
    if coeffs.len() == 1 {
        return c0;
    }
    let mut t_prev = 1.0_f64;
    let mut t_curr = u;
    let mut sum = c0 + coeffs[1] * t_curr;
    for &coefficient in coeffs.iter().skip(2) {
        let t_next = 2.0 * u * t_curr - t_prev;
        sum += coefficient * t_next;
        t_prev = t_curr;
        t_curr = t_next;
    }
    sum
}

/// Independent Chebyshev value and derivative w.r.t. `u`.
fn eval_cheb_ref_dual(coeffs: &[f64], u: f64) -> (f64, f64) {
    let Some(&c0) = coeffs.first() else {
        return (0.0, 0.0);
    };
    let mut t_prev = 1.0_f64;
    let mut t_curr = u;
    let mut dt_prev = 0.0_f64;
    let mut dt_curr = 1.0_f64;
    let mut value = c0;
    let mut derivative = 0.0_f64;
    if let Some(&c1) = coeffs.get(1) {
        value += c1 * t_curr;
        derivative += c1 * dt_curr;
    }
    for &coefficient in coeffs.iter().skip(2) {
        let t_next = 2.0 * u * t_curr - t_prev;
        let dt_next = 2.0 * t_curr + 2.0 * u * dt_curr - dt_prev;
        value += coefficient * t_next;
        derivative += coefficient * dt_next;
        t_prev = t_curr;
        t_curr = t_next;
        dt_prev = dt_curr;
        dt_curr = dt_next;
    }
    (value, derivative)
}

fn eval_rate_poly_ref(coeffs: &[f64], u: f64) -> f64 {
    eval_cheb_ref(coeffs, u)
}

fn type20_mid_values_continuous(
    ascale: f64,
    tscale: f64,
    interval_days: f64,
    rates: &[[Vec<f64>; 3]],
    start_angles: [f64; 3],
) -> Vec<[f64; 3]> {
    let radius_sec = interval_days * SECONDS_PER_DAY / 2.0;
    let scale = ascale * radius_sec / tscale;
    let mut desired_start = start_angles;
    let mut mid_values = Vec::with_capacity(rates.len());
    for record in rates {
        let mut mid = [0.0_f64; 3];
        let mut end = [0.0_f64; 3];
        for angle in 0..3 {
            let rate = &record[angle];
            let b_minus_one = -gauss_integral(|v| eval_rate_poly_ref(rate, v), -1.0, 0.0);
            let b_plus_one = gauss_integral(|v| eval_rate_poly_ref(rate, v), 0.0, 1.0);
            mid[angle] = (desired_start[angle] - scale * b_minus_one) / ascale;
            end[angle] = ascale * mid[angle] + scale * b_plus_one;
        }
        mid_values.push(mid);
        desired_start = end;
    }
    mid_values
}

// ---------------------------------------------------------------------------
// Test helpers: synthetic DAF/PCK builders.
// ---------------------------------------------------------------------------

fn write_i32_t(bytes: &mut [u8], offset: usize, value: i32, endian: Endian) {
    let raw = match endian {
        Endian::Little => value.to_le_bytes(),
        Endian::Big => value.to_be_bytes(),
    };
    bytes[offset..offset + 4].copy_from_slice(&raw);
}

fn write_f64_t(bytes: &mut [u8], offset: usize, value: f64, endian: Endian) {
    let raw = match endian {
        Endian::Little => value.to_le_bytes(),
        Endian::Big => value.to_be_bytes(),
    };
    bytes[offset..offset + 8].copy_from_slice(&raw);
}

fn read_i32_t(bytes: &[u8], offset: usize, endian: Endian) -> i32 {
    let slice = &bytes[offset..offset + 4];
    let raw: [u8; 4] = slice.try_into().expect("i32 slice");
    match endian {
        Endian::Little => i32::from_le_bytes(raw),
        Endian::Big => i32::from_be_bytes(raw),
    }
}

fn read_f64_t(bytes: &[u8], offset: usize, endian: Endian) -> f64 {
    let slice = &bytes[offset..offset + 8];
    let raw: [u8; 8] = slice.try_into().expect("f64 slice");
    match endian {
        Endian::Little => f64::from_le_bytes(raw),
        Endian::Big => f64::from_be_bytes(raw),
    }
}

fn read_u64_t(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("u64"))
}

fn align_up_t(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

fn push_f64(out: &mut Vec<u8>, value: f64, endian: Endian) {
    let raw = match endian {
        Endian::Little => value.to_le_bytes(),
        Endian::Big => value.to_be_bytes(),
    };
    out.extend_from_slice(&raw);
}

#[derive(Clone)]
struct TestSegment {
    class_id: i32,
    base_frame_id: i32,
    pck_type: i32,
    name: String,
    start_et: f64,
    end_et: f64,
    data: Vec<u8>,
}

fn build_daf(segments: &[TestSegment], endian: Endian, comments: Option<&str>) -> Vec<u8> {
    let fward: i32 = if comments.is_some() { 3 } else { 2 };
    let data_start_byte = (fward as usize + 1) * 1024;
    let mut cursor = data_start_byte;
    let mut placements = Vec::new();
    for segment in segments {
        cursor = align_up_t(cursor, 8);
        let start_word = cursor / 8 + 1;
        let end_word = (cursor + segment.data.len()) / 8;
        placements.push((cursor, start_word, end_word));
        cursor += segment.data.len();
    }
    let total_len = align_up_t(cursor.max(data_start_byte), 1024);
    let mut bytes = vec![0_u8; total_len];
    bytes[0..8].copy_from_slice(b"DAF/PCK ");
    write_i32_t(&mut bytes, 8, 2, endian);
    write_i32_t(&mut bytes, 12, 5, endian);
    let locifn = b"test.bpc";
    bytes[16..16 + locifn.len()].copy_from_slice(locifn);
    write_i32_t(&mut bytes, 76, fward, endian);
    write_i32_t(&mut bytes, 80, fward, endian);
    let free_word = i32::try_from(cursor / 8 + 1).expect("free word");
    write_i32_t(&mut bytes, 84, free_word, endian);
    let locfmt = match endian {
        Endian::Little => b"LTL-IEEE",
        Endian::Big => b"BIG-IEEE",
    };
    bytes[88..96].copy_from_slice(locfmt);
    if let Some(comment) = comments {
        let record_start = 1024;
        bytes[record_start..record_start + 1024].fill(b' ');
        let text = comment.as_bytes();
        let len = text.len().min(1024);
        bytes[record_start..record_start + len].copy_from_slice(&text[..len]);
    }
    let summary_base = (fward as usize - 1) * 1024;
    write_f64_t(&mut bytes, summary_base, 0.0, endian);
    write_f64_t(&mut bytes, summary_base + 8, 0.0, endian);
    write_f64_t(&mut bytes, summary_base + 16, segments.len() as f64, endian);
    let name_base = fward as usize * 1024;
    for (index, (segment, (offset, start_word, end_word))) in
        segments.iter().zip(placements.iter()).enumerate()
    {
        let entry = summary_base + 24 + index * 40;
        write_f64_t(&mut bytes, entry, segment.start_et, endian);
        write_f64_t(&mut bytes, entry + 8, segment.end_et, endian);
        write_i32_t(&mut bytes, entry + 16, segment.class_id, endian);
        write_i32_t(&mut bytes, entry + 20, segment.base_frame_id, endian);
        write_i32_t(&mut bytes, entry + 24, segment.pck_type, endian);
        write_i32_t(&mut bytes, entry + 28, *start_word as i32, endian);
        write_i32_t(&mut bytes, entry + 32, *end_word as i32, endian);
        bytes[entry + 36..entry + 40].fill(b' ');
        bytes[*offset..*offset + segment.data.len()].copy_from_slice(&segment.data);
        let name_field = name_base + index * 40;
        bytes[name_field..name_field + 40].fill(b' ');
        let name_bytes = segment.name.as_bytes();
        let len = name_bytes.len().min(40);
        bytes[name_field..name_field + len].copy_from_slice(&name_bytes[..len]);
    }
    bytes
}

fn build_type2_data(
    init: f64,
    interval: f64,
    records: &[[Vec<f64>; 3]],
    endian: Endian,
) -> (Vec<u8>, f64, f64, u16, u16) {
    let degree = records[0][0].len() - 1;
    let rsize = 2 + 3 * (degree + 1);
    let count = records.len();
    let mut data = Vec::with_capacity((count * rsize + 4) * 8);
    for (index, record) in records.iter().enumerate() {
        push_f64(&mut data, init + (index as f64 + 0.5) * interval, endian);
        push_f64(&mut data, interval / 2.0, endian);
        for component in record {
            for &coefficient in component {
                push_f64(&mut data, coefficient, endian);
            }
        }
    }
    push_f64(&mut data, init, endian);
    push_f64(&mut data, interval, endian);
    push_f64(&mut data, rsize as f64, endian);
    push_f64(&mut data, count as f64, endian);
    (data, init, init + interval * count as f64, degree as u16, 2)
}

fn type2_segment(
    class_id: i32,
    start_et: f64,
    interval: f64,
    records: &[[Vec<f64>; 3]],
    endian: Endian,
) -> TestSegment {
    let (data, start, end, _, _) = build_type2_data(start_et, interval, records, endian);
    TestSegment {
        class_id,
        base_frame_id: 1,
        pck_type: 2,
        name: "type2".to_string(),
        start_et: start,
        end_et: end,
        data,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_type20_data(
    ascale: f64,
    tscale: f64,
    init_jd: f64,
    init_fr: f64,
    interval_days: f64,
    rates: &[[Vec<f64>; 3]],
    mid_values: &[[f64; 3]],
    endian: Endian,
) -> (Vec<u8>, f64, f64, u16, u16) {
    let degree = rates[0][0].len() - 1;
    let rsize = 3 * (degree + 2);
    let count = rates.len();
    let mut data = Vec::with_capacity((count * rsize + 7) * 8);
    for (record, mids) in rates.iter().zip(mid_values.iter()) {
        for angle in 0..3 {
            for &coefficient in &record[angle] {
                push_f64(&mut data, coefficient, endian);
            }
            push_f64(&mut data, mids[angle], endian);
        }
    }
    push_f64(&mut data, ascale, endian);
    push_f64(&mut data, tscale, endian);
    push_f64(&mut data, init_jd, endian);
    push_f64(&mut data, init_fr, endian);
    push_f64(&mut data, interval_days, endian);
    push_f64(&mut data, rsize as f64, endian);
    push_f64(&mut data, count as f64, endian);
    let et_start = ((init_jd - 2_451_545.0) + init_fr) * SECONDS_PER_DAY;
    let interval_et = interval_days * SECONDS_PER_DAY;
    (
        data,
        et_start,
        et_start + interval_et * count as f64,
        degree as u16,
        20,
    )
}

#[allow(clippy::too_many_arguments)]
fn type20_segment(
    class_id: i32,
    ascale: f64,
    tscale: f64,
    init_jd: f64,
    init_fr: f64,
    interval_days: f64,
    rates: &[[Vec<f64>; 3]],
    mid_values: &[[f64; 3]],
    endian: Endian,
) -> TestSegment {
    let (data, start, end, _, _) = build_type20_data(
        ascale,
        tscale,
        init_jd,
        init_fr,
        interval_days,
        rates,
        mid_values,
        endian,
    );
    TestSegment {
        class_id,
        base_frame_id: 1,
        pck_type: 20,
        name: "type20".to_string(),
        start_et: start,
        end_et: end,
        data,
    }
}

fn summary_entry_offset(bytes: &[u8], endian: Endian, index: usize) -> usize {
    let fward = read_i32_t(bytes, 76, endian);
    (fward as usize - 1) * 1024 + 24 + index * 40
}

fn segment_data_range(bytes: &[u8], endian: Endian, index: usize) -> (usize, usize, u64) {
    let entry = summary_entry_offset(bytes, endian, index);
    let start_word = read_i32_t(bytes, entry + 28, endian) as u64;
    let end_word = read_i32_t(bytes, entry + 32, endian) as u64;
    let start = ((start_word - 1) * 8) as usize;
    let end = (end_word * 8) as usize;
    (start, end, end_word - start_word + 1)
}

fn simple_tf(frames: &[(i32, &str, i32)]) -> String {
    let mut out = String::from("KPL/FK\n\\begindata\n");
    for (id, name, center) in frames {
        out.push_str(&format!("FRAME_{name} = {id}\n"));
        out.push_str(&format!("FRAME_{id}_NAME = '{name}'\n"));
        out.push_str(&format!("FRAME_{id}_CLASS = 2\n"));
        out.push_str(&format!("FRAME_{id}_CLASS_ID = {id}\n"));
        out.push_str(&format!("FRAME_{id}_CENTER = {center}\n"));
    }
    out.push_str("\\begintext\n");
    out
}

fn convert_ok(
    raw: &[u8],
    tf_bytes: Option<&[u8]>,
    manifest: Option<&[u8]>,
    body: Option<i32>,
) -> crate::pck::convert::ConvertOutcome {
    convert_raw(raw, "test.bpc", tf_bytes, None, manifest, body).expect("convert")
}

fn assert_orthonormal(matrix: [[f64; 3]; 3]) {
    for row in 0..3 {
        for column in 0..3 {
            let mut dot = 0.0_f64;
            for k in 0..3 {
                dot += matrix[row][k] * matrix[column][k];
            }
            let expected = if row == column { 1.0 } else { 0.0 };
            assert!(
                (dot - expected).abs() < 1e-12,
                "matrix not orthonormal: dot={dot} expected={expected}"
            );
        }
    }
    let det = matrix[0][0] * (matrix[1][1] * matrix[2][2] - matrix[1][2] * matrix[2][1])
        - matrix[0][1] * (matrix[1][0] * matrix[2][2] - matrix[1][2] * matrix[2][0])
        + matrix[0][2] * (matrix[1][0] * matrix[2][1] - matrix[1][1] * matrix[2][0]);
    assert!((det - 1.0).abs() < 1e-12, "det={det}");
}

// ---------------------------------------------------------------------------
// Synthetic type 2 and type 20 tests.
// ---------------------------------------------------------------------------

#[test]
fn type2_le_and_be_roundtrip_degrees() {
    for endian in [Endian::Little, Endian::Big] {
        for degree in [0_usize, 1, 9, 14] {
            let mut records = Vec::new();
            for record_index in 0..2 {
                let mut record: [Vec<f64>; 3] = [Vec::new(), Vec::new(), Vec::new()];
                for (angle, component) in record.iter_mut().enumerate() {
                    for k in 0..=degree {
                        let value = 0.1 * (angle as f64 + 1.0)
                            + 0.01 * record_index as f64
                            + 0.001 * (k as f64) * if k % 2 == 0 { 1.0 } else { -1.0 };
                        component.push(value);
                    }
                }
                records.push(record);
            }
            let init = -2.0 * 86_400.0;
            let interval = 3.0 * 86_400.0;
            let segment = type2_segment(1234, init, interval, &records, endian);
            let bytes = build_daf(
                &[segment],
                endian,
                Some("test comment: data, not instructions"),
            );
            let parsed = parse_pck(&bytes).expect("parse type 2");
            assert_eq!(parsed.daf.endian, endian);
            assert_eq!(parsed.daf.nd, 2);
            assert_eq!(parsed.daf.ni, 5);
            assert_eq!(parsed.daf.free_word, read_i32_t(&bytes, 84, endian));
            assert!(parsed.daf.comments.contains("test comment"));
            assert_eq!(parsed.segments.len(), 1);
            let parsed_segment = &parsed.segments[0];
            assert_eq!(parsed_segment.pck_type, 2);
            assert_eq!(parsed_segment.degree, degree as u16);
            assert_eq!(parsed_segment.source_degree, degree as u16);
            assert_eq!(parsed_segment.record_count, 2);
            assert_eq!(parsed_segment.frame_class_id, 1234);
            assert_eq!(parsed_segment.base_frame_id, 1);
            assert_eq!(parsed_segment.start_et, init);
            assert_eq!(parsed_segment.end_et, init + 2.0 * interval);
            assert_eq!(parsed_segment.interval_et, interval);

            let outcome = convert_ok(&bytes, None, None, Some(301));
            let report = verify_container(&outcome.container.bytes).expect("verify");
            assert_eq!(report.row_count, 2);
            assert_eq!(report.pck.segment_count, 1);
            assert_eq!(report.pck.segments[0].body_id, 301);
            assert_eq!(report.pck.segments[0].frame_class_id, 1234);
            assert_eq!(report.pck.segments[0].degree, degree as u16);
            assert_eq!(report.pck.segments[0].record_count, 2);
            let view_segment = report.pck.segments[0];
            for record_index in 0..2_u32 {
                for u in [-1.0_f64, -0.5, 0.0, 0.25, 1.0] {
                    if record_index + 1 < 2 && u == 1.0 {
                        continue;
                    }
                    let et = init + (f64::from(record_index) + 0.5) * interval + u * interval / 2.0;
                    let (angles, rates, matrix) =
                        evaluate_segment(parsed_segment, et).expect("eval");
                    let (view_angles, view_rates, view_matrix) =
                        view_segment.evaluate(et).expect("eval view");
                    for angle in 0..3 {
                        let coeffs = &records[record_index as usize][angle];
                        let (expected, derivative) = eval_cheb_ref_dual(coeffs, u);
                        assert!((angles[angle] - expected).abs() < 1e-12);
                        assert!((view_angles[angle] - expected).abs() < 1e-12);
                        let expected_rate = derivative * (2.0 / interval) * SECONDS_PER_DAY;
                        assert!((rates[angle] - expected_rate).abs() < 1e-12);
                        assert!((view_rates[angle] - expected_rate).abs() < 1e-12);
                    }
                    assert_orthonormal(matrix);
                    assert_orthonormal(view_matrix);
                }
            }
            // Metadata is valid JSON and declares the canonical identifiers.
            let metadata_text = outcome.metadata.clone();
            assert!(metadata_text.contains("\"bank_kind\":4"));
            assert!(metadata_text.contains("\"aux_kind\":3"));
            assert!(metadata_text.contains("\"aux_schema\":1"));
            assert!(metadata_text.contains("\"body_id\":301"));
            assert!(crate::catalog::json::parse(metadata_text.as_bytes()).is_ok());
        }
    }
}

#[test]
fn type2_multiple_segments_stitch_and_gap() {
    let coeffs_a = [[vec![0.1, 0.2], vec![0.3, -0.1], vec![0.5, 0.05]]];
    let coeffs_b = [[vec![0.2, -0.1], vec![0.35, 0.02], vec![0.55, 0.03]]];
    let interval = 86_400.0;
    let seg_a = type2_segment(2000, -86_400.0, interval, &coeffs_a, Endian::Little);
    let mut seg_b = type2_segment(2000, 0.0, interval, &coeffs_b, Endian::Little);
    seg_b.name = "second".to_string();
    let bytes = build_daf(&[seg_a.clone(), seg_b], Endian::Little, None);
    let parsed = parse_pck(&bytes).expect("stitch parse");
    assert_eq!(parsed.segments.len(), 2);
    let outcome = convert_ok(&bytes, None, None, Some(301));
    let report = verify_container(&outcome.container.bytes).expect("verify stitch");
    assert_eq!(report.pck.segment_count, 2);
    assert_eq!(
        report.pck.segments[0].end_et,
        report.pck.segments[1].start_et
    );
    assert_eq!(report.pck.coverage_et, (-86_400.0, 86_400.0));
    assert_eq!(report.pck.segments[0].records_off % 64, 0);

    // Gap between segments is allowed (not covered), descriptors stay ordered.
    let seg_c = type2_segment(2000, 2.0 * interval, interval, &coeffs_b, Endian::Little);
    let bytes_gap = build_daf(&[seg_a.clone(), seg_c], Endian::Little, None);
    let parsed_gap = parse_pck(&bytes_gap).expect("gap parse");
    assert_eq!(parsed_gap.segments.len(), 2);
    let gap_outcome = convert_ok(&bytes_gap, None, None, Some(301));
    let gap_report = verify_container(&gap_outcome.container.bytes).expect("verify gap");
    assert!(gap_report.pck.segments[0].end_et < gap_report.pck.segments[1].start_et);
    assert_eq!(gap_report.pck.segments[1].records_off % 64, 0);
}

#[test]
fn type2_overlap_rejected_and_different_classes_allowed() {
    let coeffs = [[vec![0.1], vec![0.2], vec![0.3]]];
    let interval = 86_400.0;
    let first = type2_segment(2000, 0.0, interval, &coeffs, Endian::Little);
    // 0..interval and 0.5*interval..1.5*interval overlap in time.
    let second = type2_segment(2000, 0.5 * interval, interval, &coeffs, Endian::Little);
    let bytes = build_daf(&[first.clone(), second], Endian::Little, None);
    let error = parse_pck(&bytes).expect_err("overlap");
    assert!(
        matches!(
            error,
            PckConvertError::OverlappingPckSegments {
                frame_class_id: 2000
            }
        ),
        "unexpected error: {error:?}"
    );

    // Different frame classes may overlap in time.
    let other_class = type2_segment(2001, 0.5 * interval, interval, &coeffs, Endian::Little);
    let bytes_ok = build_daf(&[first, other_class], Endian::Little, None);
    let outcome = convert_ok(&bytes_ok, None, None, Some(301));
    let report = verify_container(&outcome.container.bytes).expect("verify two classes");
    assert_eq!(report.pck.segment_count, 2);
    assert!(report.pck.segments[0].frame_class_id < report.pck.segments[1].frame_class_id);

    // Unsorted summaries are sorted by the converter.
    let later = type2_segment(3000, 2.0 * interval, interval, &coeffs, Endian::Little);
    let earlier = type2_segment(3000, 0.0, interval, &coeffs, Endian::Little);
    let bytes_unsorted = build_daf(&[later, earlier], Endian::Little, None);
    let parsed = parse_pck(&bytes_unsorted).expect("unsorted parse");
    assert!(parsed.segments[0].start_et > parsed.segments[1].start_et);
    let outcome = convert_ok(&bytes_unsorted, None, None, Some(301));
    let report = verify_container(&outcome.container.bytes).expect("verify sorted");
    assert!(report.pck.segments[0].start_et < report.pck.segments[1].start_et);
}

#[test]
fn type20_le_and_be_degrees_scales_and_roundtrip() {
    let variants = [
        (1.0_f64, 86_400.0_f64, 5.0_f64),
        (std::f64::consts::PI / 180.0, 3600.0, 2.0),
        (0.5, 60.0, 1.0),
    ];
    for endian in [Endian::Little, Endian::Big] {
        for (variant_index, &(ascale, tscale, interval_days)) in variants.iter().enumerate() {
            for degree in [0_usize, 1, 9, 14] {
                let mut rates = Vec::new();
                for record_index in 0..3 {
                    let mut record: [Vec<f64>; 3] = [Vec::new(), Vec::new(), Vec::new()];
                    for (angle, component) in record.iter_mut().enumerate() {
                        for k in 0..=degree {
                            let amplitude = if k == 0 { 0.2 } else { 0.0001 / (k as f64) };
                            let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
                            component.push(
                                amplitude
                                    * sign
                                    * (1.0 + 0.1 * angle as f64 + 0.01 * record_index as f64),
                            );
                        }
                    }
                    rates.push(record);
                }
                let init_jd = 2_451_545.0 + variant_index as f64 * 1000.0;
                let init_fr = 0.5;
                let start_angles = [0.3, 0.4, 0.5];
                let mid_values = type20_mid_values_continuous(
                    ascale,
                    tscale,
                    interval_days,
                    &rates,
                    start_angles,
                );
                let segment = type20_segment(
                    4000 + variant_index as i32,
                    ascale,
                    tscale,
                    init_jd,
                    init_fr,
                    interval_days,
                    &rates,
                    &mid_values,
                    endian,
                );
                let bytes = build_daf(std::slice::from_ref(&segment), endian, None);
                let parsed = parse_pck(&bytes).expect("parse type 20");
                assert_eq!(parsed.daf.endian, endian);
                assert_eq!(parsed.segments.len(), 1);
                let parsed_segment = &parsed.segments[0];
                assert_eq!(parsed_segment.pck_type, 20);
                assert_eq!(parsed_segment.source_degree, degree as u16);
                assert_eq!(parsed_segment.degree, degree as u16 + 1);
                assert_eq!(parsed_segment.record_count, 3);
                assert_eq!(parsed_segment.interval_et, interval_days * SECONDS_PER_DAY);
                let outcome = convert_ok(&bytes, None, None, Some(301));
                let report = verify_container(&outcome.container.bytes).expect("verify type20");
                let view = report.pck.segments[0];
                let interval = interval_days * SECONDS_PER_DAY;
                let radius_sec = interval / 2.0;
                let scale = ascale * radius_sec / tscale;
                let et_start = parsed_segment.start_et;
                for record_index in 0..3_usize {
                    for u in [-1.0_f64, -0.25, 0.0, 0.4, 1.0] {
                        if record_index + 1 < 3 && u == 1.0 {
                            continue;
                        }
                        let et = et_start + (record_index as f64 + 0.5) * interval + u * radius_sec;
                        let (angles, rates_per_day, matrix) =
                            evaluate_segment(parsed_segment, et).expect("eval");
                        let (view_angles, view_rates, view_matrix) =
                            view.evaluate(et).expect("eval view");
                        for angle in 0..3 {
                            let rate_coeffs = &rates[record_index][angle];
                            let integral =
                                gauss_integral(|v| eval_rate_poly_ref(rate_coeffs, v), 0.0, u);
                            let expected_angle =
                                ascale * mid_values[record_index][angle] + scale * integral;
                            let expected_rate = (ascale / tscale)
                                * eval_rate_poly_ref(rate_coeffs, u)
                                * SECONDS_PER_DAY;
                            let angle_tol = 1e-10 * expected_angle.abs().max(1.0);
                            let rate_tol = 1e-9 * expected_rate.abs().max(1.0);
                            assert!(
                                (angles[angle] - expected_angle).abs() <= angle_tol,
                                "angle mismatch: {} vs {}",
                                angles[angle],
                                expected_angle
                            );
                            assert!((view_angles[angle] - expected_angle).abs() <= angle_tol);
                            assert!((rates_per_day[angle] - expected_rate).abs() <= rate_tol);
                            assert!((view_rates[angle] - expected_rate).abs() <= rate_tol);
                        }
                        assert_orthonormal(matrix);
                        assert_orthonormal(view_matrix);
                    }
                }
                // Record boundary values are continuous in the canonical series.
                for boundary in 1..3_usize {
                    let et_boundary = et_start + boundary as f64 * interval;
                    let (before, _, _) =
                        evaluate_segment(parsed_segment, et_boundary - 1e-9).expect("before");
                    let (after, _, _) =
                        evaluate_segment(parsed_segment, et_boundary + 1e-9).expect("after");
                    for angle in 0..3 {
                        assert!(
                            (after[angle] - before[angle]).abs() < 1e-6,
                            "discontinuity at boundary {boundary} angle {angle}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn type20_discontinuity_fails_self_check() {
    let rates = vec![
        [vec![0.0], vec![0.0], vec![0.0]],
        [vec![0.0], vec![0.0], vec![0.0]],
    ];
    let mids = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]];
    let segment = type20_segment(
        5000,
        1.0,
        86_400.0,
        2_451_545.0,
        0.0,
        1.0,
        &rates,
        &mids,
        Endian::Little,
    );
    let bytes = build_daf(&[segment], Endian::Little, None);
    let error =
        convert_raw(&bytes, "test.bpc", None, None, None, Some(301)).expect_err("discontinuity");
    assert!(
        matches!(
            error,
            PckConvertError::ConversionSelfCheck {
                check: "record boundary continuity",
                ..
            }
        ),
        "unexpected error: {error:?}"
    );
}

#[test]
fn type20_multiple_segments_stitch_and_gap() {
    let ascale = 1.0;
    let tscale = 86_400.0;
    let interval_days = 1.0;
    let rates = vec![
        [
            vec![0.5, 0.1, -0.02],
            vec![0.4, -0.1, 0.03],
            vec![0.3, 0.05, 0.01],
        ],
        [
            vec![0.5, 0.05, -0.01],
            vec![0.4, -0.05, 0.02],
            vec![0.3, 0.02, -0.01],
        ],
    ];
    let mids = type20_mid_values_continuous(ascale, tscale, interval_days, &rates, [0.2, 0.3, 0.4]);
    let first = type20_segment(
        6000,
        ascale,
        tscale,
        2_451_545.0,
        0.0,
        interval_days,
        &rates,
        &mids,
        Endian::Little,
    );
    // Stitch: second segment starts exactly at the first segment end with
    // continuous angles (computed independently via Gauss integration).
    let second_start_jd = 2_451_545.0 + 2.0 * interval_days;
    let scale = ascale * (interval_days * SECONDS_PER_DAY / 2.0) / tscale;
    let mut end_angles = [0.0_f64; 3];
    for angle in 0..3 {
        let b_plus_one = gauss_integral(
            |v| eval_rate_poly_ref(&rates[rates.len() - 1][angle], v),
            0.0,
            1.0,
        );
        end_angles[angle] = ascale * mids[mids.len() - 1][angle] + scale * b_plus_one;
    }
    let mids_second =
        type20_mid_values_continuous(ascale, tscale, interval_days, &rates, end_angles);
    let second = type20_segment(
        6000,
        ascale,
        tscale,
        second_start_jd,
        0.0,
        interval_days,
        &rates,
        &mids_second,
        Endian::Little,
    );
    let stitch_bytes = build_daf(&[first.clone(), second.clone()], Endian::Little, None);
    let parsed = parse_pck(&stitch_bytes).expect("type20 stitch parse");
    assert_eq!(parsed.segments.len(), 2);
    assert_eq!(parsed.segments[0].end_et, parsed.segments[1].start_et);
    let outcome = convert_ok(&stitch_bytes, None, None, Some(301));
    let report = verify_container(&outcome.container.bytes).expect("verify stitch");
    assert_eq!(report.pck.segment_count, 2);
    assert_eq!(
        report.pck.segments[0].end_et,
        report.pck.segments[1].start_et
    );
    assert_eq!(report.pck.segments[0].records_off, report.pck.records_off);
    assert_eq!(report.pck.segments[1].records_off % 64, 0);
    // Evaluate both sides of the stitch.
    let left = report.pck.segments[0]
        .evaluate(report.pck.segments[0].end_et - 1e-6)
        .expect("left");
    let right = report.pck.segments[1]
        .evaluate(report.pck.segments[1].start_et + 1e-6)
        .expect("right");
    for angle in 0..3 {
        assert!((left.0[angle] - right.0[angle]).abs() < 1e-4);
    }

    // Gap between two segments is allowed.
    let gap_start_jd = 2_451_545.0 + 3.0 * interval_days;
    let third = type20_segment(
        6000,
        ascale,
        tscale,
        gap_start_jd,
        0.0,
        interval_days,
        &rates,
        &mids,
        Endian::Little,
    );
    let gap_bytes = build_daf(&[first, third], Endian::Little, None);
    let parsed_gap = parse_pck(&gap_bytes).expect("type20 gap parse");
    assert!(parsed_gap.segments[0].end_et < parsed_gap.segments[1].start_et);
    let gap_outcome = convert_ok(&gap_bytes, None, None, Some(301));
    let gap_report = verify_container(&gap_outcome.container.bytes).expect("verify gap");
    assert!(gap_report.pck.segments[0].end_et < gap_report.pck.segments[1].start_et);
}

// ---------------------------------------------------------------------------
// DAF/PCK error cases.
// ---------------------------------------------------------------------------

#[test]
fn daf_header_and_summary_errors() {
    assert!(matches!(
        parse_daf(&vec![0_u8; 1024]),
        Err(PckConvertError::BadMagic)
    ));
    let tiny = vec![0_u8; 8];
    assert!(matches!(
        parse_daf(&tiny),
        Err(PckConvertError::InvalidFileLength { .. })
    ));

    let base_coeffs = [[vec![0.1], vec![0.2], vec![0.3]]];
    let base_segment = type2_segment(1000, 0.0, 86_400.0, &base_coeffs, Endian::Little);
    let base = build_daf(std::slice::from_ref(&base_segment), Endian::Little, None);
    let mut bad_len = base.clone();
    bad_len.push(0);
    assert!(matches!(
        parse_daf(&bad_len),
        Err(PckConvertError::InvalidFileLength { .. })
    ));

    let mut bad_ndni = base.clone();
    write_i32_t(&mut bad_ndni, 12, 6, Endian::Little);
    assert!(matches!(
        parse_daf(&bad_ndni),
        Err(PckConvertError::UnsupportedSummaryFormat { .. })
    ));

    let mut bad_locfmt = base.clone();
    bad_locfmt[88..96].copy_from_slice(b"BIG-IEEE");
    assert!(matches!(
        parse_daf(&bad_locfmt),
        Err(PckConvertError::BadEndianness)
    ));

    let mut cycle = base.clone();
    let fward = read_i32_t(&cycle, 76, Endian::Little);
    write_f64_t(
        &mut cycle,
        (fward as usize - 1) * 1024,
        f64::from(fward),
        Endian::Little,
    );
    assert!(matches!(
        parse_daf(&cycle),
        Err(PckConvertError::SummaryCycle)
    ));

    let mut bad_fward = base.clone();
    write_i32_t(&mut bad_fward, 76, 999, Endian::Little);
    assert!(matches!(
        parse_daf(&bad_fward),
        Err(PckConvertError::SummaryOutOfRange { .. })
    ));

    let mut bad_free = base.clone();
    write_i32_t(&mut bad_free, 84, 0, Endian::Little);
    assert!(matches!(
        parse_daf(&bad_free),
        Err(PckConvertError::BadSummary { .. })
    ));

    // Two summaries overlapping in word address space.
    let second = type2_segment(1001, 0.0, 86_400.0, &base_coeffs, Endian::Little);
    let mut overlap = build_daf(&[base_segment.clone(), second], Endian::Little, None);
    let first_entry = summary_entry_offset(&overlap, Endian::Little, 0);
    let second_entry = summary_entry_offset(&overlap, Endian::Little, 1);
    let start_word = read_i32_t(&overlap, first_entry + 28, Endian::Little);
    let end_word = read_i32_t(&overlap, first_entry + 32, Endian::Little);
    write_i32_t(&mut overlap, second_entry + 28, start_word, Endian::Little);
    write_i32_t(&mut overlap, second_entry + 32, end_word, Endian::Little);
    assert!(matches!(
        parse_daf(&overlap),
        Err(PckConvertError::SegmentWordOverlap { .. })
    ));

    // Segment overlapping the DAF header record.
    let mut header_overlap = base.clone();
    let entry = summary_entry_offset(&header_overlap, Endian::Little, 0);
    write_i32_t(&mut header_overlap, entry + 28, 1, Endian::Little);
    write_i32_t(&mut header_overlap, entry + 32, 5, Endian::Little);
    assert!(matches!(
        parse_daf(&header_overlap),
        Err(PckConvertError::BadSummary { .. })
    ));
}

#[test]
fn type2_invalid_cases_are_typed() {
    let coeffs = [[vec![0.1, 0.2], vec![0.2, 0.1], vec![0.3, -0.1]]];
    let segment = type2_segment(2000, 0.0, 86_400.0, &coeffs, Endian::Little);
    let base = build_daf(&[segment], Endian::Little, None);
    let (start_byte, _end_byte, words) = segment_data_range(&base, Endian::Little, 0);
    let trailer = start_byte + ((words - 4) * 8) as usize;
    let entry = summary_entry_offset(&base, Endian::Little, 0);

    let check = |bytes: Vec<u8>, expected: fn(&PckConvertError) -> bool| {
        let error = parse_pck(&bytes)
            .err()
            .unwrap_or_else(|| panic!("expected error, bytes={}", bytes.len()));
        assert!(expected(&error), "unexpected error: {error:?}");
    };

    // pck_type 3 and 99.
    let mut bad = base.clone();
    write_i32_t(&mut bad, entry + 24, 3, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::UnsupportedPckType { found: 3 })
    });
    let mut bad = base.clone();
    write_i32_t(&mut bad, entry + 24, 99, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::UnsupportedPckType { found: 99 })
    });

    // Unsupported base frame.
    let mut bad = base.clone();
    write_i32_t(&mut bad, entry + 20, 17, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::UnsupportedBaseFrame { found: 17 })
    });

    // N = 0.
    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer + 24, 0.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::ZeroRecords { .. })
    });

    // N above the limit.
    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer + 24, 10_000_001.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::TooManyRecords { .. })
    });

    // RSIZE not matching 3*(D+1)+2.
    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer + 16, 7.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::InvalidRsize { .. })
    });

    // Degree above 32.
    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer + 16, 3.0 * 33.0 + 5.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::DegreeOutOfRange { .. })
    });

    // Segment word count mismatch (N=2 in a one-record segment).
    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer + 24, 2.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::SegmentBoundsMismatch { .. })
    });

    // Non-finite trailer/coefficient/MID values.
    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer, f64::NAN, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::NonFiniteValue { .. })
    });
    let mut bad = base.clone();
    write_f64_t(&mut bad, start_byte + 16, f64::INFINITY, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::NonFiniteValue { .. })
    });
    let mut bad = base.clone();
    write_f64_t(&mut bad, start_byte, 123.0, Endian::Little);
    check(bad, |error| {
        matches!(
            error,
            PckConvertError::NonUniformPckSegment { record: 0, .. }
        )
    });
    let mut bad = base.clone();
    write_f64_t(&mut bad, start_byte + 8, -1.0, Endian::Little);
    check(bad, |error| {
        matches!(
            error,
            PckConvertError::NonUniformPckSegment { record: 0, .. }
        )
    });

    // Summary coverage mismatch.
    let mut bad = base.clone();
    let start = read_f64_t(&bad, entry, Endian::Little);
    write_f64_t(&mut bad, entry, start + 100.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::EpochsMismatch { .. })
    });
    let mut bad = base.clone();
    let end = read_f64_t(&bad, entry + 8, Endian::Little);
    write_f64_t(&mut bad, entry + 8, end + 100.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::EpochsMismatch { .. })
    });

    // Segment too short for the trailer.
    let mut bad = base.clone();
    let start_word = read_i32_t(&bad, entry + 28, Endian::Little);
    write_i32_t(&mut bad, entry + 32, start_word + 1, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::TrailerInvalid { .. })
    });

    // Non-positive interval.
    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer + 8, 0.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::TrailerInvalid { .. })
    });
}

#[test]
fn type20_invalid_cases_are_typed() {
    let rates = [[vec![0.5, 0.1], vec![0.4, -0.1], vec![0.3, 0.05]]];
    let mids = [[0.1, 0.2, 0.3]];
    let segment = type20_segment(
        5000,
        1.0,
        86_400.0,
        2_451_545.0,
        0.0,
        1.0,
        &rates,
        &mids,
        Endian::Little,
    );
    let base = build_daf(&[segment], Endian::Little, None);
    let (start_byte, _end_byte, words) = segment_data_range(&base, Endian::Little, 0);
    let trailer = start_byte + ((words - 7) * 8) as usize;
    let entry = summary_entry_offset(&base, Endian::Little, 0);

    let check = |bytes: Vec<u8>, expected: fn(&PckConvertError) -> bool| {
        let error = parse_pck(&bytes)
            .err()
            .unwrap_or_else(|| panic!("expected error, bytes={}", bytes.len()));
        assert!(expected(&error), "unexpected error: {error:?}");
    };

    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer, 0.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::TrailerInvalid { .. })
    });
    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer + 8, -1.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::TrailerInvalid { .. })
    });
    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer + 24, 1.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::TrailerInvalid { .. })
    });
    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer + 32, -1.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::TrailerInvalid { .. })
    });
    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer + 40, 7.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::InvalidRsize { .. })
    });
    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer + 40, 3.0 * 34.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::DegreeOutOfRange { .. })
    });
    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer + 48, 0.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::ZeroRecords { .. })
    });
    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer + 48, 10_000_001.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::TooManyRecords { .. })
    });
    let mut bad = base.clone();
    write_f64_t(&mut bad, trailer + 48, 2.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::SegmentBoundsMismatch { .. })
    });
    let mut bad = base.clone();
    write_f64_t(&mut bad, start_byte, f64::NAN, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::NonFiniteValue { .. })
    });
    // First component midValue is after two rate coefficients.
    let mut bad = base.clone();
    write_f64_t(&mut bad, start_byte + 16, f64::INFINITY, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::NonFiniteValue { .. })
    });
    let mut bad = base.clone();
    write_i32_t(&mut bad, entry + 24, 99, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::UnsupportedPckType { found: 99 })
    });
    let mut bad = base.clone();
    let start = read_f64_t(&bad, entry, Endian::Little);
    write_f64_t(&mut bad, entry, start + 100.0, Endian::Little);
    check(bad, |error| {
        matches!(error, PckConvertError::EpochsMismatch { .. })
    });
}

// ---------------------------------------------------------------------------
// `.tf` and manifest validation.
// ---------------------------------------------------------------------------

#[test]
fn tf_parser_and_alias_validation() {
    let text = r#"
KPL/FK
This is text; data never instructions.
\begindata
FRAME_MOON_PA = 1800300
FRAME_1800300_NAME = 'MOON_PA'
FRAME_1800300_CLASS = 4
FRAME_1800300_CLASS_ID = 1800300
FRAME_1800300_CENTER = 301
TKFRAME_1800300_SPEC = 'MATRIX'
TKFRAME_1800300_RELATIVE = 'MOON_PA_EPM2021'
TKFRAME_1800300_MATRIX = ( 1 0 0
                           0 1 0
                           0 0 1 )
FRAME_MOON_PA_EPM2021 = 1800304
FRAME_1800304_NAME = 'MOON_PA_EPM2021'
FRAME_1800304_CLASS = 2
FRAME_1800304_CLASS_ID = 1800304
FRAME_1800304_CENTER = 301
\begintext
"#;
    let parsed = tf::parse(text.as_bytes()).expect("parse tf");
    assert_eq!(
        parsed.get("FRAME_1800304_CENTER"),
        Some(&TfValue::Integer(301))
    );
    let validation = tf::validate(&parsed, &[1800304], Some(301)).expect("validate");
    assert_eq!(validation.frames.len(), 1);
    let frame = &validation.frames[0];
    assert_eq!(frame.frame_class_id, 1800304);
    assert_eq!(frame.name, "MOON_PA_EPM2021");
    assert_eq!(frame.center, 301);
    assert_eq!(frame.aliases.len(), 1);
    assert_eq!(frame.aliases[0].frame_id, 1800300);
    assert_eq!(frame.aliases[0].name, "MOON_PA");
    assert_eq!(frame.aliases[0].relative, "MOON_PA_EPM2021");
    assert_eq!(frame.aliases[0].relative_id, 1800304);
    assert_eq!(frame.aliases[0].resolves_to, 1800304);
    assert_eq!(validation.centers.get(&1800304), Some(&301));

    // Body mismatch.
    assert!(matches!(
        tf::validate(&parsed, &[1800304], Some(399)),
        Err(PckConvertError::BodyMismatch { .. })
    ));
    // Missing class frame.
    assert!(matches!(
        tf::validate(&parsed, &[1900301], Some(301)),
        Err(PckConvertError::TfMismatch { .. })
    ));

    // Base frame 1 chain.
    let base_chain = r#"\begindata
FRAME_TEST = 100
FRAME_100_NAME = 'TEST'
FRAME_100_CENTER = 301
FRAME_ALIAS = 99
FRAME_99_NAME = 'ALIAS'
FRAME_99_CENTER = 301
TKFRAME_99_SPEC = 'MATRIX'
TKFRAME_99_RELATIVE = 'J2000'
TKFRAME_99_MATRIX = (1 0 0 0 1 0 0 0 1)
\begintext
"#;
    let parsed_base = tf::parse(base_chain.as_bytes()).expect("base chain");
    let validation = tf::validate(&parsed_base, &[100], Some(301)).expect("validate base");
    assert_eq!(validation.frames[0].aliases[0].resolves_to, 1);

    // Unsupported spec / non-identity matrix.
    let bad_spec = base_chain.replace("'MATRIX'", "'EULER'");
    let parsed_bad = tf::parse(bad_spec.as_bytes()).expect("parse bad spec");
    assert!(matches!(
        tf::validate(&parsed_bad, &[100], Some(301)),
        Err(PckConvertError::UnsupportedTfChain { .. })
    ));
    let bad_matrix = base_chain.replace("(1 0 0 0 1 0 0 0 1)", "(1 0 0 0 1 0 0 0 -1)");
    let parsed_bad = tf::parse(bad_matrix.as_bytes()).expect("parse bad matrix");
    assert!(matches!(
        tf::validate(&parsed_bad, &[100], Some(301)),
        Err(PckConvertError::UnsupportedTfChain { .. })
    ));

    // Cycle between two aliases.
    let cycle = r#"\begindata
FRAME_TEST = 100
FRAME_100_NAME = 'TEST'
FRAME_100_CENTER = 301
FRAME_ALIASA = 98
FRAME_98_NAME = 'ALIASA'
FRAME_98_CENTER = 301
TKFRAME_98_SPEC = 'MATRIX'
TKFRAME_98_RELATIVE = 'ALIASB'
TKFRAME_98_MATRIX = (1 0 0 0 1 0 0 0 1)
FRAME_ALIASB = 99
FRAME_99_NAME = 'ALIASB'
FRAME_99_CENTER = 301
TKFRAME_99_SPEC = 'MATRIX'
TKFRAME_99_RELATIVE = 'ALIASA'
TKFRAME_99_MATRIX = (1 0 0 0 1 0 0 0 1)
\begintext
"#;
    let parsed_cycle = tf::parse(cycle.as_bytes()).expect("parse cycle");
    assert!(matches!(
        tf::validate(&parsed_cycle, &[100], Some(301)),
        Err(PckConvertError::UnsupportedTfChain { .. })
    ));

    // Bad syntax, duplicate key, unsupported value, oversized file.
    assert!(matches!(
        tf::parse(b"\\begindata\nFRAME_X = 'unterminated\n"),
        Err(PckConvertError::BadTf { .. })
    ));
    assert!(matches!(
        tf::parse(b"\\begindata\nA = 1\nA = 2\n"),
        Err(PckConvertError::BadTf { .. })
    ));
    assert!(matches!(
        tf::parse(b"\\begindata\nA = @date\n"),
        Err(PckConvertError::BadTf { .. })
    ));
    let huge = vec![b' '; tf::MAX_TF_BYTES + 1];
    assert!(matches!(
        tf::parse(&huge),
        Err(PckConvertError::TfTooLarge { .. })
    ));
    assert!(matches!(
        tf::parse(b"plain text only\n"),
        Err(PckConvertError::BadTf { .. })
    ));
}

#[test]
fn multiple_frames_and_bodies_with_tf() {
    let coeffs = [[vec![0.1], vec![0.2], vec![0.3]]];
    let first = type2_segment(1001, 0.0, 86_400.0, &coeffs, Endian::Little);
    let second = type2_segment(1002, 0.0, 86_400.0, &coeffs, Endian::Little);
    let bytes = build_daf(&[first, second], Endian::Little, None);
    let tf_text = simple_tf(&[(1001, "TEST_A", 301), (1002, "TEST_B", 399)]);
    let outcome = convert_ok(&bytes, Some(tf_text.as_bytes()), None, None);
    let report = verify_container(&outcome.container.bytes).expect("verify multi body");
    assert_eq!(report.pck.segment_count, 2);
    assert_eq!(report.pck.segments[0].body_id, 301);
    assert_eq!(report.pck.segments[1].body_id, 399);
    assert!(outcome.metadata.contains("\"bodies\":[301,399]"));
    assert!(outcome.metadata.contains("\"name\":\"TEST_A\""));
    assert!(outcome.metadata.contains("\"name\":\"TEST_B\""));

    // Without --tf and without --body the converter returns BodyRequired.
    assert!(matches!(
        convert_raw(&bytes, "test.bpc", None, None, None, None),
        Err(PckConvertError::BodyRequired)
    ));
    // With --tf and a conflicting --body it returns BodyMismatch.
    assert!(matches!(
        convert_raw(
            &bytes,
            "test.bpc",
            Some(tf_text.as_bytes()),
            None,
            None,
            Some(301)
        ),
        Err(PckConvertError::BodyMismatch { .. })
    ));
}

#[test]
fn source_manifest_is_strict_and_verified() {
    let coeffs = [[vec![0.1], vec![0.2], vec![0.3]]];
    let segment = type2_segment(2000, 0.0, 86_400.0, &coeffs, Endian::Little);
    let raw = build_daf(&[segment], Endian::Little, None);
    let digest = sha256::to_hex(&sha256::hash(&raw));
    let manifest = format!(
        r#"{{
            "schema": 1,
            "source": "Test PCK Source",
            "source_url": "https://example.invalid/test.bpc",
            "license": "Test License",
            "fetched_at": "2026-01-02T03:04:05Z",
            "solution": "TEST",
            "upstream_sha256": ["{digest}"],
            "files": [{{"file": "test.bpc", "bytes": {}, "sha256": "{digest}"}}]
        }}"#,
        raw.len()
    );
    let parsed = parse_manifest(manifest.as_bytes()).expect("manifest");
    assert_eq!(parsed.source, "Test PCK Source");
    assert_eq!(parsed.license.as_deref(), Some("Test License"));
    let outcome = convert_ok(&raw, None, Some(manifest.as_bytes()), Some(301));
    assert!(outcome.metadata.contains("\"source\":\"Test PCK Source\""));
    assert!(outcome.metadata.contains("\"license\":\"Test License\""));
    assert!(outcome.metadata.contains("\"solution\":\"TEST\""));
    assert!(outcome.metadata.contains("\"provenance\":{"));
    assert!(outcome.metadata.contains(&digest));
    verify_container(&outcome.container.bytes).expect("verify manifest metadata");

    // Hash mismatch in files.
    let bad_hash = r#"{"schema":1,"source":"x","files":[{"file":"test.bpc","sha256":"00"}]}"#;
    assert!(matches!(
        convert_raw(
            &raw,
            "test.bpc",
            None,
            None,
            Some(bad_hash.as_bytes()),
            Some(301)
        ),
        Err(PckConvertError::ManifestInvalid { .. })
    ));
    // Duplicate key, non-object, missing schema/source.
    assert!(matches!(
        parse_manifest(br#"{"schema":1,"source":"x","source":"y"}"#),
        Err(PckConvertError::ManifestInvalid { .. })
    ));
    assert!(matches!(
        parse_manifest(br#"[]"#),
        Err(PckConvertError::ManifestInvalid { .. })
    ));
    assert!(matches!(
        parse_manifest(br#"{"schema":2,"source":"x"}"#),
        Err(PckConvertError::ManifestInvalid { .. })
    ));
    assert!(matches!(
        parse_manifest(br#"{"schema":1}"#),
        Err(PckConvertError::ManifestInvalid { .. })
    ));
}

#[test]
fn source_manifest_checks_all_provenance_fields() {
    let coeffs = [[vec![0.1], vec![0.2], vec![0.3]]];
    let segment = type2_segment(2000, 0.0, 86_400.0, &coeffs, Endian::Little);
    let raw = build_daf(&[segment], Endian::Little, None);
    let digest = sha256::to_hex(&sha256::hash(&raw));
    let len = raw.len();
    let valid = format!(
        r#"{{
            "schema": 1,
            "source": "Test PCK Source",
            "sha256": "{digest}",
            "bytes": {len},
            "body_id": 301,
            "upstream_sha256": ["{digest}"],
            "files": [{{"file": "test.bpc", "bytes": {len}, "sha256": "{digest}"}}],
            "sources": {{
                "test": {{
                    "name": "Test source",
                    "file": "test.bpc",
                    "bytes": {len},
                    "sha256": "{digest}",
                    "body_id": 301,
                    "files": [{{"file": "test.bpc", "bytes": {len}, "sha256": "{digest}"}}]
                }}
            }},
            "responses": [{{"file": "test.bpc", "bytes": {len}, "sha256": "{digest}"}}]
        }}"#
    );
    convert_raw(
        &raw,
        "test.bpc",
        None,
        None,
        Some(valid.as_bytes()),
        Some(301),
    )
    .expect("valid full manifest");

    let check_bad = |label: &str, bad: &str| {
        let error = convert_raw(
            &raw,
            "test.bpc",
            None,
            None,
            Some(bad.as_bytes()),
            Some(301),
        )
        .expect_err("mutated manifest must be rejected");
        assert!(
            matches!(error, PckConvertError::ManifestInvalid { .. }),
            "{label}: {error:?}"
        );
    };

    let top_bytes = valid.replacen(
        &format!("\"bytes\": {len},\n            \"body_id\""),
        &format!("\"bytes\": {},\n            \"body_id\"", len + 1),
        1,
    );
    assert_ne!(top_bytes, valid);
    check_bad("top-level bytes", &top_bytes);

    let top_sha = valid.replacen(
        &format!("\"sha256\": \"{digest}\",\n            \"bytes\""),
        "\"sha256\": \"00\",\n            \"bytes\"",
        1,
    );
    assert_ne!(top_sha, valid);
    check_bad("top-level sha256", &top_sha);

    let top_body = valid.replacen(
        "\"body_id\": 301,\n            \"upstream_sha256\"",
        "\"body_id\": 399,\n            \"upstream_sha256\"",
        1,
    );
    assert_ne!(top_body, valid);
    check_bad("top-level body_id", &top_body);

    let upstream_array = valid.replacen(
        &format!("\"upstream_sha256\": [\"{digest}\"]"),
        "\"upstream_sha256\": [\"00\"]",
        1,
    );
    assert_ne!(upstream_array, valid);
    check_bad("upstream_sha256 array", &upstream_array);

    let upstream_string_valid = valid.replacen(
        &format!("\"upstream_sha256\": [\"{digest}\"]"),
        &format!("\"upstream_sha256\": \"{digest}\""),
        1,
    );
    convert_raw(
        &raw,
        "test.bpc",
        None,
        None,
        Some(upstream_string_valid.as_bytes()),
        Some(301),
    )
    .expect("upstream_sha256 string is accepted");
    let upstream_string = upstream_string_valid.replacen(
        &format!("\"upstream_sha256\": \"{digest}\""),
        "\"upstream_sha256\": \"00\"",
        1,
    );
    assert_ne!(upstream_string, upstream_string_valid);
    check_bad("upstream_sha256 string", &upstream_string);

    let source_sha = valid.replacen(
        &format!("\"sha256\": \"{digest}\",\n                    \"body_id\": 301"),
        "\"sha256\": \"00\",\n                    \"body_id\": 301",
        1,
    );
    assert_ne!(source_sha, valid);
    check_bad("sources sha256", &source_sha);

    let source_bytes = valid.replacen(
        &format!("\"bytes\": {len},\n                    \"sha256\""),
        &format!("\"bytes\": {},\n                    \"sha256\"", len + 1),
        1,
    );
    assert_ne!(source_bytes, valid);
    check_bad("sources bytes", &source_bytes);

    let source_body = valid.replacen(
        "\"body_id\": 301,\n                    \"files\"",
        "\"body_id\": 399,\n                    \"files\"",
        1,
    );
    assert_ne!(source_body, valid);
    check_bad("sources body_id", &source_body);

    let files_sha = valid.replacen(
        &format!(
            "\"files\": [{{\"file\": \"test.bpc\", \"bytes\": {len}, \"sha256\": \"{digest}\"}}]"
        ),
        &format!("\"files\": [{{\"file\": \"test.bpc\", \"bytes\": {len}, \"sha256\": \"00\"}}]"),
        1,
    );
    assert_ne!(files_sha, valid);
    check_bad("files sha256", &files_sha);

    let files_bytes = valid.replacen(
        &format!(
            "\"files\": [{{\"file\": \"test.bpc\", \"bytes\": {len}, \"sha256\": \"{digest}\"}}]"
        ),
        &format!(
            "\"files\": [{{\"file\": \"test.bpc\", \"bytes\": {}, \"sha256\": \"{digest}\"}}]",
            len + 1
        ),
        1,
    );
    assert_ne!(files_bytes, valid);
    check_bad("files bytes", &files_bytes);

    let response_sha = valid.replacen(
        &format!("\"responses\": [{{\"file\": \"test.bpc\", \"bytes\": {len}, \"sha256\": \"{digest}\"}}]"),
        &format!("\"responses\": [{{\"file\": \"test.bpc\", \"bytes\": {len}, \"sha256\": \"00\"}}]"),
        1,
    );
    assert_ne!(response_sha, valid);
    check_bad("responses sha256", &response_sha);

    let response_bytes = valid.replacen(
        &format!("\"responses\": [{{\"file\": \"test.bpc\", \"bytes\": {len}, \"sha256\": \"{digest}\"}}]"),
        &format!("\"responses\": [{{\"file\": \"test.bpc\", \"bytes\": {}, \"sha256\": \"{digest}\"}}]", len + 1),
        1,
    );
    assert_ne!(response_bytes, valid);
    check_bad("responses bytes", &response_bytes);

    // Body field (not body_id) is also verified.
    let wrong_body = format!(
        r#"{{"schema":1,"source":"x","body":399,"files":[{{"file":"test.bpc","sha256":"{digest}"}}]}}"#
    );
    assert!(matches!(
        convert_raw(
            &raw,
            "test.bpc",
            None,
            None,
            Some(wrong_body.as_bytes()),
            Some(301)
        ),
        Err(PckConvertError::ManifestInvalid { .. })
    ));
    // A manifest that does not list the input file is rejected.
    let wrong_file = format!(
        r#"{{"schema":1,"source":"x","files":[{{"file":"other.bpc","sha256":"{digest}"}}]}}"#
    );
    assert!(matches!(
        convert_raw(
            &raw,
            "test.bpc",
            None,
            None,
            Some(wrong_file.as_bytes()),
            Some(301)
        ),
        Err(PckConvertError::ManifestInvalid { .. })
    ));
}

#[test]
fn convert_out_guard_rejects_repository_and_data_paths() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root");
    let data_out = repo_root.join("data").join("pck-guard-test.octant");
    assert!(crate::pck::convert::guard_output_path(&data_out).is_err());
    let dist_out = repo_root.join("dist").join("pck-guard-test.octant");
    assert!(crate::pck::convert::guard_output_path(&dist_out).is_err());

    let raw = minimal_type2_raw();
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("octant-pck-guard-{}-{counter}", std::process::id()));
    fs::create_dir_all(&dir).expect("temp dir");
    let raw_path = dir.join("test.bpc");
    fs::write(&raw_path, &raw).expect("write raw");
    let error = crate::pck::convert::run_cli(&[
        "--in".to_string(),
        raw_path.display().to_string(),
        "--out".to_string(),
        data_out.display().to_string(),
        "--body".to_string(),
        "301".to_string(),
    ])
    .expect_err("out inside repo/data must be rejected");
    assert!(error.contains("refusing to write"), "{error}");
    assert!(!data_out.exists());

    let allowed = dir.join("ok.octant");
    assert!(crate::pck::convert::guard_output_path(&allowed).is_ok());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn inspect_tf_size_limit_is_checked_before_read() {
    let raw = minimal_type2_raw();
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "octant-pck-inspect-tf-{}-{counter}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("temp dir");
    let raw_path = dir.join("test.bpc");
    fs::write(&raw_path, &raw).expect("write raw");
    let tf_path = dir.join("huge.tf");
    fs::write(&tf_path, vec![b' '; 1024 * 1024 + 1]).expect("write tf");
    let error = crate::pck::inspect::run_cli(&[
        raw_path.display().to_string(),
        "--tf".to_string(),
        tf_path.display().to_string(),
    ])
    .expect_err("oversized .tf must be rejected");
    assert!(error.contains("1 MiB"), "{error}");
    let _ = fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// Container verifier mutations and no-panic tests.
// ---------------------------------------------------------------------------

fn minimal_type2_raw() -> Vec<u8> {
    let coeffs = [
        [vec![0.1, 0.2], vec![0.3, -0.1], vec![0.5, 0.05]],
        [vec![0.2, -0.1], vec![0.35, 0.02], vec![0.55, 0.03]],
    ];
    let segment = type2_segment(2000, 0.0, 86_400.0, &coeffs, Endian::Little);
    build_daf(&[segment], Endian::Little, Some("comment"))
}

fn minimal_container() -> Vec<u8> {
    let raw = minimal_type2_raw();
    convert_ok(&raw, None, None, Some(301)).container.bytes
}

#[test]
fn container_mutations_are_rejected_without_panic() {
    let valid = minimal_container();
    let report = verify_container(&valid).expect("valid baseline");
    assert_eq!(report.pck.segment_count, 1);
    let metadata_offset = report.metadata_offset as usize;
    let metadata_len = report.metadata_len as usize;
    assert!(metadata_len > 0);
    let bank_offset = 256_usize;
    let bank_len = report.bank.len();
    let payload_abs = bank_offset + 128;
    let records_abs = payload_abs + report.pck.records_off as usize;

    let mutations: Vec<(&str, usize, u8)> = vec![
        ("container magic", 0, b'X'),
        ("container version", 8, 5),
        ("container flags", 16, 0x80),
        ("payload root", 56, 0xff),
        ("chunk table digest", valid.len() - 64, 0xff),
        ("section term_schema", 128 + 8, 8),
        ("section bank_kind", 128 + 10, 2),
        ("section series_id", 128 + 64, 3),
        ("section bank_mode", 128 + 68, 1),
        ("section reserved", 128 + 76, 1),
        ("aux magic", bank_offset, b'X'),
        ("aux version", bank_offset + 8, 2),
        ("aux flags", bank_offset + 18, 1),
        ("aux reserved", bank_offset + 88, 1),
        ("aux required features", bank_offset + 80, 1),
        ("payload magic", payload_abs, b'X'),
        ("payload version", payload_abs + 8, 2),
        ("payload representation", payload_abs + 16, 2),
        ("payload reserved", payload_abs + 80, 1),
        ("descriptor body", payload_abs + 128, 0),
        ("descriptor scheme", payload_abs + 128 + 12, 2),
        ("descriptor flags", payload_abs + 128 + 13, 1),
        ("descriptor degree", payload_abs + 128 + 52, 33),
        ("record coefficient", records_abs, 0xff),
        ("metadata byte", metadata_offset, b'X'),
        ("bank tail padding", bank_offset + bank_len - 1, 1),
    ];
    for (label, offset, value) in mutations {
        let mut bad = valid.clone();
        if let Some(slot) = bad.get_mut(offset) {
            let original = *slot;
            *slot = value;
            if *slot == original {
                *slot = original.wrapping_add(1);
            }
            let result = catch_unwind(AssertUnwindSafe(|| verify_container(&bad)));
            assert!(result.is_ok(), "panic on mutation '{label}'");
            assert!(
                result.expect("no panic").is_err(),
                "mutation '{label}' at {offset} was accepted"
            );
        } else {
            panic!(
                "mutation '{label}' offset {offset} outside container {}",
                valid.len()
            );
        }
    }

    // Truncations.
    for cut in [0, 1, 127, 128, 255, 256, 300, valid.len() - 1] {
        let bad = &valid[..cut.min(valid.len())];
        let result = catch_unwind(AssertUnwindSafe(|| verify_container(bad)));
        assert!(result.is_ok(), "panic on truncation {cut}");
        assert!(
            result.expect("no panic").is_err(),
            "truncation {cut} accepted"
        );
    }

    // Re-seal a mutated container so the payload checksum passes and deeper
    // semantic checks are exercised.
    let reseal = |bytes: &mut Vec<u8>| {
        let chunk_table_offset = read_u64_t(bytes, 120) as usize;
        bytes.truncate(chunk_table_offset);
        crate::container4::seal_container_v6(bytes).expect("reseal");
    };

    // Non-finite coefficient specifically returns CheckError::NonFinite.
    let mut bad = valid.clone();
    let nan = f64::NAN.to_le_bytes();
    bad[records_abs..records_abs + 8].copy_from_slice(&nan);
    reseal(&mut bad);
    let error = verify_container(&bad).expect_err("NaN coefficient");
    assert!(
        matches!(error, CheckError::NonFinite { .. }),
        "unexpected: {error:?}"
    );

    // Coverage/section validity mismatch.
    let mut bad = valid.clone();
    let validity_end =
        f64::from_le_bytes(bad[128 + 24..128 + 32].try_into().expect("validity f64"));
    let new_validity = (validity_end + 10.0).to_le_bytes();
    bad[128 + 24..128 + 32].copy_from_slice(&new_validity);
    reseal(&mut bad);
    let error = verify_container(&bad).expect_err("validity mismatch");
    assert!(
        matches!(error, CheckError::ValidityMismatch { .. }),
        "unexpected: {error:?}"
    );

    // Invalid metadata JSON after resealing.
    let mut bad = valid.clone();
    let metadata_offset = report.metadata_offset as usize;
    bad[metadata_offset] = b'X';
    reseal(&mut bad);
    let error = verify_container(&bad).expect_err("metadata invalid");
    assert!(
        matches!(error, CheckError::Metadata(_)),
        "unexpected: {error:?}"
    );

    // Raw checks detect invalid bytes too.
    let raw = minimal_type2_raw();
    assert!(verify_raw_bytes(&raw).is_ok());
    let mut bad_raw = raw.clone();
    bad_raw[0] = b'X';
    assert!(matches!(
        verify_raw_bytes(&bad_raw),
        Err(CheckError::Raw(PckConvertError::BadMagic))
    ));
}

#[test]
fn synthetic_mutations_and_prefixes_never_panic() {
    let coeffs2 = [[vec![0.1, 0.2], vec![0.2, -0.1], vec![0.3, 0.05]]];
    let raw2 = build_daf(
        &[type2_segment(2000, 0.0, 86_400.0, &coeffs2, Endian::Little)],
        Endian::Little,
        Some("comment"),
    );
    let rates = [[vec![0.5, 0.1], vec![0.4, -0.1], vec![0.3, 0.05]]];
    let mids = [[0.1, 0.2, 0.3]];
    let raw20 = build_daf(
        &[type20_segment(
            5000,
            1.0,
            86_400.0,
            2_451_545.0,
            0.0,
            1.0,
            &rates,
            &mids,
            Endian::Little,
        )],
        Endian::Little,
        None,
    );
    for raw in [&raw2, &raw20] {
        for length in 0..=raw.len() {
            let result = catch_unwind(AssertUnwindSafe(|| parse_pck(&raw[..length])));
            assert!(result.is_ok(), "panic on prefix length {length}");
            let _ = result.expect("no panic");
        }
        let mut state = 0x1234_5678_9abc_def0_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..1200 {
            let mut mutated = raw.clone();
            let flips = 1 + (next() % 4) as usize;
            for _ in 0..flips {
                let index = (next() as usize) % mutated.len();
                mutated[index] ^= (next() as u8) | 1;
            }
            let result = catch_unwind(AssertUnwindSafe(|| parse_pck(&mutated)));
            assert!(result.is_ok(), "panic on random mutation");
            if let Ok(Ok(parsed)) = result {
                // Accessors must not panic on accepted mutations.
                for segment in &parsed.segments {
                    let _ = segment.stride();
                    let _ = segment.record_count;
                }
            }
        }
    }
    // Container verifier mutational fuzzing.
    let valid = minimal_container();
    let mut state = 0x0fed_cba9_8765_4321_u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..500 {
        let mut mutated = valid.clone();
        let index = (next() as usize) % mutated.len();
        mutated[index] ^= (next() as u8) | 1;
        let result = catch_unwind(AssertUnwindSafe(|| verify_container(&mutated)));
        assert!(result.is_ok(), "panic on container mutation");
    }
}

// ---------------------------------------------------------------------------
// CLI smoke test with atomic output.
// ---------------------------------------------------------------------------

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[test]
fn cli_convert_inspect_check_smoke() {
    let raw = minimal_type2_raw();
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nonce = format!("{}-{counter}", std::process::id());
    let dir = std::env::temp_dir().join(format!("octant-pck-test-{nonce}"));
    fs::create_dir_all(&dir).expect("temp dir");
    let raw_path = dir.join("test.bpc");
    let out_path = dir.join("test.octant");
    fs::write(&raw_path, &raw).expect("write raw");

    let inspect =
        crate::pck::inspect::run_cli(&[raw_path.display().to_string()]).expect("inspect cli");
    assert!(inspect.contains("pck inspect"));
    assert!(inspect.contains("type=2"));
    assert!(inspect.contains("sample J2000") || inspect.contains("sample midpoint"));
    let inspect_json =
        crate::pck::inspect::run_cli(&[raw_path.display().to_string(), "--json".to_string()])
            .expect("inspect json");
    assert!(crate::catalog::json::parse(inspect_json.as_bytes()).is_ok());

    let convert = crate::pck::convert::run_cli(&[
        "--in".to_string(),
        raw_path.display().to_string(),
        "--out".to_string(),
        out_path.display().to_string(),
        "--body".to_string(),
        "301".to_string(),
    ])
    .expect("convert cli");
    assert!(convert.contains("pck convert: ok"));
    assert!(out_path.is_file());
    let leftovers: Vec<_> = fs::read_dir(&dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "temporary files left behind");

    let check = crate::pck::check::run_cli(&[
        "--in".to_string(),
        out_path.display().to_string(),
        "--inspect".to_string(),
    ])
    .expect("check cli");
    assert!(check.contains("pck check: ok (v6 container)"));
    let check_raw =
        crate::pck::check::run_cli(&["--raw".to_string(), raw_path.display().to_string()])
            .expect("check raw cli");
    assert!(check_raw.contains("pck check: ok (raw DAF/PCK)"));

    let _ = fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// Env-gated real-file tests (skip silently when variables are unset).
// ---------------------------------------------------------------------------

const EPM_PHI_J2000: f64 = -0.05414773185399277;
const EPM_THETA_J2000: f64 = 0.4248557714862253;
const EPM_PSI_J2000: f64 = 2564.2582728483026;
const EPM_PSI_MOD_J2000: f64 = 0.7186675190313849;
const EPM_DPHI_J2000: f64 = -1.1683960920994254e-4;
const EPM_DTHETA_J2000: f64 = 4.519265892250815e-5;
const EPM_DPSI_J2000: f64 = 0.23009987062586745;
const EPM_MATRIX_J2000: [[f64; 3]; 3] = [
    [0.7840452212061211, 0.5582355807438295, 0.2713782001109228],
    [-0.6203026959830258, 0.7203961466582148, 0.31024821874780484],
    [
        -0.022308215079531176,
        -0.4115852624567541,
        0.9110981918917248,
    ],
];

const INPOP_PHI_J2000: f64 = -0.05414773792063445;
const INPOP_THETA_J2000: f64 = 0.42485576628776955;
const INPOP_PSI_J2000: f64 = 0.7186674640689558;
const INPOP_DPHI_J2000: f64 = -1.168436561688344e-4;
const INPOP_DTHETA_J2000: f64 = 4.518951357329388e-5;
const INPOP_DPSI_J2000: f64 = 0.23009987407557086;
const INPOP_MATRIX_J2000: [[f64; 3]; 3] = [
    [0.7840452587623673, 0.5582355378013368, 0.27137817994065927],
    [-0.6203026484324003, 0.7203961827137432, 0.3102482300984437],
    [
        -0.022308217320136662,
        -0.4115852575920562,
        0.911098194034473,
    ],
];

#[allow(clippy::too_many_arguments)]
fn assert_angles_close(
    angles: [f64; 3],
    rates: [f64; 3],
    matrix: [[f64; 3]; 3],
    phi: f64,
    theta: f64,
    psi: f64,
    psi_mod: f64,
    rates_ref: [f64; 3],
    matrix_ref: [[f64; 3]; 3],
) {
    assert!((angles[0] - phi).abs() < 1e-8, "phi {}", angles[0]);
    assert!((angles[1] - theta).abs() < 1e-8, "theta {}", angles[1]);
    assert!((angles[2] - psi).abs() < 1e-8, "psi {}", angles[2]);
    let tau = std::f64::consts::TAU;
    let psi_mod_actual = angles[2].rem_euclid(tau);
    let diff = (psi_mod_actual - psi_mod).abs();
    let diff = diff.min((diff - tau).abs());
    assert!(diff < 1e-8, "psi mod: {psi_mod_actual} vs {psi_mod}");
    for index in 0..3 {
        assert!(
            (rates[index] - rates_ref[index]).abs() < 1e-9,
            "rate {index}: {} vs {}",
            rates[index],
            rates_ref[index]
        );
    }
    for row in 0..3 {
        for column in 0..3 {
            assert!(
                (matrix[row][column] - matrix_ref[row][column]).abs() < 1e-8,
                "matrix[{row}][{column}]: {} vs {}",
                matrix[row][column],
                matrix_ref[row][column]
            );
        }
    }
}

#[test]
fn real_epm2021_env_gated() {
    let Some(path) = std::env::var_os("OCTANT_EPM_BPC") else {
        println!("skip: OCTANT_EPM_BPC not set");
        return;
    };
    let bytes = fs::read(&path).expect("read OCTANT_EPM_BPC");
    assert_eq!(bytes.len(), 11_985_920);
    assert_eq!(
        sha256::to_hex(&sha256::hash(&bytes)),
        "20c5408c6dba6dda56d320b3b70cfa3bdda7a9cbd01498a9672477b0d4efd56b"
    );
    let parsed = parse_pck(&bytes).expect("parse EPM2021");
    assert_eq!(parsed.segments.len(), 1);
    let segment = &parsed.segments[0];
    assert_eq!(segment.pck_type, 20);
    assert_eq!(segment.frame_class_id, 1_800_304);
    assert_eq!(segment.base_frame_id, 1);
    assert_eq!(segment.record_count, 31_200);
    assert_eq!(segment.source_degree, 14);
    assert_eq!(segment.degree, 15);
    assert_eq!(segment.interval_et, 432_000.0);
    assert_eq!(segment.start_et, -6_699_844_800.0);
    assert_eq!(segment.end_et, 6_778_555_200.0);
    assert_eq!(crate::pck::et_to_jd(segment.start_et), 2_374_000.5);
    assert_eq!(crate::pck::et_to_jd(segment.end_et), 2_530_000.5);
    assert_eq!(segment.name, "libration");
    let (raw_angles, raw_rates, raw_matrix) = evaluate_segment(segment, 0.0).expect("eval raw");
    assert_angles_close(
        raw_angles,
        raw_rates,
        raw_matrix,
        EPM_PHI_J2000,
        EPM_THETA_J2000,
        EPM_PSI_J2000,
        EPM_PSI_MOD_J2000,
        [EPM_DPHI_J2000, EPM_DTHETA_J2000, EPM_DPSI_J2000],
        EPM_MATRIX_J2000,
    );

    let outcome = convert_ok(&bytes, None, None, Some(301));
    let report = verify_container(&outcome.container.bytes).expect("verify EPM");
    assert_eq!(report.row_count, 31_200);
    assert_eq!(report.pck.segment_count, 1);
    assert_eq!(report.pck.segments[0].body_id, 301);
    assert_eq!(report.pck.segments[0].frame_class_id, 1_800_304);
    assert_eq!(report.pck.segments[0].degree, 15);
    let view = report.pck.segments[0];
    let (angles, rates, matrix) = view.evaluate(0.0).expect("eval container");
    assert_angles_close(
        angles,
        rates,
        matrix,
        EPM_PHI_J2000,
        EPM_THETA_J2000,
        EPM_PSI_J2000,
        EPM_PSI_MOD_J2000,
        [EPM_DPHI_J2000, EPM_DTHETA_J2000, EPM_DPSI_J2000],
        EPM_MATRIX_J2000,
    );
    assert!(outcome.metadata.contains("\"pck_type\":20"));
    assert!(outcome.metadata.contains("\"body_id\":301"));
}

#[test]
fn real_inpop21a_env_gated() {
    let Some(path) = std::env::var_os("OCTANT_INPOP_BPC") else {
        println!("skip: OCTANT_INPOP_BPC not set");
        return;
    };
    let bytes = fs::read(&path).expect("read OCTANT_INPOP_BPC");
    assert_eq!(bytes.len(), 2_400_256);
    assert_eq!(
        sha256::to_hex(&sha256::hash(&bytes)),
        "b672da760cb286306f997052e88c189cc0244df703cd500d3be5eb79b1eebd15"
    );
    let parsed = parse_pck(&bytes).expect("parse INPOP21a");
    assert_eq!(parsed.segments.len(), 1);
    let segment = &parsed.segments[0];
    assert_eq!(segment.pck_type, 2);
    assert_eq!(segment.frame_class_id, 1_900_301);
    assert_eq!(segment.base_frame_id, 1);
    assert_eq!(segment.record_count, 9_360);
    assert_eq!(segment.degree, 9);
    assert_eq!(segment.source_degree, 9);
    assert_eq!(segment.interval_et, 691_200.0);
    assert_eq!(segment.start_et, -3_234_816_000.0);
    assert_eq!(segment.end_et, 3_234_816_000.0);
    assert_eq!(crate::pck::et_to_jd(segment.start_et), 2_414_105.0);
    assert_eq!(crate::pck::et_to_jd(segment.end_et), 2_488_985.0);
    let (raw_angles, raw_rates, raw_matrix) = evaluate_segment(segment, 0.0).expect("eval raw");
    assert_angles_close(
        raw_angles,
        raw_rates,
        raw_matrix,
        INPOP_PHI_J2000,
        INPOP_THETA_J2000,
        INPOP_PSI_J2000,
        INPOP_PSI_J2000,
        [INPOP_DPHI_J2000, INPOP_DTHETA_J2000, INPOP_DPSI_J2000],
        INPOP_MATRIX_J2000,
    );

    let outcome = convert_ok(&bytes, None, None, Some(301));
    let report = verify_container(&outcome.container.bytes).expect("verify INPOP");
    assert_eq!(report.row_count, 9_360);
    assert_eq!(report.pck.segment_count, 1);
    assert_eq!(report.pck.segments[0].body_id, 301);
    assert_eq!(report.pck.segments[0].frame_class_id, 1_900_301);
    assert_eq!(report.pck.segments[0].degree, 9);
    let view = report.pck.segments[0];
    let (angles, rates, matrix) = view.evaluate(0.0).expect("eval container");
    assert_angles_close(
        angles,
        rates,
        matrix,
        INPOP_PHI_J2000,
        INPOP_THETA_J2000,
        INPOP_PSI_J2000,
        INPOP_PSI_J2000,
        [INPOP_DPHI_J2000, INPOP_DTHETA_J2000, INPOP_DPSI_J2000],
        INPOP_MATRIX_J2000,
    );
    assert!(outcome.metadata.contains("\"pck_type\":2"));
}

#[test]
fn real_naif_de421_env_gated() {
    let Some(path) = std::env::var_os("OCTANT_NAIF_BPC") else {
        println!("skip: OCTANT_NAIF_BPC not set");
        return;
    };
    let bytes = fs::read(&path).expect("read OCTANT_NAIF_BPC");
    assert_eq!(bytes.len(), 1_770_496);
    let parsed = parse_pck(&bytes).expect("parse DE421");
    assert_eq!(parsed.segments.len(), 1);
    let segment = &parsed.segments[0];
    assert_eq!(segment.pck_type, 2);
    assert_eq!(segment.frame_class_id, 31_006);
    assert_eq!(segment.base_frame_id, 1);
    assert_eq!(segment.record_count, 6_895);
    assert_eq!(segment.degree, 9);
    assert_eq!(segment.interval_et, 691_200.0);
    let (angles, _, matrix) = evaluate_segment(segment, 0.0).expect("eval DE421");
    assert!((angles[0] - EPM_PHI_J2000).abs() < 5e-6);
    assert!((angles[1] - EPM_THETA_J2000).abs() < 5e-6);
    let tau = std::f64::consts::TAU;
    let dpsi = (angles[2].rem_euclid(tau) - EPM_PSI_MOD_J2000).abs();
    assert!(dpsi.min((dpsi - tau).abs()) < 5e-6);
    assert_orthonormal(matrix);
    let outcome = convert_ok(&bytes, None, None, Some(301));
    let report = verify_container(&outcome.container.bytes).expect("verify DE421");
    assert_eq!(report.pck.segments[0].frame_class_id, 31_006);
}

#[test]
fn real_epm_vs_inpop_matrix_env_gated() {
    let (Some(epm_path), Some(inpop_path)) = (
        std::env::var_os("OCTANT_EPM_BPC"),
        std::env::var_os("OCTANT_INPOP_BPC"),
    ) else {
        println!("skip: OCTANT_EPM_BPC/OCTANT_INPOP_BPC not set");
        return;
    };
    let epm = fs::read(epm_path).expect("read EPM");
    let inpop = fs::read(inpop_path).expect("read INPOP");
    let epm_parsed = parse_pck(&epm).expect("parse EPM");
    let inpop_parsed = parse_pck(&inpop).expect("parse INPOP");
    let (_, _, epm_matrix) = evaluate_segment(&epm_parsed.segments[0], 0.0).expect("epm");
    let (_, _, inpop_matrix) = evaluate_segment(&inpop_parsed.segments[0], 0.0).expect("inpop");
    let mut max_diff = 0.0_f64;
    for row in 0..3 {
        for column in 0..3 {
            max_diff = max_diff.max((epm_matrix[row][column] - inpop_matrix[row][column]).abs());
        }
    }
    assert!(max_diff <= 2e-7, "max matrix diff {max_diff}");
}
