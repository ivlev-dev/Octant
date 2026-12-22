//! Data roots and read-only stores.

use std::fs;
#[cfg(any(feature = "mmap", feature = "copy-fallback"))]
use std::fs::{File, Metadata, OpenOptions};
use std::path::{Path, PathBuf};

use crate::LoadError;
#[cfg(any(feature = "mmap", feature = "copy-fallback"))]
use crate::{DataStore, path};

#[cfg(feature = "copy-fallback")]
use std::io::Read;

#[cfg(feature = "mmap")]
use crate::mmap::map_read_only;

/// Default upper bound for a data file: 128 MiB.
///
/// This is a **resource limit, not a security boundary**: it stops an accidental
/// `mmap` of an enormous or special file before address space and parser work
/// are committed, while the parser itself stays linear in the checked size.
///
/// The largest containers of the workspace are VSOP2013 (~80 MiB) and VSOP2010
/// (~77 MiB); VSOP87 is about 5 MB, ELP2000-82B about 20 MB and TOP2010/TOP2013
/// about 9 and 11 MB, so the default loads every published container and leaves
/// room for future theories. `DataRoot::with_max_file_size` overrides it for
/// callers that want a tighter or looser bound.
pub const DEFAULT_MAX_FILE_SIZE: u64 = 128 * 1024 * 1024;

/// Default upper bound for a numerical ephemeris file: 16 GiB.
///
/// Numerical DE containers can be several gigabytes (DE440s is ~33 MB, DE440
/// and DE441 are multi-GB). This limit is intended for callers that open
/// `jpl_de.octant` or other numerical containers through
/// [`DataRoot::new_numeric`]. Like [`DEFAULT_MAX_FILE_SIZE`] it is a resource
/// guard, not a security boundary; all path, symlink and TOCTOU checks are
/// identical for both limits.
pub const DEFAULT_MAX_FILE_SIZE_NUMERIC: u64 = 16 * 1024 * 1024 * 1024;

/// Environment variable that overrides the maximum file size (in bytes) for
/// [`DataRoot::from_env`]. Invalid or zero values are ignored.
pub const MAX_FILE_SIZE_ENV: &str = "OCTANT_MAX_FILE_SIZE";

/// A canonicalised data directory with a path allowlist.
///
/// `DataRoot` resolves both bundled names (`vsop87a.octant` and the other
/// entries of the allowlist) and explicit paths. Every opened file must be a
/// non-empty regular file inside the canonical root, must not be a symlink or
/// Windows reparse point, must not exceed [`DataRoot::max_file_size`] bytes, and
/// is opened read-only.
///
/// The struct is cheap to clone and safe to share across threads; opening a
/// file is independent per call and the returned store keeps whatever file
/// handle it needs.
///
/// Only available with the `std` feature.
///
/// # Example
///
/// ```no_run
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # #[cfg(all(feature = "std", feature = "mmap"))]
/// # {
/// use octant_data::DataRoot;
///
/// let root = DataRoot::new("/path/to/octant-data")?;
/// let store = root.open("vsop87a.octant")?;
/// assert!(!store.as_bytes().is_empty());
/// # }
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct DataRoot {
    root: PathBuf,
    max_file_size: u64,
}

