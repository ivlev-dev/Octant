#![no_main]
//! Generic container target: arbitrary bytes, with every accepted input on the
//! single supported layout (`format_version = 2`, `term_schema = 6` revision 2).

mod common;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    common::parse_and_walk(data);
});
