//! Verification of the raw IMCCE directory.
//!
//! IMCCE publishes no checksums, so the digests below were computed once from
//! the official files and pinned here. They are also pinned in
//! `scripts/fetch-planetary-data.sh`; a revision upstream must update both.
//!
//! The data itself is **not** vendored: it is licensed by IMCCE and must be
//! fetched into a scratch directory (see the script).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::sha256;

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

/// Every file `planetary convert` and `planetary check` require.
pub const SOURCES: &[Source] = &[
    Source {
        name: "VSOP2013p1.dat",
        bytes: 31_869_778,
        sha256: "5f23200176fbf5375f0601743cc1fcc743c3dbec86364a6615b1c98a5ba66a2f",
    },
    Source {
        name: "VSOP2013p2.dat",
        bytes: 33_892_239,
        sha256: "1c79c368f8ba68ed5bf98468bb7c4188421fee8a8555e0d42aa313daae8e22f6",
    },
    Source {
        name: "VSOP2013p3.dat",
        bytes: 34_451_146,
        sha256: "5f620e683e620e011ea3468ecadea0332094e0c22e208c06860bc2e16ddc4a76",
    },
    Source {
        name: "VSOP2013p4.dat",
        bytes: 36_172_448,
        sha256: "6ff5680e11a24740ae452a0c9d9dbcd047af5d3653a4f1289209c52fc4767e1e",
    },
    Source {
        name: "VSOP2013p5.dat",
        bytes: 37_983_856,
        sha256: "69897ebded6177d208a4bdafab12adf0898a16e561cfefaea6754e09489478fa",
    },
    Source {
        name: "VSOP2013p6.dat",
        bytes: 41_016_145,
        sha256: "3ae8fb446e7f27187af997c485c0cca36b86ca6b575f7b50b2aafa45187c2a72",
    },
    Source {
        name: "VSOP2013p7.dat",
        bytes: 38_681_458,
        sha256: "3a7eb832d1ea5d8f5d259c169f771ed2d9d6c990a158948e84e0365cb8c8d3bd",
    },
    Source {
        name: "VSOP2013p8.dat",
        bytes: 37_744_759,
        sha256: "ddc364af8a6a837e6bdd09db5088a8756827ee14a0ce93a0adfede22a850e61e",
    },
    Source {
        name: "VSOP2013p9.dat",
        bytes: 13_352_898,
        sha256: "783ff628f52c6b94138c06ccc4e213cb03df0e5ad3d53514969babf5ad507b71",
    },
    Source {
        name: "VSOP2013.ctl",
        bytes: 35_478,
        sha256: "ac3a375a7da0b53863bcf2e0824d6291e932e7b76ae79aede11a6a4327cda223",
    },
    Source {
        name: "VSOP2013.f",
        bytes: 15_226,
        sha256: "58b972ad10ed8e9b24957d9b3a4d61d7069b1617585e0eacd7d52e152ba4ae8e",
    },
    Source {
        name: "VSOP2013-secular.dat",
        bytes: 57_686,
        sha256: "be9d4f29dd9fc0bc809651887c55112a4dad7a7e77e78f73f0c1593e19e4eb43",
    },
    Source {
        name: "VSOP2013_ctl.txt",
        bytes: 51_583,
        sha256: "73c42d4e1897d498356f3d3252eda0162563513b7f1e73e888e4261ff29e1a71",
    },
    Source {
        name: "VSOP2010p1.dat",
        bytes: 31_708_786,
        sha256: "c7962b5320bdd7d683b296f8efa453800e7c8ac4fbdbc24b73d0e76b2ac74c59",
    },
    Source {
        name: "VSOP2010p2.dat",
        bytes: 33_614_247,
        sha256: "30580dedb3a1217bcce4d7ec9e0d6eb49562b1839e96c446228920df3a9807ad",
    },
    Source {
        name: "VSOP2010p3.dat",
        bytes: 33_847_309,
        sha256: "e4df0aa8471d459ecdc06dce7416e52aababefcfa4c71ba568cd1ce574ec1c90",
    },
    Source {
        name: "VSOP2010p4.dat",
        bytes: 33_798_635,
        sha256: "ea05541cbad9fe51b5f29e3c9b43bfd78033563b4a2ad6eb5d1bcd98b369a788",
    },
    Source {
        name: "VSOP2010p5.dat",
        bytes: 36_114_782,
        sha256: "27f54af3ba579e61560f6652d742499371362da97325c0015e53403a3e072d3a",
    },
    Source {
        name: "VSOP2010p6.dat",
        bytes: 40_409_793,
        sha256: "2b84548bd911f31253abded769aca6591a9924cda9b4f8e904a56e76e64564e8",
    },
    Source {
        name: "VSOP2010p7.dat",
        bytes: 38_165_020,
        sha256: "e8a36a23be4fbad975682d6f42e4396ca1df0d80006a19e8a2c849e354595871",
    },
    Source {
        name: "VSOP2010p8.dat",
        bytes: 36_964_720,
        sha256: "9cae42b3ada958e3efc7c7a6c7aa133f81413b946b3627be6a2662d59196b6b2",
    },
    Source {
        name: "VSOP2010p9.dat",
        bytes: 10_850_970,
        sha256: "4cb02ecf54e5afed0d8fe98817fd49d67beb72a4389444166bfd274ec02b7820",
    },
    Source {
        name: "VSOP2010.ctl",
        bytes: 35_019,
        sha256: "2f94ccd3a40c1f2e4795c9f368260be649f0d73a057b0e3bc9d720de08139b9b",
    },
    Source {
        name: "VSOP2010.f",
        bytes: 15_386,
        sha256: "6a106b0fbd4b3fec03825117a7fe4f81bf6c7e49e8075403acf7c78250c07195",
    },
    Source {
        name: "TOP2013.dat",
        bytes: 24_915_274,
        sha256: "cb3950fe79eb2edf5255bfbf5ca28c276f2793a18f6b1de01b01dcb7c8a2017f",
    },
    Source {
        name: "TOP2013.ctl",
        bytes: 19_705,
        sha256: "bdea4b281874251260d151d1959018a4b756cb1f26221f1d17415d0e0e01cf87",
    },
    Source {
        name: "TOP2013.f",
        bytes: 12_929,
        sha256: "7e03be95ef15e9c45fd771415d152d198c6056511ee0bb23cf40e8949d84a1bd",
    },
    Source {
        name: "TOP2013-secular.txt",
        bytes: 39_959,
        sha256: "0c0e6ec381411055520707e56c76f6a780f0d666e886cf9d08b936ca7c2ccead",
    },
    Source {
        name: "TOP2010.dat",
        bytes: 20_429_182,
        sha256: "0e968adf01d491219bc52b8642f65ef43e3448dca20c97f111b98d9fd300b5db",
    },
    Source {
        name: "TOP2010.ctl",
        bytes: 19_705,
        sha256: "2058900d4a5d838242fd7259cccfbf5154c339e81bbeae45b9c7dc7dca739014",
    },
    Source {
        name: "TOP2010.f",
        bytes: 12_451,
        sha256: "b8d59cc1649323df076ad2eacbe15b7d3d74a3aa8bb96665d3fd210baf22f5c0",
    },
];

