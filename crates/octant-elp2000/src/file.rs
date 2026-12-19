//! `std`-only file loader for `elp82b.octant`.
//!
//! Mirrors `octant-vsop87`'s loader and `octant-planetary::File`: the file is
//! opened read-only (memory map by default, copy fallback on request), the
//! payload SHA-256 is verified once per handle, and [`File::dataset`] then
//! parses the header without re-hashing.
//!
//! # Verification modes
//!
//! [`File::open`] and [`File::open_path`] keep the safe default: the payload
//! digest is checked before [`File::dataset`] returns. The `*_with_verify`
//! constructors take [`Verify`] explicitly:
//!
//! * [`Verify::Payload`] — the default; the whole payload is hashed.
//! * [`Verify::HeaderOnly`] — structural validation only. **The checksum is
//!   not checked**: [`File::dataset`] accepts bytes that may have been altered
//!   while the file was at rest, and [`File::payload_verified`] stays `false`.
//!   Call [`File::verify_payload`] later (for example on a worker thread once
//!   the first evaluation is running, or whenever the data are not on the hot
//!   start-up path) to check the digest and cache the outcome.
//!
//! `HeaderOnly` only removes the SHA-256 pass; the data root allowlist, the
//! structural parser (`magic`, version, bounds, alignment, section ordering,
//! term layout, finite coefficients) and the mmap/`stat` snapshot checks run
//! exactly as before.

use std::path::Path;
use std::sync::OnceLock;

use octant_data::{Container, DataError, DataRoot, DataStore, LoadError, Store, Verify};

use crate::dataset::{Elp82b, FILE_ENV, FILE_NAME};

/// Owns a data root and the mapped (or copied) container.
///
/// The handle keeps the canonical root and the byte store alive for any
/// [`Elp82b`](crate::Elp82b) borrowing from it. The payload SHA-256 is verified
/// once per handle (the first [`File::dataset`] call on a `Payload` handle) and
/// cached in a `OnceLock`, so concurrent first callers wait for the same
/// result. A `HeaderOnly` handle skips that pass in [`File::dataset`] and
/// leaves it to [`File::verify_payload`]. The handle is immutable and safe to
/// share across threads.
pub struct File {
    root: DataRoot,
    store: Store,
    /// Mode requested at open time; [`File::dataset`] honours it.
    verify: Verify,
    /// Cached [`Verify::Payload`] parse (structure plus SHA-256).
    payload: OnceLock<Result<(), DataError>>,
}

impl File {
    /// Bundled container file name (`elp82b.octant`).
    pub const FILE_NAME: &'static str = FILE_NAME;
    /// Environment variable that points at an explicit file.
    pub const ENV: &'static str = FILE_ENV;

    fn new(root: &DataRoot, store: Store, verify: Verify) -> Self {
        Self {
            root: root.clone(),
            store,
            verify,
            payload: OnceLock::new(),
        }
    }

    /// Opens the bundled `elp82b.octant` through a read-only memory map.
    ///
    /// The payload SHA-256 is verified when [`File::dataset`] is called
    /// (`Verify::Payload`); use [`File::open_with_verify`] to opt into
    /// `Verify::HeaderOnly`.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError`] for unknown names, missing or non-regular files,
    /// symlinks, size violations and mapping failures.
    #[cfg(feature = "mmap")]
    pub fn open(root: &DataRoot) -> Result<Self, LoadError> {
        Self::open_with_verify(root, Verify::Payload)
    }

    /// Opens the bundled `elp82b.octant` through a read-only memory map with an
    /// explicit [`Verify`] mode.
    ///
    /// [`Verify::HeaderOnly`] skips the payload SHA-256 in [`File::dataset`]
    /// (see the module documentation) and is the opt-in fast start-up path for
    /// a trusted, immutable data directory.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "mmap")]
    pub fn open_with_verify(root: &DataRoot, verify: Verify) -> Result<Self, LoadError> {
        Ok(Self::new(
            root,
            Store::Mmap(root.open(Self::FILE_NAME)?),
            verify,
        ))
    }

