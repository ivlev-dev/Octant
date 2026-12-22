//! Test-only module wiring the xtask SPK converter sources into octant-spk.

#[path = "../../../../xtask/src/spk/daf.rs"]
pub mod daf;

#[path = "../../../../xtask/src/spk/convert.rs"]
pub mod convert;

/// Test-only in-memory replacement for the xtask mmap helper.
pub mod mmap {
    use std::fs::File;
    use std::io;
    use std::path::Path;

    /// Loaded input bytes.
    pub type Mapped = Vec<u8>;

    /// Reads `path` into memory.
    pub fn map_file(path: &Path) -> io::Result<(File, Mapped)> {
        let file = File::open(path)?;
        let bytes = std::fs::read(path)?;
        Ok((file, bytes))
    }
}
