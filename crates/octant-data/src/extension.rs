//! Optional bank extension block (`OCTEXT1`) and feature masks.
//!
//! Each v6 bank header reserves an `(ext_off, ext_len)` pair and a
//! `required_features` mask. Extension offsets are relative to the start of the
//! bank, both lengths are multiples of 8, and the extension block is a
//! versioned TLV container:
//!
//! ```text
//! magic = "OCTEXT1\0" (8)
//! version = 1 (2)
//! entry_count (2)
//! reserved = 0 (4)
//! { tag: u16, flags: u16 (bit 0 CRITICAL), len: u32, value: [u8; len],
//!   zero padding to 8 }
//! ```
//!
//! Unknown non-critical tags are skipped after bounds/padding validation;
//! unknown critical tags are rejected with
//! [`crate::DataError::UnsupportedExtensionTag`]. Malformed headers, flags,
//! lengths, ordering and non-zero padding are rejected with
//! [`crate::DataError::CorruptExtension`]. No allocation is performed.

use crate::container::{read_u16, read_u32};
use crate::error::DataError;

/// Magic bytes of an `OCTEXT1` extension block.
pub const EXTENSION_MAGIC: [u8; 8] = *b"OCTEXT1\0";

/// Revision stored at offset 8 of an extension block header.
pub const EXTENSION_VERSION: u16 = 1;

/// Size of the fixed extension header in bytes.
pub const EXTENSION_HEADER_LEN: usize = 16;

/// Size of one extension entry header in bytes.
pub const EXTENSION_ENTRY_HEADER_LEN: usize = 8;

/// Extension entry flag bit 0: the tag is critical and must be understood.
pub const EXTENSION_FLAG_CRITICAL: u16 = 1 << 0;

/// All extension entry flag bits defined by `OCTEXT1`.
pub const EXTENSION_FLAGS_KNOWN: u16 = EXTENSION_FLAG_CRITICAL;

/// Container header features understood by this v6 core.
pub const SUPPORTED_FEATURES_V6: u32 = 0;

/// Bank header features understood by this v6 core.
pub const SUPPORTED_BANK_FEATURES_V6: u64 = 0;

/// Decoded `OCTEXT1` extension header.
///
/// The parser validates the header in place without interpreting it as a raw
/// struct; the fields are documented for future extension readers.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TlvHeader {
    /// Magic bytes, always [`EXTENSION_MAGIC`].
    pub magic: [u8; 8],
    /// Format revision, always [`EXTENSION_VERSION`].
    pub version: u16,
    /// Number of TLV entries in the block.
    pub entry_count: u16,
    /// Reserved, must be zero.
    pub reserved: u32,
}

/// Decoded `OCTEXT1` TLV entry header.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TlvEntryHeader {
    /// Entry tag, strictly increasing within one extension block.
    pub tag: u16,
    /// Entry flags (`bit 0` = critical; all other bits zero).
    pub flags: u16,
    /// Length of the entry value in bytes.
    pub len: u32,
}

/// Validates an optional bank extension region.
///
/// Returns the bank-relative `[start, end)` byte range occupied by the
/// extension, or `None` when both fields are zero. The caller must record the
/// returned range in its overlap/gap registry so the extension cannot overlap
/// the bank header, payload planes or any other structure and all gaps stay
/// zero.
pub(crate) fn validate_extension(
    bank: &[u8],
    ext_off: u64,
    ext_len: u64,
    min_offset: usize,
) -> Result<Option<(usize, usize)>, DataError> {
    if ext_off == 0 && ext_len == 0 {
        return Ok(None);
    }
    if ext_off == 0 || ext_len == 0 || ext_off % 8 != 0 || ext_len % 8 != 0 {
        return Err(DataError::CorruptExtension);
    }
    let start = usize::try_from(ext_off).map_err(|_| DataError::CorruptExtension)?;
    let len = usize::try_from(ext_len).map_err(|_| DataError::CorruptExtension)?;
    if start < min_offset {
        return Err(DataError::CorruptExtension);
    }
    let end = start.checked_add(len).ok_or(DataError::CorruptExtension)?;
    let ext = bank.get(start..end).ok_or(DataError::CorruptExtension)?;
    if ext.len() < EXTENSION_HEADER_LEN {
        return Err(DataError::CorruptExtension);
    }
    if ext.get(..8) != Some(EXTENSION_MAGIC.as_slice()) {
        return Err(DataError::CorruptExtension);
    }
    let version = read_u16(ext, 8).ok_or(DataError::CorruptExtension)?;
    if version != EXTENSION_VERSION {
        return Err(DataError::UnsupportedBankVersion { found: version });
    }
    let entry_count = read_u16(ext, 10).ok_or(DataError::CorruptExtension)?;
    if read_u32(ext, 12) != Some(0) {
        return Err(DataError::CorruptExtension);
    }

    let mut cursor = EXTENSION_HEADER_LEN;
    let mut previous_tag: Option<u16> = None;
    for _ in 0..entry_count {
        let header_end = cursor
            .checked_add(EXTENSION_ENTRY_HEADER_LEN)
            .ok_or(DataError::CorruptExtension)?;
        let header = ext
            .get(cursor..header_end)
            .ok_or(DataError::CorruptExtension)?;
        let tag = read_u16(header, 0).ok_or(DataError::CorruptExtension)?;
        let flags = read_u16(header, 2).ok_or(DataError::CorruptExtension)?;
        let value_len = read_u32(header, 4).ok_or(DataError::CorruptExtension)?;
        if flags & !EXTENSION_FLAGS_KNOWN != 0 {
            return Err(DataError::CorruptExtension);
        }
        if let Some(previous) = previous_tag {
            if tag <= previous {
                return Err(DataError::CorruptExtension);
            }
        }
        previous_tag = Some(tag);

        let value_len = usize::try_from(value_len).map_err(|_| DataError::CorruptExtension)?;
        let value_start = cursor
            .checked_add(EXTENSION_ENTRY_HEADER_LEN)
            .ok_or(DataError::CorruptExtension)?;
        let value_end = value_start
            .checked_add(value_len)
            .ok_or(DataError::CorruptExtension)?;
        if value_end > ext.len() {
            return Err(DataError::CorruptExtension);
        }
        let padded_end = value_end
            .checked_add(7)
            .map(|value| value & !7)
            .ok_or(DataError::CorruptExtension)?;
        if padded_end > ext.len() {
            return Err(DataError::CorruptExtension);
        }
        if ext
            .get(value_end..padded_end)
            .is_none_or(|padding| padding.iter().any(|byte| *byte != 0))
        {
            return Err(DataError::CorruptExtension);
        }
        if flags & EXTENSION_FLAG_CRITICAL != 0 {
            return Err(DataError::UnsupportedExtensionTag { tag });
        }
        cursor = padded_end;
    }
    if cursor != ext.len() {
        return Err(DataError::CorruptExtension);
    }
    Ok(Some((start, end)))
}
