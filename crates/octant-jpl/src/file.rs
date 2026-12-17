//! `std`-only file loader for JPL DE containers.

use std::path::Path;

use octant_data::{DataError, DataRoot, LoadError, Verify};
use octant_spk::File as SpkFile;

use crate::ephemeris::{Ephemeris, FILE_ENV, FILE_NAME};
use crate::error::EvalError;

/// Owns a data root and the mapped (or copied) `.octant` container.
///
/// Delegates path confinement, size limits and mapping to `octant-spk` /
/// `octant-data`. `open*` constructors verify the payload SHA-256; the
/// `*_with_verify` variants accept [`Verify::HeaderOnly`] with a deferred
/// [`File::verify_payload`].
#[derive(Debug)]
pub struct File {
    inner: SpkFile,
}

impl File {
    /// Environment variable that points at an explicit container:
    /// `OCTANT_JPL_FILE`.
    pub const ENV: &'static str = FILE_ENV;
    /// Default file name inside `OCTANT_DATA_DIR`.
    pub const NAME: &'static str = FILE_NAME;

    /// Opens `<root>/jpl_de.octant` through a read-only memory map.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError`] for path, mapping or size violations.
    #[cfg(feature = "mmap")]
    pub fn open(root: &DataRoot) -> Result<Self, LoadError> {
        Ok(Self {
            inner: SpkFile::open(root)?,
        })
    }

    /// Opens `<root>/jpl_de.octant` with an explicit [`Verify`] mode.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "mmap")]
    pub fn open_with_verify(root: &DataRoot, verify: Verify) -> Result<Self, LoadError> {
        Ok(Self {
            inner: SpkFile::open_with_verify(root, verify)?,
        })
    }

    /// Opens an explicit path inside `root` through a read-only memory map.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "mmap")]
    pub fn open_path(root: &DataRoot, path: impl AsRef<Path>) -> Result<Self, LoadError> {
        Ok(Self {
            inner: SpkFile::open_path(root, path)?,
        })
    }

    /// Opens an explicit path with an explicit [`Verify`] mode.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "mmap")]
    pub fn open_path_with_verify(
        root: &DataRoot,
        path: impl AsRef<Path>,
        verify: Verify,
    ) -> Result<Self, LoadError> {
        Ok(Self {
            inner: SpkFile::open_path_with_verify(root, path, verify)?,
        })
    }

    /// Copies `<root>/jpl_de.octant` into memory instead of mapping it.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_copy(root: &DataRoot) -> Result<Self, LoadError> {
        Ok(Self {
            inner: SpkFile::open_copy(root)?,
        })
    }

    /// Copies `<root>/jpl_de.octant` with an explicit [`Verify`] mode.
    ///
    /// # Errors
    ///
    /// See [`File::open`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_copy_with_verify(root: &DataRoot, verify: Verify) -> Result<Self, LoadError> {
        Ok(Self {
            inner: SpkFile::open_copy_with_verify(root, verify)?,
        })
    }

    /// Copies an explicit path inside `root` into memory.
    ///
    /// # Errors
    ///
    /// See [`File::open_path`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_path_copy(root: &DataRoot, path: impl AsRef<Path>) -> Result<Self, LoadError> {
        Ok(Self {
            inner: SpkFile::open_path_copy(root, path)?,
        })
    }

    /// Copies an explicit path with an explicit [`Verify`] mode.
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
        Ok(Self {
            inner: SpkFile::open_path_copy_with_verify(root, path, verify)?,
        })
    }

    /// Opens `OCTANT_JPL_FILE` (or `OCTANT_SPK_FILE`) or
    /// `OCTANT_DATA_DIR/jpl_de.octant`, verifying the payload.
    ///
    /// # Errors
    ///
    /// See [`octant_spk::File::open_from_env`].
    pub fn open_from_env() -> Result<Self, LoadError> {
        Ok(Self {
            inner: SpkFile::open_from_env()?,
        })
    }

    /// Like [`File::open_from_env`] with an explicit [`Verify`] mode.
    ///
    /// # Errors
    ///
    /// See [`octant_spk::File::open_from_env`].
    pub fn open_from_env_with_verify(verify: Verify) -> Result<Self, LoadError> {
        Ok(Self {
            inner: SpkFile::open_from_env_with_verify(verify)?,
        })
    }

    /// Returns the raw container bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.inner.bytes()
    }

    /// Returns the canonical data root this file was opened from.
    #[must_use]
    pub fn root(&self) -> &Path {
        self.inner.root()
    }

    /// Returns the [`Verify`] mode requested at open time.
    #[must_use]
    pub fn verify_mode(&self) -> Verify {
        self.inner.verify_mode()
    }

    /// Returns whether this handle has successfully verified the payload.
    #[must_use]
    pub fn payload_verified(&self) -> bool {
        self.inner.payload_verified()
    }

    /// Verifies the payload SHA-256 once per handle and caches the outcome.
    ///
    /// # Errors
    ///
    /// Returns [`DataError`] on checksum or structural errors.
    pub fn verify_payload(&self) -> Result<(), DataError> {
        self.inner.verify_payload()
    }

    /// Verifies the payload (in `Payload` mode) and parses the ephemeris.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError`] for checksum/container/frame errors.
    pub fn ephemeris(&self) -> Result<Ephemeris<'_>, EvalError> {
        if self.verify_mode() == Verify::Payload {
            self.verify_payload()?;
            Ephemeris::from_verified_bytes(self.bytes())
        } else {
            Ephemeris::from_bytes_with_verify(self.bytes(), Verify::HeaderOnly)
        }
    }
}
