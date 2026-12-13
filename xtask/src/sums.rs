//! Parsing and rendering of `sha256sum`-style checksum files.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::sha256;

/// Parses a checksum file into `name -> lowercase hex digest`.
///
/// Only the common `sha256sum` format is accepted: 64 hex digits, two spaces,
/// then a file name without directories. Blank lines and `#` comments are
/// ignored.
pub fn parse(text: &str, source: &Path) -> Result<BTreeMap<String, String>, String> {
    let mut entries = BTreeMap::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, "  ");
        let digest = parts
            .next()
            .ok_or_else(|| format!("{}:{}: missing digest", source.display(), index + 1))?;
        let name = parts
            .next()
            .ok_or_else(|| format!("{}:{}: missing file name", source.display(), index + 1))?;
        if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!(
                "{}:{}: '{digest}' is not a SHA-256 digest",
                source.display(),
                index + 1
            ));
        }
        if name.contains('/') || name.contains('\\') || name == "." || name == ".." {
            return Err(format!(
                "{}:{}: '{name}' is not a plain file name",
                source.display(),
                index + 1
            ));
        }
        if entries
            .insert(name.to_string(), digest.to_ascii_lowercase())
            .is_some()
        {
            return Err(format!(
                "{}:{}: duplicate entry for '{name}'",
                source.display(),
                index + 1
            ));
        }
    }
    if entries.is_empty() {
        return Err(format!("{}: no checksum entries", source.display()));
    }
    Ok(entries)
}

/// Verifies one file against an expected digest.
pub fn verify_file(path: &Path, expected_hex: &str) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let actual = sha256::to_hex(&sha256::hash(&bytes));
    if actual != expected_hex {
        return Err(format!(
            "{}: SHA-256 mismatch: expected {expected_hex}, actual {actual}",
            path.display()
        ));
    }
    Ok(())
}

/// Renders `name -> digest` entries in the supplied order.
pub fn render(entries: &[(String, [u8; 32])]) -> String {
    let mut out = String::new();
    for (name, digest) in entries {
        out.push_str(&sha256::to_hex(digest));
        out.push_str("  ");
        out.push_str(name);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn parses_entries() {
        let text = "\
e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  a.octant

# comment
0000000000000000000000000000000000000000000000000000000000000000  b
";
        let entries = parse(text, &PathBuf::from("SHA256SUMS")).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries.contains_key("a.octant"));
    }

    #[test]
    fn rejects_directories() {
        let text = "0000000000000000000000000000000000000000000000000000000000000000  data/a\n";
        assert!(parse(text, &PathBuf::from("SHA256SUMS")).is_err());
    }

    #[test]
    fn rejects_short_digest() {
        assert!(parse("abc  a\n", &PathBuf::from("SHA256SUMS")).is_err());
    }
}
