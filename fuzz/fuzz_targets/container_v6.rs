#![no_main]
//! ELP82B v6 target: the input is an edit script applied to `elp82b.octant`.
//!
//! The ELP82B v6 container covers 128-byte section records with
//! `term_schema = 9`, the 192-byte `OCTBANK5` header (`bank_version = 5`),
//! per-section bank offsets, 4..11 arguments, six source coefficients,
//! calibration fields, zero planes and the linear per-term perturbation banks.
//! Prefixes and field edits must fail with typed errors or walk safely; the
//! legacy v5 layout is rejected by the v6 parser.

mod common;

use libfuzzer_sys::fuzz_target;

const SEED: &[u8] = include_bytes!("../../data/elp82b/octant/elp82b.octant");

fuzz_target!(|data: &[u8]| {
    let edited = common::edit_seed(SEED, data);
    common::parse_and_walk(&edited);
});
