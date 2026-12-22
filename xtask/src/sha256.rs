//! SHA-256 (FIPS 180-4) backed by the pinned `sha2` crate.
//!
//! On x86/x86-64 `sha2` detects the CPU's SHA-NI instructions at run time and
//! uses them for large streams (falling back to its portable implementation
//! otherwise), which makes multi-GB converter input/output hashing fast. The
//! public surface mirrors the former dependency-free wrapper so callers and
//! digests stay byte-for-byte identical.

use sha2::{Digest, Sha256 as Inner};

/// Incremental SHA-256 hasher.
#[derive(Clone, Debug, Default)]
pub struct Sha256 {
    inner: Inner,
}

impl Sha256 {
    /// Creates a fresh hasher.
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Inner::new(),
        }
    }

    /// Feeds bytes into the hash.
    pub fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    /// Finalizes and returns the 32-byte digest.
    #[must_use]
    pub fn finish(self) -> [u8; 32] {
        let mut output = [0_u8; 32];
        output.copy_from_slice(self.inner.finalize().as_slice());
        output
    }
}

/// Hashes `data` and returns the raw 32-byte digest.
pub fn hash(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finish()
}

/// Lowercase hexadecimal representation of a digest.
pub fn to_hex(digest: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_answers() {
        assert_eq!(
            to_hex(&hash(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            to_hex(&hash(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            to_hex(&hash(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            to_hex(&hash(&[b'a'; 1_000_000])),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
        let data: Vec<u8> = (0..10_000_u32).map(|v| (v * 31) as u8).collect();
        let mut hasher = Sha256::new();
        for chunk in data.chunks(37) {
            hasher.update(chunk);
        }
        assert_eq!(hasher.finish(), hash(&data));
    }
}
