//! Synthetic tests for EOP and leap-second parsers (no real IERS data).

use octant_observer::{
    EopError, EopParseOptions, PredictionPolicy, parse_c04_into, parse_finals2000a_into,
    parse_leap_dat_into, parse_leap_seconds_into,
};
use octant_time::{DAS2R, EopSample, Epoch, LeapEntry, LeapTable, Utc};

const EMPTY_EOP: EopSample = EopSample {
    mjd_utc: 0,
    ut1_minus_utc: 0.0,
    xp: 0.0,
    yp: 0.0,
    dx: 0.0,
    dy: 0.0,
};

const EMPTY_LEAP: LeapEntry = LeapEntry {
    mjd: 0,
    ref_mjd: 0,
    offset_at_ref: 0.0,
    rate_per_day: 0.0,
};

fn assert_close(actual: f64, expected: f64, tolerance: f64, label: &str) {
    let diff = (actual - expected).abs();
    assert!(
        diff <= tolerance,
        "{label}: actual={actual:.17e} expected={expected:.17e} diff={diff:.3e}"
    );
}

fn put(buf: &mut [u8], start1: usize, end1: usize, text: &str) {
    let width = end1 - start1 + 1;
    assert!(text.len() <= width, "text {text:?} wider than {width}");
    let start = end1 - text.len();
    buf[start..end1].copy_from_slice(text.as_bytes());
}

fn finals_line(yy: u8, month: u8, day: u8, mjd: i64) -> Vec<u8> {
    let mut buf = vec![b' '; 190];
    put(&mut buf, 1, 2, &format!("{yy:02}"));
    put(&mut buf, 3, 4, &format!("{month:2}"));
    put(&mut buf, 5, 6, &format!("{day:2}"));
    put(&mut buf, 8, 15, &format!("{:8.2}", mjd as f64));
    buf
}

fn finals_a(
    buf: &mut [u8],
    flag_pm: &str,
    xp: f64,
    yp: f64,
    flag_ut1: &str,
    ut1: f64,
    cip: Option<(&str, f64, f64)>,
) {
    put(buf, 17, 17, flag_pm);
    put(buf, 19, 27, &format!("{xp:9.6}"));
    put(buf, 38, 46, &format!("{yp:9.6}"));
    put(buf, 58, 58, flag_ut1);
    put(buf, 59, 68, &format!("{ut1:10.6}"));
    if let Some((flag, dx, dy)) = cip {
        put(buf, 96, 96, flag);
        put(buf, 98, 106, &format!("{dx:9.3}"));
        put(buf, 117, 125, &format!("{dy:9.3}"));
    }
}

fn finals_b(buf: &mut [u8], xp: f64, yp: f64, ut1: f64, dx: f64, dy: f64) {
    put(buf, 135, 144, &format!("{xp:10.6}"));
    put(buf, 145, 154, &format!("{yp:10.6}"));
    put(buf, 155, 165, &format!("{ut1:11.6}"));
    put(buf, 166, 175, &format!("{dx:10.3}"));
    put(buf, 176, 185, &format!("{dy:10.3}"));
}

#[allow(clippy::too_many_arguments)]
fn c04_line(
    year: i32,
    month: u8,
    day: u8,
    hour: u8,
    mjd: &str,
    x: f64,
    y: f64,
    ut1: f64,
    dx: f64,
    dy: f64,
    extra: usize,
) -> String {
    let mut parts = vec![
        format!("{year:04}"),
        format!("{month:02}"),
        format!("{day:02}"),
        format!("{hour:02}"),
        mjd.to_owned(),
        format!("{x:.7}"),
        format!("{y:.7}"),
        format!("{ut1:.7}"),
        format!("{dx:.7}"),
        format!("{dy:.7}"),
        format!("{:.6}", 0.0),
        format!("{:.6}", 0.0),
        format!("{:.6}", 0.0),
    ];
    for _ in 0..extra {
        parts.push(format!("{:.6}", 0.0));
    }
    parts.join(" ")
}

#[test]
fn finals_bulletin_b_priority_and_units() {
    let mut row = finals_line(13, 4, 2, 56_384);
    finals_a(
        &mut row,
        "I",
        0.111_111,
        -0.072_345,
        "I",
        0.123_456,
        Some(("I", 1.5, -2.5)),
    );
    finals_b(&mut row, 0.250_000, -0.125_000, 0.234_567, 10.0, -20.0);
    let text = String::from_utf8(row).expect("ascii");
    let mut out = [EMPTY_EOP; 4];
    let parsed = parse_finals2000a_into(
        text.as_bytes(),
        &mut out,
        EopParseOptions::default(),
        "finals-test",
    )
    .expect("parse");
    assert_eq!(parsed.len(), 1);
    let sample = parsed.samples()[0];
    assert_eq!(sample.mjd_utc, 56_384);
    // Bulletin B wins: xp/yp in arcseconds, dX/dY in mas.
    assert_close(sample.xp, 0.250_000 * DAS2R, 1e-18, "xp B");
    assert_close(sample.yp, -0.125_000 * DAS2R, 1e-18, "yp B");
    assert_close(sample.ut1_minus_utc, 0.234_567, 1e-15, "ut1 B");
    assert_close(sample.dx, 10.0 * 0.001 * DAS2R, 1e-18, "dx B");
    assert_close(sample.dy, -20.0 * 0.001 * DAS2R, 1e-18, "dy B");
    let meta = parsed.meta();
    assert!(meta.has_cip_offsets);
    assert_eq!(meta.predicted_rows, 0);
    assert_eq!(meta.start_mjd, 56_384);
    assert_eq!(meta.end_mjd, 56_384);
    assert!(parsed.table().is_ok());
}

