//! Validation of the raw VSOP87 input directory.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::spec::{RAW_DOC_FILES, RAW_EXTRA_FILES, expected_raw_files};
use crate::sums;

/// Verifies the raw file set and every SHA-256 digest in `SHA256SUMS`.
pub fn verify_raw_inputs(raw_dir: &Path) -> Result<(), String> {
    let expected: BTreeSet<String> = expected_raw_files()
        .into_iter()
        .chain(RAW_DOC_FILES.iter().map(|name| (*name).to_string()))
        .collect();
    let extras: BTreeSet<&str> = RAW_EXTRA_FILES.iter().copied().collect();

    let entries =
        fs::read_dir(raw_dir).map_err(|error| format!("{}: {error}", raw_dir.display()))?;

    let mut present = BTreeSet::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("{}: {error}", raw_dir.display()))?;
        let file_type = entry
            .file_type()
            .map_err(|error| format!("{}: {error}", entry.path().display()))?;
        if file_type.is_dir() {
            let name = entry.file_name();
            if name != "octant" {
                return Err(format!(
                    "{}: unexpected subdirectory '{}'",
                    raw_dir.display(),
                    name.to_string_lossy()
                ));
            }
            continue;
        }
        if !file_type.is_file() {
            return Err(format!("{}: not a regular file", entry.path().display()));
        }
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| format!("{}: non-UTF-8 file name", raw_dir.display()))?;
        if expected.contains(&name) {
            present.insert(name);
        } else if !extras.contains(name.as_str()) {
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
    let checksums = sums::parse(&text, &sums_path)?;

    let listed: BTreeSet<String> = checksums.keys().cloned().collect();
    if listed != expected {
        let missing: Vec<&String> = expected.difference(&listed).collect();
        let extra: Vec<&String> = listed.difference(&expected).collect();
        return Err(format!(
            "{}: checksum entries do not match the expected raw set (missing {missing:?}, extra {extra:?})",
            sums_path.display()
        ));
    }

    for (name, digest) in &checksums {
        sums::verify_file(&raw_dir.join(name), digest)?;
    }
    Ok(())
}
