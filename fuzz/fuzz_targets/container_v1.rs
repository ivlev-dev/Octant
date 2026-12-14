#![no_main]
//! v1 target: the input is an edit script applied to `vsop87a.octant`.
//!
//! A valid v1 file is always the starting point, so the fuzzer reaches the
//! section table, the 24-byte term records and the payload checksum instead of
//! spending its budget rediscovering `OCTANT\0\0`. The truncation selector
//! exercises every structural prefix, including mmap-length truncations.

mod common;

use libfuzzer_sys::fuzz_target;

const SEED: &[u8] = include_bytes!("../../data/vsop87/octant/vsop87a.octant");

fuzz_target!(|data: &[u8]| {
    let edited = common::edit_seed(SEED, data);
    common::parse_and_walk(&edited);
});
