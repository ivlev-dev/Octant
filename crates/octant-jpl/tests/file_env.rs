//! `File` loader contract: payload verification, deferred HeaderOnly mode and
//! path confinement (no environment mutation, so tests stay parallel-safe).

#![cfg(all(feature = "std", feature = "mmap"))]

mod support;

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

use octant_data::{DataRoot, LoadError, Verify};
use octant_jpl::{Body, Ephemeris, File};
use support::{TestGroup, TestRecord, build_container};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "octant-jpl-file-{}-{}-{}",
        std::process::id(),
        label,
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn fixture_bytes() -> Vec<u8> {
    build_container(&[TestGroup::new(
        1,
        0,
        1,
        0,
        vec![TestRecord::position(
            0.0,
            1000.0,
            [vec![1.0], vec![2.0], vec![3.0]],
        )],
    )])
}

#[test]
fn file_open_verifies_payload_and_header_only_defers_it() {
    let dir = temp_dir("open");
    let path = dir.join("jpl_de.octant");
    let bytes = fixture_bytes();
    fs::write(&path, &bytes).unwrap();
    let root = DataRoot::new(&dir).unwrap();

    let file = File::open(&root).unwrap();
    assert!(!file.payload_verified());
    let ephemeris = file.ephemeris().unwrap();
    assert!(file.payload_verified());
    assert_eq!(ephemeris.segment_count(), 1);
    assert_eq!(
        ephemeris
            .state_km(Body::MercuryBarycenter, octant_core::JulianDate::J2000)
            .unwrap()
            .position
            .x,
        1.0
    );

    let lazy = File::open_with_verify(&root, Verify::HeaderOnly).unwrap();
    let ephemeris = lazy.ephemeris().unwrap();
    assert!(!lazy.payload_verified());
    assert_eq!(ephemeris.segment_count(), 1);
    // A HeaderOnly handle still allows the deferred checksum check.
    lazy.verify_payload().unwrap();
    assert!(lazy.payload_verified());

    // Corrupt the checksum byte in the header: Payload mode must reject.
    let mut bad = bytes.clone();
    bad[56] ^= 1;
    fs::write(&path, &bad).unwrap();
    let file = File::open(&root).unwrap();
    assert!(file.ephemeris().is_err());
    assert!(!file.payload_verified());

    // Direct parsing also rejects and accepts HeaderOnly structurally.
    assert!(Ephemeris::from_bytes(&bad).is_err());
    assert!(Ephemeris::from_bytes_with_verify(&bad, Verify::HeaderOnly).is_ok());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn explicit_path_outside_root_is_rejected() {
    let root_dir = temp_dir("root");
    let outside_dir = temp_dir("outside");
    let outside = outside_dir.join("jpl_de.octant");
    fs::write(&outside, fixture_bytes()).unwrap();
    let root = DataRoot::new(&root_dir).unwrap();
    assert!(matches!(
        File::open_path(&root, &outside),
        Err(LoadError::PathNotAllowed { .. })
    ));
    fs::remove_dir_all(&root_dir).unwrap();
    fs::remove_dir_all(&outside_dir).unwrap();
}