impl DataRoot {
    /// Canonicalises `root` and prepares it for loading data files.
    ///
    /// The default size limit is [`DEFAULT_MAX_FILE_SIZE`] (128 MiB).
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::FileNotFound`] when the directory is missing and
    /// [`LoadError::NotAFile`] when the path is not a directory. Other
    /// canonicalisation failures are reported as [`LoadError::Io`].
    pub fn new(root: impl AsRef<Path>) -> Result<Self, LoadError> {
        let requested = root.as_ref();
        let canonical = fs::canonicalize(requested).map_err(|error| io_error(requested, error))?;
        let metadata = fs::metadata(&canonical).map_err(|error| io_error(requested, error))?;
        if !metadata.is_dir() {
            return Err(LoadError::NotAFile { path: canonical });
        }
        Ok(Self {
            root: canonical,
            max_file_size: DEFAULT_MAX_FILE_SIZE,
        })
    }

    /// Canonicalises `root` and sets a custom maximum file size in bytes.
    ///
    /// The limit is a resource guard, not a security boundary; it is checked
    /// before opening and after mapping/copying every file.
    ///
    /// # Errors
    ///
    /// See [`DataRoot::new`].
    pub fn with_max_file_size(
        root: impl AsRef<Path>,
        max_file_size: u64,
    ) -> Result<Self, LoadError> {
        let mut data_root = Self::new(root)?;
        data_root.max_file_size = max_file_size;
        Ok(data_root)
    }

    /// Canonicalises `root` and sets the numerical default limit
    /// ([`DEFAULT_MAX_FILE_SIZE_NUMERIC`], 16 GiB).
    ///
    /// Equivalent to [`DataRoot::new`] followed by setting the numeric limit;
    /// the path-policy and TOCTOU checks are unchanged.
    ///
    /// # Errors
    ///
    /// See [`DataRoot::new`].
    pub fn new_numeric(root: impl AsRef<Path>) -> Result<Self, LoadError> {
        let mut data_root = Self::new(root)?;
        data_root.max_file_size = DEFAULT_MAX_FILE_SIZE_NUMERIC;
        Ok(data_root)
    }

    /// Reads `OCTANT_DATA_DIR` and opens it as a data root.
    ///
    /// The variable must name an existing directory; the usual
    /// [`DataRoot::new`] validation applies. If `OCTANT_MAX_FILE_SIZE` is set
    /// to a positive decimal byte count, it overrides the default size limit.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::DataDirNotSet`] when the variable is missing and
    /// propagates [`DataRoot::new`] errors otherwise.
    pub fn from_env() -> Result<Self, LoadError> {
        let value = std::env::var_os("OCTANT_DATA_DIR").ok_or(LoadError::DataDirNotSet)?;
        let mut data_root = Self::new(value)?;
        if let Some(limit) = std::env::var_os(MAX_FILE_SIZE_ENV)
            .and_then(|value| value.to_str().and_then(|text| text.parse::<u64>().ok()))
            .filter(|limit| *limit > 0)
        {
            data_root.max_file_size = limit;
        }
        Ok(data_root)
    }

    /// Returns a copy of this root with a different maximum file size.
    #[must_use]
    pub fn with_limit(mut self, max_file_size: u64) -> Self {
        self.max_file_size = max_file_size;
        self
    }

    /// Returns the canonical root path.
    ///
    /// This is the result of filesystem canonicalisation, not the raw argument
    /// passed to [`DataRoot::new`].
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the configured maximum file size in bytes.
    #[must_use]
    pub const fn max_file_size(&self) -> u64 {
        self.max_file_size
    }

    /// Opens a bundled container by file name through a read-only memory map.
    ///
    /// The name must be a single `.octant` file name from the bundled
    /// allowlist; paths and traversal components are rejected before touching
    /// the filesystem.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::InvalidFileName`] for malformed names,
    /// [`LoadError::PathNotAllowed`] for valid-but-unknown names,
    /// [`LoadError::FileNotFound`] for missing files, [`LoadError::NotAFile`]
    /// for non-regular files, [`LoadError::SymlinkNotAllowed`] for symlinks,
    /// [`LoadError::EmptyFile`]/[`LoadError::TooLarge`] for size violations,
    /// [`LoadError::SizeChanged`]/[`LoadError::ConcurrentModification`] for
    /// concurrent changes and [`LoadError::MmapFailed`] for mapping failures.
    #[cfg(feature = "mmap")]
    pub fn open(&self, file_name: &str) -> Result<MmapStore, LoadError> {
        let path = self.resolve_name(file_name)?;
        self.open_mmap(&path)
    }

    /// Opens an explicit path inside the data root through a read-only map.
    ///
    /// The path is canonicalised and must resolve inside [`DataRoot::root`] and
    /// have the `.octant` extension. Symlinks are rejected before
    /// canonicalisation.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::PathNotAllowed`] when the resolved file is outside
    /// the canonical root, [`LoadError::InvalidFileName`] when it does not have
    /// the `.octant` extension, and the same errors as [`DataRoot::open`].
    #[cfg(feature = "mmap")]
    pub fn open_path(&self, path: impl AsRef<Path>) -> Result<MmapStore, LoadError> {
        let path = self.resolve_path(path.as_ref())?;
        self.open_mmap(&path)
    }

    /// Opens a bundled container by copying it into memory.
    ///
    /// This is an explicit fallback for platforms where memory maps are not
    /// usable. It is not enabled by default (feature `copy-fallback`). The
    /// same name, symlink, size and TOCTOU checks as [`DataRoot::open`] are
    /// performed, and the copied length is re-checked against the metadata
    /// snapshots.
    ///
    /// # Errors
    ///
    /// See [`DataRoot::open`]; a copy that does not fit in memory is reported
    /// as [`LoadError::TooLarge`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_copy(&self, file_name: &str) -> Result<CopyStore, LoadError> {
        let path = self.resolve_name(file_name)?;
        self.read_copy(&path)
    }

    /// Opens an explicit path inside the data root by copying it into memory.
    ///
    /// # Errors
    ///
    /// See [`DataRoot::open_path`] and [`DataRoot::open_copy`].
    #[cfg(feature = "copy-fallback")]
    pub fn open_path_copy(&self, path: impl AsRef<Path>) -> Result<CopyStore, LoadError> {
        let path = self.resolve_path(path.as_ref())?;
        self.read_copy(&path)
    }

    #[cfg(any(feature = "mmap", feature = "copy-fallback"))]
    fn resolve_name(&self, file_name: &str) -> Result<PathBuf, LoadError> {
        path::validate_file_name(file_name)?;
        if !path::is_allowed_file_name(file_name) {
            return Err(LoadError::PathNotAllowed {
                path: self.root.join(file_name),
                root: self.root.clone(),
            });
        }
        let full = self.root.join(file_name);
        reject_symlink(&full)?;
        Ok(full)
    }

    #[cfg(any(feature = "mmap", feature = "copy-fallback"))]
    fn resolve_path(&self, requested: &Path) -> Result<PathBuf, LoadError> {
        reject_symlink(requested)?;
        let canonical = fs::canonicalize(requested).map_err(|error| io_error(requested, error))?;
        if !canonical.starts_with(&self.root) {
            return Err(LoadError::PathNotAllowed {
                path: canonical,
                root: self.root.clone(),
            });
        }
        if !path::has_octant_extension(&canonical) {
            return Err(LoadError::InvalidFileName {
                name: canonical.display().to_string(),
            });
        }
        Ok(canonical)
    }

    #[cfg(feature = "mmap")]
    fn open_mmap(&self, path: &Path) -> Result<MmapStore, LoadError> {
        let before = checked_metadata(path, self.max_file_size)?;
        let before_identity = file_identity(&before);
        let file = open_read_only(path).map_err(|error| io_error(path, error))?;
        let opened = file.metadata().map_err(|error| io_error(path, error))?;
        if !opened.is_file() {
            return Err(LoadError::NotAFile {
                path: path.to_path_buf(),
            });
        }
        if opened.len() != before.len() {
            return Err(LoadError::SizeChanged {
                path: path.to_path_buf(),
            });
        }
        if file_identity(&opened) != before_identity {
            return Err(LoadError::ConcurrentModification {
                path: path.to_path_buf(),
            });
        }
        let size = opened.len();

        let mmap = map_read_only(&file).map_err(|source| LoadError::MmapFailed {
            path: path.to_path_buf(),
            source,
        })?;

        let after = file.metadata().map_err(|error| io_error(path, error))?;
        if after.len() != size {
            return Err(LoadError::SizeChanged {
                path: path.to_path_buf(),
            });
        }
        if file_identity(&after) != file_identity(&opened) {
            return Err(LoadError::ConcurrentModification {
                path: path.to_path_buf(),
            });
        }
        if mmap.len() as u64 != size {
            return Err(LoadError::SizeChanged {
                path: path.to_path_buf(),
            });
        }

        Ok(MmapStore { _file: file, mmap })
    }

    #[cfg(feature = "copy-fallback")]
    fn read_copy(&self, path: &Path) -> Result<CopyStore, LoadError> {
        let before = checked_metadata(path, self.max_file_size)?;
        let before_identity = file_identity(&before);
        let mut file = open_read_only(path).map_err(|error| io_error(path, error))?;
        let opened = file.metadata().map_err(|error| io_error(path, error))?;
        if opened.len() != before.len() {
            return Err(LoadError::SizeChanged {
                path: path.to_path_buf(),
            });
        }
        if file_identity(&opened) != before_identity {
            return Err(LoadError::ConcurrentModification {
                path: path.to_path_buf(),
            });
        }
        let size = usize::try_from(opened.len()).map_err(|_| LoadError::TooLarge {
            path: path.to_path_buf(),
            size: opened.len(),
            limit: self.max_file_size,
        })?;
        let mut bytes = Vec::with_capacity(size);
        file.read_to_end(&mut bytes)
            .map_err(|error| io_error(path, error))?;
        if bytes.len() != size {
            return Err(LoadError::SizeChanged {
                path: path.to_path_buf(),
            });
        }
        let after = file.metadata().map_err(|error| io_error(path, error))?;
        if after.len() != opened.len() || file_identity(&after) != file_identity(&opened) {
            return Err(LoadError::ConcurrentModification {
                path: path.to_path_buf(),
            });
        }
        Ok(CopyStore { bytes })
    }
}

