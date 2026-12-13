//! Verification of the raw ELP2000-82B input directory.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::elp82b::spec::FILES;
use crate::sums;

/// Checked raw inputs, with the vendored SHA-256 of every source file.
pub struct RawInputs {
    /// `file name -> lowercase SHA-256`, as listed in `SHA256SUMS`.
    pub hashes: BTreeMap<String, String>,
}

/// Documentation files that must be present next to the 36 series.
pub const DOC_FILES: [&str; 2] = ["README", "elp82b.ps"];
/// Local files allowed in the raw directory but not part of the upstream set.
const EXTRA_FILES: [&str; 2] = ["PROVENANCE.md", "SHA256SUMS"];

/// Verifies the raw file set and every SHA-256 digest in `SHA256SUMS`.
pub fn verify_raw_inputs(raw_dir: &Path) -> Result<RawInputs, String> {
    let mut expected: BTreeSet<String> = FILES.iter().map(|file| file.name.to_string()).collect();
    for name in DOC_FILES {
        expected.insert(name.to_string());
    }

    let entries =
        fs::read_dir(raw_dir).map_err(|error| format!("{}: {error}", raw_dir.display()))?;
    let mut present = BTreeSet::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("{}: {error}", raw_dir.display()))?;
        let file_type = entry
            .file_type()
            .map_err(|error| format!("{}: {error}", entry.path().display()))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| format!("{}: non-UTF-8 file name", raw_dir.display()))?;
        if file_type.is_dir() {
            if name != "octant" {
                return Err(format!(
                    "{}: unexpected subdirectory '{name}'",
                    raw_dir.display()
                ));
            }
            continue;
        }
        if !file_type.is_file() {
            return Err(format!(
                "{}: '{name}' is not a regular file",
                raw_dir.display()
            ));
        }
        if expected.contains(&name) {
            present.insert(name);
        } else if !EXTRA_FILES.contains(&name.as_str()) {
            return Err(format!(
                "{}: unexpected file '{name}' (raw data directory must be exact)",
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

    let sums_path = raw_dir.join("SHA256SUMS");
    let text = fs::read_to_string(&sums_path)
        .map_err(|error| format!("{}: {error}", sums_path.display()))?;
    let hashes = sums::parse(&text, &sums_path)?;

    let listed: BTreeSet<String> = hashes.keys().cloned().collect();
    if listed != expected {
        let missing: Vec<&String> = expected.difference(&listed).collect();
        let extra: Vec<&String> = listed.difference(&expected).collect();
        return Err(format!(
            "{}: checksum entries do not match the expected raw set (missing {missing:?}, extra {extra:?})",
            sums_path.display()
        ));
    }

    for (name, digest) in &hashes {
        sums::verify_file(&raw_dir.join(name), digest)?;
    }

    Ok(RawInputs { hashes })
}
