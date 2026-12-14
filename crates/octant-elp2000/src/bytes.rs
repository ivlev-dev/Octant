//! Little-endian column readers for the hot loops.
//!
//! The container stores every column as little-endian bytes. On a
//! little-endian target these readers compile to a single unaligned load; the
//! bounds check is kept so the crate stays safe.

/// Reads the `f64` at `index` from a little-endian column.
#[inline(always)]
pub(crate) fn f64_at(bytes: &[u8], index: usize) -> f64 {
    let start = index * 8;
    f64::from_le_bytes([
        bytes[start],
        bytes[start + 1],
        bytes[start + 2],
        bytes[start + 3],
        bytes[start + 4],
        bytes[start + 5],
        bytes[start + 6],
        bytes[start + 7],
    ])
}

/// Reads the `i16` at `index` from a little-endian column.
#[inline(always)]
pub(crate) fn i16_at(bytes: &[u8], index: usize) -> i16 {
    let start = index * 2;
    i16::from_le_bytes([bytes[start], bytes[start + 1]])
}
