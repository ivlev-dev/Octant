//! `std`-only file loader for ELP/MPP02 containers.
//!
//! Mirrors `octant-elp2000`'s loader: the file is opened read-only (memory map
//! by default, copy fallback on request), the payload SHA-256 is verified once
//! per handle, and [`File::dataset`] then parses without re-hashing. The
//! pre-expanded phase-coefficient block is built once and cached in the
//! handle, so repeated `File::dataset` calls borrow it without allocating.
//!
//! The env variable [`crate::FILE_ENV`] (`OCTANT_ELPMPP02_FILE`), if set, must
//! point inside the canonical `OCTANT_DATA_DIR` root.

use std::path::Path;
use std::sync::OnceLock;

use octant_data::{Container, DataError, DataRoot, DataStore, LoadError, Store, Verify};

use crate::dataset::{CachedPolynomials, Elpmpp02, FILE_ENV, FILE_NAME, prepare_cached};
use crate::model::Variant;

/// Owns a data root and the mapped (or copied) container.
pub struct File {
    root: DataRoot,
    store: Store,
    verify: Verify,
    payload: OnceLock<Result<(), DataError>>,
    coefficients: OnceLock<Result<CachedPolynomials, DataError>>,
}

impl File {
    /// Default bundled file name (`elpmpp02.octant`, the LLR variant by
    /// convention when the caller chooses its own naming).
    pub const FILE_NAME: &'static str = FILE_NAME;
    /// File names of the two converter outputs.
    pub const FILE_NAMES: [&'static str; 2] = crate::dataset::FILE_NAMES;
    /// Environment variable that points at an explicit file.
    pub const ENV: &'static str = FILE_ENV;

    fn new(root: &DataRoot, store: Store, verify: Verify) -> Self {
        Self {
            root: root.clone(),
            store,
            verify,
            payload: OnceLock::new(),
            coefficients: OnceLock::new(),
        }
    }

    /// Opens the bundled `elpmpp02.octant` through a read-only memory map.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError`] for missing/non-regular files, symlinks, size
    /// violations and mapping failures.
    #[cfg(feature = "mmap")]
    pub fn open(root: &DataRoot) -> Result<Self, LoadError> {
        Self::open_with_verify(root, Verify::Payload)
    }

    /// Opens the bundled `elpmpp02.octant` with an explicit [`Verify`] mode.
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

    /// Opens the converter output for `variant` (`elpmpp02-llr.octant` or
    /// `elpmpp02-de405.octant`) through a read-only memory map.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "mmap")]
    pub fn open_variant(root: &DataRoot, variant: Variant) -> Result<Self, LoadError> {
        Self::open_variant_with_verify(root, variant, Verify::Payload)
    }

    /// Opens the converter output for `variant` with an explicit [`Verify`].
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "mmap")]
    pub fn open_variant_with_verify(
        root: &DataRoot,
        variant: Variant,
        verify: Verify,
    ) -> Result<Self, LoadError> {
        Ok(Self::new(
            root,
            Store::Mmap(root.open(variant.file_name())?),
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

    /// Opens an explicit path inside `root` with an explicit [`Verify`] mode.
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

    /// Opens the converter output for `variant` by copying it into memory.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_variant_copy(root: &DataRoot, variant: Variant) -> Result<Self, LoadError> {
        Self::open_variant_copy_with_verify(root, variant, Verify::Payload)
    }

    /// Opens the converter output for `variant` by copying it into memory with
    /// an explicit [`Verify`] mode.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_variant_copy_with_verify(
        root: &DataRoot,
        variant: Variant,
        verify: Verify,
    ) -> Result<Self, LoadError> {
        Ok(Self::new(
            root,
            Store::Copy(root.open_copy(variant.file_name())?),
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

    /// Opens `OCTANT_ELPMPP02_FILE` or `OCTANT_DATA_DIR/elpmpp02.octant`.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::DataDirNotSet`], `DataDirRequiredForExplicitPath`,
    /// `PathNotAllowed`, `SymlinkNotAllowed`, `FileNotFound`, `TooLarge`,
    /// `ConcurrentModification`, `MmapFailed` and other loader errors.
    pub fn open_from_env() -> Result<Self, LoadError> {
        Self::open_from_env_with_verify(Verify::Payload)
    }

    /// Opens `OCTANT_ELPMPP02_FILE` or `OCTANT_DATA_DIR/elpmpp02.octant` with
    /// an explicit [`Verify`] mode.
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

    /// Opens `OCTANT_ELPMPP02_FILE` or `OCTANT_DATA_DIR/<variant file>`.
    ///
    /// When the explicit environment variable is set it takes precedence and
    /// the dataset reports the variant actually stored in that container.
    ///
    /// # Errors
    ///
    /// See [`File::open_from_env`].
    pub fn open_from_env_variant(variant: Variant) -> Result<Self, LoadError> {
        Self::open_from_env_variant_with_verify(variant, Verify::Payload)
    }

    /// Opens `OCTANT_ELPMPP02_FILE` or `OCTANT_DATA_DIR/<variant file>` with an
    /// explicit [`Verify`] mode.
    ///
    /// # Errors
    ///
    /// See [`File::open_from_env`].
    pub fn open_from_env_variant_with_verify(
        variant: Variant,
        verify: Verify,
    ) -> Result<Self, LoadError> {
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
        Self::open_variant_in_root(&root, variant, verify)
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

    #[cfg(feature = "mmap")]
    fn open_variant_in_root(
        root: &DataRoot,
        variant: Variant,
        verify: Verify,
    ) -> Result<Self, LoadError> {
        Self::open_variant_with_verify(root, variant, verify)
    }

    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    fn open_variant_in_root(
        root: &DataRoot,
        variant: Variant,
        verify: Verify,
    ) -> Result<Self, LoadError> {
        Self::open_variant_copy_with_verify(root, variant, verify)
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

    /// Verifies the payload SHA-256 (once per handle) and caches the outcome.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::ChecksumMismatch`] or a structural [`DataError`].
    pub fn verify_payload(&self) -> Result<(), DataError> {
        *self
            .payload
            .get_or_init(|| Container::parse(self.store.as_bytes(), Verify::Payload).map(|_| ()))
    }

    /// Verifies the payload once for this handle and parses the dataset.
    ///
    /// # Errors
    ///
    /// Returns [`DataError`] when a requested checksum fails or the container
    /// does not belong to ELP/MPP02 or fails structural validation.
    pub fn dataset(&self) -> Result<Elpmpp02<'_>, DataError> {
        let bytes = self.store.as_bytes();
        let container = if self.verify == Verify::Payload {
            if let Some(result) = self.payload.get() {
                match result {
                    Ok(()) => Container::parse(bytes, Verify::HeaderOnly)?,
                    Err(error) => return Err(*error),
                }
            } else {
                let container = match Container::parse(bytes, Verify::Payload) {
                    Ok(container) => container,
                    Err(error) => {
                        let _ = self.payload.set(Err(error));
                        return Err(error);
                    }
                };
                let _ = self.payload.set(Ok(()));
                container
            }
        } else {
            Container::parse(bytes, Verify::HeaderOnly)?
        };
        let cached = match self.coefficients.get() {
            Some(result) => result,
            None => {
                let result = prepare_cached(container);
                let _ = self.coefficients.set(result);
                self.coefficients
                    .get()
                    .expect("coefficients were just initialized")
            }
        };
        match cached {
            Ok(cached) => Elpmpp02::from_container_with_cache(container, cached),
            Err(error) => Err(*error),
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
