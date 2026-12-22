#![no_main]
//! EOP and leap-second parser targets.
//!
//! The allocation-free parsers in `octant-observer::eop` are a byte-level
//! trust boundary: arbitrary files from IERS/NOAA caches (or corrupted
//! downloads) must produce typed `EopError` values and never panic, loop
//! forever or write past the caller's fixed buffers. This target feeds the
//! same bytes to `parse_finals2000a_into`, `parse_c04_into`,
//! `parse_leap_seconds_into` and `parse_leap_dat_into` using stack-allocated
//! fixed-size output buffers and bounded parse limits.

use libfuzzer_sys::fuzz_target;
use octant_observer::{
    EopParseOptions, PredictionPolicy, parse_c04_into, parse_finals2000a_into, parse_leap_dat_into,
    parse_leap_seconds_into,
};
use octant_time::{EopSample, LeapEntry};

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

fuzz_target!(|data: &[u8]| {
    // Bounded limits keep per-input cost small while still exercising
    // prediction flags, header/comment classification and multi-row tables.
    // The parser's own `max_bytes` limit mirrors the default 64 MiB scale at
    // a fuzzing-friendly size.
    let opts = EopParseOptions {
        predictions: PredictionPolicy::Allow,
        max_bytes: 64 * 1024,
        max_rows: 512,
        max_gap_mjd: 10_000,
        max_header_lines: 256,
    };

    let mut eop = [EMPTY_EOP; 64];
    let mut leap = [EMPTY_LEAP; 64];

    if let Ok(parsed) = parse_finals2000a_into(data, &mut eop, opts, "fuzz") {
        let _ = parsed.table();
    }
    if let Ok(parsed) = parse_c04_into(data, &mut eop, opts, "fuzz") {
        let _ = parsed.table();
    }
    if let Ok(parsed) = parse_leap_seconds_into(data, &mut leap, opts, "fuzz") {
        let _ = parsed.table();
    }
    if let Ok(parsed) = parse_leap_dat_into(data, &mut leap, opts, "fuzz") {
        let _ = parsed.table();
    }
});
