//! Verification modes of [`octant_planetary::File`].
//!
//! The opt-in `Verify::HeaderOnly` path skips the payload SHA-256 at start-up.
//! These tests pin down that the default stays on `Verify::Payload`, that the
//! deferred [`File::verify_payload`] still catches corruption, and that the
//! `DataRoot` path allowlist is unchanged. The timing test reads the real
//! VSOP2013 container when it is present and is a no-op otherwise, like
//! `tests/reference.rs`:
//!
//! ```text
//! cargo test -p octant-planetary --release --test file_verify -- --ignored --nocapture
//! ```

#![cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]

mod support;

use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use octant_core::{JulianDate, Tdb};
use octant_data::{Container, DataError, DataRoot, LoadError, Verify};
use octant_planetary::{Body, File, Theory};

/// Best-of repetitions for the load measurement.
const REPS: usize = 3;

fn require_data() -> bool {
    std::env::var("OCTANT_REQUIRE_DATA").is_ok_and(|value| !value.is_empty() && value != "0")
}

fn skip_or_fail(message: impl AsRef<str>) {
    let message = message.as_ref();
    assert!(
        !require_data(),
        "required test data is missing: {message} (OCTANT_REQUIRE_DATA=1)"
    );
    eprintln!("skipping: {message}");
}

/// A private temporary directory, removed on drop.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "octant-planetary-file-{tag}-{}-{sequence}",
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

/// Opens an explicit path with the requested verification mode.
#[cfg(feature = "mmap")]
fn open_verified(root: &DataRoot, path: &Path, verify: Verify) -> Result<File, LoadError> {
    File::open_path_with_verify(root, path, verify)
}

#[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
fn open_verified(root: &DataRoot, path: &Path, verify: Verify) -> Result<File, LoadError> {
    File::open_path_copy_with_verify(root, path, verify)
}

/// Opens an explicit path through the default (`Verify::Payload`) constructor.
#[cfg(feature = "mmap")]
fn open_default(root: &DataRoot, path: &Path) -> Result<File, LoadError> {
    File::open_path(root, path)
}

#[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
fn open_default(root: &DataRoot, path: &Path) -> Result<File, LoadError> {
    File::open_path_copy(root, path)
}

/// Opens a container by its allowlisted file name (mmap or copy fallback).
#[cfg(feature = "mmap")]
fn open_bundled(root: &DataRoot, theory: Theory) -> Result<File, LoadError> {
    File::open(root, theory)
}

#[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
fn open_bundled(root: &DataRoot, theory: Theory) -> Result<File, LoadError> {
    File::open_copy(root, theory)
}

/// Opens a container by name with an explicit verification mode.
#[cfg(feature = "mmap")]
fn open_bundled_verified(
    root: &DataRoot,
    theory: Theory,
    verify: Verify,
) -> Result<File, LoadError> {
    File::open_with_verify(root, theory, verify)
}

#[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
fn open_bundled_verified(
    root: &DataRoot,
    theory: Theory,
    verify: Verify,
) -> Result<File, LoadError> {
    File::open_copy_with_verify(root, theory, verify)
}

/// Resolves a name through the `DataRoot` allowlist without caring about the
/// store implementation; returns the error when the name is rejected.
fn try_open_name(root: &DataRoot, name: &str) -> Option<LoadError> {
    #[cfg(feature = "mmap")]
    {
        root.open(name).err()
    }
    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    {
        root.open_copy(name).err()
    }
}

/// Path of a real container in `OCTANT_PLANETARY_DIR`
/// (default `/tmp/octant-planetary-out`), or `None` when it is absent.
fn real_container(name: &str) -> Option<PathBuf> {
    let directory = std::env::var_os("OCTANT_PLANETARY_DIR")
        .map_or_else(|| PathBuf::from("/tmp/octant-planetary-out"), PathBuf::from);
    let path = directory.join(name);
    path.is_file().then_some(path)
}