    /// Opens an explicit path inside `root` through a read-only memory map.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::PathNotAllowed`] when the resolved file is outside
    /// the canonical root, and the same errors as [`File::open`].
    #[cfg(feature = "mmap")]
    pub fn open_path(root: &DataRoot, path: impl AsRef<Path>) -> Result<Self, LoadError> {
        Self::open_path_with_verify(root, path, Verify::Payload)
    }

    /// Opens an explicit path inside `root` through a read-only memory map with
    /// an explicit [`Verify`] mode.
    ///
    /// # Errors
    ///
    /// See [`File::open_path`].
    #[cfg(feature = "mmap")]
    pub fn open_path_with_verify(
        root: &DataRoot,
        path: impl AsRef<Path>,
        verify: Verify,
    ) -> Result<Self, LoadError> {
        Ok(Self::new(root, Store::Mmap(root.open_path(path)?), verify))
    }

    /// Opens the bundled file by copying it into memory.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_copy(root: &DataRoot) -> Result<Self, LoadError> {
        Self::open_copy_with_verify(root, Verify::Payload)
    }

    /// Opens the bundled file by copying it into memory with an explicit
    /// [`Verify`] mode.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_copy_with_verify(root: &DataRoot, verify: Verify) -> Result<Self, LoadError> {
        Ok(Self::new(
            root,
            Store::Copy(root.open_copy(Self::FILE_NAME)?),
            verify,
        ))
    }

    /// Opens an explicit path by copying it into memory.
    ///
    /// # Errors
    ///
    /// See [`File::open_path`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_path_copy(root: &DataRoot, path: impl AsRef<Path>) -> Result<Self, LoadError> {
        Self::open_path_copy_with_verify(root, path, Verify::Payload)
    }

    /// Opens an explicit path by copying it into memory with an explicit
    /// [`Verify`] mode.
    ///
    /// # Errors
    ///
    /// See [`File::open_path`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_path_copy_with_verify(
        root: &DataRoot,
        path: impl AsRef<Path>,
        verify: Verify,
    ) -> Result<Self, LoadError> {
        Ok(Self::new(
            root,
            Store::Copy(root.open_path_copy(path)?),
            verify,
        ))
    }

    /// Opens `OCTANT_ELP82B_FILE` or `OCTANT_DATA_DIR/elp82b.octant`.
    ///
    /// This default constructor verifies the payload (`Verify::Payload`); use
    /// [`File::open_from_env_with_verify`] to opt into `Verify::HeaderOnly`.
    /// An explicit `OCTANT_ELP82B_FILE` path is confined to the canonical
    /// `OCTANT_DATA_DIR` root: the directory is read through
    /// [`DataRoot::from_env`] and the path is opened with [`DataRoot::open_path`].
    /// If the explicit variable is set it takes precedence over the bundled
    /// `elp82b.octant` name.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::DataDirNotSet`] when neither variable is present,
    /// [`LoadError::DataDirRequiredForExplicitPath`] when `OCTANT_ELP82B_FILE`
    /// is set but `OCTANT_DATA_DIR` is missing, and forwards the loader errors
    /// otherwise (`PathNotAllowed`, `SymlinkNotAllowed`, `FileNotFound`,
    /// `TooLarge`, `ConcurrentModification`, `MmapFailed`, …).
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # #[cfg(all(feature = "std", feature = "mmap"))]
    /// # {
    /// use octant_elp2000::File;
    ///
    /// let file = File::open_from_env()?;
    /// let moon = file.dataset()?;
    /// # let _ = moon;
    /// # }
    /// # Ok(())
    /// # }
    /// # #[cfg(not(all(feature = "std", feature = "mmap")))]
    /// # fn main() {}
    /// ```
    pub fn open_from_env() -> Result<Self, LoadError> {
        Self::open_from_env_with_verify(Verify::Payload)
    }

    /// Opens `OCTANT_ELP82B_FILE` or `OCTANT_DATA_DIR/elp82b.octant` with an
    /// explicit [`Verify`] mode.
    ///
    /// See [`File::open_from_env`] for the environment contract.
    ///
    /// # Errors
    ///
    /// See [`File::open_from_env`].
    pub fn open_from_env_with_verify(verify: Verify) -> Result<Self, LoadError> {
        if let Some(value) = std::env::var_os(Self::ENV) {
            let path = std::path::PathBuf::from(value);
            let root = DataRoot::from_env().map_err(|error| match error {
                LoadError::DataDirNotSet => {
                    LoadError::DataDirRequiredForExplicitPath { path: path.clone() }
                }
                other => other,
            })?;
            return Self::open_explicit(&root, &path, verify);
        }
        let root = DataRoot::from_env()?;
        Self::open_bundled(&root, verify)
    }

    #[cfg(feature = "mmap")]
    fn open_explicit(root: &DataRoot, path: &Path, verify: Verify) -> Result<Self, LoadError> {
        Self::open_path_with_verify(root, path, verify)
    }

    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    fn open_explicit(root: &DataRoot, path: &Path, verify: Verify) -> Result<Self, LoadError> {
        Self::open_path_copy_with_verify(root, path, verify)
    }

    #[cfg(feature = "mmap")]
    fn open_bundled(root: &DataRoot, verify: Verify) -> Result<Self, LoadError> {
        Self::open_with_verify(root, verify)
    }

    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    fn open_bundled(root: &DataRoot, verify: Verify) -> Result<Self, LoadError> {
        Self::open_copy_with_verify(root, verify)
    }

    /// Returns the raw container bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.store.as_bytes()
    }

    /// Returns the canonical data root this file was opened from.
    #[must_use]
    pub fn root(&self) -> &Path {
        self.root.root()
    }

    /// Returns the [`Verify`] mode requested at open time.
    ///
    /// [`Verify::HeaderOnly`] means [`File::dataset`] does **not** check the
    /// payload checksum; it does not mean the checksum has already been
    /// checked. Use [`File::payload_verified`] for the observed state.
    #[must_use]
    pub const fn verify_mode(&self) -> Verify {
        self.verify
    }

    /// Returns whether this handle has successfully verified the payload
    /// SHA-256 so far.
    ///
    /// This is `true` only after a [`Verify::Payload`] parse succeeded for
    /// these bytes — through [`File::dataset`] on a `Payload` handle or through
    /// [`File::verify_payload`]. A freshly opened [`Verify::HeaderOnly`] handle
    /// reports `false`, because the checksum has not been checked yet.
    #[must_use]
    pub fn payload_verified(&self) -> bool {
        self.payload.get().is_some_and(Result::is_ok)
    }

    /// Verifies the payload SHA-256 (once per handle) and caches the outcome.
    ///
    /// This is the deferred check for handles opened with
    /// [`Verify::HeaderOnly`]. Structural validation runs again as part of the
    /// parse; later calls are free.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::ChecksumMismatch`] when the bytes no longer match
    /// the digest in the header, or any structural [`DataError`].
    pub fn verify_payload(&self) -> Result<(), DataError> {
        *self
            .payload
            .get_or_init(|| Container::parse(self.store.as_bytes(), Verify::Payload).map(|_| ()))
    }

    /// Verifies the payload once for this handle and parses the dataset.
    ///
    /// On a handle opened with [`Verify::Payload`] (the default) the digest is
    /// computed at most once per `File`; later calls reuse the cached result.
    /// On a handle opened with [`Verify::HeaderOnly`] the payload checksum is
    /// **not** checked here: the returned [`Elp82b`] is backed by bytes whose
    /// digest is still unverified and [`File::payload_verified`] remains
    /// `false`; call [`File::verify_payload`] to close that gap.
    ///
    /// Structural and theory-level validation still run on every call, so bind
    /// the returned [`Elp82b`](crate::Elp82b) once and reuse it rather than
    /// calling this method in a hot loop.
    ///
    /// # Errors
    ///
    /// Returns [`DataError`] when a requested checksum fails
    /// (`DataError::ChecksumMismatch`) or the container does not belong to
    /// ELP2000-82B or fails structural validation.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # #[cfg(all(feature = "std", feature = "mmap"))]
    /// # {
    /// use octant_elp2000::File;
    ///
    /// let file = File::open_from_env()?;
    /// let moon = file.dataset()?;
    /// assert_eq!(moon.series_count(), 36);
    /// # }
    /// # Ok(())
    /// # }
    /// # #[cfg(not(all(feature = "std", feature = "mmap")))]
    /// # fn main() {}
    /// ```
    pub fn dataset(&self) -> Result<Elp82b<'_>, DataError> {
        let bytes = self.store.as_bytes();
        if self.verify == Verify::Payload {
            if let Some(result) = self.payload.get() {
                return match result {
                    Ok(()) => Elp82b::from_verified_bytes(bytes),
                    Err(error) => Err(*error),
                };
            }
            // Parse and validate once (structure + SHA-256) and build the
            // dataset from that same container instead of parsing the bytes a
            // second time.
            let container = match Container::parse(bytes, Verify::Payload) {
                Ok(container) => container,
                Err(error) => {
                    let _ = self.payload.set(Err(error));
                    return Err(error);
                }
            };
            let dataset = Elp82b::from_container(container);
            let _ = self.payload.set(Ok(()));
            dataset
        } else {
            // `HeaderOnly` deliberately skips the digest: `from_verified_bytes`
            // still runs the full structural validation, and the checksum is
            // left to `verify_payload`.
            Elp82b::from_verified_bytes(bytes)
        }
    }
}