#[test]
fn finals_bulletin_a_cip_absent_and_prediction_policy() {
    let mut row1 = finals_line(13, 4, 2, 56_384);
    finals_a(&mut row1, "I", 0.100_000, 0.200_000, "I", 0.123_456, None);
    let text = String::from_utf8(row1).expect("ascii");
    let mut out = [EMPTY_EOP; 2];
    let parsed = parse_finals2000a_into(
        text.as_bytes(),
        &mut out,
        EopParseOptions::default(),
        "absent-cip",
    )
    .expect("parse");
    let sample = parsed.samples()[0];
    assert_close(sample.xp, 0.1 * DAS2R, 1e-18, "xp A");
    assert_eq!(sample.dx, 0.0);
    assert_eq!(sample.dy, 0.0);
    assert!(!parsed.meta().has_cip_offsets);

    let mut row_pred = finals_line(13, 4, 3, 56_385);
    finals_a(
        &mut row_pred,
        "P",
        0.100_000,
        0.200_000,
        "I",
        0.123_456,
        None,
    );
    let pred_text = String::from_utf8(row_pred).expect("ascii");
    let mut out_pred = [EMPTY_EOP; 2];
    assert_eq!(
        parse_finals2000a_into(
            pred_text.as_bytes(),
            &mut out_pred,
            EopParseOptions::default(),
            "reject-pred",
        )
        .map(|p| p.len()),
        Err(EopError::PredictionNotAllowed)
    );
    let allow = EopParseOptions {
        predictions: PredictionPolicy::Allow,
        ..EopParseOptions::default()
    };
    let parsed = parse_finals2000a_into(pred_text.as_bytes(), &mut out_pred, allow, "allow-pred")
        .expect("allow predicted");
    assert_eq!(parsed.meta().predicted_rows, 1);
    assert_close(parsed.samples()[0].xp, 0.1 * DAS2R, 1e-18, "pred xp");
}

#[test]
fn finals_partial_cip_and_malformed_rows() {
    let mut r1 = finals_line(13, 4, 2, 56_384);
    finals_a(&mut r1, "I", 0.1, 0.2, "I", 0.1, Some(("I", 1.0, 1.0)));
    let mut r2 = finals_line(13, 4, 3, 56_385);
    finals_a(&mut r2, "I", 0.1, 0.2, "I", 0.1, None);
    let text = format!(
        "{}\n{}",
        String::from_utf8(r1).expect("ascii"),
        String::from_utf8(r2).expect("ascii")
    );
    let mut out = [EMPTY_EOP; 4];
    assert_eq!(
        parse_finals2000a_into(
            text.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "partial",
        )
        .map(|p| p.len()),
        Err(EopError::PartialCipOffsets)
    );

    let mut incomplete = finals_line(13, 4, 2, 56_384);
    finals_a(&mut incomplete, "I", 0.1, 0.2, "I", 0.1, None);
    // Clear the xp field.
    for byte in &mut incomplete[18..27] {
        *byte = b' ';
    }
    let text = String::from_utf8(incomplete).expect("ascii");
    assert_eq!(
        parse_finals2000a_into(
            text.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "incomplete",
        )
        .map(|p| p.len()),
        Err(EopError::IncompleteRow)
    );

    // Partially filled B block.
    let mut partial_b = finals_line(13, 4, 2, 56_384);
    finals_a(&mut partial_b, "I", 0.1, 0.2, "I", 0.1, None);
    put(&mut partial_b, 135, 144, "0.100000");
    let text = String::from_utf8(partial_b).expect("ascii");
    assert_eq!(
        parse_finals2000a_into(
            text.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "partial-b",
        )
        .map(|p| p.len()),
        Err(EopError::IncompleteRow)
    );
}