/// Flips one mantissa bit of the first cosine amplitude of the synthetic
/// container.
///
/// The change is inside the payload (so the digest must fail) but leaves every
/// structural invariant, including the finite-coefficient check, intact.
fn corrupt_payload(bytes: &[u8]) -> Vec<u8> {
    let container =
        Container::parse(bytes, Verify::HeaderOnly).expect("synthetic container is valid");
    let section = container
        .section(0)
        .expect("synthetic container has a section");
    let start = usize::try_from(section.term_offset).expect("term offset fits usize");
    let flags = u64::from_le_bytes(section.terms[8..16].try_into().expect("bank flags field"));
    let offset_field = if flags & octant_data::BANK_FLAG_INTERLEAVED_SC != 0 {
        40
    } else if flags & octant_data::BANK_FLAG_ZERO_C == 0 {
        48
    } else if flags & octant_data::BANK_FLAG_ZERO_S == 0 {
        40
    } else {
        panic!("the synthetic section has no amplitude plane to corrupt");
    };
    let field: [u8; 8] = section.terms[offset_field..offset_field + 8]
        .try_into()
        .expect("amplitude offset field");
    let plane = usize::try_from(u64::from_le_bytes(field)).expect("offset fits usize");

    let mut corrupted = bytes.to_vec();
    corrupted[start + plane] ^= 0x01;
    corrupted
}

/// Writes a synthetic VSOP2013 container into a fresh directory.
fn synthetic_root(tag: &str, bytes: &[u8]) -> (TempDir, DataRoot, PathBuf) {
    let directory = TempDir::new(tag);
    let path = directory.path().join("vsop2013.octant");
    fs::write(&path, bytes).expect("write container");
    let root = DataRoot::new(directory.path()).expect("data root");
    (directory, root, path)
}

/// Minimum wall time of `REPS` runs of `f`, in seconds.
fn best_of(mut f: impl FnMut()) -> Duration {
    let mut best = Duration::from_secs(3600);
    for _ in 0..REPS {
        let start = Instant::now();
        f();
        best = best.min(start.elapsed());
    }
    best
}

#[test]
fn header_only_opens_the_real_vsop2013_container() {
    let Some(path) = real_container("vsop2013.octant") else {
        skip_or_fail("vsop2013.octant is not present");
        return;
    };
    let directory = path.parent().expect("container has a parent");
    let root = DataRoot::new(directory).expect("data root");

    let file = open_verified(&root, &path, Verify::HeaderOnly).expect("header-only open");
    assert_eq!(file.verify_mode(), Verify::HeaderOnly);
    assert!(!file.payload_verified(), "nothing is hashed at open time");

    let dataset = file.dataset().expect("header-only dataset");
    assert_eq!(dataset.theory(), Theory::Vsop2013);
    assert_eq!(dataset.bodies().len(), 9);
    let state = dataset
        .state(Body::Mars, JulianDate::<Tdb>::J2000)
        .expect("Mars evaluates");
    assert!(state.position.x.is_finite());
    assert!(
        !file.payload_verified(),
        "dataset() must not claim a digest"
    );

    file.verify_payload().expect("the real payload is intact");
    assert!(file.payload_verified());
    // The outcome is cached.
    file.verify_payload().expect("cached verification");
}

#[test]
fn header_only_dataset_matches_the_default_path() {
    let bytes = support::all_bodies(7, &[1, 2, 4]);
    let (_directory, root, path) = synthetic_root("match", &bytes);
    let time = JulianDate::<Tdb>::J2000;

    let default_file = open_default(&root, &path).expect("default open");
    assert_eq!(default_file.verify_mode(), Verify::Payload);
    assert!(!default_file.payload_verified(), "verification is lazy");
    let default = default_file.dataset().expect("payload-verified dataset");
    assert!(default_file.payload_verified());
    let cached = default_file.dataset().expect("cached payload dataset");
    assert!(default_file.verify_payload().is_ok(), "cached success");
    assert_eq!(cached.term_count(), default.term_count());

    let header_file = open_verified(&root, &path, Verify::HeaderOnly).expect("header-only open");
    let header = header_file.dataset().expect("header-only dataset");
    assert!(!header_file.payload_verified());
    header_file
        .verify_payload()
        .expect("intact payload verifies on demand");
    assert!(header_file.payload_verified());

    assert_eq!(header.bodies(), default.bodies());
    assert_eq!(header.term_count(), default.term_count());
    for body in header.bodies() {
        assert_eq!(
            header.state(body, time).expect("header state"),
            default.state(body, time).expect("default state"),
            "{body:?}"
        );
    }
}