#[cfg(any(feature = "mmap", feature = "copy-fallback"))]
fn reject_symlink(path: &Path) -> Result<(), LoadError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| io_error(path, error))?;
    if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
        return Err(LoadError::SymlinkNotAllowed {
            path: path.to_path_buf(),
        });
    }
    Ok(())
}

#[cfg(any(feature = "mmap", feature = "copy-fallback"))]
fn checked_metadata(path: &Path, limit: u64) -> Result<Metadata, LoadError> {
    let metadata = fs::metadata(path).map_err(|error| io_error(path, error))?;
    if !metadata.is_file() {
        return Err(LoadError::NotAFile {
            path: path.to_path_buf(),
        });
    }
    let size = metadata.len();
    if size == 0 {
        return Err(LoadError::EmptyFile {
            path: path.to_path_buf(),
        });
    }
    if size > limit {
        return Err(LoadError::TooLarge {
            path: path.to_path_buf(),
            size,
            limit,
        });
    }
    Ok(metadata)
}

#[cfg(any(feature = "mmap", feature = "copy-fallback"))]
fn open_read_only(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    options.open(path)
}

fn io_error(path: &Path, error: std::io::Error) -> LoadError {
    if error.kind() == std::io::ErrorKind::NotFound {
        LoadError::FileNotFound {
            path: path.to_path_buf(),
        }
    } else {
        LoadError::Io(error)
    }
}

