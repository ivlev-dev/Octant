#![no_main]
//! v2 target: the input is an edit script applied to `elp82b.octant`.
//!
//! The ELP82B container covers 112-byte v2 section records, the 80-byte
//! `OCTBANK` SoA header, per-section bank offsets, 4..11 arguments, six source
//! coefficients, calibration fields and the optional period plane.

mod common;

use libfuzzer_sys::fuzz_target;

const SEED: &[u8] = include_bytes!("../../data/elp82b/octant/elp82b.octant");

fuzz_target!(|data: &[u8]| {
    let edited = common::edit_seed(SEED, data);
    common::parse_and_walk(&edited);
});
