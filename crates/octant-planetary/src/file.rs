//! `std`-only file loader for the planetary containers.
//!
//! Mirrors the other theory crates: the file is opened read-only (memory map by
//! default, copy fallback on request), the payload SHA-256 is verified once per
//! handle, and [`File::dataset`] then parses the header without re-hashing.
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

use crate::dataset::{FILE_ENV, Planetary};
use crate::theory::Theory;

/// Owns a data root and the mapped (or copied) container.
///
/// The handle keeps the canonical data root and the byte store alive for the
/// lifetime of any [`Planetary`] parsed from it. The payload digest is computed
/// at most once per handle (cached in a `OnceLock`) and
/// [`File::payload_verified`] reports whether it succeeded. The handle contains
/// only immutable data and is safe to share across threads.
pub struct File {
    root: DataRoot,
    store: Store,
    /// Mode requested at open time; [`File::dataset`] honours it.
    verify: Verify,
    /// Cached [`Verify::Payload`] parse (structure plus SHA-256).
    payload: OnceLock<Result<(), DataError>>,
}

impl File {
    /// Environment variable that points at an explicit container.
    pub const ENV: &'static str = FILE_ENV;

    fn new(root: &DataRoot, store: Store, verify: Verify) -> Self {
        Self {
            root: root.clone(),
            store,
            verify,
            payload: OnceLock::new(),
        }
    }

    /// Opens `<root>/<theory>.octant` through a read-only memory map.
    ///
    /// The payload SHA-256 is verified when [`File::dataset`] is called.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError`] for unknown names, missing or non-regular files,
    /// symlinks, size violations and mapping failures.
    #[cfg(feature = "mmap")]
    pub fn open(root: &DataRoot, theory: Theory) -> Result<Self, LoadError> {
        Self::open_with_verify(root, theory, Verify::Payload)
    }

    /// Opens `<root>/<theory>.octant` with an explicit [`Verify`] mode.
    ///
    /// [`Verify::Payload`] behaves exactly like [`File::open`];
    /// [`Verify::HeaderOnly`] skips the payload SHA-256 (see the module
    /// documentation) and is the opt-in fast start-up path for a trusted,
    /// immutable data directory.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "mmap")]
    pub fn open_with_verify(
        root: &DataRoot,
        theory: Theory,
        verify: Verify,
    ) -> Result<Self, LoadError> {
        Ok(Self::new(
            root,
            Store::Mmap(root.open(theory.file_name())?),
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

    /// Opens an explicit path with an explicit [`Verify`] mode.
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

    /// Opens `<root>/<theory>.octant` by copying it into memory.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_copy(root: &DataRoot, theory: Theory) -> Result<Self, LoadError> {
        Self::open_copy_with_verify(root, theory, Verify::Payload)
    }

    /// Copies `<root>/<theory>.octant` into memory with an explicit [`Verify`]
    /// mode.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_copy_with_verify(
        root: &DataRoot,
        theory: Theory,
        verify: Verify,
    ) -> Result<Self, LoadError> {
        Ok(Self::new(
            root,
            Store::Copy(root.open_copy(theory.file_name())?),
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

    /// Opens `OCTANT_PLANETARY_FILE` or `OCTANT_DATA_DIR/<theory>.octant`.
    ///
    /// This default constructor verifies the payload (`Verify::Payload`); use
    /// [`File::open_from_env_with_verify`] to opt into [`Verify::HeaderOnly`].
    /// If `OCTANT_PLANETARY_FILE` is set, that explicit path takes precedence
    /// over `theory.file_name()` for every `theory` argument; the loaded
    /// container's own [`Planetary::theory`] is authoritative, so check it (or
    /// use [`File::open`] with a [`DataRoot`] per theory) when multiple
    /// planetary containers are in play.
    ///
    /// An explicit `OCTANT_PLANETARY_FILE` path is confined to the canonical
    /// `OCTANT_DATA_DIR` root: the directory is read through
    /// [`DataRoot::from_env`] and the path is opened with [`DataRoot::open_path`].
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::DataDirNotSet`] when neither variable is present,
    /// [`LoadError::DataDirRequiredForExplicitPath`] when `OCTANT_PLANETARY_FILE`
    /// is set but `OCTANT_DATA_DIR` is missing, and forwards the loader errors
    /// otherwise (`PathNotAllowed`, `SymlinkNotAllowed`, `FileNotFound`,
    /// `TooLarge`, `ConcurrentModification`, `MmapFailed`, …).
    pub fn open_from_env(theory: Theory) -> Result<Self, LoadError> {
        Self::open_from_env_with_verify(theory, Verify::Payload)
    }

    /// Opens `OCTANT_PLANETARY_FILE` or `OCTANT_DATA_DIR/<theory>.octant` with
    /// an explicit [`Verify`] mode.
    ///
    /// See [`File::open_from_env`] for the environment contract and the
    /// precedence of `OCTANT_PLANETARY_FILE` over `theory`.
    ///
    /// # Errors
    ///
    /// See [`File::open_from_env`].
    pub fn open_from_env_with_verify(theory: Theory, verify: Verify) -> Result<Self, LoadError> {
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
        Self::open_bundled(&root, theory, verify)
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
    fn open_bundled(root: &DataRoot, theory: Theory, verify: Verify) -> Result<Self, LoadError> {
        Self::open_with_verify(root, theory, verify)
    }

    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    fn open_bundled(root: &DataRoot, theory: Theory, verify: Verify) -> Result<Self, LoadError> {
        Self::open_copy_with_verify(root, theory, verify)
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
    /// On a handle opened with [`Verify::HeaderOnly`] the payload checksum is
    /// **not** checked here: the returned [`Planetary`] is backed by bytes whose
    /// digest is still unverified and [`File::payload_verified`] remains
    /// `false`. Call [`File::verify_payload`] to close that gap. The structural
    /// checks of [`Container::parse`] still run either way.
    ///
    /// # Errors
    ///
    /// Returns [`DataError`] when the requested checksum fails or the container
    /// does not belong to a supported planetary theory.
    pub fn dataset(&self) -> Result<Planetary<'_>, DataError> {
        let bytes = self.store.as_bytes();
        if self.verify == Verify::Payload {
            if let Some(result) = self.payload.get() {
                return match result {
                    Ok(()) => Planetary::from_verified_bytes(bytes),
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
            let dataset = Planetary::from_container(container);
            let _ = self.payload.set(Ok(()));
            dataset
        } else {
            // `HeaderOnly` deliberately skips the digest: `from_verified_bytes`
            // still runs the full structural validation, and the checksum is
            // left to `verify_payload`.
            Planetary::from_verified_bytes(bytes)
        }
    }
}

impl core::fmt::Debug for File {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("File")
            .field("root", &self.root.root())
            .field("len", &self.store.as_bytes().len())
            .field("verify", &self.verify)
            .field("payload_verified", &self.payload_verified())
            .finish_non_exhaustive()
    }
}