#[cfg(any(feature = "mmap", feature = "copy-fallback"))]
#[derive(Clone, Copy, PartialEq, Eq)]
struct FileIdentity {
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    len: u64,
    modified: Option<std::time::SystemTime>,
}

#[cfg(any(feature = "mmap", feature = "copy-fallback"))]
fn file_identity(metadata: &Metadata) -> FileIdentity {
    FileIdentity {
        #[cfg(unix)]
        device: {
            use std::os::unix::fs::MetadataExt;
            metadata.dev()
        },
        #[cfg(unix)]
        inode: {
            use std::os::unix::fs::MetadataExt;
            metadata.ino()
        },
        len: metadata.len(),
        modified: metadata.modified().ok(),
    }
}

/// Returns whether `metadata` describes a Windows reparse point.
///
/// On Unix symbolic links are rejected before opening with `O_NOFOLLOW`. On
/// Windows there is no portable `O_NOFOLLOW`; this attribute check rejects
/// symlinks and junctions reported by `symlink_metadata`.
#[cfg(all(windows, any(feature = "mmap", feature = "copy-fallback")))]
fn is_reparse_point(metadata: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(all(not(windows), any(feature = "mmap", feature = "copy-fallback")))]
fn is_reparse_point(_metadata: &Metadata) -> bool {
    false
}

/// A read-only memory-mapped container.
///
/// The open [`File`] is retained so that the mapping stays valid for its whole
/// lifetime. See the crate-level note about `SIGBUS` and concurrent file
/// truncation.
///
/// `MmapStore` is `Send + Sync`, implements [`DataStore`] and exposes its bytes
/// through both the inherent [`MmapStore::as_bytes`] and the trait method.
#[cfg(feature = "mmap")]
pub struct MmapStore {
    _file: File,
    mmap: memmap2::Mmap,
}

#[cfg(feature = "mmap")]
impl MmapStore {
    /// Returns the mapped bytes.
    ///
    /// The slice borrows the mapping and stays valid while the store is alive.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.mmap
    }

    /// Returns the mapped length in bytes.
    ///
    /// This is the size checked against the file metadata when the map was
    /// created.
    #[must_use]
    pub fn len(&self) -> usize {
        self.mmap.len()
    }

    /// Returns whether the map is empty.
    ///
    /// Valid containers are never empty: [`DataRoot::open`] rejects zero-byte
    /// files with [`LoadError::EmptyFile`].
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.mmap.is_empty()
    }
}

