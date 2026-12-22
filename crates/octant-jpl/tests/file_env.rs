#![cfg(all(feature = "std", feature = "mmap"))]

mod support;

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

use octant_data::ids::NumericEncoding;
use octant_data::{DataRoot, LoadError, Verify};
use octant_jpl::{Body, File};
use support::{SectionSpec, assemble, enc1_bank, jd_from_et};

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

fn fixture() -> Vec<u8> {
    let bank = enc1_bank(
        1,
        0,
        0,
        0.0,
        1000.0,
        false,
        &[([vec![1.5], vec![0.0], vec![0.0]], None)],
    );
    let mut sections = vec![SectionSpec::new(
        1,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(1000.0),
        NumericEncoding::ChebUniformFixed,
        1,
        bank,
    )];
    assemble(&mut sections)
}

#[test]
fn file_open_verifies_payload_and_header_only_defers_it() {
    let dir = temp_dir("open");
    let path = dir.join("jpl_de.octant");
    let bytes = fixture();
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
        1.5
    );

    let lazy = File::open_with_verify(&root, Verify::HeaderOnly).unwrap();
    let ephemeris = lazy.ephemeris().unwrap();
    assert!(!lazy.payload_verified());
    assert_eq!(ephemeris.segment_count(), 1);
    lazy.verify_payload().unwrap();
    assert!(lazy.payload_verified());

    let mut bad = bytes.clone();
    bad[56] ^= 1;
    fs::write(&path, &bad).unwrap();
    let file = File::open(&root).unwrap();
    assert!(file.ephemeris().is_err());
    assert!(!file.payload_verified());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn explicit_path_outside_root_is_rejected() {
    let root_dir = temp_dir("root");
    let outside_dir = temp_dir("outside");
    let outside = outside_dir.join("jpl_de.octant");
    fs::write(&outside, fixture()).unwrap();
    let root = DataRoot::new(&root_dir).unwrap();
    assert!(matches!(
        File::open_path(&root, &outside),
        Err(LoadError::PathNotAllowed { .. })
    ));
    fs::remove_dir_all(&root_dir).unwrap();
    fs::remove_dir_all(&outside_dir).unwrap();
}
