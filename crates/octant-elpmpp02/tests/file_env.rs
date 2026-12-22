//! File loader: verification modes, variants and env path confinement.

#![cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use octant_data::{DataError, DataRoot, LoadError, Verify};
use octant_elpmpp02::{Elpmpp02, File, Variant};

mod support;

const EXPLICIT_ENV: &str = "OCTANT_ELPMPP02_FILE";
const DATA: &[u8] = b"octant-elpmpp02-test-payload";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "octant-elpmpp02-{tag}-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn root(&self) -> DataRoot {
        DataRoot::new(&self.path).expect("data root")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn synthetic(variant: Variant) -> Vec<u8> {
    let validity = (2_451_545.0 - 36_525.0, 2_451_545.0 + 36_525.0);
    support::build(support::minimal_sections(variant), validity)
}

#[cfg(feature = "mmap")]
fn open_path(root: &DataRoot, path: &Path, verify: Verify) -> Result<File, LoadError> {
    File::open_path_with_verify(root, path, verify)
}

#[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
fn open_path(root: &DataRoot, path: &Path, verify: Verify) -> Result<File, LoadError> {
    File::open_path_copy_with_verify(root, path, verify)
}

#[test]
fn default_and_variant_handles() {
    let dir = TempDir::new("variants");
    let root = dir.root();
    fs::write(dir.path.join("elpmpp02.octant"), synthetic(Variant::Llr)).unwrap();
    fs::write(
        dir.path.join("elpmpp02-de405.octant"),
        synthetic(Variant::De405),
    )
    .unwrap();
    #[cfg(feature = "mmap")]
    let default = File::open(&root).expect("default");
    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    let default = File::open_copy(&root).expect("default");
    assert_eq!(default.verify_mode(), Verify::Payload);
    assert!(!default.payload_verified());
    let dataset = default.dataset().expect("dataset");
    assert_eq!(dataset.variant(), Variant::Llr);
    assert!(default.payload_verified());
    assert!(default.dataset().is_ok());
    assert!(default.verify_payload().is_ok());

    #[cfg(feature = "mmap")]
    let de = File::open_variant(&root, Variant::De405).expect("de405");
    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    let de = File::open_variant_copy(&root, Variant::De405).expect("de405");
    let dataset = de.dataset().expect("de dataset");
    assert_eq!(dataset.variant(), Variant::De405);
}

#[test]
fn header_only_defers_and_corrupt_payload_fails() {
    let dir = TempDir::new("verify");
    let root = dir.root();
    let mut bytes = synthetic(Variant::Llr);
    fs::write(dir.path.join("good.octant"), &bytes).unwrap();
    let good = open_path(&root, &dir.path.join("good.octant"), Verify::HeaderOnly).expect("open");
    assert_eq!(good.verify_mode(), Verify::HeaderOnly);
    assert!(!good.payload_verified());
    let _dataset = good.dataset().expect("header only dataset");
    assert!(!good.payload_verified());
    good.verify_payload().expect("deferred digest");
    assert!(good.payload_verified());

    // Flip one mantissa bit of a nonzero main amplitude: structure stays
    // valid while the payload digest must fail.
    let container =
        octant_data::Container::parse(&bytes, Verify::HeaderOnly).expect("valid container");
    let section = container
        .sections()
        .find(|section| section.term_count > 0 && section.series_id == 1)
        .expect("main section");
    let term_offset = section.term_offset as usize;
    let a_offset = u64::from_le_bytes(
        bytes[term_offset + 80..term_offset + 88]
            .try_into()
            .expect("a_off"),
    ) as usize;
    bytes[term_offset + a_offset] ^= 0x01;
    let corrupted = dir.path.join("bad.octant");
    fs::write(&corrupted, &bytes).unwrap();
    let header = open_path(&root, &corrupted, Verify::HeaderOnly).expect("open");
    assert!(header.dataset().is_ok());
    assert!(matches!(
        header.verify_payload(),
        Err(DataError::ChecksumMismatch { .. })
    ));

    let default = open_path(&root, &corrupted, Verify::Payload).expect("open");
    assert!(matches!(
        default.dataset(),
        Err(DataError::ChecksumMismatch { .. })
    ));
    assert!(!default.payload_verified());
}

#[test]
fn explicit_file_inside_data_dir_opens() {
    let (_workspace, root, _outside) = layout("inside");
    let explicit = root.join("elpmpp02.octant");
    spawn_child("inside", |command| {
        command
            .env("OCTANT_DATA_DIR", &root)
            .env(EXPLICIT_ENV, &explicit);
    });
}