#[test]
fn default_open_still_rejects_a_corrupted_payload() {
    let bytes = support::all_bodies(7, &[1, 2, 4]);
    let corrupted = corrupt_payload(&bytes);
    let (_directory, root, path) = synthetic_root("corrupt", &corrupted);

    // The corruption is invisible to the structural parser, so `HeaderOnly`
    // opens and evaluates; only the deferred digest catches it.
    let header_file = open_verified(&root, &path, Verify::HeaderOnly).expect("structural open");
    let dataset = header_file.dataset().expect("header-only skips the digest");
    assert!(dataset.has(Body::Mercury));
    match header_file.verify_payload() {
        Err(DataError::ChecksumMismatch { .. }) => {}
        other => panic!("expected ChecksumMismatch, got {other:?}"),
    }
    assert!(!header_file.payload_verified(), "a failure is not a pass");

    // The safe default hashes the payload and refuses the dataset.
    let default_file = open_default(&root, &path).expect("mmap accepts the file");
    match default_file.dataset() {
        Err(DataError::ChecksumMismatch { .. }) => {}
        other => panic!("expected ChecksumMismatch, got {other:?}"),
    }
    assert!(!default_file.payload_verified());
    // A cached failure is returned without re-verifying.
    assert!(matches!(
        default_file.dataset(),
        Err(DataError::ChecksumMismatch { .. })
    ));
    // The cached failure does not turn into a pass.
    match default_file.verify_payload() {
        Err(DataError::ChecksumMismatch { .. }) => {}
        other => panic!("expected ChecksumMismatch, got {other:?}"),
    }
}

#[test]
fn path_allowlist_still_rejects_outside_files() {
    let bytes = support::all_bodies(7, &[1]);
    let (_inside, root, _path) = synthetic_root("inside", &bytes);
    let outside = TempDir::new("outside");
    let outside_path = outside.path().join("vsop2013.octant");
    fs::write(&outside_path, &bytes).expect("write outside container");

    match open_verified(&root, &outside_path, Verify::HeaderOnly) {
        Err(LoadError::PathNotAllowed { .. }) => {}
        other => panic!("expected PathNotAllowed, got {other:?}"),
    }
    match open_default(&root, &outside_path) {
        Err(LoadError::PathNotAllowed { .. }) => {}
        other => panic!("expected PathNotAllowed, got {other:?}"),
    }
}

#[test]
fn bundled_name_open_accepts_the_planetary_containers() {
    let (Some(vsop), Some(_top)) = (
        real_container("vsop2013.octant"),
        real_container("top2013.octant"),
    ) else {
        // No real data: the same name resolution runs against a synthetic root.
        let bytes = support::all_bodies(7, &[1, 2, 4]);
        let (_directory, root, _path) = synthetic_root("bundled", &bytes);
        let file = open_bundled(&root, Theory::Vsop2013).expect("bundled-name open");
        assert!(file.dataset().expect("dataset").has(Body::Mercury));
        return;
    };
    let directory = vsop.parent().expect("container has a parent");

    // A plain `DataRoot::new` (128 MiB cap) resolves both allowlisted names,
    // including the ~80 MiB VSOP2013 container: no `with_max_file_size` needed.
    let root = DataRoot::new(directory).expect("default data root");
    let top_file = open_bundled(&root, Theory::Top2013).expect("default-root TOP2013 open");
    assert_eq!(top_file.verify_mode(), Verify::Payload);
    assert!(
        top_file
            .dataset()
            .expect("TOP2013 dataset")
            .has(Body::Jupiter)
    );

    let file = open_bundled(&root, Theory::Vsop2013).expect("bundled-name open");
    assert_eq!(file.verify_mode(), Verify::Payload);
    let dataset = file.dataset().expect("dataset");
    assert_eq!(dataset.theory(), Theory::Vsop2013);
    assert!(dataset.has(Body::Mars));

    let header = open_bundled_verified(&root, Theory::Vsop2013, Verify::HeaderOnly)
        .expect("header-only bundled open");
    assert!(!header.payload_verified());
    assert!(
        header
            .dataset()
            .expect("header-only dataset")
            .has(Body::Mercury)
    );
}