#[cfg(feature = "mmap")]
impl DataStore for MmapStore {
    fn as_bytes(&self) -> &[u8] {
        &self.mmap
    }
}

/// A container fully copied into memory.
///
/// No file handle is retained and no mapping exists, so later changes to the
/// file cannot affect the bytes returned by [`CopyStore::as_bytes`].
///
/// Only available with the `copy-fallback` feature.
#[cfg(feature = "copy-fallback")]
pub struct CopyStore {
    bytes: Vec<u8>,
}

#[cfg(feature = "copy-fallback")]
impl CopyStore {
    /// Opens a bundled container through an existing data root.
    ///
    /// Convenience wrapper around [`DataRoot::open_copy`].
    ///
    /// # Errors
    ///
    /// See [`DataRoot::open_copy`].
    pub fn open_user(root: &DataRoot, file_name: &str) -> Result<Self, LoadError> {
        root.open_copy(file_name)
    }

    /// Opens an explicit path through an existing data root.
    ///
    /// Convenience wrapper around [`DataRoot::open_path_copy`].
    ///
    /// # Errors
    ///
    /// See [`DataRoot::open_path_copy`].
    pub fn open_user_path(root: &DataRoot, path: impl AsRef<Path>) -> Result<Self, LoadError> {
        root.open_path_copy(path)
    }

