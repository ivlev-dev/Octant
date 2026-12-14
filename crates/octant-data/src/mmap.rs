//! One of the workspace's three `unsafe` files (five `#[allow(unsafe_code)]`
//! attributes in total, alongside `octant-data/src/container.rs` and
//! `octant-series/src/sincos/x86.rs`): creation of a read-only map.

use std::fs::File;
use std::io;

use memmap2::{Mmap, MmapOptions};

/// Creates a read-only memory map of `file`.
///
/// The mapping is never writable and is kept alive by the returned [`Mmap`].
/// The caller must keep the file open (or otherwise ensure it is not closed and
/// truncated) while the map is used.
///
/// # Safety
///
/// This function itself does not expose the `unsafe` contract to callers: it
/// only wraps `memmap2`'s mapping call. The safety obligations of
/// `MmapOptions::map` are upheld by the caller in this crate:
///
/// * the `File` is open for reading and refers to a regular file,
/// * the mapping is read-only (`map`, never `map_mut`),
/// * the file is retained for at least as long as the map.
///
/// As with every memory map, truncating or rewriting the file while the map is
/// alive can cause inconsistent reads or `SIGBUS`. That risk is documented at
/// the crate level and cannot be removed by this function.
#[allow(unsafe_code)]
pub(crate) fn map_read_only(file: &File) -> io::Result<Mmap> {
    // SAFETY: the file is open for reading, the mapping is read-only, and the
    // caller keeps the `File` alive for the lifetime of the `Mmap`.
    unsafe { MmapOptions::new().map(file) }
}
