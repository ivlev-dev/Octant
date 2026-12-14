//! `std`-only file loader for `elp82b.octant`.
//!
//! Mirrors `octant-vsop87`'s loader: the file is opened read-only (memory map by
//! default, copy fallback on request), the payload SHA-256 is verified once per
//! handle, and [`File::dataset`] then parses the header without re-hashing.

use std::path::Path;
use std::sync::OnceLock;

use octant_data::{Container, DataError, DataRoot, DataStore, LoadError, Store, Verify};

use crate::dataset::{Elp82b, FILE_ENV, FILE_NAME};

/// Owns a data root and the mapped (or copied) container.
///
/// The handle keeps the canonical root and the byte store alive for any
/// [`Elp82b`](crate::Elp82b) borrowing from it. The payload SHA-256 is verified
/// once per handle (the first [`File::dataset`] call) and cached in a
/// `OnceLock`, so concurrent first callers wait for the same result. The handle
/// is immutable and safe to share across threads.
pub struct File {
    root: DataRoot,
    store: Store,
    verification: OnceLock<Result<(), DataError>>,
}

impl File {
    /// Bundled container file name (`elp82b.octant`).
    pub const FILE_NAME: &'static str = FILE_NAME;
    /// Environment variable that points at an explicit file.
    pub const ENV: &'static str = FILE_ENV;

    fn new(root: &DataRoot, store: Store) -> Self {
        Self {
            root: root.clone(),
            store,
            verification: OnceLock::new(),
        }
    }

    /// Opens the bundled `elp82b.octant` through a read-only memory map.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError`] for unknown names, missing or non-regular files,
    /// symlinks, size violations and mapping failures.
    #[cfg(feature = "mmap")]
    pub fn open(root: &DataRoot) -> Result<Self, LoadError> {
        Ok(Self::new(root, Store::Mmap(root.open(Self::FILE_NAME)?)))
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

    /// Opens the bundled file by copying it into memory.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_copy(root: &DataRoot) -> Result<Self, LoadError> {
        Ok(Self::new(
            root,
            Store::Copy(root.open_copy(Self::FILE_NAME)?),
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

    /// Opens `OCTANT_ELP82B_FILE` or `OCTANT_DATA_DIR/elp82b.octant`.
    ///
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
        if let Some(value) = std::env::var_os(Self::ENV) {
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
        Self::open_bundled(&root)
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
    fn open_bundled(root: &DataRoot) -> Result<Self, LoadError> {
        Self::open(root)
    }

    #[cfg(all(not(feature = "mmap"), feature = "copy-fallback"))]
    fn open_bundled(root: &DataRoot) -> Result<Self, LoadError> {
        Self::open_copy(root)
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
    /// The digest is computed at most once per `File`; later calls reuse the
    /// cached result. Structural and theory-level validation still run on every
    /// call, so bind the returned [`Elp82b`](crate::Elp82b) once and reuse it
    /// rather than calling this method in a hot loop.
    ///
    /// # Errors
    ///
    /// Returns [`DataError`] when the checksum fails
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
        let verification = *self
            .verification
            .get_or_init(|| Container::parse(self.store.as_bytes(), Verify::Payload).map(|_| ()));
        verification?;
        Elp82b::from_verified_bytes(self.store.as_bytes())
    }
}

impl core::fmt::Debug for File {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("File")
            .field("root", &self.root.root())
            .field("len", &self.store.as_bytes().len())
            .finish_non_exhaustive()
    }
}
