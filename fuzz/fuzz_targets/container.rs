#![no_main]
//! Generic container target: every format version and term schema is reachable
//! from the seed corpus, including the schema-5 fixtures in `fuzz/seeds`.

mod common;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    common::parse_and_walk(data);
});