#[test]
fn finals_validation_limits_and_calendar() {
    let mut out = [EMPTY_EOP; 4];
    let base = {
        let mut row = finals_line(13, 4, 2, 56_384);
        finals_a(&mut row, "I", 0.1, 0.2, "I", 0.1, None);
        String::from_utf8(row).expect("ascii")
    };

    // Headers, blank lines and comments before data are accepted.
    let with_headers = format!("# comment\n\nMJD YEAR\n{base}\n");
    assert!(
        parse_finals2000a_into(
            with_headers.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "headers",
        )
        .is_ok()
    );
    // Comments after data are not data and are rejected.
    let trailing_comment = format!("{base}\n# trailing\n");
    assert_eq!(
        parse_finals2000a_into(
            trailing_comment.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "trailing",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidFormat)
    );

    // Duplicate and decreasing MJD.
    let dup = format!("{base}\n{base}");
    assert_eq!(
        parse_finals2000a_into(dup.as_bytes(), &mut out, EopParseOptions::default(), "dup",)
            .map(|p| p.len()),
        Err(EopError::DuplicateEpoch)
    );
    let mut prev = finals_line(13, 4, 3, 56_385);
    finals_a(&mut prev, "I", 0.1, 0.2, "I", 0.1, None);
    let prev_text = String::from_utf8(prev).expect("ascii");
    let decreasing = format!("{prev_text}\n{base}");
    assert_eq!(
        parse_finals2000a_into(
            decreasing.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "decreasing",
        )
        .map(|p| p.len()),
        Err(EopError::NotMonotonic)
    );

    // Gap of two days is rejected with default max_gap_mjd=1.
    let mut later = finals_line(13, 4, 4, 56_386);
    finals_a(&mut later, "I", 0.1, 0.2, "I", 0.1, None);
    let later_text = String::from_utf8(later).expect("ascii");
    let gap = format!("{base}\n{later_text}");
    assert_eq!(
        parse_finals2000a_into(gap.as_bytes(), &mut out, EopParseOptions::default(), "gap",)
            .map(|p| p.len()),
        Err(EopError::GapTooLarge)
    );
    let allow_gap = EopParseOptions {
        max_gap_mjd: 2,
        ..EopParseOptions::default()
    };
    assert!(parse_finals2000a_into(gap.as_bytes(), &mut out, allow_gap, "gap-ok").is_ok());

    // Calendar mismatch.
    let mut bad_date = finals_line(13, 4, 3, 56_384);
    finals_a(&mut bad_date, "I", 0.1, 0.2, "I", 0.1, None);
    let bad_date_text = String::from_utf8(bad_date).expect("ascii");
    assert_eq!(
        parse_finals2000a_into(
            bad_date_text.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "bad-date",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidCalendar)
    );

    // Out of physical range (xp > 1 arcsec) and non-finite value.
    let mut out_of_range = finals_line(13, 4, 2, 56_384);
    finals_a(&mut out_of_range, "I", 2.0, 0.2, "I", 0.1, None);
    let text = String::from_utf8(out_of_range).expect("ascii");
    assert_eq!(
        parse_finals2000a_into(
            text.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "range",
        )
        .map(|p| p.len()),
        Err(EopError::OutOfRange)
    );
    let mut nonfinite = finals_line(13, 4, 2, 56_384);
    finals_a(&mut nonfinite, "I", f64::NAN, 0.2, "I", 0.1, None);
    let text = String::from_utf8(nonfinite).expect("ascii");
    assert_eq!(
        parse_finals2000a_into(text.as_bytes(), &mut out, EopParseOptions::default(), "nan",)
            .map(|p| p.len()),
        Err(EopError::NonFinite)
    );

    // Invalid UTF-8, long line, too many lines, input too large, id,
    // capacity and empty input.
    assert_eq!(
        parse_finals2000a_into(b"\xff", &mut out, EopParseOptions::default(), "utf8")
            .map(|p| p.len()),
        Err(EopError::InvalidUtf8)
    );
    let long = " ".repeat(513);
    assert_eq!(
        parse_finals2000a_into(
            long.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "long"
        )
        .map(|p| p.len()),
        Err(EopError::LineTooLong)
    );
    let one_line = EopParseOptions {
        max_rows: 1,
        ..EopParseOptions::default()
    };
    assert_eq!(
        parse_finals2000a_into(
            format!("{base}\n{base}\n").as_bytes(),
            &mut out,
            one_line,
            "rows",
        )
        .map(|p| p.len()),
        Err(EopError::TooManyLines)
    );
    let tiny = EopParseOptions {
        max_bytes: 4,
        ..EopParseOptions::default()
    };
    assert_eq!(
        parse_finals2000a_into(base.as_bytes(), &mut out, tiny, "bytes").map(|p| p.len()),
        Err(EopError::InputTooLarge)
    );
    assert_eq!(
        parse_finals2000a_into(base.as_bytes(), &mut out, EopParseOptions::default(), "")
            .map(|p| p.len()),
        Err(EopError::MissingId)
    );
    let mut empty_out: [EopSample; 0] = [];
    assert_eq!(
        parse_finals2000a_into(
            base.as_bytes(),
            &mut empty_out,
            EopParseOptions::default(),
            "cap",
        )
        .map(|p| p.len()),
        Err(EopError::CapacityTooSmall)
    );
    assert_eq!(
        parse_finals2000a_into(&[], &mut out, EopParseOptions::default(), "empty").map(|p| p.len()),
        Err(EopError::EmptyTable)
    );
    // Header limit is inclusive.
    let zero_headers = EopParseOptions {
        max_header_lines: 0,
        ..EopParseOptions::default()
    };
    assert_eq!(
        parse_finals2000a_into(
            format!("# header\n{base}").as_bytes(),
            &mut out,
            zero_headers,
            "hdr",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidFormat)
    );
    // Invalid / unknown alphabetic header.
    assert_eq!(
        parse_finals2000a_into(
            format!("garbage\n{base}").as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "garbage",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidFormat)
    );
}

#[test]
fn finals_leap_second_boundary_keeps_ut1_continuous() {
    let mut r1 = finals_line(16, 12, 31, 57_753);
    finals_a(&mut r1, "I", 0.1, 0.2, "I", 0.5, Some(("I", 1.0, 2.0)));
    let mut r2 = finals_line(17, 1, 1, 57_754);
    finals_a(&mut r2, "I", 0.1, 0.2, "I", 1.5, Some(("I", 1.0, 2.0)));
    let mut r3 = finals_line(17, 1, 2, 57_755);
    finals_a(&mut r3, "I", 0.1, 0.2, "I", 1.5, Some(("I", 1.0, 2.0)));
    let text = format!(
        "{}\n{}\n{}",
        String::from_utf8(r1).expect("ascii"),
        String::from_utf8(r2).expect("ascii"),
        String::from_utf8(r3).expect("ascii")
    );
    let mut out = [EMPTY_EOP; 4];
    let parsed = parse_finals2000a_into(
        text.as_bytes(),
        &mut out,
        EopParseOptions::default(),
        "leap-day",
    )
    .expect("parse leap boundary");
    assert_eq!(parsed.samples()[0].ut1_minus_utc, 0.5);
    assert_eq!(parsed.samples()[1].ut1_minus_utc, 1.5);
    assert_eq!(parsed.samples()[2].ut1_minus_utc, 1.5);
    let eop = parsed.table().expect("table");
    let leap = LeapTable::iers();
    let before = Epoch::<Utc>::parse_utc_iso8601("2016-12-31T23:59:60.5Z", &leap)
        .expect("leap second")
        .to_tai(&leap)
        .expect("TAI");
    let after = Epoch::<Utc>::parse_utc_iso8601("2017-01-01T00:00:00.5Z", &leap)
        .expect("after leap")
        .to_tai(&leap)
        .expect("TAI");
    let eop_before = eop.at(before, &leap).expect("EOP at leap second");
    let eop_after = eop.at(after, &leap).expect("EOP after leap second");
    let dt_ut1 = eop_after
        .ut1_at(after)
        .difference(eop_before.ut1_at(before))
        .expect("dt")
        .to_seconds();
    assert_close(dt_ut1, 1.0, 1e-9, "UT1 continuity over leap second");
}

