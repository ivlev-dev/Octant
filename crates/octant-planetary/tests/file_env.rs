//! Confinement of the explicit `OCTANT_PLANETARY_FILE` environment variable.
//!
//! Explicit paths are opened through the canonical `OCTANT_DATA_DIR` root, so
//! files inside the root open, paths outside it (absolute, `..` or symlinks)
//! are rejected, and `OCTANT_DATA_DIR` is required whenever the explicit
//! variable is set. Environment variables are exercised in child processes
//! because `set_var` is unsafe in edition 2024 and would race with other tests.

#![cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use octant_data::LoadError;
use octant_planetary::{File, Theory};

const EXPLICIT_ENV: &str = "OCTANT_PLANETARY_FILE";
const DATA: &[u8] = b"octant-test-payload";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "octant-planetary-env-{tag}-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temporary directory");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Creates `<workspace>/root/vsop2013.octant` and
/// `<workspace>/outside/vsop2013.octant`.
fn layout(tag: &str) -> (TempDir, PathBuf, PathBuf) {
    let workspace = TempDir::new(tag);
    let root = workspace.path().join("root");
    let outside = workspace.path().join("outside");
    fs::create_dir_all(&root).expect("create root");
    fs::create_dir_all(&outside).expect("create outside");
    fs::write(root.join("vsop2013.octant"), DATA).expect("write inside file");
    fs::write(outside.join("vsop2013.octant"), DATA).expect("write outside file");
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
fn explicit_file_inside_data_dir_opens() {
    let (_workspace, root, _outside) = layout("inside");
    let explicit = root.join("vsop2013.octant");
    spawn_child("inside", |command| {
        command
            .env("OCTANT_DATA_DIR", &root)
            .env(EXPLICIT_ENV, &explicit);
    });
}

#[test]
fn explicit_file_outside_data_dir_is_rejected() {
    let (_workspace, root, outside) = layout("outside");
    let explicit = outside.join("vsop2013.octant");
    spawn_child("outside", |command| {
        command
            .env("OCTANT_DATA_DIR", &root)
            .env(EXPLICIT_ENV, &explicit);
    });
}

#[test]
fn explicit_dotdot_escape_is_rejected() {
    let (_workspace, root, _outside) = layout("dotdot");
    let explicit = root.join("../outside/vsop2013.octant");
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
    std::os::unix::fs::symlink(outside.join("vsop2013.octant"), &link).expect("create symlink");
    spawn_child("symlink", |command| {
        command
            .env("OCTANT_DATA_DIR", &root)
            .env(EXPLICIT_ENV, &link);
    });
}

#[test]
fn explicit_file_requires_data_dir() {
    let (_workspace, root, _outside) = layout("missing-dir");
    let explicit = root.join("vsop2013.octant");
    spawn_child("missing-dir", |command| {
        command
            .env_remove("OCTANT_DATA_DIR")
            .env(EXPLICIT_ENV, &explicit);
    });
}

#[test]
fn bundled_mode_still_reads_data_dir() {
    let (_workspace, root, _outside) = layout("bundled");
    spawn_child("bundled", |command| {
        command
            .env("OCTANT_DATA_DIR", &root)
            .env_remove(EXPLICIT_ENV);
    });
}

#[test]
fn child_env_checks() {
    let Ok(mode) = std::env::var("OCTANT_TEST_MODE") else {
        return;
    };
    match mode.as_str() {
        "inside" => {
            let file = File::open_from_env(Theory::Vsop2013).expect("explicit file inside root");
            assert_eq!(file.bytes(), DATA);
        }
        "outside" => match File::open_from_env(Theory::Vsop2013) {
            Err(LoadError::PathNotAllowed { .. }) => {}
            Err(other) => panic!("expected PathNotAllowed, got {other:?}"),
            Ok(_) => panic!("path outside data root was accepted"),
        },
        "symlink" => match File::open_from_env(Theory::Vsop2013) {
            Err(LoadError::SymlinkNotAllowed { .. }) => {}
            Err(other) => panic!("expected SymlinkNotAllowed, got {other:?}"),
            Ok(_) => panic!("symlink was accepted"),
        },
        "missing-dir" => match File::open_from_env(Theory::Vsop2013) {
            Err(LoadError::DataDirRequiredForExplicitPath { path }) => {
                assert!(path.ends_with("vsop2013.octant"));
            }
            Err(other) => panic!("expected DataDirRequiredForExplicitPath, got {other:?}"),
            Ok(_) => panic!("explicit path without OCTANT_DATA_DIR was accepted"),
        },
        "bundled" => {
            let file =
                File::open_from_env(Theory::Vsop2013).expect("bundled file from OCTANT_DATA_DIR");
            assert_eq!(file.bytes(), DATA);
        }
        other => panic!("unknown mode {other}"),
    }
}
