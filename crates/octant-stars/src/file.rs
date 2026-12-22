//! `std`-only file loader for star catalog containers.
//!
//! Mirrors the other Octant data crates: the file is opened read-only (memory
//! map by default, copy fallback on request), the payload SHA-256 is verified
//! once per handle, and [`File::catalog`] parses the container without hashing
//! it again when [`Verify::Payload`] was requested.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use octant_data::{Container, DataError, DataRoot, DataStore, LoadError, Store, Verify};

use crate::StarCatalog;

/// Default container file name inside `OCTANT_DATA_DIR`.
pub const FILE_NAME: &str = "stars.octant";
/// Environment variable selecting an explicit star catalog container.
pub const FILE_ENV: &str = "OCTANT_STARS_FILE";
/// Alias environment variable accepted after [`FILE_ENV`].
pub const STAR_CATALOG_FILE_ENV: &str = "OCTANT_STAR_CATALOG_FILE";

fn stars_root_from_env() -> Result<DataRoot, LoadError> {
    let value = std::env::var_os("OCTANT_DATA_DIR").ok_or(LoadError::DataDirNotSet)?;
    if std::env::var_os(octant_data::MAX_FILE_SIZE_ENV).is_some() {
        DataRoot::from_env()
    } else {
        // Star catalogs can be hundreds of MiB, so use the same larger default
        // limit as numerical containers.
        let root = DataRoot::new_numeric(&value)?;
        Ok(root)
    }
}

/// Owns a data root and a mapped (or copied) star catalog `.octant` container.
///
/// Path policy, symlink/TOCTOU checks and the size limit are delegated to
/// `octant-data`. `open*` constructors verify the payload SHA-256 by default;
/// the `*_with_verify` variants accept [`Verify::HeaderOnly`] and
/// [`File::verify_payload`] performs the deferred check.
pub struct File {
    root: DataRoot,
    store: Store,
    verify: Verify,
    payload: OnceLock<Result<(), DataError>>,
}

impl File {
    /// Environment variable checked first for an explicit path.
    pub const ENV: &'static str = FILE_ENV;
    /// Alias environment variable checked after [`File::ENV`].
    pub const ALIAS_ENV: &'static str = STAR_CATALOG_FILE_ENV;
    /// Default file name opened from `OCTANT_DATA_DIR`.
    pub const NAME: &'static str = FILE_NAME;

    fn new(root: &DataRoot, store: Store, verify: Verify) -> Self {
        Self {
            root: root.clone(),
            store,
            verify,
            payload: OnceLock::new(),
        }
    }

    /// Opens `<root>/stars.octant` through a read-only memory map.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError`] for unknown names, missing or non-regular files,
    /// symlinks, size violations and mapping failures.
    #[cfg(feature = "mmap")]
    pub fn open(root: &DataRoot) -> Result<Self, LoadError> {
        Self::open_with_verify(root, Verify::Payload)
    }

    /// Opens `<root>/stars.octant` with an explicit verification mode.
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
    /// Returns [`LoadError::PathNotAllowed`] when the path escapes `root`, and
    /// the same errors as [`File::open`].
    #[cfg(feature = "mmap")]
    pub fn open_path(root: &DataRoot, path: impl AsRef<Path>) -> Result<Self, LoadError> {
        Self::open_path_with_verify(root, path, Verify::Payload)
    }

    /// Opens an explicit path with an explicit verification mode.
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

    /// Copies `<root>/stars.octant` into memory instead of mapping it.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_copy(root: &DataRoot) -> Result<Self, LoadError> {
        Self::open_copy_with_verify(root, Verify::Payload)
    }

    /// Copies `<root>/stars.octant` into memory with an explicit mode.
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

    /// Copies an explicit path inside `root` with an explicit mode.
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

    /// Opens `OCTANT_STARS_FILE`, then `OCTANT_STAR_CATALOG_FILE`, then
    /// `OCTANT_DATA_DIR/stars.octant`.
    ///
    /// An explicit path is confined to the canonical `OCTANT_DATA_DIR` root.
    /// The payload is verified by default.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::DataDirNotSet`] when `OCTANT_DATA_DIR` is unset,
    /// [`LoadError::DataDirRequiredForExplicitPath`] when an explicit variable
    /// is set without `OCTANT_DATA_DIR`, and forwards path/mapping errors.
    pub fn open_from_env() -> Result<Self, LoadError> {
        Self::open_from_env_with_verify(Verify::Payload)
    }

    /// Like [`File::open_from_env`] with an explicit verification mode.
    ///
    /// # Errors
    ///
    /// See [`File::open_from_env`].
    pub fn open_from_env_with_verify(verify: Verify) -> Result<Self, LoadError> {
        let explicit = std::env::var_os(FILE_ENV)
            .map(PathBuf::from)
            .or_else(|| std::env::var_os(STAR_CATALOG_FILE_ENV).map(PathBuf::from));
        if let Some(path) = explicit {
            let root = stars_root_from_env().map_err(|error| match error {
                LoadError::DataDirNotSet => {
                    LoadError::DataDirRequiredForExplicitPath { path: path.clone() }
                }
                other => other,
            })?;
            return Self::open_explicit(&root, &path, verify);
        }
        let root = stars_root_from_env()?;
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

    /// Returns the verification mode requested at open time.
    #[must_use]
    pub const fn verify_mode(&self) -> Verify {
        self.verify
    }

    /// Returns whether this handle has successfully verified the payload so
    /// far.
    #[must_use]
    pub fn payload_verified(&self) -> bool {
        self.payload.get().is_some_and(Result::is_ok)
    }

    /// Verifies the payload SHA-256 once and caches the outcome.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::ChecksumMismatch`] or a structural error.
    pub fn verify_payload(&self) -> Result<(), DataError> {
        *self
            .payload
            .get_or_init(|| Container::parse(self.store.as_bytes(), Verify::Payload).map(|_| ()))
    }

    /// Verifies the payload (when opened in `Payload` mode) and parses the star
    /// catalog.
    ///
    /// When opened in [`Verify::Payload`] mode the payload is verified once
    /// and the result is cached on this handle; subsequent calls parse only the
    /// structure.
    ///
    /// # Errors
    ///
    /// Returns [`DataError`] for checksum, container, section or star catalog
    /// bank validation failures.
    pub fn catalog(&self) -> Result<StarCatalog<'_>, DataError> {
        let bytes = self.store.as_bytes();
        if self.verify == Verify::Payload {
            if let Some(result) = self.payload.get() {
                return match result {
                    Ok(()) => StarCatalog::from_bytes_with_verify(bytes, Verify::HeaderOnly),
                    Err(error) => Err(*error),
                };
            }
            let container = Container::parse(bytes, Verify::Payload)?;
            let catalog = StarCatalog::from_container(container)?;
            let _ = self.payload.set(Ok(()));
            Ok(catalog)
        } else {
            StarCatalog::from_bytes_with_verify(bytes, Verify::HeaderOnly)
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