#[test]
fn c04_units_sampling_and_validation() {
    let mut out = [EMPTY_EOP; 4];
    let line0 = c04_line(
        2013,
        4,
        2,
        0,
        "56384.00",
        0.123_456,
        -0.1,
        0.155_067_5,
        0.05,
        -0.04,
        0,
    );
    let parsed = parse_c04_into(
        line0.as_bytes(),
        &mut out,
        EopParseOptions::default(),
        "c04-test",
    )
    .expect("parse c04");
    let sample = parsed.samples()[0];
    assert_eq!(sample.mjd_utc, 56_384);
    // C04 x,y,dX,dY are arcseconds (dX/dY NOT mas).
    assert_close(sample.xp, 0.123_456 * DAS2R, 1e-18, "c04 xp");
    assert_close(sample.yp, -0.1 * DAS2R, 1e-18, "c04 yp");
    assert_close(sample.ut1_minus_utc, 0.155_067_5, 1e-15, "c04 ut1");
    assert_close(sample.dx, 0.05 * DAS2R, 1e-18, "c04 dx");
    assert_close(sample.dy, -0.04 * DAS2R, 1e-18, "c04 dy");
    assert!(parsed.meta().has_cip_offsets);

    // 21 columns (13 values + 8 error columns) accepted.
    let line21 = c04_line(2013, 4, 2, 0, "56384.00", 0.05, 0.02, 0.1, 0.01, 0.02, 8);
    let mut out21 = [EMPTY_EOP; 2];
    assert!(
        parse_c04_into(
            line21.as_bytes(),
            &mut out21,
            EopParseOptions::default(),
            "c04-21",
        )
        .is_ok()
    );

    // HH=12 rejected as unsupported sampling.
    let line12 = c04_line(2013, 4, 2, 12, "56384.50", 0.05, 0.02, 0.1, 0.01, 0.02, 0);
    assert_eq!(
        parse_c04_into(
            line12.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "c04-12h",
        )
        .map(|p| p.len()),
        Err(EopError::UnsupportedSampling)
    );

    // Wrong field counts (14 or 20).
    let line14 = c04_line(2013, 4, 2, 0, "56384.00", 0.05, 0.02, 0.1, 0.01, 0.02, 1);
    assert_eq!(
        parse_c04_into(
            line14.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "c04-14",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidFormat)
    );
    let line20 = c04_line(2013, 4, 2, 0, "56384.00", 0.05, 0.02, 0.1, 0.01, 0.02, 7);
    assert_eq!(
        parse_c04_into(
            line20.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "c04-20",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidFormat)
    );

    // Calendar mismatch and out-of-range dX.
    let wrong_mjd = c04_line(2013, 4, 3, 0, "56384.00", 0.05, 0.02, 0.1, 0.01, 0.02, 0);
    assert_eq!(
        parse_c04_into(
            wrong_mjd.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "c04-date",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidCalendar)
    );
    let bad_range = c04_line(2013, 4, 2, 0, "56384.00", 0.05, 0.02, 0.1, 0.2, 0.02, 0);
    assert_eq!(
        parse_c04_into(
            bad_range.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "c04-range",
        )
        .map(|p| p.len()),
        Err(EopError::OutOfRange)
    );
    // Duplicate and gap.
    let line1 = c04_line(2013, 4, 3, 0, "56385.00", 0.05, 0.02, 0.1, 0.01, 0.02, 0);
    let dup = format!("{line0}\n{line0}");
    assert_eq!(
        parse_c04_into(
            dup.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "c04-dup"
        )
        .map(|p| p.len()),
        Err(EopError::DuplicateEpoch)
    );
    let ok_two = format!("{line0}\n{line1}");
    assert!(
        parse_c04_into(
            ok_two.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "c04-two",
        )
        .is_ok()
    );
    let line3 = c04_line(2013, 4, 4, 0, "56386.00", 0.05, 0.02, 0.1, 0.01, 0.02, 0);
    let gap = format!("{line0}\n{line3}");
    assert_eq!(
        parse_c04_into(
            gap.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "c04-gap"
        )
        .map(|p| p.len()),
        Err(EopError::GapTooLarge)
    );
    // Comments and empty.
    assert!(
        parse_c04_into(
            format!("# header\n{line0}").as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "c04-comment",
        )
        .is_ok()
    );
    assert_eq!(
        parse_c04_into(&[], &mut out, EopParseOptions::default(), "c04-empty").map(|p| p.len()),
        Err(EopError::EmptyTable)
    );
}

