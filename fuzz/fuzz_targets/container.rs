#![no_main]
//! Generic container target: arbitrary bytes, with every accepted input on the
//! single supported layout (`format_version = 4`, `term_schema = 8`, 128-byte
//! sections, `OCTBANK4` analytical and `OCTNUM4` numerical banks, bank version
//! 4).

mod common;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    common::parse_and_walk(data);
});
