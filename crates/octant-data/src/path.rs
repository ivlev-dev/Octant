//! Path allowlists and file-name validation for data loading.

use std::path::{Component, Path};

use crate::LoadError;

/// Container file names accepted by [`crate::DataRoot::open`].
///
/// VSOP87A–E and ELP2000-82B are bundled with the data archive; the four
/// planetary containers, `jpl_de.octant` (JPL DE numerical v4),
/// `lunar.octant` (lunar PCK orientation, `OCTAUX1`) and `stars.octant`
/// (star catalog, `OCTAUX1`) are fetch-only (see `NOTICE`/`docs/jpl.md`) but
/// are legitimate container names of this workspace, so a data directory
/// populated by `cargo xtask planetary convert`, `cargo xtask jpl convert`,
/// `cargo xtask pck convert` or `cargo xtask stars convert` resolves them
/// through the same allowlist.
pub const ALLOWED_FILE_NAMES: &[&str] = &[
    "vsop87a.octant",
    "vsop87b.octant",
    "vsop87c.octant",
    "vsop87d.octant",
    "vsop87e.octant",
    "elp82b.octant",
    "elpmpp02.octant",
    "elpmpp02-llr.octant",
    "elpmpp02-de405.octant",
    "vsop2013.octant",
    "vsop2010.octant",
    "top2013.octant",
    "top2010.octant",
    "jpl_de.octant",
    "small-bodies.octant",
    "lunar.octant",
    "stars.octant",
];

/// Returns whether `name` is one of the bundled container file names.
#[must_use]
pub fn is_allowed_file_name(name: &str) -> bool {
    ALLOWED_FILE_NAMES.contains(&name)
}

/// Validates that `name` is a single normal path component with the
/// `.octant` extension.
///
/// # Errors
///
/// Returns [`LoadError::InvalidFileName`] for empty names, separators,
/// parent components and other extensions.
pub fn validate_file_name(name: &str) -> Result<(), LoadError> {
    let invalid = || LoadError::InvalidFileName {
        name: name.to_owned(),
    };

    if name.is_empty() || name.contains('\0') || name.contains('/') || name.contains('\\') {
        return Err(invalid());
    }

    let mut components = Path::new(name).components();
    match components.next() {
        Some(Component::Normal(_)) => {}
        _ => return Err(invalid()),
    }
    if components.next().is_some() {
        return Err(invalid());
    }

    if Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        != Some("octant")
    {
        return Err(invalid());
    }

    Ok(())
}

/// Returns whether `path` has the `.octant` extension.
#[must_use]
pub fn has_octant_extension(path: &Path) -> bool {
    path.extension().and_then(|extension| extension.to_str()) == Some("octant")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_every_allowed_name() {
        for name in ALLOWED_FILE_NAMES {
            assert!(validate_file_name(name).is_ok());
            assert!(is_allowed_file_name(name));
        }
    }

    #[test]
    fn accepts_the_fetch_only_containers() {
        for name in [
            "vsop2013.octant",
            "vsop2010.octant",
            "top2013.octant",
            "top2010.octant",
            "jpl_de.octant",
            "elpmpp02.octant",
            "elpmpp02-llr.octant",
            "elpmpp02-de405.octant",
            "small-bodies.octant",
            "lunar.octant",
            "stars.octant",
        ] {
            assert!(is_allowed_file_name(name), "rejected {name:?}");
            assert!(validate_file_name(name).is_ok(), "invalid {name:?}");
        }
    }

    #[test]
    fn rejects_planetary_lookalikes_and_manifests() {
        for name in [
            "vsop2012.octant",
            "vsop2013.octant.bak",
            "VSOP2013.octant",
            "top2013.ocnt",
            "planetary.octant",
            "jpl.octant",
            "de440s.octant",
            "manifest.toml",
            "manifest-vsop87.toml",
            "manifest-elp82b.toml",
            "small-bodies.octant.bak",
            "small-bodies.octant.tmp",
            "small-bodies.bin",
            "Small-Bodies.octant",
            "lunar.octant.bak",
            "Lunar.octant",
            "moon.octant",
            "stars.octant.bak",
            "stars.octant.tmp",
            "Stars.octant",
            "star.octant",
            "stars.log",
        ] {
            assert!(!is_allowed_file_name(name), "accepted {name:?}");
        }
    }

    #[test]
    fn rejects_traversal_and_separators() {
        for name in [
            "",
            ".",
            "..",
            "../vsop87a.octant",
            "dir/vsop87a.octant",
            "dir\\vsop87a.octant",
            "/vsop87a.octant",
        ] {
            assert!(validate_file_name(name).is_err(), "accepted {name:?}");
        }
    }

    #[test]
    fn rejects_other_extensions() {
        assert!(validate_file_name("vsop87a.bin").is_err());
        assert!(validate_file_name("manifest.toml").is_err());
        assert!(!is_allowed_file_name("other.octant"));
        assert!(has_octant_extension(Path::new("x.octant")));
        assert!(!has_octant_extension(Path::new("x.bin")));
    }
}