#[test]
fn leap_seconds_list_values_and_errors() {
    let input = "# comment\n$ expires\n#@ directive\n2272060800 10  # 1 Jan 1972\n2287785600 11 # 1 Jul 1972\n3692217600 37 # 1 Jan 2017\n";
    let mut out = [EMPTY_LEAP; 4];
    let parsed = parse_leap_seconds_into(
        input.as_bytes(),
        &mut out,
        EopParseOptions::default(),
        "leap-test",
    )
    .expect("leap list");
    let entries = parsed.entries();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].mjd, 41_317);
    assert_eq!(entries[0].offset_at_ref, 10.0);
    assert_eq!(entries[0].rate_per_day, 0.0);
    assert_eq!(entries[0].ref_mjd, entries[0].mjd);
    assert_eq!(entries[1].mjd, 41_499);
    assert_eq!(entries[1].offset_at_ref, 11.0);
    assert_eq!(entries[2].mjd, 57_754);
    assert_eq!(entries[2].offset_at_ref, 37.0);
    assert_eq!(parsed.first_mjd(), 41_317);
    assert_eq!(parsed.last_mjd(), 57_754);
    // The 11 -> 37 jump is rejected by LeapTable::new, not the parser.
    assert!(parsed.table().is_err());

    // A valid constant-step table with only the first two entries.
    let valid = "2272060800 10\n2287785600 11\n";
    let mut out2 = [EMPTY_LEAP; 2];
    let parsed = parse_leap_seconds_into(
        valid.as_bytes(),
        &mut out2,
        EopParseOptions::default(),
        "leap-valid",
    )
    .expect("valid leap");
    assert_eq!(parsed.len(), 2);
    assert!(parsed.table().is_ok());

    let mut out = [EMPTY_LEAP; 4];
    // Non-0h NTP time.
    assert_eq!(
        parse_leap_seconds_into(
            b"2272060801 10\n",
            &mut out,
            EopParseOptions::default(),
            "id",
        )
        .map(|p| p.len()),
        Err(EopError::UnsupportedSampling)
    );
    // Duplicate and non-monotonic.
    assert_eq!(
        parse_leap_seconds_into(
            b"2272060800 10\n2272060800 11\n",
            &mut out,
            EopParseOptions::default(),
            "id",
        )
        .map(|p| p.len()),
        Err(EopError::DuplicateEpoch)
    );
    assert_eq!(
        parse_leap_seconds_into(
            b"2287785600 11\n2272060800 10\n",
            &mut out,
            EopParseOptions::default(),
            "id",
        )
        .map(|p| p.len()),
        Err(EopError::NotMonotonic)
    );
    // Out of range offset and malformed rows.
    assert_eq!(
        parse_leap_seconds_into(
            b"2272060800 101\n",
            &mut out,
            EopParseOptions::default(),
            "id",
        )
        .map(|p| p.len()),
        Err(EopError::OutOfRange)
    );
    assert_eq!(
        parse_leap_seconds_into(b"2272060800\n", &mut out, EopParseOptions::default(), "id",)
            .map(|p| p.len()),
        Err(EopError::InvalidFormat)
    );
    assert_eq!(
        parse_leap_seconds_into(
            b"2272060800 10 extra\n",
            &mut out,
            EopParseOptions::default(),
            "id",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidFormat)
    );
    assert_eq!(
        parse_leap_seconds_into(
            b"# only comments\n",
            &mut out,
            EopParseOptions::default(),
            "id"
        )
        .map(|p| p.len()),
        Err(EopError::EmptyTable)
    );
}

#[test]
fn leap_seconds_accepts_tabs_in_85_line_header_but_keeps_data_strict() {
    assert_eq!(EopParseOptions::default().max_header_lines, 256);
    let mut input = String::new();
    for index in 0..85 {
        match index {
            0 => input.push_str("#\tATOMIC TIME\n"),
            1 => {
                input.push_str("#\tCoordinated Universal Time (UTC) is the reference time scale\n")
            }
            2 => input.push_str("#    \tCOPYRIGHT STATUS OF THIS FILE\n"),
            3 => input.push_str("#$\t3992312697\n"),
            4 => input.push_str("#@\t4023129600\n"),
            5 => input.push_str("#\n"),
            6 => input.push_str("#\t\n"),
            _ => {
                input.push_str("#\tcomment line ");
                input.push_str(&index.to_string());
                input.push('\n');
            }
        }
    }
    input.push_str("2272060800      10      # 1 Jan 1972\n");
    input.push_str("2287785600      11      # 1 Jul 1972\n");
    input.push_str("2303683200      12      # 1 Jan 1973\n");
    input.push_str("#\n#\thash block trailer\n#h\ta9bad145 84c31c70\n");

    let mut out = [EMPTY_LEAP; 4];
    let parsed = parse_leap_seconds_into(
        input.as_bytes(),
        &mut out,
        EopParseOptions::default(),
        "official-shape",
    )
    .expect("85-line header with tabs");
    assert_eq!(parsed.len(), 3);
    assert_eq!(parsed.entries()[0].mjd, 41_317);
    assert_eq!(parsed.entries()[0].offset_at_ref, 10.0);
    assert_eq!(parsed.entries()[1].mjd, 41_499);
    assert_eq!(parsed.entries()[1].offset_at_ref, 11.0);
    assert_eq!(parsed.entries()[2].mjd, 41_683);
    assert_eq!(parsed.entries()[2].offset_at_ref, 12.0);
    assert_eq!(parsed.first_mjd(), 41_317);
    assert_eq!(parsed.last_mjd(), 41_683);
    assert!(parsed.table().is_ok());

    // The old 64-line limit still rejects the same input when configured.
    let old_limit = EopParseOptions {
        max_header_lines: 64,
        ..EopParseOptions::default()
    };
    assert_eq!(
        parse_leap_seconds_into(input.as_bytes(), &mut out, old_limit, "old-limit")
            .map(|p| p.len()),
        Err(EopError::InvalidFormat)
    );

    // The new default (256) remains an enforced bound.
    let mut too_many = String::new();
    for _ in 0..=EopParseOptions::default().max_header_lines {
        too_many.push_str("#\theader\n");
    }
    too_many.push_str("2272060800 10\n");
    assert_eq!(
        parse_leap_seconds_into(
            too_many.as_bytes(),
            &mut out,
            EopParseOptions::default(),
            "too-many-headers",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidFormat)
    );

    // Data rows remain strict: tabs and other ASCII controls are rejected,
    // including inside an inline comment on a data row.
    for bad in [
        "2272060800\t10\n",
        "2272060800 10 #\tcomment\n",
        "2272060800 10\n#\0comment\n",
        "# bad\0header\n2272060800 10\n",
    ] {
        assert_eq!(
            parse_leap_seconds_into(
                bad.as_bytes(),
                &mut out,
                EopParseOptions::default(),
                "strict",
            )
            .map(|p| p.len()),
            Err(EopError::InvalidFormat),
            "bad input {bad:?} must be rejected"
        );
    }
}

