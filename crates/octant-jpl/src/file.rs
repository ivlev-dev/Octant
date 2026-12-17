//! `std`-only file loader for schema-7 JPL DE containers.

use std::path::Path;
use std::sync::OnceLock;

use octant_data::{Container, DataError, DataRoot, DataStore, LoadError, Store, Verify};

use crate::ephemeris::{Ephemeris, FILE_ENV, FILE_NAME};

/// Owns a data root and the mapped (or copied) `.octant` container.
///
/// The loader follows the same path and verification contract as the other
/// Octant theory crates: `DataRoot` canonicalises `OCTANT_DATA_DIR`, rejects
/// symlinks, non-regular files, paths outside the root and oversized files,
/// and validates a device/inode/size/mtime snapshot before and after opening.
/// [`File::open`] and [`File::open_from_env`] verify the payload SHA-256;
/// the `*_with_verify` constructors accept [`Verify::HeaderOnly`] for an
/// explicit fast start-up path and [`File::verify_payload`] can perform the
/// deferred check later.
pub struct File {
    root: DataRoot,
    store: Store,
    verify: Verify,
    payload: OnceLock<Result<(), DataError>>,
}

impl File {
    /// Environment variable that points at an explicit container:
    /// `OCTANT_JPL_FILE`.
    pub const ENV: &'static str = FILE_ENV;

    fn new(root: &DataRoot, store: Store, verify: Verify) -> Self {
        Self {
            root: root.clone(),
            store,
            verify,
            payload: OnceLock::new(),
        }
    }

    /// Opens `<root>/<FILE_NAME>` through a read-only memory map.
    ///
    /// `/` is `jpl_de.octant`. The payload SHA-256 is verified when
    /// [`File::ephemeris`] is called.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError`] for unknown names, missing or non-regular files,
    /// symlinks, size violations and mapping failures.
    #[cfg(feature = "mmap")]
    pub fn open(root: &DataRoot) -> Result<Self, LoadError> {
        Self::open_with_verify(root, Verify::Payload)
    }

    /// Opens `<root>/<FILE_NAME>` with an explicit [`Verify`] mode.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "mmap")]
    pub fn open_with_verify(root: &DataRoot, verify: Verify) -> Result<Self, LoadError> {
        Ok(Self::new(root, Store::Mmap(root.open(FILE_NAME)?), verify))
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

    /// Copies `<root>/<FILE_NAME>` into memory instead of mapping it.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_copy(root: &DataRoot) -> Result<Self, LoadError> {
        Self::open_copy_with_verify(root, Verify::Payload)
    }

    /// Copies `<root>/<FILE_NAME>` into memory with an explicit [`Verify`]
    /// mode.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_copy_with_verify(root: &DataRoot, verify: Verify) -> Result<Self, LoadError> {
        Ok(Self::new(
            root,
            Store::Copy(root.open_copy(FILE_NAME)?),
            verify,
        ))
    }

    /// Copies an explicit path inside `root` into memory.
    ///
    /// # Errors
    ///
    /// See [`File::open_path`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_path_copy(root: &DataRoot, path: impl AsRef<Path>) -> Result<Self, LoadError> {
        Self::open_path_copy_with_verify(root, path, Verify::Payload)
    }

    /// Copies an explicit path inside `root` into memory with an explicit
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

    /// Opens `OCTANT_JPL_FILE` or `OCTANT_DATA_DIR/jpl_de.octant`.
    ///
    /// An explicit `OCTANT_JPL_FILE` is confined to the canonical
    /// `OCTANT_DATA_DIR` root and requires that variable to be set; it takes
    /// precedence over the default file name. This constructor verifies the
    /// payload SHA-256.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::DataDirNotSet`] when `OCTANT_DATA_DIR` is unset and
    /// no explicit variable is present, and
    /// [`LoadError::DataDirRequiredForExplicitPath`] when `OCTANT_JPL_FILE` is
    /// set without `OCTANT_DATA_DIR`; other variants are forwarded from the
    /// path/mapping layer.
    pub fn open_from_env() -> Result<Self, LoadError> {
        Self::open_from_env_with_verify(Verify::Payload)
    }

    /// Opens `OCTANT_JPL_FILE` or `OCTANT_DATA_DIR/jpl_de.octant` with an
    /// explicit [`Verify`] mode.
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
    #[must_use]
    pub const fn verify_mode(&self) -> Verify {
        self.verify
    }

    /// Returns whether this handle has successfully verified the payload
    /// SHA-256 so far.
    #[must_use]
    pub fn payload_verified(&self) -> bool {
        self.payload.get().is_some_and(Result::is_ok)
    }

    /// Verifies the payload SHA-256 once per handle and caches the outcome.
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

    /// Verifies the payload once (for [`Verify::Payload`] handles) and parses
    /// the ephemeris.
    ///
    /// A handle opened with [`Verify::HeaderOnly`] does not hash the payload
    /// here: structural validation still runs and [`File::payload_verified`]
    /// stays `false` until [`File::verify_payload`] is called.
    ///
    /// # Errors
    ///
    /// Returns [`DataError`] for a checksum mismatch (in `Payload` mode) or a
    /// container/theory mismatch.
    pub fn ephemeris(&self) -> Result<Ephemeris<'_>, DataError> {
        if self.verify == Verify::Payload {
            self.verify_payload()?;
        }
        Ephemeris::from_verified_bytes(self.store.as_bytes())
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