    /// Returns the copied bytes.
    ///
    /// The slice stays valid while the store is alive.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[cfg(feature = "copy-fallback")]
impl DataStore for CopyStore {
    fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// A loaded container, either memory-mapped or copied.
///
/// Which variants exist depends on the enabled features: `Mmap` requires
/// `mmap`, `Copy` requires `copy-fallback`. The enum is `#[non_exhaustive]` so
/// additional store kinds can be added without a breaking change.
#[cfg(any(feature = "mmap", feature = "copy-fallback"))]
#[non_exhaustive]
pub enum Store {
    /// A read-only memory map.
    #[cfg(feature = "mmap")]
    Mmap(MmapStore),
    /// An in-memory copy.
    #[cfg(feature = "copy-fallback")]
    Copy(CopyStore),
}

#[cfg(any(feature = "mmap", feature = "copy-fallback"))]
impl DataStore for Store {
    fn as_bytes(&self) -> &[u8] {
        match self {
            #[cfg(feature = "mmap")]
            Self::Mmap(store) => store.as_bytes(),
            #[cfg(feature = "copy-fallback")]
            Self::Copy(store) => store.as_bytes(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            let unique = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let mut path = std::env::temp_dir();
            path.push(format!(
                "octant-data-test-{tag}-{}-{unique}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }

        fn write(&self, name: &str, contents: &[u8]) -> PathBuf {
            let path = self.path.join(name);
            fs::write(&path, contents).expect("write temp file");
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    const DATA: &[u8] = b"octant-test-payload";

    #[test]
    fn root_rejects_missing_directory() {
        let dir = TempDir::new("missing");
        let missing = dir.path.join("absent");
        assert!(matches!(
            DataRoot::new(&missing),
            Err(LoadError::FileNotFound { .. })
        ));
    }

    #[test]
    fn root_rejects_regular_file() {
        let dir = TempDir::new("fileroot");
        let file = dir.write("not-a-dir", DATA);
        assert!(matches!(
            DataRoot::new(&file),
            Err(LoadError::NotAFile { .. })
        ));
    }

    #[cfg(feature = "mmap")]
    #[test]
    fn rejects_unknown_and_traversal_names() {
        let dir = TempDir::new("names");
        dir.write("vsop87a.octant", DATA);
        let root = DataRoot::new(&dir.path).expect("root");

        assert!(matches!(
            root.open("other.octant"),
            Err(LoadError::PathNotAllowed { .. })
        ));
        assert!(matches!(
            root.open("../vsop87a.octant"),
            Err(LoadError::InvalidFileName { .. })
        ));
    }

    #[cfg(feature = "mmap")]
    #[test]
    fn rejects_missing_and_empty_files() {
        let dir = TempDir::new("missingfile");
        let root = DataRoot::new(&dir.path).expect("root");
        assert!(matches!(
            root.open("vsop87a.octant"),
            Err(LoadError::FileNotFound { .. })
        ));

        dir.write("vsop87a.octant", b"");
        assert!(matches!(
            root.open("vsop87a.octant"),
            Err(LoadError::EmptyFile { .. })
        ));
    }

    #[test]
    fn numeric_root_uses_larger_default_and_with_limit_overrides() {
        let dir = TempDir::new("numeric-limit");
        let root = DataRoot::new_numeric(&dir.path).expect("numeric root");
        assert_eq!(root.max_file_size(), DEFAULT_MAX_FILE_SIZE_NUMERIC);
        assert!(root.max_file_size() > DEFAULT_MAX_FILE_SIZE);
        let limited = root.with_limit(4096);
        assert_eq!(limited.max_file_size(), 4096);
    }

    #[cfg(feature = "mmap")]
    #[test]
    fn rejects_too_large_files() {
        let dir = TempDir::new("large");
        dir.write("vsop87a.octant", DATA);
        let root = DataRoot::with_max_file_size(&dir.path, 2).expect("root");
        assert!(matches!(
            root.open("vsop87a.octant"),
            Err(LoadError::TooLarge { .. })
        ));
    }

    #[cfg(all(feature = "mmap", unix))]
    #[test]
    fn rejects_symlinks() {
        {
            let dir = TempDir::new("symlink");
            let target = dir.write("target.bin", DATA);
            let link = dir.path.join("vsop87a.octant");
            std::os::unix::fs::symlink(&target, &link).expect("create symlink");
            let root = DataRoot::new(&dir.path).expect("root");
            assert!(matches!(
                root.open("vsop87a.octant"),
                Err(LoadError::SymlinkNotAllowed { .. })
            ));
        }
    }

    #[cfg(feature = "mmap")]
    #[test]
    fn rejects_paths_outside_root() {
        let inside = TempDir::new("inside");
        let outside = TempDir::new("outside");
        let outside_file = outside.write("x.octant", DATA);
        let root = DataRoot::new(&inside.path).expect("root");
        assert!(matches!(
            root.open_path(&outside_file),
            Err(LoadError::PathNotAllowed { .. })
        ));
    }

    #[cfg(feature = "mmap")]
    #[test]
    fn rejects_non_octant_explicit_path() {
        let dir = TempDir::new("explicit");
        let file = dir.write("notes.txt", DATA);
        let root = DataRoot::new(&dir.path).expect("root");
        assert!(matches!(
            root.open_path(&file),
            Err(LoadError::InvalidFileName { .. })
        ));
    }

    #[cfg(feature = "mmap")]
    #[test]
    fn mmap_store_exposes_bytes() {
        let dir = TempDir::new("mmap");
        dir.write("vsop87a.octant", DATA);
        let root = DataRoot::new(&dir.path).expect("root");
        let store = root.open("vsop87a.octant").expect("open");
        assert_eq!(store.as_bytes(), DATA);
        assert_eq!(store.len(), DATA.len());
        assert!(!store.is_empty());
        assert_eq!(DataStore::as_bytes(&store), DATA);

        let explicit = root
            .open_path(dir.path.join("vsop87a.octant"))
            .expect("open path");
        assert_eq!(explicit.as_bytes(), DATA);
    }

    #[cfg(feature = "copy-fallback")]
    #[test]
    fn copy_store_exposes_bytes() {
        let dir = TempDir::new("copy");
        dir.write("vsop87a.octant", DATA);
        let root = DataRoot::new(&dir.path).expect("root");
        let store = CopyStore::open_user(&root, "vsop87a.octant").expect("copy");
        assert_eq!(store.as_bytes(), DATA);
        assert_eq!(
            CopyStore::open_user_path(&root, dir.path.join("vsop87a.octant"))
                .expect("copy path")
                .as_bytes(),
            DATA
        );
    }

    #[cfg(all(feature = "mmap", feature = "copy-fallback"))]
    #[test]
    fn mmap_and_copy_agree() {
        let dir = TempDir::new("agree");
        dir.write("vsop87a.octant", DATA);
        let root = DataRoot::new(&dir.path).expect("root");
        let mapped = root.open("vsop87a.octant").expect("mmap");
        let copied = root.open_copy("vsop87a.octant").expect("copy");
        assert_eq!(mapped.as_bytes(), copied.as_bytes());
    }
}