#[test]
fn leap_seconds_real_format_compact_fixture() {
    // Compact fixture in the layout of the official IERS/NIST
    // `leap-seconds.list`: 85 header/comment lines with tab indentation,
    // `#`/`#@`/`#$` directive lines, fixed data rows and a trailing hash block.
    // The full official file is not vendored.
    let mut fixture = String::new();
    for index in 0..85 {
        match index {
            0 => fixture.push_str("#\tATOMIC TIME\n"),
            1 => fixture.push_str("#\tCoordinated Universal Time (UTC)\n"),
            10 => fixture.push_str("#\tLEAP SECOND\n"),
            40 => fixture.push_str("#\tCOPYRIGHT STATUS OF THIS FILE\n"),
            50 => fixture.push_str("#$\t3992312697\n"),
            51 => fixture.push_str("#@\t4023129600\n"),
            52 => fixture.push_str("#\tNTP Time      DTAI    Day Month Year\n"),
            53 => fixture.push_str("#\n"),
            _ => fixture.push_str("#\tIERS/NIST leap-second header line\n"),
        }
    }
    fixture.push_str("2272060800      10      # 1 Jan 1972\n");
    fixture.push_str("2287785600      11      # 1 Jul 1972\n");
    fixture.push_str("2303683200      12      # 1 Jan 1973\n");
    fixture.push_str("#\n#\thash code trailer\n#h\ta9bad145 84c31c70 758402aa\n");

    let mut out = [EMPTY_LEAP; 4];
    let parsed = parse_leap_seconds_into(
        fixture.as_bytes(),
        &mut out,
        EopParseOptions::default(),
        "leap-seconds",
    )
    .expect("real-format fixture");
    assert_eq!(parsed.len(), 3);
    assert_eq!(parsed.id(), "leap-seconds");
    let offsets: Vec<f64> = parsed.entries().iter().map(|e| e.offset_at_ref).collect();
    assert_eq!(offsets, vec![10.0, 11.0, 12.0]);
    assert_eq!(parsed.first_mjd(), 41_317);
    assert_eq!(parsed.last_mjd(), 41_683);
    assert!(parsed.table().is_ok());
}

#[test]
fn finals_c04_and_tai_utc_allow_tabs_only_in_comments_and_headers() {
    let mut out_eop = [EMPTY_EOP; 4];
    let mut row = finals_line(13, 4, 2, 56_384);
    finals_a(&mut row, "I", 0.1, 0.2, "I", 0.1, None);
    let row_text = String::from_utf8(row).expect("ascii");

    // finals2000A: tab-indented comments and header rows are accepted.
    let finals_header = format!("#\tfinals comment\nMJD\tYEAR\tXP\tYP\n\n{row_text}\n");
    let parsed = parse_finals2000a_into(
        finals_header.as_bytes(),
        &mut out_eop,
        EopParseOptions::default(),
        "finals-tabs",
    )
    .expect("tabs in finals header");
    assert_eq!(parsed.len(), 1);
    // Data rows remain strict (tab in the padding area or trailing).
    let finals_bad_data = format!("{row_text}\t\n");
    assert_eq!(
        parse_finals2000a_into(
            finals_bad_data.as_bytes(),
            &mut out_eop,
            EopParseOptions::default(),
            "finals-tab-data",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidFormat)
    );
    // Trailing comments after data are still rejected.
    let finals_trailing = format!("{row_text}\n#\tcomment\n");
    assert_eq!(
        parse_finals2000a_into(
            finals_trailing.as_bytes(),
            &mut out_eop,
            EopParseOptions::default(),
            "finals-trailing",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidFormat)
    );

    // EOP 20 C04: tab-indented comments are accepted; data rejects tabs.
    let line0 = c04_line(2013, 4, 2, 0, "56384.00", 0.05, 0.02, 0.1, 0.01, 0.02, 0);
    let c04_header = format!("#\tEOP 20 C04 header\n# format ...\n\n{line0}\n");
    let parsed = parse_c04_into(
        c04_header.as_bytes(),
        &mut out_eop,
        EopParseOptions::default(),
        "c04-tabs",
    )
    .expect("tabs in c04 header");
    assert_eq!(parsed.len(), 1);
    let c04_bad_data = format!("{line0}\t\n");
    assert_eq!(
        parse_c04_into(
            c04_bad_data.as_bytes(),
            &mut out_eop,
            EopParseOptions::default(),
            "c04-tab-data",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidFormat)
    );
    let c04_bad_comment = format!("{line0}\n#\0bad\n");
    assert_eq!(
        parse_c04_into(
            c04_bad_comment.as_bytes(),
            &mut out_eop,
            EopParseOptions::default(),
            "c04-bad-comment",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidFormat)
    );

    // tai-utc.dat: tab-indented comments are accepted; data rejects tabs.
    let mut out_leap = [EMPTY_LEAP; 4];
    let dat = "#\tUSNO/IERS tai-utc.dat synthetic fixture\n#\tcomment\n 1972 JAN  1 JD 2441317.5 TAI-UTC= 10.0 S + (MJD - 2441317.5) X 0.0 S\n";
    let parsed = parse_leap_dat_into(
        dat.as_bytes(),
        &mut out_leap,
        EopParseOptions::default(),
        "dat-tabs",
    )
    .expect("tabs in tai-utc comments");
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed.entries()[0].mjd, 41_317);
    let dat_bad = "1972 JAN  1 JD 2441317.5 TAI-UTC= 10.0 S\t + (MJD - 2441317.5) X 0.0 S\n";
    assert_eq!(
        parse_leap_dat_into(
            dat_bad.as_bytes(),
            &mut out_leap,
            EopParseOptions::default(),
            "dat-tab-data",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidFormat)
    );
}

