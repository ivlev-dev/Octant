#![no_main]
//! Generic v6 container target: arbitrary bytes, with every accepted input on
//! the single supported layout (`format_version = 6`, `term_schema = 9`,
//! 128-byte sections, `OCTBANK5` analytical and `OCTNUM5` numerical banks,
//! bank version 5, optional `OCTEXT1` extensions and `OCTIDX1` index). Legacy
//! v5 bytes (`format_version = 5`, `term_schema = 8`, `OCTBANK4`/`OCTNUM4`)
//! are negative cases and must be rejected with `UnsupportedVersion`.

mod common;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    common::parse_and_walk(data);
});