#[test]
fn explicit_file_outside_data_dir_is_rejected() {
    let (_workspace, root, outside) = layout("outside");
    let explicit = outside.join("elpmpp02.octant");
    spawn_child("outside", |command| {
        command
            .env("OCTANT_DATA_DIR", &root)
            .env(EXPLICIT_ENV, &explicit);
    });
}

#[test]
fn explicit_dotdot_escape_is_rejected() {
    let (_workspace, root, _outside) = layout("dotdot");
    let explicit = root.join("../outside/elpmpp02.octant");
    spawn_child("outside", |command| {
        command
            .env("OCTANT_DATA_DIR", &root)
            .env(EXPLICIT_ENV, &explicit);
    });
}

#[cfg(unix)]
#[test]
fn explicit_symlink_outside_is_rejected() {
    let (_workspace, root, outside) = layout("symlink");
    let link = root.join("link.octant");
    std::os::unix::fs::symlink(outside.join("elpmpp02.octant"), &link).unwrap();
    spawn_child("symlink", |command| {
        command
            .env("OCTANT_DATA_DIR", &root)
            .env(EXPLICIT_ENV, &link);
    });
}

#[test]
fn explicit_file_requires_data_dir() {
    let (_workspace, root, _outside) = layout("missing-dir");
    let explicit = root.join("elpmpp02.octant");
    spawn_child("missing-dir", |command| {
        command
            .env_remove("OCTANT_DATA_DIR")
            .env(EXPLICIT_ENV, &explicit);
    });
}

#[test]
fn bundled_mode_reads_data_dir_and_variant() {
    let (_workspace, root, _outside) = layout("bundled");
    spawn_child("bundled", |command| {
        command
            .env("OCTANT_DATA_DIR", &root)
            .env_remove(EXPLICIT_ENV);
    });
    spawn_child("bundled-variant", |command| {
        command
            .env("OCTANT_DATA_DIR", &root)
            .env_remove(EXPLICIT_ENV);
    });
}

fn layout(tag: &str) -> (TempDir, PathBuf, PathBuf) {
    let workspace = TempDir::new(tag);
    let root = workspace.path.join("root");
    let outside = workspace.path.join("outside");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(root.join("elpmpp02.octant"), synthetic(Variant::Llr)).unwrap();
    fs::write(
        root.join("elpmpp02-de405.octant"),
        synthetic(Variant::De405),
    )
    .unwrap();
    fs::write(outside.join("elpmpp02.octant"), DATA).unwrap();
    (workspace, root, outside)
}

fn spawn_child(mode: &str, configure: impl FnOnce(&mut Command)) {
    let exe = std::env::current_exe().expect("test binary path");
    let mut command = Command::new(exe);
    command
        .args(["child_env_checks", "--exact", "--nocapture"])
        .env("OCTANT_TEST_MODE", mode)
        .env_remove("OCTANT_DATA_DIR")
        .env_remove(EXPLICIT_ENV);
    configure(&mut command);
    let status = command.status().expect("spawn child test");
    assert!(status.success(), "child scenario {mode} failed: {status}");
}

#[test]
fn child_env_checks() {
    let Ok(mode) = std::env::var("OCTANT_TEST_MODE") else {
        return;
    };
    match mode.as_str() {
        "inside" => {
            let file = File::open_from_env().expect("explicit inside");
            let dataset = file.dataset().expect("dataset");
            assert_eq!(dataset.variant(), Variant::Llr);
        }
        "outside" => match File::open_from_env() {
            Err(LoadError::PathNotAllowed { .. }) => {}
            other => panic!("expected PathNotAllowed, got {other:?}"),
        },
        "symlink" => match File::open_from_env() {
            Err(LoadError::SymlinkNotAllowed { .. }) => {}
            other => panic!("expected SymlinkNotAllowed, got {other:?}"),
        },
        "missing-dir" => match File::open_from_env() {
            Err(LoadError::DataDirRequiredForExplicitPath { path }) => {
                assert!(path.ends_with("elpmpp02.octant"));
            }
            other => panic!("expected DataDirRequiredForExplicitPath, got {other:?}"),
        },
        "bundled" => {
            let file = File::open_from_env().expect("bundled");
            let dataset = file.dataset().expect("dataset");
            assert_eq!(dataset.variant(), Variant::Llr);
        }
        "bundled-variant" => {
            let file = File::open_from_env_variant(Variant::De405).expect("bundled variant");
            let dataset = file.dataset().expect("dataset");
            assert_eq!(dataset.variant(), Variant::De405);
        }
        other => panic!("unknown mode {other}"),
    }
}

#[test]
fn direct_elpmpp02_verify_helpers() {
    let bytes = synthetic(Variant::Llr);
    let dataset = Elpmpp02::from_bytes(&bytes).expect("from_bytes");
    assert_eq!(dataset.variant(), Variant::Llr);
}