#[test]
fn allowlist_still_rejects_foreign_names_and_traversal() {
    let bytes = support::all_bodies(7, &[1]);
    let (_directory, root, _path) = synthetic_root("foreign", &bytes);

    // Well-formed `.octant` names that are not on the allowlist.
    for name in ["other.octant", "vsop2012.octant", "planetary.octant"] {
        match try_open_name(&root, name) {
            Some(LoadError::PathNotAllowed { .. }) => {}
            other => panic!("expected PathNotAllowed for {name:?}, got {other:?}"),
        }
    }
    // Separators, traversal, foreign extensions and the manifest names.
    for name in [
        "../vsop2013.octant",
        "dir/vsop2013.octant",
        "/vsop2013.octant",
        "vsop2013.octan",
        "vsop2013.octant.bak",
        "manifest.toml",
        "manifest-vsop87.toml",
        "manifest-elp82b.toml",
    ] {
        match try_open_name(&root, name) {
            Some(LoadError::InvalidFileName { .. }) => {}
            other => panic!("expected InvalidFileName for {name:?}, got {other:?}"),
        }
    }
    // The planetary names are the only addition: they resolve.
    match try_open_name(&root, "vsop2013.octant") {
        None => {}
        Some(error) => panic!("allowlisted planetary name was rejected: {error:?}"),
    }
}

#[test]
fn open_from_env_reads_octant_data_dir() {
    // `set_var` is unsafe in edition 2024 and would race with the other tests in
    // this binary, so the environment is exercised in a child process of this
    // same test binary.
    let bytes = support::all_bodies(7, &[1, 2, 4]);
    let (directory, _root, _path) = synthetic_root("env", &bytes);
    let exe = std::env::current_exe().expect("test binary path");
    let status = Command::new(exe)
        .args(["child_opens_from_octant_data_dir", "--exact", "--nocapture"])
        .env("OCTANT_TEST_CHILD", "1")
        .env("OCTANT_DATA_DIR", directory.path())
        .env_remove("OCTANT_PLANETARY_FILE")
        .status()
        .expect("spawn the child test");
    assert!(status.success(), "child run failed: {status}");
}

/// Child process of [`open_from_env_reads_octant_data_dir`].
///
/// It only runs when the parent sets `OCTANT_TEST_CHILD`, so a normal test run
/// treats it as a no-op.
#[test]
fn child_opens_from_octant_data_dir() {
    if std::env::var_os("OCTANT_TEST_CHILD").is_none() {
        return;
    }
    let file = File::open_from_env(Theory::Vsop2013).expect("open_from_env(OCTANT_DATA_DIR)");
    let dataset = file.dataset().expect("dataset");
    assert_eq!(dataset.theory(), Theory::Vsop2013);
    assert!(dataset.has(Body::Mercury));
}

#[test]
#[ignore = "load measurement; run with --release --ignored --nocapture"]
fn load_payload_vs_header_only() {
    let Some(path) = real_container("vsop2013.octant") else {
        skip_or_fail("vsop2013.octant is not present");
        return;
    };
    let directory = path.parent().expect("container has a parent");
    let root = DataRoot::new(directory).expect("data root");
    let size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);

    // One open + dataset per repetition; the minimum hides scheduler noise.
    let payload = best_of(|| {
        let file = open_default(&root, &path).expect("payload open");
        let dataset = file.dataset().expect("payload dataset");
        assert!(file.payload_verified());
        black_box(dataset.term_count());
    });
    let header = best_of(|| {
        let file = open_verified(&root, &path, Verify::HeaderOnly).expect("header-only open");
        let dataset = file.dataset().expect("header-only dataset");
        assert!(!file.payload_verified());
        black_box(dataset.term_count());
    });

    // Deferred check on a handle that already parsed the dataset.
    let file = open_verified(&root, &path, Verify::HeaderOnly).expect("header-only open");
    let dataset = file.dataset().expect("header-only dataset");
    let start = Instant::now();
    file.verify_payload().expect("intact payload");
    let deferred = start.elapsed();
    drop(dataset);

    let saved = payload.saturating_sub(header);
    let percent = 100.0 * saved.as_secs_f64() / payload.as_secs_f64().max(f64::MIN_POSITIVE);
    println!(
        "file_verify: VSOP2013 {:.1} MiB: payload {:.1} ms, header-only {:.1} ms, \
         deferred verify_payload {:.1} ms; save {:.1} ms ({percent:.0}%)",
        size as f64 / (1024.0 * 1024.0),
        payload.as_secs_f64() * 1e3,
        header.as_secs_f64() * 1e3,
        deferred.as_secs_f64() * 1e3,
        saved.as_secs_f64() * 1e3,
    );
    assert!(
        header < payload,
        "header-only ({header:?}) should beat payload ({payload:?})"
    );
}
