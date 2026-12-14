//! `std`-only file loader shared by all VSOP87 variants.

use std::path::Path;
use std::sync::OnceLock;

use octant_data::{Container, DataError, DataRoot, DataStore, LoadError, Store, Verify};

/// Owns a data root and a loaded store.
pub(crate) struct FileData {
    _root: DataRoot,
    store: Store,
    verification: OnceLock<Result<(), DataError>>,
}

impl FileData {
    fn new(root: &DataRoot, store: Store) -> Self {
        Self {
            _root: root.clone(),
            store,
            verification: OnceLock::new(),
        }
    }

    /// Returns the loaded bytes.
    pub(crate) fn as_bytes(&self) -> &[u8] {
        self.store.as_bytes()
    }

    /// Verifies the payload SHA-256 once for this file handle.
    ///
    /// Later calls are free. `OnceLock` makes concurrent first calls wait for
    /// the same verification result.
    pub(crate) fn ensure_verified(&self) -> Result<(), DataError> {
        *self
            .verification
            .get_or_init(|| Container::parse(self.store.as_bytes(), Verify::Payload).map(|_| ()))
    }

    /// Opens a bundled file through a read-only map.
    #[cfg(feature = "mmap")]
    pub(crate) fn open_mmap(root: &DataRoot, file_name: &str) -> Result<Self, LoadError> {
        Ok(Self::new(root, Store::Mmap(root.open(file_name)?)))
    }

    /// Opens an explicit path through a read-only map.
    #[cfg(feature = "mmap")]
    pub(crate) fn open_path_mmap(
        root: &DataRoot,
        path: impl AsRef<Path>,
    ) -> Result<Self, LoadError> {
        Ok(Self::new(root, Store::Mmap(root.open_path(path)?)))
    }

    /// Opens a bundled file by copying it into memory.
    #[cfg(feature = "copy-fallback")]
    pub(crate) fn open_copy(root: &DataRoot, file_name: &str) -> Result<Self, LoadError> {
        Ok(Self::new(root, Store::Copy(root.open_copy(file_name)?)))
    }

    /// Opens an explicit path by copying it into memory.
    #[cfg(feature = "copy-fallback")]
    pub(crate) fn open_path_copy(
        root: &DataRoot,
        path: impl AsRef<Path>,
    ) -> Result<Self, LoadError> {
        Ok(Self::new(root, Store::Copy(root.open_path_copy(path)?)))
    }

    /// Resolves `OCTANT_VSOP87*_FILE` or `OCTANT_DATA_DIR` and opens the file.
    ///
    /// An explicit `OCTANT_VSOP87*_FILE` path is confined to the canonical
    /// `OCTANT_DATA_DIR` root: the variable is read through [`DataRoot::from_env`]
    /// and the path is opened with [`DataRoot::open_path`]. If the explicit
    /// variable is set while `OCTANT_DATA_DIR` is missing, this returns
    /// [`LoadError::DataDirRequiredForExplicitPath`].
    pub(crate) fn open_from_env(file_name: &str, env_name: &str) -> Result<Self, LoadError> {
        if let Some(value) = std::env::var_os(env_name) {
            let path = std::path::PathBuf::from(value);
            let root = DataRoot::from_env().map_err(|error| match error {
                LoadError::DataDirNotSet => {
                    LoadError::DataDirRequiredForExplicitPath { path: path.clone() }
                }
                other => other,
            })?;
            return Self::open_explicit(&root, &path);
        }

        let root = DataRoot::from_env()?;
        Self::open_bundled(&root, file_name)
    }

    #[cfg(feature = "mmap")]
    fn open_explicit(root: &DataRoot, path: &Path) -> Result<Self, LoadError> {
        Self::open_path_mmap(root, path)
    }

    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    fn open_explicit(root: &DataRoot, path: &Path) -> Result<Self, LoadError> {
        Self::open_path_copy(root, path)
    }

    #[cfg(feature = "mmap")]
    fn open_bundled(root: &DataRoot, file_name: &str) -> Result<Self, LoadError> {
        Self::open_mmap(root, file_name)
    }

    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    fn open_bundled(root: &DataRoot, file_name: &str) -> Result<Self, LoadError> {
        Self::open_copy(root, file_name)
    }
}
