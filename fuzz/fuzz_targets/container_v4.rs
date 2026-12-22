#![no_main]
//! ELP82B target: the input is an edit script applied to `elp82b.octant`.
//!
//! The ELP82B v4 container covers 128-byte section records, the 192-byte
//! `OCTBANK4` header (`bank_version = 4`), per-section bank offsets, 4..11
//! arguments, six source coefficients, calibration fields, zero planes and the
//! linear per-term perturbation banks.

mod common;

use libfuzzer_sys::fuzz_target;

const SEED: &[u8] = include_bytes!("../../data/elp82b/octant/elp82b.octant");

fuzz_target!(|data: &[u8]| {
    let edited = common::edit_seed(SEED, data);
    common::parse_and_walk(&edited);
});
