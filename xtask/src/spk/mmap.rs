//! Read-only memory mapping for SPK input files.

use std::fs::File;
use std::io;
use std::path::Path;

use memmap2::{Mmap, MmapOptions};

/// Read-only mapped input bytes.
pub type Mapped = Mmap;

/// Opens and maps `path` read-only. The returned [`File`] keeps the mapping
/// valid for as long as both values are alive.
#[allow(unsafe_code)]
pub fn map_file(path: &Path) -> io::Result<(File, Mapped)> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    if metadata.len() == 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "empty file"));
    }
    // SAFETY: the file is open read-only for the lifetime of the map; the map
    // itself is read-only and the caller keeps the File alive with the Mmap.
    let map = unsafe { MmapOptions::new().map(&file)? };
    Ok((file, map))
}
