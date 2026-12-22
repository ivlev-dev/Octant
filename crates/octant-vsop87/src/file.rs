//! `std`-only file loader shared by all VSOP87 variants.
//!
//! Verification modes mirror `octant-planetary::File`: [`Verify::Payload`]
//! (the default) hashes the payload before the variant's `File::dataset`
//! returns, while [`Verify::HeaderOnly`] is an explicit opt-in that runs only
//! the structural parser and leaves the checksum to a deferred
//! `File::verify_payload` call.

use std::path::Path;
use std::sync::OnceLock;

use octant_data::{Container, DataError, DataRoot, DataStore, LoadError, Store, Verify};

/// Owns a data root and a loaded store.
pub(crate) struct FileData {
    _root: DataRoot,
    store: Store,
    /// Mode requested at open time; `dataset()` honours it.
    verify: Verify,
    /// Cached [`Verify::Payload`] parse (structure plus SHA-256).
    payload: OnceLock<Result<(), DataError>>,
}

impl FileData {
    fn new(root: &DataRoot, store: Store, verify: Verify) -> Self {
        Self {
            _root: root.clone(),
            store,
            verify,
            payload: OnceLock::new(),
        }
    }

    /// Returns the loaded bytes.
    pub(crate) fn as_bytes(&self) -> &[u8] {
        self.store.as_bytes()
    }

    /// Returns the [`Verify`] mode requested at open time.
    pub(crate) const fn verify_mode(&self) -> Verify {
        self.verify
    }

    /// Returns whether this handle has successfully verified the payload
    /// SHA-256 so far.
    pub(crate) fn payload_verified(&self) -> bool {
        self.payload.get().is_some_and(Result::is_ok)
    }

    /// Returns the cached payload-verification outcome, if any.
    pub(crate) fn cached_payload(&self) -> Option<&Result<(), DataError>> {
        self.payload.get()
    }

    /// Caches a payload-verification outcome (first writer wins).
    pub(crate) fn cache_payload(&self, result: Result<(), DataError>) {
        let _ = self.payload.set(result);
    }

    /// Verifies the payload SHA-256 once for this file handle.
    ///
    /// Later calls are free. `OnceLock` makes concurrent first calls wait for
    /// the same verification result. The full structural parse runs as part of
    /// the check and its outcome is cached together with the digest.
    pub(crate) fn verify_payload(&self) -> Result<(), DataError> {
        *self
            .payload
            .get_or_init(|| Container::parse(self.store.as_bytes(), Verify::Payload).map(|_| ()))
    }

    /// Opens a bundled file through a read-only map.
    #[cfg(feature = "mmap")]
    pub(crate) fn open_mmap(
        root: &DataRoot,
        file_name: &str,
        verify: Verify,
    ) -> Result<Self, LoadError> {
        Ok(Self::new(root, Store::Mmap(root.open(file_name)?), verify))
    }

    /// Opens an explicit path through a read-only map.
    #[cfg(feature = "mmap")]
    pub(crate) fn open_path_mmap(
        root: &DataRoot,
        path: impl AsRef<Path>,
        verify: Verify,
    ) -> Result<Self, LoadError> {
        Ok(Self::new(root, Store::Mmap(root.open_path(path)?), verify))
    }

    /// Opens a bundled file by copying it into memory.
    #[cfg(feature = "copy-fallback")]
    pub(crate) fn open_copy(
        root: &DataRoot,
        file_name: &str,
        verify: Verify,
    ) -> Result<Self, LoadError> {
        Ok(Self::new(
            root,
            Store::Copy(root.open_copy(file_name)?),
            verify,
        ))
    }

    /// Opens an explicit path by copying it into memory.
    #[cfg(feature = "copy-fallback")]
    pub(crate) fn open_path_copy(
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

    /// Resolves `OCTANT_VSOP87*_FILE` or `OCTANT_DATA_DIR` and opens the file.
    ///
    /// An explicit `OCTANT_VSOP87*_FILE` path is confined to the canonical
    /// `OCTANT_DATA_DIR` root: the variable is read through [`DataRoot::from_env`]
    /// and the path is opened with [`DataRoot::open_path`]. If the explicit
    /// variable is set while `OCTANT_DATA_DIR` is missing, this returns
    /// [`LoadError::DataDirRequiredForExplicitPath`].
    pub(crate) fn open_from_env(
        file_name: &str,
        env_name: &str,
        verify: Verify,
    ) -> Result<Self, LoadError> {
        if let Some(value) = std::env::var_os(env_name) {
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
        Self::open_bundled(&root, file_name, verify)
    }

    #[cfg(feature = "mmap")]
    fn open_explicit(root: &DataRoot, path: &Path, verify: Verify) -> Result<Self, LoadError> {
        Self::open_path_mmap(root, path, verify)
    }

    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    fn open_explicit(root: &DataRoot, path: &Path, verify: Verify) -> Result<Self, LoadError> {
        Self::open_path_copy(root, path, verify)
    }

    #[cfg(feature = "mmap")]
    fn open_bundled(root: &DataRoot, file_name: &str, verify: Verify) -> Result<Self, LoadError> {
        Self::open_mmap(root, file_name, verify)
    }

    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    fn open_bundled(root: &DataRoot, file_name: &str, verify: Verify) -> Result<Self, LoadError> {
        Self::open_copy(root, file_name, verify)
    }
}