impl core::fmt::Debug for File {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("File")
            .field("root", &self.root.root())
            .field("len", &self.store.as_bytes().len())
            .field("verify", &self.verify)
            .field("payload_verified", &self.payload_verified())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use octant_core::{JulianDate, Tdb};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    const DATA_PATH: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../data/elp82b/octant/elp82b.octant"
    );

    fn load_data() -> Option<Vec<u8>> {
        let path = Path::new(DATA_PATH);
        if !path.is_file() {
            eprintln!("skipping: {DATA_PATH} is not present");
            return None;
        }
        Some(std::fs::read(path).expect("read elp82b.octant"))
    }

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "octant-elp2000-file-{tag}-{}-{sequence}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }

        fn root(&self) -> DataRoot {
            DataRoot::new(&self.path).expect("data root")
        }

        fn write(&self, bytes: &[u8]) -> PathBuf {
            let path = self.path.join(FILE_NAME);
            std::fs::write(&path, bytes).expect("write container");
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    /// Flips one mantissa bit of the first main-problem amplitude: the bank
    /// stays structurally valid, but the payload digest no longer matches.
    fn corrupted_payload() -> Option<Vec<u8>> {
        let mut bytes = load_data()?;
        let container = Container::parse(&bytes, Verify::HeaderOnly).expect("valid container");
        let section = container.section(0).expect("section");
        let start = usize::try_from(section.term_offset).expect("offset");
        let amplitude = usize::try_from(u64::from_le_bytes(
            section.terms[80..88].try_into().expect("amplitude field"),
        ))
        .expect("amplitude offset");
        bytes[start + amplitude] ^= 0x01;
        Some(bytes)
    }

    #[cfg(feature = "mmap")]
    fn open_default(root: &DataRoot, path: &Path) -> Result<File, LoadError> {
        File::open_path(root, path)
    }

    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    fn open_default(root: &DataRoot, path: &Path) -> Result<File, LoadError> {
        File::open_path_copy(root, path)
    }

    #[cfg(feature = "mmap")]
    fn open_verified(root: &DataRoot, path: &Path, verify: Verify) -> Result<File, LoadError> {
        File::open_path_with_verify(root, path, verify)
    }

    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    fn open_verified(root: &DataRoot, path: &Path, verify: Verify) -> Result<File, LoadError> {
        File::open_path_copy_with_verify(root, path, verify)
    }

    #[test]
    fn default_verifies_payload_and_header_only_defers() {
        let Some(bytes) = load_data() else {
            return;
        };
        let directory = TempDir::new("modes");
        let path = directory.write(&bytes);
        let root = directory.root();

        let default = open_default(&root, &path).expect("default open");
        assert_eq!(default.verify_mode(), Verify::Payload);
        assert!(!default.payload_verified());
        let moon = default.dataset().expect("verified dataset");
        assert!(default.payload_verified());
        let cached = default.dataset().expect("cached dataset");
        assert!(default.verify_payload().is_ok(), "cached success");
        let state = moon
            .state_cartesian(JulianDate::<Tdb>::J2000)
            .expect("state");
        assert_eq!(
            cached
                .state_cartesian(JulianDate::<Tdb>::J2000)
                .expect("cached state")
                .position(),
            state.position()
        );

        let header = open_verified(&root, &path, Verify::HeaderOnly).expect("header open");
        assert_eq!(header.verify_mode(), Verify::HeaderOnly);
        assert!(!header.payload_verified());
        let moon = header.dataset().expect("header-only dataset");
        assert!(
            !header.payload_verified(),
            "dataset() must not claim a digest"
        );
        assert_eq!(moon.term_count(), 37_872);
        assert_eq!(
            moon.state_cartesian(JulianDate::<Tdb>::J2000)
                .expect("state")
                .position(),
            state.position()
        );

        header.verify_payload().expect("deferred digest");
        assert!(header.payload_verified());
    }

    #[test]
    fn default_rejects_corrupt_payload_header_only_leaves_it_deferred() {
        let Some(bytes) = corrupted_payload() else {
            return;
        };
        let directory = TempDir::new("corrupt");
        let path = directory.write(&bytes);
        let root = directory.root();

        let header = open_verified(&root, &path, Verify::HeaderOnly).expect("structural open");
        let moon = header.dataset().expect("header-only skips digest");
        assert_eq!(moon.series_count(), 36);
        assert!(!header.payload_verified());
        match header.verify_payload() {
            Err(DataError::ChecksumMismatch { .. }) => {}
            other => panic!("expected ChecksumMismatch, got {other:?}"),
        }
        assert!(!header.payload_verified(), "a failure is not a pass");

        let default = open_default(&root, &path).expect("open");
        assert_eq!(default.verify_mode(), Verify::Payload);
        assert!(matches!(
            default.dataset(),
            Err(DataError::ChecksumMismatch { .. })
        ));
        assert!(!default.payload_verified());
        // The cached failure is returned by a second call too.
        assert!(matches!(
            default.dataset(),
            Err(DataError::ChecksumMismatch { .. })
        ));
        assert!(matches!(
            default.verify_payload(),
            Err(DataError::ChecksumMismatch { .. })
        ));
    }

    #[test]
    fn bundled_constructors_honor_verify_mode() {
        let Some(bytes) = corrupted_payload() else {
            return;
        };
        let directory = TempDir::new("bundled");
        let _ = directory.write(&bytes);
        let root = directory.root();

        #[cfg(feature = "mmap")]
        {
            let header =
                File::open_with_verify(&root, Verify::HeaderOnly).expect("bundled header-only");
            assert_eq!(header.verify_mode(), Verify::HeaderOnly);
            header.dataset().expect("header-only dataset");
            assert!(!header.payload_verified());

            let default = File::open(&root).expect("bundled default");
            assert_eq!(default.verify_mode(), Verify::Payload);
            assert!(matches!(
                default.dataset(),
                Err(DataError::ChecksumMismatch { .. })
            ));
        }
        #[cfg(feature = "copy-fallback")]
        {
            let header =
                File::open_copy_with_verify(&root, Verify::HeaderOnly).expect("copy header-only");
            assert_eq!(header.verify_mode(), Verify::HeaderOnly);
            header.dataset().expect("header-only dataset");
            let default = File::open_copy(&root).expect("copy default");
            assert!(matches!(
                default.dataset(),
                Err(DataError::ChecksumMismatch { .. })
            ));
        }
    }
}
