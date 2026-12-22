//! SHA-256 payload checksums.
//!
//! Runtime verification uses the pinned `sha2` crate (`0.10.x`, `no_std`
//! capable). On x86/x86-64 the crate's built-in backend detects the CPU's
//! SHA-NI extension at run time (through `cpufeatures`) and uses the hardware
//! compression instructions when available, falling back to the portable
//! software implementation otherwise; the `asm` feature is not needed (and
//! pulls in a C toolchain plus a block-by-block wrapper). Every path computes
//! the standard FIPS 180-4 SHA-256 digest. The `xtask` data tool uses the same
//! pinned `sha2` crate (SHA-NI accelerated at run time) for input, chunk and
//! root hashing; the known-answer vectors below pin this module, while
//! `xtask check` compares generated files byte-for-byte against the committed
//! containers.
//!
//! Format v6 stores a chunked payload integrity tree. The payload content is
//! split into fixed [`CHUNK_SIZE`] (4 MiB) chunks; the header stores the
//! SHA-256 root over a domain-separated encoding of the chunk digests
//! (`payload_sha256`), and the chunk digest table is stored after the content.
//! [`crate::Container::parse`] with [`crate::Verify::Payload`] checks every
//! chunk digest and the root using this module.

use sha2::{Digest, Sha256};

use crate::DataError;

/// Size of one hashed payload chunk in bytes (4 MiB).
pub const CHUNK_SIZE: usize = 4 * 1024 * 1024;

/// Size of one chunk (or root) SHA-256 digest in bytes.
pub const CHUNK_DIGEST_LEN: usize = 32;

/// Domain separator used when hashing the v6 chunk-digest root.
pub const ROOT_DOMAIN: &[u8; 24] = b"OCTANT-V6-CHUNKED-SHA256";

/// Streaming hasher for the v6 chunk-tree root digest.
///
/// The hashed byte string is [`ROOT_DOMAIN`], then `CHUNK_SIZE` as a
/// little-endian `u64`, `hashed_len`, `chunk_count`, and every 32-byte chunk
/// digest in order (all three integers are little-endian `u64`).
pub(crate) struct RootHasher {
    hasher: Sha256,
}

impl RootHasher {
    pub(crate) fn new(hashed_len: u64, chunk_count: u64) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(ROOT_DOMAIN);
        hasher.update((CHUNK_SIZE as u64).to_le_bytes());
        hasher.update(hashed_len.to_le_bytes());
        hasher.update(chunk_count.to_le_bytes());
        Self { hasher }
    }

    pub(crate) fn update_digest(&mut self, digest: &[u8; CHUNK_DIGEST_LEN]) {
        self.hasher.update(digest);
    }

    pub(crate) fn finish(self) -> [u8; 32] {
        let mut output = [0_u8; 32];
        output.copy_from_slice(self.hasher.finalize().as_slice());
        output
    }
}

/// Computes the SHA-256 digest of `bytes`.
///
/// The result is the standard 32-byte FIPS 180-4 digest.
///
/// # Example
///
/// ```
/// use octant_data::sha256;
///
/// let digest = sha256(b"abc");
/// assert_eq!(digest[0], 0xba);
/// assert_eq!(digest[31], 0xad);
/// ```
#[must_use]
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(bytes);
    let mut output = [0_u8; 32];
    output.copy_from_slice(digest.as_slice());
    output
}

/// Compares the SHA-256 digest of `bytes` against `expected`.
///
/// # Errors
///
/// Returns [`DataError::ChecksumMismatch`] when the digests differ, carrying
/// both the expected digest and the actual one.
///
/// # Example
///
/// ```
/// use octant_data::{sha256, verify_sha256};
///
/// let digest = sha256(b"octant");
/// assert_eq!(verify_sha256(b"octant", &digest), Ok(()));
/// assert!(verify_sha256(b"other", &digest).is_err());
/// ```
pub fn verify_sha256(bytes: &[u8], expected: &[u8; 32]) -> Result<(), DataError> {
    let actual = sha256(bytes);
    if actual == *expected {
        Ok(())
    } else {
        Err(DataError::ChecksumMismatch {
            expected: *expected,
            actual,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_answer() {
        // FIPS 180-2 test vector for "abc".
        let digest = sha256(b"abc");
        assert_eq!(
            digest,
            [
                0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
                0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
                0xf2, 0x00, 0x15, 0xad,
            ]
        );
    }

    #[test]
    fn sha256_empty_and_multiblock_known_answers() {
        // FIPS 180-4, empty message.
        assert_eq!(
            sha256(b""),
            [
                0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f,
                0xb9, 0x24, 0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b,
                0x78, 0x52, 0xb8, 0x55,
            ]
        );

        // FIPS 180-4, 56-byte two-block message.
        assert_eq!(
            sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            [
                0x24, 0x8d, 0x6a, 0x61, 0xd2, 0x06, 0x38, 0xb8, 0xe5, 0xc0, 0x26, 0x93, 0x0c, 0x3e,
                0x60, 0x39, 0xa3, 0x3c, 0xe4, 0x59, 0x64, 0xff, 0x21, 0x67, 0xf6, 0xec, 0xed, 0xd4,
                0x19, 0xdb, 0x06, 0xc1,
            ]
        );
    }

    #[test]
    fn verify_accepts_matching_digest() {
        let digest = sha256(b"octant");
        assert_eq!(verify_sha256(b"octant", &digest), Ok(()));
    }

    #[test]
    fn verify_rejects_changed_payload() {
        let digest = sha256(b"octant");
        let error = verify_sha256(b"octanT", &digest).expect_err("digest must differ");
        assert!(matches!(error, DataError::ChecksumMismatch { .. }));
    }
}