#[test]
fn tai_utc_dat_drift_and_steps() {
    let input = "\
# USNO tai-utc.dat synthetic fixture
 1961 JAN  1 JD 2437300.5 TAI-UTC= 1.4228180 S + (MJD - 37300.) X 0.001296 S
 1972 JAN  1 JD 2441317.5 TAI-UTC= 10.0 S + (MJD - 2441317.5) X 0.0 S
 1972 JUL  1 JD 2441499.5 TAI-UTC= 11.0 S + (MJD - 2441499.5) X 0.0 S
 2017 JAN  1 JD 2457754.5 TAI-UTC= 37.0 S + (MJD - 57754.) X 0.0 S
";
    let mut out = [EMPTY_LEAP; 6];
    let parsed = parse_leap_dat_into(
        input.as_bytes(),
        &mut out,
        EopParseOptions::default(),
        "dat-test",
    )
    .expect("tai-utc.dat");
    let entries = parsed.entries();
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0].mjd, 37_300);
    assert_eq!(entries[0].ref_mjd, 37_300);
    assert_close(entries[0].offset_at_ref, 1.4228180, 1e-15, "1961 offset");
    assert_close(entries[0].rate_per_day, 0.001296, 1e-15, "1961 rate");
    assert_eq!(entries[1].mjd, 41_317);
    assert_eq!(entries[1].ref_mjd, 41_317);
    assert_eq!(entries[1].offset_at_ref, 10.0);
    assert_eq!(entries[1].rate_per_day, 0.0);
    assert_eq!(entries[2].mjd, 41_499);
    assert_eq!(entries[2].offset_at_ref, 11.0);
    assert_eq!(entries[3].mjd, 57_754);
    assert_eq!(entries[3].offset_at_ref, 37.0);
    assert_eq!(entries[3].ref_mjd, 57_754);
    // Constant entries pass, but the last 11->37 jump makes table invalid.
    assert!(parsed.table().is_err());

    // JD reference conversion for a drift entry, optional time token and
    // no drift block.
    let input2 = "\
1961 JAN 1 00:00:00 TAI-UTC= 1.5 S\n
1961 JAN 2 JD 2437301.5 TAI-UTC= 1.4 S + (JD - 2437301.5) X 0.001 S\n
";
    let mut out2 = [EMPTY_LEAP; 4];
    let parsed2 = parse_leap_dat_into(
        input2.as_bytes(),
        &mut out2,
        EopParseOptions::default(),
        "dat2",
    )
    .expect("dat2");
    assert_eq!(parsed2.len(), 2);
    assert_eq!(parsed2.entries()[0].ref_mjd, parsed2.entries()[0].mjd);
    assert_eq!(parsed2.entries()[0].rate_per_day, 0.0);
    assert_eq!(parsed2.entries()[1].ref_mjd, 37_301);
    assert_eq!(parsed2.entries()[1].rate_per_day, 0.001);

    let mut out = [EMPTY_LEAP; 4];
    // Bad date / malformed / out-of-range / duplicate.
    assert_eq!(
        parse_leap_dat_into(
            b"1972 FOO 1 TAI-UTC= 10.0 S\n",
            &mut out,
            EopParseOptions::default(),
            "id",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidCalendar)
    );
    assert_eq!(
        parse_leap_dat_into(
            b"1972 JAN 1 garbage\n",
            &mut out,
            EopParseOptions::default(),
            "id",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidFormat)
    );
    assert_eq!(
        parse_leap_dat_into(
            b"1972 JAN 1 TAI-UTC= 101.0 S\n",
            &mut out,
            EopParseOptions::default(),
            "id",
        )
        .map(|p| p.len()),
        Err(EopError::OutOfRange)
    );
    let dup = "1972 JAN 1 TAI-UTC= 10.0 S\n1972 JAN 1 TAI-UTC= 10.0 S\n";
    assert_eq!(
        parse_leap_dat_into(dup.as_bytes(), &mut out, EopParseOptions::default(), "id")
            .map(|p| p.len()),
        Err(EopError::DuplicateEpoch)
    );
    // JD mismatch with calendar date.
    assert_eq!(
        parse_leap_dat_into(
            b"1972 JAN 1 JD 2441318.5 TAI-UTC= 10.0 S\n",
            &mut out,
            EopParseOptions::default(),
            "id",
        )
        .map(|p| p.len()),
        Err(EopError::InvalidCalendar)
    );
    assert_eq!(
        parse_leap_dat_into(b"# empty\n", &mut out, EopParseOptions::default(), "id")
            .map(|p| p.len()),
        Err(EopError::EmptyTable)
    );
}

