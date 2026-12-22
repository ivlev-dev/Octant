//! `std` file-loader tests for the star catalog.

#![cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]

mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use octant_data::{DataError, DataRoot, LoadError, Verify};
use octant_stars::{FILE_ENV, FILE_NAME, File, STAR_CATALOG_FILE_ENV, StarCatalog};
use support::{PAYLOAD_OFFSET, StarSpec, build_container, layout, wf64};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct TempFixture {
    dir: PathBuf,
    bytes: Vec<u8>,
}

impl TempFixture {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "octant-stars-file-{}-{}-{}",
            std::process::id(),
            label,
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        let bytes = build_container(&[StarSpec::new(32_349, 1.767_818_535_9, -0.291_699_374_8)
            .with_epoch(-3_196, 48_600.0)
            .with_name("HIP 32349")]);
        fs::write(dir.join(FILE_NAME), &bytes).expect("write fixture");
        Self { dir, bytes }
    }
}

impl Drop for TempFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn corrupt_payload_ra(bytes: &mut [u8]) {
    let ra_offset = PAYLOAD_OFFSET + layout(1).starts[1];
    wf64(bytes, ra_offset, 0.5);
}

fn assert_payload(catalog: &StarCatalog<'_>) {
    assert_eq!(catalog.len(), 1);
    assert_eq!(catalog.find_by_id(32_349).map(|e| e.index()), Some(0));
    assert_eq!(
        catalog.find_by_id(32_349).map(|e| e.name()),
        Some("HIP 32349")
    );
}

