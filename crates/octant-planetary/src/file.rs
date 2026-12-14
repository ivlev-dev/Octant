//! `std`-only file loader for the planetary containers.
//!
//! Mirrors the other theory crates: the file is opened read-only (memory map by
//! default, copy fallback on request), the payload SHA-256 is verified once per
//! handle, and [`File::dataset`] then parses the header without re-hashing.

use std::path::Path;
use std::sync::OnceLock;

use octant_data::{Container, DataError, DataRoot, DataStore, LoadError, Store, Verify};

use crate::dataset::{FILE_ENV, Planetary};
use crate::theory::Theory;

/// Owns a data root and the mapped (or copied) container.
pub struct File {
    root: DataRoot,
    store: Store,
    verification: OnceLock<Result<(), DataError>>,
}

impl File {
    /// Environment variable that points at an explicit container.
    pub const ENV: &'static str = FILE_ENV;

    fn new(root: &DataRoot, store: Store) -> Self {
        Self {
            root: root.clone(),
            store,
            verification: OnceLock::new(),
        }
    }

    /// Opens `<root>/<theory>.octant` through a read-only memory map.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError`] for unknown names, missing or non-regular files,
    /// symlinks, size violations and mapping failures.
    #[cfg(feature = "mmap")]
    pub fn open(root: &DataRoot, theory: Theory) -> Result<Self, LoadError> {
        Ok(Self::new(root, Store::Mmap(root.open(theory.file_name())?)))
    }

    /// Opens an explicit path inside `root` through a read-only memory map.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::PathNotAllowed`] when the resolved file is outside
    /// the canonical root, and the same errors as [`File::open`].
    #[cfg(feature = "mmap")]
    pub fn open_path(root: &DataRoot, path: impl AsRef<Path>) -> Result<Self, LoadError> {
        Ok(Self::new(root, Store::Mmap(root.open_path(path)?)))
    }

    /// Opens `<root>/<theory>.octant` by copying it into memory.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_copy(root: &DataRoot, theory: Theory) -> Result<Self, LoadError> {
        Ok(Self::new(
            root,
            Store::Copy(root.open_copy(theory.file_name())?),
        ))
    }

    /// Opens an explicit path by copying it into memory.
    ///
    /// # Errors
    ///
    /// See [`File::open_path`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_path_copy(root: &DataRoot, path: impl AsRef<Path>) -> Result<Self, LoadError> {
        Ok(Self::new(root, Store::Copy(root.open_path_copy(path)?)))
    }

    /// Opens `OCTANT_PLANETARY_FILE` or `OCTANT_DATA_DIR/<theory>.octant`.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::DataDirNotSet`] when neither variable is present and
    /// forwards the loader errors otherwise.
    pub fn open_from_env(theory: Theory) -> Result<Self, LoadError> {
        if let Some(value) = std::env::var_os(Self::ENV) {
            let path = std::path::PathBuf::from(value);
            let parent = match path.parent() {
                Some(parent) if !parent.as_os_str().is_empty() => parent,
                _ => Path::new("."),
            };
            let root = DataRoot::new(parent)?;
            return Self::open_explicit(&root, &path);
        }
        let root = DataRoot::from_env()?;
        Self::open_bundled(&root, theory)
    }

    #[cfg(feature = "mmap")]
    fn open_explicit(root: &DataRoot, path: &Path) -> Result<Self, LoadError> {
        Self::open_path(root, path)
    }

    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    fn open_explicit(root: &DataRoot, path: &Path) -> Result<Self, LoadError> {
        Self::open_path_copy(root, path)
    }

    #[cfg(feature = "mmap")]
    fn open_bundled(root: &DataRoot, theory: Theory) -> Result<Self, LoadError> {
        Self::open(root, theory)
    }

    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    fn open_bundled(root: &DataRoot, theory: Theory) -> Result<Self, LoadError> {
        Self::open_copy(root, theory)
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

    /// Verifies the payload SHA-256 once for this handle and parses the dataset.
    ///
    /// # Errors
    ///
    /// Returns [`DataError`] when the checksum fails or the container does not
    /// belong to a supported planetary theory.
    pub fn dataset(&self) -> Result<Planetary<'_>, DataError> {
        let verification = *self
            .verification
            .get_or_init(|| Container::parse(self.store.as_bytes(), Verify::Payload).map(|_| ()));
        verification?;
        Planetary::from_verified_bytes(self.store.as_bytes())
    }
}

impl core::fmt::Debug for File {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("File")
            .field("root", &self.root.root())
            .field("len", &self.store.as_bytes().len())
            .finish_non_exhaustive()
    }
}
