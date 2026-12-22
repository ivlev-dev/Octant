//! Property tests: arbitrary bytes, truncations and mutations of a valid
//! synthetic star catalog never panic; accessors on accepted bytes never panic.

mod support;

use std::panic::{AssertUnwindSafe, catch_unwind};

use octant_data::Verify;
use octant_stars::StarCatalog;
use support::{build_container, cohort_sample, layout, reseal};

fn walk_catalog(catalog: &StarCatalog<'_>) {
    let _ = catalog.bytes();
    let _ = catalog.bank().len();
    let _ = catalog.raw_bank().epoch_bounds();
    let _ = catalog.is_empty();
    let len = catalog.len();
    let probe = len.min(64);
    for index in 0..probe {
        let _ = catalog.get(index);
        let _ = catalog.entry(index);
    }
    let _ = catalog.entry(len);
    let _ = catalog.get(len);
    let _ = catalog.entry(usize::MAX);
    let mut iter = catalog.iter();
    let _ = iter.len();
    let _ = iter.size_hint();
    for _ in 0..probe {
        let _ = iter.next();
    }
    let _ = catalog.find_by_id(0);
    let _ = catalog.find_by_id(u64::MAX);
    let _ = catalog.find_by_id(32_349);
    let _ = catalog.resolve_id(32_349);
    let _ = catalog.epoch_bounds();
}

fn check_bytes(bytes: &[u8], verify: Verify) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let parsed = StarCatalog::from_bytes_with_verify(bytes, verify);
        if let Ok(catalog) = parsed {
            walk_catalog(&catalog);
        }
    }));
    assert!(result.is_ok(), "panic on {} bytes", bytes.len());
}

fn xorshift(state: &mut u64) -> u64 {
    let mut value = *state;
    value ^= value << 13;
    value ^= value >> 7;
    value ^= value << 17;
    *state = value;
    value
}

#[test]
fn every_truncation_is_rejected_without_panic() {
    let bytes = build_container(&cohort_sample());
    for length in 0..bytes.len() {
        check_bytes(&bytes[..length], Verify::HeaderOnly);
    }
    check_bytes(&bytes, Verify::Payload);
}

#[test]
fn arbitrary_bytes_never_panic() {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    for case in 0..512_u32 {
        let length = (xorshift(&mut state) as usize) % 640;
        let mut bytes = vec![0_u8; length];
        for byte in &mut bytes {
            *byte = (xorshift(&mut state) & 0xff) as u8;
        }
        check_bytes(
            &bytes,
            if case % 2 == 0 {
                Verify::HeaderOnly
            } else {
                Verify::Payload
            },
        );
    }
}

#[test]
fn mutations_of_a_valid_container_never_panic() {
    let valid = build_container(&cohort_sample());
    let mut state = 0x1234_5678_9abc_def0_u64;
    for case in 0..512_u32 {
        let mut bytes = valid.clone();
        let mutations = 1 + (xorshift(&mut state) as usize % 4);
        for _ in 0..mutations {
            let index = (xorshift(&mut state) as usize) % bytes.len();
            bytes[index] ^= (xorshift(&mut state) & 0xff) as u8;
        }
        if case % 3 == 0 {
            reseal(&mut bytes);
        }
        check_bytes(&bytes, Verify::HeaderOnly);
        if case % 4 == 0 {
            check_bytes(&bytes, Verify::Payload);
        }
        // Random prefix of the mutated container.
        let cut = (xorshift(&mut state) as usize) % (bytes.len() + 1);
        check_bytes(&bytes[..cut], Verify::HeaderOnly);
    }
}

#[test]
fn layout_is_consistent_for_small_catalogs() {
    for n in [1_usize, 2, 3, 7, 16] {
        let l = layout(n);
        assert_eq!(l.starts[0], 128);
        assert_eq!(l.astrometry_len % 64, 0);
        assert_eq!(l.name_pool_off, 128 + l.astrometry_len);
    }
}
