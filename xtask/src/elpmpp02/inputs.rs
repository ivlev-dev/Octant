//! Verification of the raw ELP/MPP02 input directory.
//!
//! The official IMCCE/SYRTE files publish no checksum table, so the digests
//! and sizes below were computed from the December 2002 distribution fetched
//! from `https://polac.obspm.fr/pub/2_lunar_solutions/2_elpmpp02/` and are
//! pinned here (and in `scripts/fetch-elpmpp02.sh`). The data are fetch-only
//! and must not be vendored or committed.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::sha256;
use crate::sums;

/// A pinned raw input: file name, size in bytes, SHA-256.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    /// File name inside the raw directory.
    pub name: &'static str,
    /// Size in bytes.
    pub bytes: u64,
    /// Lowercase SHA-256 digest.
    pub sha256: &'static str,
}

/// Every file `elpmpp02 convert` and `elpmpp02 check` require.
pub const SOURCES: &[Source] = &[
    Source {
        name: "README.TXT",
        bytes: 4_445,
        sha256: "aee2edbd7cc679fd6f1e871fb017493f075a6befc7f720f4f6bb8ee2b56e7fd8",
    },
    Source {
        name: "ELPMPP02.for",
        bytes: 28_112,
        sha256: "3a95c77de63dddc4d438765da3f91598ddd4f1ce3601683cb2c1af8e4acd838f",
    },
    Source {
        name: "elpmpp02.pdf",
        bytes: 215_008,
        sha256: "08b988dda14deb8850f82ea4077115a6d44251c325dd48de137b15bc5c0c2c93",
    },
    Source {
        name: "ELP_MAIN.S1",
        bytes: 103_360,
        sha256: "3602147c43b77f86394c9034ea0e66807c6a674eeac87ada2a23aecd328706f1",
    },
    Source {
        name: "ELP_MAIN.S2",
        bytes: 92_755,
        sha256: "c06fca782f973a5365a4a19dd8b8a2a5ce711063e007ad929be6206686e459b8",
    },
    Source {
        name: "ELP_MAIN.S3",
        bytes: 71_141,
        sha256: "22f2cebde62d7451bc984ea67716b32091848c6f33ce746a9d1ba5de76074a56",
    },
    Source {
        name: "ELP_PERT.S1",
        bytes: 1_209_918,
        sha256: "222b2895f476370e93b05c50bc207d5f637ca3cd7002f848054ff44b9f1742ba",
    },
    Source {
        name: "ELP_PERT.S2",
        bytes: 668_038,
        sha256: "0fd9af9d5e79fb9315c2ea295c8abe8f1ca385401fa93c8a032d64eb45c7d209",
    },
    Source {
        name: "ELP_PERT.S3",
        bytes: 1_281_928,
        sha256: "15123e2eb0683ebffacc2b67339693532060a4db1f9c26eba502e0dad941d216",
    },
];

/// Checked raw inputs.
pub struct RawInputs {
    /// `file name -> lowercase SHA-256`.
    pub hashes: BTreeMap<String, String>,
    /// Total raw bytes across the required files.
    pub bytes: u64,
}

/// Verifies all required raw files against the pinned sizes and digests.
///
/// When `SHA256SUMS.elpmpp02` is present its entries are parsed and compared
/// with the pinned table as well.
pub fn verify(raw_dir: &Path) -> Result<RawInputs, String> {
    let mut hashes = BTreeMap::new();
    let mut bytes = 0_u64;
    for source in SOURCES {
        let path = raw_dir.join(source.name);
        let metadata = fs::metadata(&path).map_err(|error| {
            format!(
                "{}: {error}\nrun scripts/fetch-elpmpp02.sh to populate the raw directory",
                path.display()
            )
        })?;
        if !metadata.is_file() {
            return Err(format!("{}: not a regular file", path.display()));
        }
        if metadata.len() != source.bytes {
            return Err(format!(
                "{}: size {} does not match pinned {}",
                path.display(),
                metadata.len(),
                source.bytes
            ));
        }
        let data = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let digest = sha256::to_hex(&sha256::hash(&data));
        if digest != source.sha256 {
            return Err(format!(
                "{}: SHA-256 mismatch: expected {}, actual {digest}",
                path.display(),
                source.sha256
            ));
        }
        hashes.insert(source.name.to_string(), digest);
        bytes += source.bytes;
    }

    let sums_path = raw_dir.join("SHA256SUMS.elpmpp02");
    if sums_path.is_file() {
        let text = fs::read_to_string(&sums_path)
            .map_err(|error| format!("{}: {error}", sums_path.display()))?;
        let listed = sums::parse(&text, &sums_path)?;
        for source in SOURCES {
            let expected = listed.get(source.name).ok_or_else(|| {
                format!("{}: missing entry for {}", sums_path.display(), source.name)
            })?;
            if expected != source.sha256 {
                return Err(format!(
                    "{}: entry for {} is {expected}, pinned {}",
                    sums_path.display(),
                    source.name,
                    source.sha256
                ));
            }
        }
    }
    Ok(RawInputs { hashes, bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_sources_are_complete() {
        assert_eq!(SOURCES.len(), 9);
        for name in [
            "README.TXT",
            "ELPMPP02.for",
            "elpmpp02.pdf",
            "ELP_MAIN.S1",
            "ELP_MAIN.S2",
            "ELP_MAIN.S3",
            "ELP_PERT.S1",
            "ELP_PERT.S2",
            "ELP_PERT.S3",
        ] {
            assert!(
                SOURCES.iter().any(|source| source.name == name),
                "missing {name}"
            );
        }
    }
}
