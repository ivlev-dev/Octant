#![no_main]
//! Generic container target: arbitrary bytes, with every accepted input on the
//! single supported layout (`format_version = 3`, `term_schema = 6` revision 3,
//! `bank_version = 3`).

mod common;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    common::parse_and_walk(data);
});