#[cfg(feature = "mmap")]
#[test]
fn mmap_loader_roundtrip_and_deferred_verify() {
    let fixture = TempFixture::new("mmap");
    let root = DataRoot::new(&fixture.dir).expect("root");
    let file = File::open(&root).expect("open bundled");
    assert_eq!(File::NAME, "stars.octant");
    assert_eq!(File::ENV, "OCTANT_STARS_FILE");
    assert_eq!(File::ALIAS_ENV, "OCTANT_STAR_CATALOG_FILE");
    assert_eq!(FILE_NAME, "stars.octant");
    assert_eq!(FILE_ENV, "OCTANT_STARS_FILE");
    assert_eq!(STAR_CATALOG_FILE_ENV, "OCTANT_STAR_CATALOG_FILE");
    assert!(!file.payload_verified());
    let catalog = file.catalog().expect("catalog");
    assert!(file.payload_verified());
    assert_payload(&catalog);
    assert_eq!(file.bytes(), fixture.bytes.as_slice());
    assert_eq!(file.root(), root.root());
    assert_eq!(file.verify_mode(), Verify::Payload);
    let from_file = StarCatalog::from_file(&file).expect("from_file");
    assert_payload(&from_file);
    file.verify_payload().expect("cached verification");

    let path = fixture.dir.join(FILE_NAME);
    let by_path = File::open_path(&root, &path).expect("open path");
    assert_payload(&by_path.catalog().expect("catalog path"));

    let lazy = File::open_with_verify(&root, Verify::HeaderOnly).expect("header only");
    assert!(!lazy.payload_verified());
    assert_payload(&lazy.catalog().expect("lazy catalog"));
    assert!(!lazy.payload_verified());
    lazy.verify_payload().expect("deferred verify");
    assert!(lazy.payload_verified());

    // A structurally valid but checksum-breaking change is rejected by
    // File::open/catalog and accepted only in HeaderOnly mode until verified.
    let mut bad = fixture.bytes.clone();
    corrupt_payload_ra(&mut bad);
    let path = fixture.dir.join(FILE_NAME);
    fs::write(&path, &bad).expect("write bad");
    let corrupt = File::open(&root).expect("open corrupt map");
    assert!(matches!(
        corrupt.catalog(),
        Err(DataError::ChecksumMismatch { .. })
    ));
    assert!(corrupt.catalog().is_err());
    assert!(!corrupt.payload_verified());

    let header_only = File::open_with_verify(&root, Verify::HeaderOnly).expect("open hdr bad");
    assert_payload(
        &header_only
            .catalog()
            .expect("header only accepts structure"),
    );
    assert!(!header_only.payload_verified());
    assert!(matches!(
        header_only.verify_payload(),
        Err(DataError::ChecksumMismatch { .. })
    ));
    assert!(!header_only.payload_verified());

    // Missing/stale checksum path: missing file.
    fs::remove_file(&path).expect("remove");
    assert!(matches!(
        File::open(&root),
        Err(LoadError::FileNotFound { .. })
    ));

    // Size limit.
    fs::write(&path, &fixture.bytes).expect("rewrite");
    let tiny = DataRoot::with_max_file_size(&fixture.dir, (fixture.bytes.len() - 1) as u64)
        .expect("tiny root");
    assert!(matches!(File::open(&tiny), Err(LoadError::TooLarge { .. })));

    // Outside path is rejected.
    let outside_dir = std::env::temp_dir().join(format!(
        "octant-stars-outside-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&outside_dir).expect("outside dir");
    let outside = outside_dir.join("outside.octant");
    fs::write(&outside, &fixture.bytes).expect("outside file");
    assert!(matches!(
        File::open_path(&root, &outside),
        Err(LoadError::PathNotAllowed { .. })
    ));
    fs::remove_dir_all(&outside_dir).expect("remove outside dir");

    // Symlink is rejected on Unix.
    #[cfg(unix)]
    {
        let alt = fixture.dir.join("alt.octant");
        fs::write(&alt, &fixture.bytes).expect("alt");
        fs::remove_file(&path).expect("remove real");
        std::os::unix::fs::symlink(&alt, &path).expect("symlink");
        assert!(matches!(
            File::open(&root),
            Err(LoadError::SymlinkNotAllowed { .. })
        ));
    }
}

#[cfg(feature = "copy-fallback")]
#[test]
fn copy_loader_roundtrip_and_verify() {
    let fixture = TempFixture::new("copy");
    let root = DataRoot::new(&fixture.dir).expect("root");
    let file = File::open_copy(&root).expect("open copy");
    let catalog = file.catalog().expect("catalog copy");
    assert_payload(&catalog);
    assert!(file.payload_verified());
    assert_eq!(file.verify_mode(), Verify::Payload);

    let path = fixture.dir.join(FILE_NAME);
    let by_path = File::open_path_copy(&root, &path).expect("open path copy");
    assert_payload(&by_path.catalog().expect("catalog path copy"));

    let lazy = File::open_copy_with_verify(&root, Verify::HeaderOnly).expect("copy header");
    assert_payload(&lazy.catalog().expect("copy header catalog"));
    assert!(!lazy.payload_verified());
    lazy.verify_payload().expect("copy deferred verify");
    assert!(lazy.payload_verified());

    let mut bad = fixture.bytes.clone();
    corrupt_payload_ra(&mut bad);
    fs::write(&path, &bad).expect("write bad");
    let corrupt = File::open_copy(&root).expect("open corrupt copy");
    assert!(matches!(
        corrupt.catalog(),
        Err(DataError::ChecksumMismatch { .. })
    ));
    assert!(!corrupt.payload_verified());

    let header_only = File::open_copy_with_verify(&root, Verify::HeaderOnly).expect("copy hdr");
    assert_payload(&header_only.catalog().expect("copy hdr catalog"));
    assert!(matches!(
        header_only.verify_payload(),
        Err(DataError::ChecksumMismatch { .. })
    ));

    let tiny = DataRoot::with_max_file_size(&fixture.dir, (fixture.bytes.len() - 1) as u64)
        .expect("tiny root");
    assert!(matches!(
        File::open_copy(&tiny),
        Err(LoadError::TooLarge { .. })
    ));

    let outside_dir = std::env::temp_dir().join(format!(
        "octant-stars-copy-outside-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&outside_dir).expect("outside dir");
    let outside = outside_dir.join("outside.octant");
    fs::write(&outside, &fixture.bytes).expect("outside file");
    assert!(matches!(
        File::open_path_copy(&root, &outside),
        Err(LoadError::PathNotAllowed { .. })
    ));
    fs::remove_dir_all(&outside_dir).expect("remove outside dir");

    #[cfg(unix)]
    {
        let alt = fixture.dir.join("alt.octant");
        fs::write(&alt, &fixture.bytes).expect("alt");
        fs::remove_file(&path).expect("remove real");
        std::os::unix::fs::symlink(&alt, &path).expect("symlink");
        assert!(matches!(
            File::open_copy(&root),
            Err(LoadError::SymlinkNotAllowed { .. })
        ));
    }
}

#[test]
fn open_from_env_discovers_bundled_and_explicit_catalog() {
    let mode = std::env::var_os("OCTANT_STARS_TEST_CHILD_MODE");
    if let Some(mode) = mode {
        if mode == "missing-data-dir" {
            match File::open_from_env() {
                Err(LoadError::DataDirRequiredForExplicitPath { path }) => {
                    let expected = std::env::var_os(FILE_ENV).expect("explicit path env");
                    assert_eq!(path, PathBuf::from(expected));
                }
                Ok(_) => panic!("open_from_env accepted an explicit path without OCTANT_DATA_DIR"),
                Err(other) => panic!("unexpected error: {other:?}"),
            }
            return;
        }
        let file = File::open_from_env().expect("child open_from_env");
        let catalog = file.catalog().expect("child catalog");
        let expected_id = if mode == "alt" { 42 } else { 32_349 };
        assert_eq!(catalog.find_by_id(expected_id).map(|e| e.index()), Some(0));
        let dir = std::env::var_os("OCTANT_DATA_DIR").expect("child data dir");
        let canonical = fs::canonicalize(&dir).expect("canonical child dir");
        assert_eq!(file.root(), canonical.as_path());
        return;
    }

    let fixture = TempFixture::new("env");
    let alt_bytes = build_container(&[StarSpec::new(42, 0.25, 0.5)]);
    let alt_path = fixture.dir.join("alt.octant");
    fs::write(&alt_path, &alt_bytes).expect("write alt");

    let executable = std::env::current_exe().expect("test executable");
    let run = |mode: &str, explicit: Option<&str>, alias: Option<&str>| {
        let mut command = std::process::Command::new(&executable);
        command
            .args([
                "--exact",
                "open_from_env_discovers_bundled_and_explicit_catalog",
                "--nocapture",
            ])
            .env("OCTANT_STARS_TEST_CHILD_MODE", mode)
            .env("OCTANT_DATA_DIR", &fixture.dir)
            .env_remove(FILE_ENV)
            .env_remove(STAR_CATALOG_FILE_ENV)
            .env_remove("OCTANT_MAX_FILE_SIZE");
        if let Some(path) = explicit {
            command.env(FILE_ENV, path);
        }
        if let Some(path) = alias {
            command.env(STAR_CATALOG_FILE_ENV, path);
        }
        let output = command.output().expect("spawn child test");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "child open_from_env test failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(stdout.contains("1 passed"), "child ran no test:\n{stdout}");
    };

    run("bundled", None, None);
    let bundled_path = fixture.dir.join(FILE_NAME);
    let bundled_str = bundled_path.to_str().expect("utf8 path");
    run("bundled", Some(bundled_str), None);
    run("bundled", None, Some(bundled_str));

    let alt_str = alt_path.to_str().expect("utf8 path");
    run("alt", Some(alt_str), None);
    run("alt", None, Some(alt_str));
    // OCTANT_STARS_FILE wins over the legacy alias.
    run("alt", Some(alt_str), Some(bundled_str));

    // Explicit variable without OCTANT_DATA_DIR is rejected before I/O.
    let mut command = std::process::Command::new(&executable);
    command
        .args([
            "--exact",
            "open_from_env_discovers_bundled_and_explicit_catalog",
            "--nocapture",
        ])
        .env("OCTANT_STARS_TEST_CHILD_MODE", "missing-data-dir")
        .env_remove("OCTANT_DATA_DIR")
        .env(FILE_ENV, &alt_path)
        .env_remove(STAR_CATALOG_FILE_ENV)
        .env_remove("OCTANT_MAX_FILE_SIZE");
    let output = command.output().expect("spawn child test");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "child DataDirRequiredForExplicitPath test failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stdout.contains("1 passed"), "child ran no test:\n{stdout}");
}