/// Files that may live next to the official set without being an error.
const LOCAL_FILES: &[&str] = &["SHA256SUMS", "PROVENANCE.md", "LICENSE-NOTES.md"];

/// Official companions that are verified when present but are not required.
///
/// These are the derived `LBR` reference outputs: they are only used by the
/// informational `check` comparison, so a directory without them is still
/// valid.
pub const OPTIONAL_SOURCES: &[Source] = &[
    Source {
        name: "TOP2013LBR.ctl",
        bytes: 4_084,
        sha256: "aa10dc3a00c07868188127ddb09e6b23201e0e4547012006e27a51b1d08639be",
    },
    Source {
        name: "TOP2010LBR.ctl",
        bytes: 4_084,
        sha256: "0eb88458d80409d3bad83ddeb94abdc3ed395d5f49e88d0c0e8d85139501c8e7",
    },
];

/// Official companions of the same IMCCE release that this converter does not
/// use. The `LBR`/`XYZ` files duplicate the elliptic series in other
/// coordinates; they are useful as an external oracle but are not converted.
const COMPANION_FILES: &[&str] = &[
    "TOP2013LBR.dat",
    "TOP2013XYZ.dat",
    "TOP2010LBR.dat",
    "TOP2010XYZ.dat",
    "TOP2013LBR.ctl",
    "TOP2013XYZ.ctl",
    "TOP2010LBR.ctl",
    "TOP2010XYZ.ctl",
    "TOP2013LBR.f",
    "TOP2013XYZ.f",
    "TOP2010LBR.f",
    "TOP2010XYZ.f",
];

/// Extensions that mark a file as series data. An unpinned file with one of
/// them means the directory holds a different (or a revised) IMCCE set, which
/// must not be silently ignored.
const DATA_EXTENSIONS: &[&str] = &["dat", "ctl", "f", "for", "txt"];

fn looks_like_series_data(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| DATA_EXTENSIONS.contains(&extension))
}