#[test]
fn parsers_do_not_panic_on_arbitrary_mutated_or_truncated_input() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let seed_row = {
        let mut row = finals_line(13, 4, 2, 56_384);
        finals_a(&mut row, "I", 0.1, 0.2, "I", 0.1, Some(("I", 1.0, 2.0)));
        let mut s = String::from_utf8(row).expect("ascii");
        s.push('\n');
        s
    };
    let seed_c04 = format!(
        "{}\n",
        c04_line(2013, 4, 2, 0, "56384.00", 0.05, 0.02, 0.1, 0.01, 0.02, 8)
    );
    let seed_leap = "2272060800 10\n2287785600 11\n";
    let seed_dat = "1961 JAN  1 JD 2437300.5 TAI-UTC= 1.4228180 S + (MJD - 37300.) X 0.001296 S\n";

    let mut state = 0x1234_5678_u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };

    let mut eop_buf = [EMPTY_EOP; 16];
    let mut leap_buf = [EMPTY_LEAP; 16];
    let opts = EopParseOptions::default();

    let check_all = |bytes: &[u8], eop_buf: &mut [EopSample], leap_buf: &mut [LeapEntry]| {
        let r1 = catch_unwind(AssertUnwindSafe(|| {
            let _ = parse_finals2000a_into(bytes, eop_buf, opts, "fuzz");
        }));
        assert!(r1.is_ok(), "finals parser panicked on {:?}", bytes);
        let r2 = catch_unwind(AssertUnwindSafe(|| {
            let _ = parse_c04_into(bytes, eop_buf, opts, "fuzz");
        }));
        assert!(r2.is_ok(), "c04 parser panicked on {:?}", bytes);
        let r3 = catch_unwind(AssertUnwindSafe(|| {
            let _ = parse_leap_seconds_into(bytes, leap_buf, opts, "fuzz");
        }));
        assert!(r3.is_ok(), "leap parser panicked on {:?}", bytes);
        let r4 = catch_unwind(AssertUnwindSafe(|| {
            let _ = parse_leap_dat_into(bytes, leap_buf, opts, "fuzz");
        }));
        assert!(r4.is_ok(), "dat parser panicked on {:?}", bytes);
    };

    // Random byte strings of various lengths.
    for len in [0_usize, 1, 2, 7, 16, 63, 64, 127, 255] {
        for _ in 0..12 {
            let mut data = vec![0_u8; len];
            for byte in &mut data {
                *byte = (next() & 0xff) as u8;
            }
            check_all(&data, &mut eop_buf, &mut leap_buf);
        }
    }

    // Truncations and single-byte mutations of valid synthetic fixtures.
    for seed in [seed_row.as_str(), seed_c04.as_str(), seed_leap, seed_dat] {
        let bytes = seed.as_bytes();
        for cut in 0..=bytes.len() {
            check_all(&bytes[..cut], &mut eop_buf, &mut leap_buf);
        }
        for index in 0..bytes.len() {
            for replacement in [0_u8, b'\n', b'#', b' ', b'N', 0xff] {
                let mut mutated = bytes.to_vec();
                mutated[index] = replacement;
                check_all(&mutated, &mut eop_buf, &mut leap_buf);
            }
        }
    }
}

#[cfg(feature = "std")]
mod std_wrappers {
    use super::*;
    use octant_observer::{EopFile, LeapFile};
    use std::path::PathBuf;

    fn temp_path(name: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!("octant-observer-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir.push(name);
        dir
    }

    #[test]
    fn owned_files_parse_and_read_with_limits() {
        let mut row = finals_line(13, 4, 2, 56_384);
        finals_a(&mut row, "I", 0.1, 0.2, "I", 0.1, None);
        let text = String::from_utf8(row).expect("ascii");
        let file = EopFile::parse_finals2000a(text.as_bytes(), EopParseOptions::default())
            .expect("EopFile");
        assert_eq!(file.samples().len(), 1);
        assert_eq!(file.meta().row_count, 1);
        assert!(file.id().starts_with("finals2000A-"));
        assert!(file.table().is_ok());

        let c04_text = c04_line(2013, 4, 2, 0, "56384.00", 0.05, 0.02, 0.1, 0.01, 0.02, 0);
        let c04 = EopFile::parse_c04(c04_text.as_bytes(), EopParseOptions::default())
            .expect("EopFile c04");
        assert!(c04.id().starts_with("eopc04-"));
        assert!(c04.table().is_ok());

        let leap = LeapFile::parse_leap_seconds(
            b"2272060800 10\n2287785600 11\n",
            EopParseOptions::default(),
        )
        .expect("LeapFile");
        assert_eq!(leap.entries().len(), 2);
        assert!(leap.id().starts_with("leap-seconds-"));
        assert!(leap.table().is_ok());

        let dat = LeapFile::parse_tai_utc_dat(
            b"1972 JAN 1 JD 2441317.5 TAI-UTC= 10.0 S + (MJD - 2441317.5) X 0.0 S\n",
            EopParseOptions::default(),
        )
        .expect("LeapFile dat");
        assert_eq!(dat.entries().len(), 1);

        let path = temp_path("finals2000A.all");
        std::fs::write(&path, text.as_bytes()).expect("write temp");
        let from_path =
            EopFile::from_path_finals2000a(&path, EopParseOptions::default()).expect("from path");
        assert_eq!(from_path.samples().len(), 1);

        let tiny = EopParseOptions {
            max_bytes: 10,
            ..EopParseOptions::default()
        };
        assert_eq!(
            EopFile::from_path_finals2000a(&path, tiny).map(|f| f.samples().len()),
            Err(EopError::InputTooLarge)
        );

        let leap_path = temp_path("leap-seconds.list");
        std::fs::write(&leap_path, b"2272060800 10\n").expect("write leap");
        let leap_from_path =
            LeapFile::from_path_leap_seconds(&leap_path, EopParseOptions::default())
                .expect("leap from path");
        assert_eq!(leap_from_path.entries().len(), 1);

        // Directory and missing path are typed errors.
        let missing = temp_path("does-not-exist");
        assert!(matches!(
            EopFile::from_path_finals2000a(&missing, EopParseOptions::default()),
            Err(EopError::Io(std::io::ErrorKind::NotFound))
        ));
        let dir = temp_path("");
        assert_eq!(
            EopFile::from_path_finals2000a(&dir, EopParseOptions::default())
                .map(|f| f.samples().len()),
            Err(EopError::NotRegularFile)
        );

        #[cfg(unix)]
        {
            let link = temp_path("link.all");
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(&path, &link).expect("symlink");
            assert_eq!(
                EopFile::from_path_finals2000a(&link, EopParseOptions::default())
                    .map(|f| f.samples().len()),
                Err(EopError::NotRegularFile)
            );
            let _ = std::fs::remove_file(&link);
        }
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&leap_path);
    }
}