/// Verified raw inputs.
#[derive(Debug)]
pub struct RawInputs {
    /// `file name -> lowercase hex digest`.
    pub hashes: BTreeMap<String, String>,
    /// Total bytes of the official set.
    pub bytes: u64,
}

/// Finds the pinned entry for a file name.
#[must_use]
pub fn source(name: &str) -> Option<&'static Source> {
    SOURCES.iter().find(|source| source.name == name)
}

/// True when the optional file was found and its digest verified.
#[must_use]
pub fn optional_present(inputs: &RawInputs, name: &str) -> bool {
    OPTIONAL_SOURCES.iter().any(|source| source.name == name) && inputs.hashes.contains_key(name)
}

/// Verifies every pinned file and rejects unexpected entries.
pub fn verify(raw_dir: &Path) -> Result<RawInputs, String> {
    let entries = fs::read_dir(raw_dir).map_err(|error| {
        format!(
            "{}: {error}\nrun scripts/fetch-planetary-data.sh <dir> first",
            raw_dir.display()
        )
    })?;
    let expected: BTreeSet<String> = SOURCES
        .iter()
        .map(|source| source.name.to_string())
        .collect();
    let mut present: BTreeSet<String> = BTreeSet::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("{}: {error}", raw_dir.display()))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| format!("{}: non-UTF-8 file name", raw_dir.display()))?;
        let file_type = entry
            .file_type()
            .map_err(|error| format!("{}: {error}", entry.path().display()))?;
        if file_type.is_dir() {
            return Err(format!(
                "{}: unexpected subdirectory '{name}'",
                raw_dir.display()
            ));
        }
        if !file_type.is_file() {
            return Err(format!(
                "{}: '{name}' is not a regular file",
                raw_dir.display()
            ));
        }
        if expected.contains(name.as_str()) {
            present.insert(name);
        } else if OPTIONAL_SOURCES.iter().any(|source| source.name == name) {
            continue;
        } else if !LOCAL_FILES.contains(&name.as_str())
            && !COMPANION_FILES.contains(&name.as_str())
            && looks_like_series_data(&name)
        {
            return Err(format!(
                "{}: unpinned series file '{name}'; the directory holds a different or a \
                 revised IMCCE set",
                raw_dir.display()
            ));
        }
    }
    let missing: Vec<&String> = expected.difference(&present).collect();
    if !missing.is_empty() {
        return Err(format!(
            "{}: missing raw files: {missing:?}",
            raw_dir.display()
        ));
    }

    let mut hashes = BTreeMap::new();
    let mut bytes = 0_u64;
    for source in SOURCES {
        let path = raw_dir.join(source.name);
        let metadata =
            fs::metadata(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        if metadata.len() != source.bytes {
            return Err(format!(
                "{}: {} bytes, expected {}",
                path.display(),
                metadata.len(),
                source.bytes
            ));
        }
        let data = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let digest = sha256::to_hex(&sha256::hash(&data));
        if digest != source.sha256 {
            return Err(format!(
                "{}: sha256 {digest}, expected {}",
                path.display(),
                source.sha256
            ));
        }
        bytes += source.bytes;
        hashes.insert(source.name.to_string(), digest);
    }
    for source in OPTIONAL_SOURCES {
        let path = raw_dir.join(source.name);
        if !path.is_file() {
            continue;
        }
        let metadata =
            fs::metadata(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        if metadata.len() != source.bytes {
            return Err(format!(
                "{}: {} bytes, expected {}",
                path.display(),
                metadata.len(),
                source.bytes
            ));
        }
        let data = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let digest = sha256::to_hex(&sha256::hash(&data));
        if digest != source.sha256 {
            return Err(format!(
                "{}: sha256 {digest}, expected {}",
                path.display(),
                source.sha256
            ));
        }
        hashes.insert(source.name.to_string(), digest);
    }
    Ok(RawInputs { hashes, bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_set_is_complete_and_unique() {
        let mut names: Vec<&str> = SOURCES.iter().map(|source| source.name).collect();
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total, "duplicate source name");
        assert_eq!(total, 31);
        for source in SOURCES {
            assert_eq!(source.sha256.len(), 64);
            assert!(source.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()));
            assert!(source.bytes > 0);
        }
    }

    #[test]
    fn every_theory_file_is_pinned() {
        for theory in crate::planetary::theory::ALL {
            for &planet in theory.planets {
                let name = theory.file_for(planet).expect("file");
                assert!(source(name).is_some(), "{}: {name}", theory.name);
            }
            let ctl = format!("{}.ctl", theory.name.to_uppercase());
            assert!(source(&ctl).is_some(), "{ctl}");
        }
    }
}
