//! `cargo xtask stars` — star catalog parsers, converter, inspector and
//! independent v6 verifier.
//!
//! Inputs are the fixed-width CDS I/311 `hip2.dat` (Hipparcos-2) and a
//! Gaia CSV/TSV/ECSV subset. Both are converted to the `OCTAUX1` star catalog
//! bank (`aux_kind = 4`, `aux_schema = 1`) with an `OCTSTR1` payload, wrapped
//! in a v6 `.octant` container with one service section (`series_id = 5`,
//! `bank_mode = 4`).
//!
//! All inputs are treated as untrusted: parsers are checked, bounded and
//! panic-free; converted containers are written atomically, re-verified from
//! disk and refused inside git repositories, the Octant tree and
//! `data/`/`dist/` directories. No network access happens here.

pub mod check;
pub mod error;
pub mod gaia;
pub mod hipparcos;
pub mod metadata;
pub mod writer;

#[cfg(test)]
mod tests;

use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use crate::catalog::json::{self, Value};
use crate::sha256;

#[allow(unused_imports)]
pub use error::{CheckError, StarsError};

/// `OCTAUX1` auxiliary bank kind for star catalogs.
pub const AUX_KIND_STAR_CATALOG: u16 = 4;
/// Supported star catalog auxiliary schema.
pub const AUX_SCHEMA_STAR_CATALOG_V1: u16 = 1;
/// Canonical `service_id` for the star catalog section.
pub const SERVICE_ID_STARS: u32 = 5;
/// Section `bank_mode` for a star catalog (`== aux_kind`).
pub const BANK_MODE_STARS: u16 = 4;
/// v6 section `bank_kind` for auxiliary tables.
pub const BANK_KIND_AUX_TABLE: u16 = 4;
/// `OCTSTR1` payload magic.
pub const STAR_PAYLOAD_MAGIC: [u8; 8] = *b"OCTSTR1\0";
/// Vertex payload version.
pub const STAR_PAYLOAD_VERSION: u16 = 1;
/// Payload header length in bytes.
pub const STAR_PAYLOAD_HEADER_LEN: usize = 128;
/// Maximum number of star entries (`MAX_RECORDS_PER_BANK`).
pub const MAX_STAR_ENTRIES: usize = 10_000_000;
/// Maximum UTF-8 name length in bytes.
pub const MAX_STAR_NAME_LEN: usize = 256;
/// Maximum total name pool size in bytes (64 MiB).
pub const MAX_STAR_NAME_POOL_BYTES: usize = 64 * 1024 * 1024;
/// Minimum split epoch day (matches `octant_time::MIN_DAY`).
pub const MIN_STAR_EPOCH_DAY: i32 = -2_483_283;
/// Maximum split epoch day (matches `octant_time::MAX_DAY`).
pub const MAX_STAR_EPOCH_DAY: i32 = 2_921_939;
/// Maximum absolute proper motion in rad/year.
pub const MAX_ABS_PM_RAD_PER_YEAR: f64 = 1.0e-3;
/// Maximum absolute parallax in arcseconds.
pub const MAX_ABS_PARALLAX_ARCSEC: f64 = 1.0e4;
/// Maximum absolute radial velocity in km/s.
pub const MAX_ABS_RV_KM_PER_S: f64 = 1.0e5;

/// Record flag: radial velocity is present.
pub const STAR_FLAG_HAS_RV: u8 = 1 << 0;
/// Record flag: name is present in the string pool.
pub const STAR_FLAG_HAS_NAME: u8 = 1 << 1;
/// Catalog kind mask (`bits 2..=3`).
pub const STAR_CATALOG_MASK: u8 = 0b11 << 2;
/// Catalog kind: unspecified/other.
#[allow(dead_code)]
pub const STAR_CATALOG_OTHER: u8 = 0;
/// Catalog kind: Hipparcos (`HIP`).
pub const STAR_CATALOG_HIPPARCOS: u8 = 1 << 2;
/// Catalog kind: Gaia `source_id`.
pub const STAR_CATALOG_GAIA: u8 = 2 << 2;
/// Known record flag bits.
pub const STAR_FLAGS_KNOWN: u8 = 0x0F;

/// Conversion factor from milliarcseconds to radians.
pub const MAS_TO_RAD: f64 = std::f64::consts::PI / 648_000_000.0;
/// Converts milliarcseconds (for example proper motion in mas/year) to radians.
#[must_use]
pub fn mas_to_rad(mas: f64) -> f64 {
    mas * MAS_TO_RAD
}
/// Degrees to radians.
pub const DEG_TO_RAD: f64 = std::f64::consts::PI / 180.0;
/// Full circle in radians.
pub const TAU: f64 = std::f64::consts::TAU;
/// Days per Julian year.
pub const DAYS_PER_JULIAN_YEAR: f64 = 365.25;
/// Seconds per day.
pub const SECONDS_PER_DAY: f64 = 86_400.0;

/// Maximum accepted `hip2.dat` input size (64 MiB; real file ~32.7 MB).
pub const MAX_HIPPARCOS_INPUT_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum accepted Gaia CSV/TSV/ECSV input size (4 GiB).
pub const MAX_GAIA_INPUT_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Maximum accepted text line length (64 KiB).
pub const MAX_TEXT_LINE_BYTES: usize = 64 * 1024;
/// Maximum accepted CSV/TSV columns per header.
pub const MAX_CSV_COLUMNS: usize = 4096;
/// Maximum decoded length of one CSV field in bytes.
pub const MAX_FIELD_BYTES: usize = 1024;
/// Maximum accepted provenance manifest size (1 MiB).
pub const MAX_PROVENANCE_BYTES: usize = 1024 * 1024;
/// Maximum accepted container metadata size (1 MiB).
pub const MAX_METADATA_BYTES: usize = 1024 * 1024;
/// Maximum file size read by `check`/`inspect` (4 GiB).
pub const MAX_CHECK_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// Source catalog of one input record.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarOrigin {
    /// Hipparcos-2 raw `hip2.dat`.
    Hipparcos,
    /// Gaia CSV/TSV/ECSV subset.
    Gaia,
    /// Synthetic/programmatic record (tests and library callers).
    Synthetic,
}

impl StarOrigin {
    /// Human-readable origin name used in errors and diagnostics.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hipparcos => "hipparcos",
            Self::Gaia => "gaia",
            Self::Synthetic => "synthetic",
        }
    }
}

/// Split TDB epoch: day relative to 2000-01-01 00:00 and seconds in the day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarEpoch {
    /// Day part (`Epoch<Tdb>::day()`).
    pub day: i32,
    /// Seconds of day in `[0, 86_400)`.
    pub sec: f64,
}

impl StarEpoch {
    /// Julian Date in TDB.
    #[must_use]
    pub fn jd_tdb(self) -> f64 {
        2_451_544.5 + f64::from(self.day) + self.sec / SECONDS_PER_DAY
    }
}

/// Canonical TDB split epoch for J1991.25 (Hipparcos).
pub const EPOCH_J1991_25: StarEpoch = StarEpoch {
    day: -3196,
    sec: 48_600.0,
};

#[allow(dead_code)]
/// Canonical TDB split epoch for J2000.0.
pub const EPOCH_J2000: StarEpoch = StarEpoch {
    day: 0,
    sec: 43_200.0,
};

#[allow(dead_code)]
/// Canonical TDB split epoch for J2016.0 (Gaia DR2/DR3/EDR3).
pub const EPOCH_J2016_0: StarEpoch = StarEpoch {
    day: 5844,
    sec: 43_200.0,
};

#[allow(dead_code)]
/// Canonical TDB split epoch for J2017.5 (expected Gaia DR4).
pub const EPOCH_J2017_5: StarEpoch = StarEpoch {
    day: 6392,
    sec: 32_400.0,
};

/// Converts a Julian year into a validated split TDB epoch.
pub fn epoch_from_julian_year(year: f64) -> Result<StarEpoch, &'static str> {
    if !year.is_finite() {
        return Err("non-finite epoch year");
    }
    let jd = 2_451_545.0 + (year - 2000.0) * DAYS_PER_JULIAN_YEAR;
    if !jd.is_finite() {
        return Err("epoch year is out of range");
    }
    let diff = jd - 2_451_544.5;
    let mut day = diff.floor();
    let mut sec = (diff - day) * SECONDS_PER_DAY;
    if sec < 0.0 {
        return Err("epoch seconds are negative");
    }
    if sec >= SECONDS_PER_DAY {
        day += 1.0;
        sec -= SECONDS_PER_DAY;
    }
    if !day.is_finite()
        || day < f64::from(MIN_STAR_EPOCH_DAY)
        || day > f64::from(MAX_STAR_EPOCH_DAY)
    {
        return Err("epoch day is outside the supported range");
    }
    if !sec.is_finite() || !(0.0..SECONDS_PER_DAY).contains(&sec) {
        return Err("epoch seconds are outside [0, 86400)");
    }
    let day_i32 = day as i32;
    Ok(StarEpoch {
        day: day_i32,
        sec: if sec == 0.0 { 0.0 } else { sec },
    })
}

/// One normalized star record before encoding.
#[derive(Clone, Debug, PartialEq)]
pub struct StarInput {
    /// Stable catalog identifier (HIP or Gaia `source_id`), `> 0`.
    pub source_id: u64,
    /// Right ascension ICRS in radians `[0, 2π)`.
    pub ra_rad: f64,
    /// Declination ICRS in radians `[-π/2, π/2]`.
    pub dec_rad: f64,
    /// Proper motion `μ_α* = cos δ · dα/dt` in rad/year.
    pub pm_ra_cosdec_rad_per_year: f64,
    /// Proper motion `μ_δ` in rad/year.
    pub pm_dec_rad_per_year: f64,
    /// Parallax in arcseconds (may be negative/zero).
    pub parallax_arcsec: f64,
    /// Radial velocity in km/s (+ receding); zero when `HAS_RV` is clear.
    pub radial_velocity_km_per_s: f64,
    /// Reference epoch in split TDB form.
    pub ref_epoch: StarEpoch,
    /// Record flags (`STAR_FLAG_*`, `STAR_CATALOG_*`).
    pub flags: u8,
    /// Optional UTF-8 name (must agree with `STAR_FLAG_HAS_NAME`).
    pub name: Option<String>,
    /// Origin used in diagnostics.
    pub origin: StarOrigin,
    /// 1-based input line number (0 for synthetic records).
    pub line: u64,
}

/// Validates the schema domains of one normalized record.
pub fn check_record_domain(record: &StarInput) -> Result<(), StarsError> {
    let origin = record.origin.name();
    let line = record.line;
    if record.source_id == 0 {
        return Err(StarsError::OutOfDomain {
            origin,
            line,
            field: "source_id",
            value: "0".to_string(),
        });
    }
    let finite_fields = [
        ("ra_rad", record.ra_rad),
        ("dec_rad", record.dec_rad),
        (
            "pm_ra_cosdec_rad_per_year",
            record.pm_ra_cosdec_rad_per_year,
        ),
        ("pm_dec_rad_per_year", record.pm_dec_rad_per_year),
        ("parallax_arcsec", record.parallax_arcsec),
        ("radial_velocity_km_per_s", record.radial_velocity_km_per_s),
        ("ref_epoch_sec_tdb", record.ref_epoch.sec),
    ];
    for (field, value) in finite_fields {
        if !value.is_finite() {
            return Err(StarsError::NonFinite {
                origin,
                line,
                field,
            });
        }
    }
    let domain_fields = [
        ("ra_rad", record.ra_rad, 0.0, TAU, false),
        (
            "dec_rad",
            record.dec_rad,
            -std::f64::consts::FRAC_PI_2,
            std::f64::consts::FRAC_PI_2,
            true,
        ),
        (
            "pm_ra_cosdec_rad_per_year",
            record.pm_ra_cosdec_rad_per_year,
            -MAX_ABS_PM_RAD_PER_YEAR,
            MAX_ABS_PM_RAD_PER_YEAR,
            true,
        ),
        (
            "pm_dec_rad_per_year",
            record.pm_dec_rad_per_year,
            -MAX_ABS_PM_RAD_PER_YEAR,
            MAX_ABS_PM_RAD_PER_YEAR,
            true,
        ),
        (
            "parallax_arcsec",
            record.parallax_arcsec,
            -MAX_ABS_PARALLAX_ARCSEC,
            MAX_ABS_PARALLAX_ARCSEC,
            true,
        ),
        (
            "radial_velocity_km_per_s",
            record.radial_velocity_km_per_s,
            -MAX_ABS_RV_KM_PER_S,
            MAX_ABS_RV_KM_PER_S,
            true,
        ),
    ];
    for (field, value, low, high, high_inclusive) in domain_fields {
        let ok = if high_inclusive {
            value >= low && value <= high
        } else {
            value >= low && value < high
        };
        if !ok {
            return Err(StarsError::OutOfDomain {
                origin,
                line,
                field,
                value: format!("{value}"),
            });
        }
    }
    if record.ref_epoch.day < MIN_STAR_EPOCH_DAY || record.ref_epoch.day > MAX_STAR_EPOCH_DAY {
        return Err(StarsError::OutOfDomain {
            origin,
            line,
            field: "ref_epoch_day_tdb",
            value: format!("{}", record.ref_epoch.day),
        });
    }
    if !(0.0..SECONDS_PER_DAY).contains(&record.ref_epoch.sec) {
        return Err(StarsError::OutOfDomain {
            origin,
            line,
            field: "ref_epoch_sec_tdb",
            value: format!("{}", record.ref_epoch.sec),
        });
    }
    if record.flags & !STAR_FLAGS_KNOWN != 0 {
        return Err(StarsError::OutOfDomain {
            origin,
            line,
            field: "flags",
            value: format!("{:#04x}", record.flags),
        });
    }
    if record.flags & STAR_CATALOG_MASK == STAR_CATALOG_MASK {
        return Err(StarsError::OutOfDomain {
            origin,
            line,
            field: "flags",
            value: format!("{:#04x}", record.flags),
        });
    }
    if record.flags & STAR_FLAG_HAS_RV == 0 && record.radial_velocity_km_per_s != 0.0 {
        return Err(StarsError::InvalidRecord {
            origin,
            line,
            reason: "radial velocity is non-zero while HAS_RV is clear".to_string(),
        });
    }
    let has_name_flag = record.flags & STAR_FLAG_HAS_NAME != 0;
    match (&record.name, has_name_flag) {
        (None, false) => {}
        (Some(name), true) => {
            if name.is_empty() {
                return Err(StarsError::InvalidRecord {
                    origin,
                    line,
                    reason: "HAS_NAME is set but the name is empty".to_string(),
                });
            }
            if name.len() > MAX_STAR_NAME_LEN {
                return Err(StarsError::InvalidRecord {
                    origin,
                    line,
                    reason: format!(
                        "name is {} bytes, exceeding limit {MAX_STAR_NAME_LEN}",
                        name.len()
                    ),
                });
            }
            if name.chars().any(char::is_control) {
                return Err(StarsError::InvalidRecord {
                    origin,
                    line,
                    reason: "name contains a control character".to_string(),
                });
            }
        }
        (None, true) => {
            return Err(StarsError::InvalidRecord {
                origin,
                line,
                reason: "HAS_NAME is set but no name is present".to_string(),
            });
        }
        (Some(_), false) => {
            return Err(StarsError::InvalidRecord {
                origin,
                line,
                reason: "name is present while HAS_NAME is clear".to_string(),
            });
        }
    }
    Ok(())
}

/// Sorts records by `source_id` and rejects duplicates.
pub fn sort_and_validate_records(records: &mut [StarInput]) -> Result<(), StarsError> {
    records.sort_by_key(|record| record.source_id);
    let mut previous: Option<(usize, u64)> = None;
    for (index, record) in records.iter().enumerate() {
        if let Some((previous_index, previous_id)) = previous {
            if record.source_id == previous_id {
                if let Some(first) = records.get(previous_index) {
                    return Err(StarsError::DuplicateSourceId {
                        source_id: record.source_id,
                        first_origin: first.origin.name(),
                        first_line: first.line,
                        second_origin: record.origin.name(),
                        second_line: record.line,
                    });
                }
            }
        }
        previous = Some((index, record.source_id));
    }
    Ok(())
}

/// Reads a regular file with a strict byte limit.
///
/// Symlinks, directories and other non-regular paths are rejected before the
/// file is opened; the limit is enforced both from metadata and while reading.
pub fn read_regular_file(path: &Path, limit: u64) -> Result<Vec<u8>, StarsError> {
    let link_metadata = fs::symlink_metadata(path).map_err(|error| StarsError::Io {
        path: path.display().to_string(),
        reason: error.to_string(),
    })?;
    if link_metadata.file_type().is_symlink() || !link_metadata.is_file() {
        return Err(StarsError::NotRegularFile {
            path: path.display().to_string(),
        });
    }
    let file = File::open(path).map_err(|error| StarsError::Io {
        path: path.display().to_string(),
        reason: error.to_string(),
    })?;
    let metadata = file.metadata().map_err(|error| StarsError::Io {
        path: path.display().to_string(),
        reason: error.to_string(),
    })?;
    if !metadata.is_file() {
        return Err(StarsError::NotRegularFile {
            path: path.display().to_string(),
        });
    }
    if metadata.len() > limit {
        return Err(StarsError::InputTooLarge {
            path: path.display().to_string(),
            bytes: metadata.len(),
            limit,
        });
    }
    let reserve = usize::try_from(metadata.len()).map_err(|_| StarsError::InputTooLarge {
        path: path.display().to_string(),
        bytes: metadata.len(),
        limit,
    })?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(reserve)
        .map_err(|_| StarsError::AllocationFailed { bytes: reserve })?;
    let mut reader = file.take(limit.saturating_add(1));
    reader
        .read_to_end(&mut bytes)
        .map_err(|error| StarsError::Io {
            path: path.display().to_string(),
            reason: error.to_string(),
        })?;
    if bytes.len() as u64 > limit {
        return Err(StarsError::InputTooLarge {
            path: path.display().to_string(),
            bytes: bytes.len() as u64,
            limit,
        });
    }
    Ok(bytes)
}

/// Reads an input file and returns its bytes plus SHA-256.
pub fn read_input_file(path: &Path, limit: u64) -> Result<(Vec<u8>, [u8; 32]), StarsError> {
    let bytes = read_regular_file(path, limit)?;
    let digest = sha256::hash(&bytes);
    Ok((bytes, digest))
}

/// Converts a SHA-256 digest to lowercase hex.
#[must_use]
pub fn sha256_hex(digest: &[u8; 32]) -> String {
    sha256::to_hex(digest)
}

/// Rejects output paths inside a git repository, the workspace tree, or
/// `data/`/`dist/`/`.crate` directories.
///
/// Existing path components (including symlinked parents) are resolved with
/// `canonicalize`; for a not-yet-existing output the longest existing prefix
/// is canonicalized and the remaining components are appended after it. This
/// keeps a symlink from hiding a git repository, the Octant tree or a
/// `data/`/`dist/` directory behind a `/tmp` or cache-looking lexical path.
pub fn guard_output_path(path: &Path) -> Result<(), String> {
    let current = std::env::current_dir().map_err(|error| format!("cwd: {error}"))?;
    let absolute = resolve_guard_path(path, &current);
    let caches = cache_locations(&current);
    let matched_cache = caches
        .iter()
        .filter(|root| absolute.starts_with(root))
        .max_by_key(|root| root.components().count());

    if has_git_ancestor(&absolute) || git_toplevel_contains(&absolute) {
        return Err(format!(
            "refusing to write star container inside a git repository ({});\n\
             use --out /tmp/<dir> or ~/.cache/<dir> — converted containers are \
             derived from fetch-only data and must not be committed",
            absolute.display()
        ));
    }
    if let Some(workspace_root) = Path::new(env!("CARGO_MANIFEST_DIR")).parent() {
        let workspace_root = resolve_guard_path(workspace_root, &current);
        if absolute.starts_with(&workspace_root) {
            return Err(format!(
                "refusing to write star container inside the Octant repository ({});\n\
                 use --out /tmp/<dir> or ~/.cache/<dir>",
                absolute.display()
            ));
        }
    }
    // Components below a cache root are still checked: `/tmp` or `~/.cache`
    // must not become a loophole for a symlink pointing at `data/`/`dist/`.
    let relative = match matched_cache {
        Some(root) => absolute.strip_prefix(root).unwrap_or(&absolute),
        None => absolute.as_path(),
    };
    if relative.components().any(|component| {
        matches!(
            component,
            Component::Normal(name) if name == "data" || name == "dist" || name == ".crate"
        )
    }) {
        return Err(format!(
            "refusing to write star container into a data/, dist/ or .crate directory ({});\n\
             use --out /tmp/<dir> or ~/.cache/<dir>",
            absolute.display()
        ));
    }
    Ok(())
}

/// Resolves every existing prefix through `canonicalize` and appends any
/// remaining (not yet existing) components.
fn resolve_guard_path(path: &Path, current: &Path) -> PathBuf {
    let raw = if path.is_absolute() {
        path.to_path_buf()
    } else {
        current.join(path)
    };
    let mut resolved = PathBuf::new();
    for component in raw.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Prefix(prefix) => resolved.push(prefix.as_os_str()),
            Component::RootDir => resolved.push(component.as_os_str()),
            Component::Normal(part) => {
                let candidate = resolved.join(part);
                match fs::canonicalize(&candidate) {
                    Ok(canonical) => resolved = canonical,
                    Err(_) => resolved.push(part),
                }
            }
        }
    }
    resolved
}

fn has_git_ancestor(path: &Path) -> bool {
    let mut probe = Some(path);
    while let Some(candidate) = probe {
        if candidate.join(".git").exists() {
            return true;
        }
        probe = candidate.parent();
    }
    false
}

fn git_toplevel_contains(path: &Path) -> bool {
    let mut probe = Some(path);
    while let Some(candidate) = probe {
        if candidate.exists() {
            let output = Command::new("git")
                .arg("-C")
                .arg(candidate)
                .args(["rev-parse", "--show-toplevel"])
                .output();
            if let Ok(output) = output {
                if output.status.success() {
                    let top = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    if !top.is_empty() {
                        let top = fs::canonicalize(Path::new(&top))
                            .unwrap_or_else(|_| PathBuf::from(&top));
                        if path.starts_with(&top) {
                            return true;
                        }
                    }
                }
            }
            return false;
        }
        probe = candidate.parent();
    }
    false
}

fn cache_locations(current: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    roots.push(resolve_guard_path(&std::env::temp_dir(), current));
    if let Some(cache) = std::env::var_os("XDG_CACHE_HOME") {
        roots.push(resolve_guard_path(Path::new(&cache), current));
    }
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(resolve_guard_path(
            &Path::new(&home).join(".cache"),
            current,
        ));
    }
    roots
}

const USAGE: &str = "\
usage: cargo xtask stars <command> [options]

commands:
  inspect --in FILE [--id SOURCE_ID] [--json]
      verify a v6 star container and print counts, id range, epochs, flags,
      column offsets, metadata sources and an optional record lookup
  convert --hipparcos FILE --gaia FILE --provenance FILE --out FILE
          [--gaia-epoch YEAR] [--strict] [--no-hipparcos-names]
          [--gaia-delimiter auto|csv|tsv|ecsv]
      merge raw CDS I/311 hip2.dat and/or a Gaia CSV/TSV/ECSV subset into a
      v6 .octant container with an OCTAUX1 star bank (aux_kind=4, schema=1);
      at least one of --hipparcos/--gaia and --out are required; --out is
      refused inside git repositories, the Octant tree and data/ or dist/
  check --in FILE
      independently verify a v6 star container, a raw OCTSTR1 payload or a
      raw OCTAUX1 star bank (auto-detected) and print a summary + SHA-256
  -h, --help
      print this help

notes:
  Hipparcos input must be the raw fixed-width 276-byte hip2.dat (RArad/DErad
  in radians), not a VizieR ASU/TSV export (which reports degrees).
  Gaia ra/dec are degrees; pmra/pmdec are mu_alpha* / mu_delta in mas/year.
  Hipparcos-2 and Gaia data are fetch-only; never commit inputs or outputs.
";

/// Entry point for `cargo xtask stars ...` (arguments exclude `stars`).
pub fn run_cli(arguments: &[String]) -> Result<String, String> {
    let Some(command) = arguments.first().map(String::as_str) else {
        return Err(format!("missing stars command\n\n{USAGE}"));
    };
    match command {
        "-h" | "--help" | "help" => Ok(USAGE.to_string()),
        "inspect" => run_inspect(&arguments[1..]),
        "convert" => run_convert(&arguments[1..]),
        "check" => run_check(&arguments[1..]),
        other => Err(format!("unknown stars command '{other}'\n\n{USAGE}")),
    }
}

fn take_value<'a>(
    arguments: &'a [String],
    index: &mut usize,
    option: &str,
) -> Result<&'a str, String> {
    *index += 1;
    arguments
        .get(*index)
        .map(String::as_str)
        .ok_or_else(|| format!("{option} requires a value"))
}

#[derive(Clone, Debug)]
struct ConvertOptions {
    hipparcos: Option<PathBuf>,
    gaia: Option<PathBuf>,
    provenance: Option<PathBuf>,
    out: PathBuf,
    gaia_epoch: Option<f64>,
    strict: bool,
    hipparcos_names: bool,
    delimiter: gaia::GaiaDelimiter,
}

fn parse_convert_options(arguments: &[String]) -> Result<Option<ConvertOptions>, String> {
    let mut hipparcos: Option<PathBuf> = None;
    let mut gaia_path: Option<PathBuf> = None;
    let mut provenance: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut gaia_epoch: Option<f64> = None;
    let mut strict = false;
    let mut hipparcos_names = true;
    let mut delimiter = gaia::GaiaDelimiter::Auto;
    let mut index = 0_usize;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-h" | "--help" => return Ok(None),
            "--hipparcos" => {
                let value = take_value(arguments, &mut index, "--hipparcos")?;
                if hipparcos.replace(PathBuf::from(value)).is_some() {
                    return Err("--hipparcos may be given only once".to_string());
                }
            }
            "--gaia" => {
                let value = take_value(arguments, &mut index, "--gaia")?;
                if gaia_path.replace(PathBuf::from(value)).is_some() {
                    return Err("--gaia may be given only once".to_string());
                }
            }
            "--provenance" => {
                let value = take_value(arguments, &mut index, "--provenance")?;
                if provenance.replace(PathBuf::from(value)).is_some() {
                    return Err("--provenance may be given only once".to_string());
                }
            }
            "--out" => {
                let value = take_value(arguments, &mut index, "--out")?;
                if out.replace(PathBuf::from(value)).is_some() {
                    return Err("--out may be given only once".to_string());
                }
            }
            "--gaia-epoch" => {
                let value = take_value(arguments, &mut index, "--gaia-epoch")?;
                if gaia_epoch.is_some() {
                    return Err("--gaia-epoch may be given only once".to_string());
                }
                let parsed: f64 = value
                    .parse()
                    .map_err(|_| format!("invalid --gaia-epoch '{value}'"))?;
                if !parsed.is_finite() {
                    return Err(format!("--gaia-epoch '{value}' is not finite"));
                }
                gaia_epoch = Some(parsed);
            }
            "--strict" => {
                strict = true;
            }
            "--no-hipparcos-names" => {
                hipparcos_names = false;
            }
            "--gaia-delimiter" => {
                let value = take_value(arguments, &mut index, "--gaia-delimiter")?;
                delimiter = gaia::GaiaDelimiter::parse(value)?;
            }
            other => return Err(format!("unknown convert option '{other}'\n\n{USAGE}")),
        }
        index += 1;
    }
    let out = out.ok_or_else(|| "--out FILE is required".to_string())?;
    if hipparcos.is_none() && gaia_path.is_none() {
        return Err("at least one of --hipparcos/--gaia is required".to_string());
    }
    Ok(Some(ConvertOptions {
        hipparcos,
        gaia: gaia_path,
        provenance,
        out,
        gaia_epoch,
        strict,
        hipparcos_names,
        delimiter,
    }))
}

fn run_convert(arguments: &[String]) -> Result<String, String> {
    let Some(options) = parse_convert_options(arguments)? else {
        return Ok(USAGE.to_string());
    };
    guard_output_path(&options.out)?;

    let provenance = match &options.provenance {
        Some(path) => Some(metadata::load_provenance(path).map_err(|e| e.to_string())?),
        None => None,
    };
    let source_date_epoch = metadata::parse_source_date_epoch().map_err(|e| e.to_string())?;

    let mut records: Vec<StarInput> = Vec::new();
    let mut input_hashes: Vec<String> = Vec::new();
    let mut provenance_sources: Vec<metadata::ProvenanceSource> = Vec::new();
    let mut skipped_incomplete = 0_usize;
    let mut hipparcos_provided = false;
    let mut gaia_provided = false;

    if let Some(path) = &options.hipparcos {
        hipparcos_provided = true;
        let (bytes, digest) = read_input_file(path, MAX_HIPPARCOS_INPUT_BYTES)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let parsed = hipparcos::parse(&bytes, options.hipparcos_names)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        records.extend(parsed);
        if records.len() > MAX_STAR_ENTRIES {
            return Err(format!(
                "row count {} exceeds limit {MAX_STAR_ENTRIES}",
                records.len()
            ));
        }
        let hex = sha256_hex(&digest);
        input_hashes.push(hex.clone());
        provenance_sources.push(metadata::ProvenanceSource {
            key: "hipparcos2",
            label: "Hipparcos-2 hip2.dat",
            sha256: hex,
        });
    }
    if let Some(path) = &options.gaia {
        gaia_provided = true;
        let (bytes, digest) = read_input_file(path, MAX_GAIA_INPUT_BYTES)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let parsed = gaia::parse(
            &bytes,
            &gaia::GaiaOptions {
                delimiter: options.delimiter,
                gaia_epoch: options.gaia_epoch,
                strict: options.strict,
            },
        )
        .map_err(|e| format!("{}: {e}", path.display()))?;
        skipped_incomplete = parsed.skipped_incomplete;
        records.extend(parsed.records);
        if records.len() > MAX_STAR_ENTRIES {
            return Err(format!(
                "row count {} exceeds limit {MAX_STAR_ENTRIES}",
                records.len()
            ));
        }
        let hex = sha256_hex(&digest);
        input_hashes.push(hex.clone());
        provenance_sources.push(metadata::ProvenanceSource {
            key: "gaia",
            label: "Gaia subset",
            sha256: hex,
        });
    }
    if records.is_empty() {
        return Err(StarsError::NoEntries.to_string());
    }
    if records.len() > MAX_STAR_ENTRIES {
        return Err(format!(
            "row count {} exceeds limit {MAX_STAR_ENTRIES}",
            records.len()
        ));
    }
    sort_and_validate_records(&mut records).map_err(|e| e.to_string())?;
    if let Some(prov) = provenance.as_ref() {
        if let Err(error) = metadata::verify_provenance_hashes(prov, &provenance_sources) {
            return Err(error.to_string());
        }
    }

    let mut hipparcos_entries = 0_usize;
    let mut gaia_entries = 0_usize;
    let mut named_entries = 0_usize;
    let mut rv_entries = 0_usize;
    for record in &records {
        match record.flags & STAR_CATALOG_MASK {
            STAR_CATALOG_HIPPARCOS => hipparcos_entries += 1,
            STAR_CATALOG_GAIA => gaia_entries += 1,
            STAR_CATALOG_OTHER => {}
            _ => {}
        }
        if record.flags & STAR_FLAG_HAS_NAME != 0 {
            named_entries += 1;
        }
        if record.flags & STAR_FLAG_HAS_RV != 0 {
            rv_entries += 1;
        }
    }
    let first = records
        .first()
        .ok_or_else(|| StarsError::NoEntries.to_string())?;
    let mut min_epoch = first.ref_epoch;
    let mut max_epoch = first.ref_epoch;
    for record in &records {
        if epoch_less(record.ref_epoch, min_epoch) {
            min_epoch = record.ref_epoch;
        }
        if epoch_less(max_epoch, record.ref_epoch) {
            max_epoch = record.ref_epoch;
        }
    }
    let fetched_at = metadata::resolve_fetched_at(provenance.as_ref(), source_date_epoch)
        .map_err(|e| e.to_string())?;
    let metadata_text = metadata::build_metadata(&metadata::MetadataInputs {
        provenance: provenance.as_ref(),
        fetched_at: fetched_at.as_deref(),
        upstream_sha256: &input_hashes,
        entries: records.len(),
        hipparcos_entries,
        gaia_entries,
        named_entries,
        rv_entries,
        skipped_incomplete,
        epoch_jd_tdb: (min_epoch.jd_tdb(), max_epoch.jd_tdb()),
        hipparcos_provided,
        gaia_provided,
    })
    .map_err(|e| e.to_string())?;

    let container = writer::build_container(&records, &metadata_text).map_err(|e| e.to_string())?;
    writer::write_atomic_verified(&options.out, &container.bytes, container.file_sha256)
        .map_err(|e| e.to_string())?;

    let mut report = String::new();
    report.push_str(&format!("stars convert: {}\n", options.out.display()));
    report.push_str(&format!("entries: {}\n", records.len()));
    report.push_str(&format!(
        "sources: hipparcos={} gaia={} skipped_incomplete={}\n",
        if hipparcos_provided {
            hipparcos_entries
        } else {
            0
        },
        if gaia_provided { gaia_entries } else { 0 },
        skipped_incomplete
    ));
    report.push_str(&format!("named={named_entries} rv={rv_entries}\n"));
    report.push_str(&format!(
        "epoch_jd_tdb: {} .. {}\n",
        min_epoch.jd_tdb(),
        max_epoch.jd_tdb()
    ));
    report.push_str(&format!("bank bytes: {}\n", container.bank_len));
    report.push_str(&format!("payload bytes: {}\n", container.payload_len));
    report.push_str(&format!("file bytes: {}\n", container.bytes.len()));
    report.push_str(&format!("file sha256: {}\n", container.file_hash_hex()));
    report.push_str(&format!(
        "payload sha256: {}\n",
        container.payload_hash_hex()
    ));
    report.push_str(&format!("metadata bytes: {}\n", metadata_text.len()));
    Ok(report)
}

fn epoch_less(left: StarEpoch, right: StarEpoch) -> bool {
    left.day < right.day || (left.day == right.day && left.sec < right.sec)
}

fn run_inspect(arguments: &[String]) -> Result<String, String> {
    let mut input: Option<PathBuf> = None;
    let mut query: Option<u64> = None;
    let mut json_output = false;
    let mut index = 0_usize;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-h" | "--help" => return Ok(USAGE.to_string()),
            "--in" => {
                let value = take_value(arguments, &mut index, "--in")?;
                if input.replace(PathBuf::from(value)).is_some() {
                    return Err("--in may be given only once".to_string());
                }
            }
            "--id" => {
                let value = take_value(arguments, &mut index, "--id")?;
                let parsed = value
                    .parse::<u64>()
                    .map_err(|_| format!("invalid --id '{value}' (expected u64)"))?;
                if query.is_some() {
                    return Err("--id may be given only once".to_string());
                }
                query = Some(parsed);
            }
            "--json" => json_output = true,
            other => return Err(format!("unknown inspect option '{other}'\n\n{USAGE}")),
        }
        index += 1;
    }
    let input = input.ok_or_else(|| "--in FILE is required".to_string())?;
    let bytes = read_regular_file(&input, MAX_CHECK_BYTES)
        .map_err(|e| format!("{}: {e}", input.display()))?;
    let report =
        check::verify_container(&bytes).map_err(|e| format!("{}: {e}", input.display()))?;
    let metadata_value = report
        .metadata
        .map(|raw| {
            std::str::from_utf8(raw)
                .map_err(|_| "metadata is not valid UTF-8".to_string())
                .and_then(|text| json::parse(text.as_bytes()).map_err(|e| format!("metadata: {e}")))
        })
        .transpose()?;
    let view = &report.payload;
    let file_sha = sha256_hex(&report.file_sha256);
    let record = query.and_then(|id| view.find_by_source_id(id));
    if json_output {
        Ok(format_inspect_json(
            &input,
            bytes.len(),
            &file_sha,
            &report,
            metadata_value.as_ref(),
            query,
            record.as_ref(),
        ))
    } else {
        Ok(format_inspect_text(
            &input,
            bytes.len(),
            &file_sha,
            &report,
            metadata_value.as_ref(),
            query,
            record.as_ref(),
        ))
    }
}

fn metadata_str<'a>(value: Option<&'a Value>, key: &str) -> Option<&'a str> {
    value?.get(key)?.as_str()
}

fn metadata_skipped(value: Option<&Value>) -> Option<u64> {
    let star = value?.get("star_catalog")?;
    let skipped = star.get("skipped_incomplete")?;
    match skipped {
        Value::Number(raw) => raw.parse::<u64>().ok(),
        _ => None,
    }
}

fn format_inspect_text(
    input: &Path,
    bytes: usize,
    sha: &str,
    report: &check::CheckReport<'_>,
    metadata_value: Option<&Value>,
    query: Option<u64>,
    record: Option<&check::StarRecordView<'_>>,
) -> String {
    let view = &report.payload;
    let mut out = String::new();
    out.push_str(&format!("file: {}\n", input.display()));
    out.push_str(&format!("file bytes: {bytes}\n"));
    out.push_str(&format!("file sha256: {sha}\n"));
    out.push_str("format: octant-v6\n");
    out.push_str("payload: OCTSTR1\n");
    out.push_str(&format!("aux_kind: {}\n", report.aux_kind));
    out.push_str(&format!("aux_schema: {}\n", report.aux_schema));
    out.push_str(&format!("bank bytes: {}\n", report.bank.len()));
    out.push_str(&format!("payload bytes: {}\n", view.payload.len()));
    out.push_str(&format!("entries: {}\n", view.entry_count));
    out.push_str(&format!(
        "source_id range: {} .. {}\n",
        view.source_id_min, view.source_id_max
    ));
    out.push_str(&format!(
        "catalog counts: hipparcos={} gaia={} other={}\n",
        view.hipparcos_entries, view.gaia_entries, view.other_entries
    ));
    out.push_str(&format!(
        "flags: rv={} named={}\n",
        view.rv_entries, view.named_entries
    ));
    if let Some(skipped) = metadata_skipped(metadata_value) {
        out.push_str(&format!("skipped_incomplete: {skipped}\n"));
    }
    let (min_epoch, max_epoch) = view.epoch_bounds();
    out.push_str(&format!(
        "epoch min: day={} sec={} jd_tdb={}\n",
        min_epoch.day,
        min_epoch.sec,
        min_epoch.jd_tdb()
    ));
    out.push_str(&format!(
        "epoch max: day={} sec={} jd_tdb={}\n",
        max_epoch.day,
        max_epoch.sec,
        max_epoch.jd_tdb()
    ));
    out.push_str(&format!(
        "astrometry: off={} len={}\n",
        view.astrometry_off, view.astrometry_len
    ));
    out.push_str(&format!(
        "name pool: off={} len={}\n",
        view.name_pool_off, view.name_pool_len
    ));
    out.push_str(&format!(
        "section validity: {:.9} .. {:.9} JD TDB\n",
        report.section_validity.0, report.section_validity.1
    ));
    if let Some(source) = metadata_str(metadata_value, "source") {
        out.push_str(&format!("source: {source}\n"));
    }
    if let Some(license) = metadata_str(metadata_value, "license") {
        out.push_str(&format!("license: {license}\n"));
    }
    if let Some(fetched_at) = metadata_str(metadata_value, "fetched_at") {
        out.push_str(&format!("fetched_at: {fetched_at}\n"));
    }
    if let Some(Value::Array(hashes)) =
        metadata_value.and_then(|value| value.get("upstream_sha256"))
    {
        out.push_str("upstream_sha256:\n");
        for hash in hashes {
            if let Some(hash) = hash.as_str() {
                out.push_str(&format!("  {hash}\n"));
            }
        }
    }
    if let Some(id) = query {
        match record {
            Some(record) => {
                out.push_str(&format!("record {id}:\n"));
                out.push_str(&format!("  index: {}\n", record.index));
                out.push_str(&format!("  source_id: {}\n", record.source_id));
                out.push_str(&format!("  ra_rad: {}\n", record.ra_rad));
                out.push_str(&format!("  dec_rad: {}\n", record.dec_rad));
                out.push_str(&format!(
                    "  pm_ra_cosdec_rad_per_year: {}\n",
                    record.pm_ra_cosdec_rad_per_year
                ));
                out.push_str(&format!(
                    "  pm_dec_rad_per_year: {}\n",
                    record.pm_dec_rad_per_year
                ));
                out.push_str(&format!("  parallax_arcsec: {}\n", record.parallax_arcsec));
                out.push_str(&format!(
                    "  radial_velocity_km_per_s: {}\n",
                    record.radial_velocity_km_per_s
                ));
                out.push_str(&format!(
                    "  ref_epoch: day={} sec={} jd_tdb={}\n",
                    record.ref_epoch.day,
                    record.ref_epoch.sec,
                    record.ref_epoch.jd_tdb()
                ));
                out.push_str(&format!(
                    "  flags: {:#04x} (rv={} name={} catalog={})\n",
                    record.flags,
                    record.has_rv(),
                    record.has_name(),
                    record.catalog_kind()
                ));
                out.push_str(&format!("  name: {:?}\n", record.name));
            }
            None => out.push_str(&format!("record {id}: not found\n")),
        }
    }
    out
}

fn json_string(value: &str) -> String {
    let mut out = String::new();
    json::write_json_string(&mut out, value);
    out
}

fn json_f64(value: f64) -> String {
    if value.is_finite() {
        value.to_string()
    } else {
        "null".to_string()
    }
}

fn push_field(out: &mut String, key: &str, value: &str) {
    if !out.is_empty() && !out.ends_with('{') {
        out.push(',');
    }
    json::write_json_string(out, key);
    out.push(':');
    out.push_str(value);
}

#[allow(clippy::too_many_arguments)]
fn format_inspect_json(
    input: &Path,
    bytes: usize,
    sha: &str,
    report: &check::CheckReport<'_>,
    metadata_value: Option<&Value>,
    query: Option<u64>,
    record: Option<&check::StarRecordView<'_>>,
) -> String {
    let view = &report.payload;
    let mut out = String::from("{");
    push_field(&mut out, "format", &json_string("octant-stars-inspect"));
    let mut file = String::from("{");
    push_field(
        &mut file,
        "path",
        &json_string(&input.display().to_string()),
    );
    push_field(&mut file, "bytes", &bytes.to_string());
    push_field(&mut file, "sha256", &json_string(sha));
    file.push('}');
    push_field(&mut out, "file", &file);
    let mut container = String::from("{");
    push_field(&mut container, "format", &json_string("octant-v6"));
    push_field(&mut container, "payload", &json_string("OCTSTR1"));
    push_field(&mut container, "aux_kind", &report.aux_kind.to_string());
    push_field(&mut container, "aux_schema", &report.aux_schema.to_string());
    push_field(&mut container, "bank_bytes", &report.bank.len().to_string());
    push_field(
        &mut container,
        "payload_bytes",
        &view.payload.len().to_string(),
    );
    push_field(
        &mut container,
        "metadata_bytes",
        &report.metadata_len.to_string(),
    );
    push_field(&mut container, "total_len", &report.total_len.to_string());
    container.push('}');
    push_field(&mut out, "container", &container);
    let mut catalog = String::from("{");
    push_field(&mut catalog, "entries", &view.entry_count.to_string());
    push_field(
        &mut catalog,
        "source_id_min",
        &view.source_id_min.to_string(),
    );
    push_field(
        &mut catalog,
        "source_id_max",
        &view.source_id_max.to_string(),
    );
    push_field(
        &mut catalog,
        "hipparcos_entries",
        &view.hipparcos_entries.to_string(),
    );
    push_field(&mut catalog, "gaia_entries", &view.gaia_entries.to_string());
    push_field(
        &mut catalog,
        "other_entries",
        &view.other_entries.to_string(),
    );
    push_field(&mut catalog, "rv_entries", &view.rv_entries.to_string());
    push_field(
        &mut catalog,
        "named_entries",
        &view.named_entries.to_string(),
    );
    if let Some(skipped) = metadata_skipped(metadata_value) {
        push_field(&mut catalog, "skipped_incomplete", &skipped.to_string());
    }
    let (min_epoch, max_epoch) = view.epoch_bounds();
    let mut min = String::from("{");
    push_field(&mut min, "day", &min_epoch.day.to_string());
    push_field(&mut min, "sec", &json_f64(min_epoch.sec));
    push_field(&mut min, "jd_tdb", &json_f64(min_epoch.jd_tdb()));
    min.push('}');
    let mut max = String::from("{");
    push_field(&mut max, "day", &max_epoch.day.to_string());
    push_field(&mut max, "sec", &json_f64(max_epoch.sec));
    push_field(&mut max, "jd_tdb", &json_f64(max_epoch.jd_tdb()));
    max.push('}');
    push_field(&mut catalog, "epoch_min", &min);
    push_field(&mut catalog, "epoch_max", &max);
    push_field(
        &mut catalog,
        "astrometry_off",
        &view.astrometry_off.to_string(),
    );
    push_field(
        &mut catalog,
        "astrometry_len",
        &view.astrometry_len.to_string(),
    );
    push_field(
        &mut catalog,
        "name_pool_off",
        &view.name_pool_off.to_string(),
    );
    push_field(
        &mut catalog,
        "name_pool_len",
        &view.name_pool_len.to_string(),
    );
    catalog.push('}');
    push_field(&mut out, "star_catalog", &catalog);
    if let Some(metadata) = metadata_value {
        push_field(&mut out, "metadata", &metadata.to_json());
    }
    if let Some(id) = query {
        let record_json = match record {
            Some(record) => {
                let mut rec = String::from("{");
                push_field(&mut rec, "found", "true");
                push_field(&mut rec, "index", &record.index.to_string());
                push_field(&mut rec, "source_id", &record.source_id.to_string());
                push_field(&mut rec, "ra_rad", &json_f64(record.ra_rad));
                push_field(&mut rec, "dec_rad", &json_f64(record.dec_rad));
                push_field(
                    &mut rec,
                    "pm_ra_cosdec_rad_per_year",
                    &json_f64(record.pm_ra_cosdec_rad_per_year),
                );
                push_field(
                    &mut rec,
                    "pm_dec_rad_per_year",
                    &json_f64(record.pm_dec_rad_per_year),
                );
                push_field(
                    &mut rec,
                    "parallax_arcsec",
                    &json_f64(record.parallax_arcsec),
                );
                push_field(
                    &mut rec,
                    "radial_velocity_km_per_s",
                    &json_f64(record.radial_velocity_km_per_s),
                );
                let mut epoch = String::from("{");
                push_field(&mut epoch, "day", &record.ref_epoch.day.to_string());
                push_field(&mut epoch, "sec", &json_f64(record.ref_epoch.sec));
                push_field(&mut epoch, "jd_tdb", &json_f64(record.ref_epoch.jd_tdb()));
                epoch.push('}');
                push_field(&mut rec, "ref_epoch", &epoch);
                push_field(&mut rec, "flags", &record.flags.to_string());
                push_field(
                    &mut rec,
                    "has_rv",
                    if record.has_rv() { "true" } else { "false" },
                );
                push_field(
                    &mut rec,
                    "has_name",
                    if record.has_name() { "true" } else { "false" },
                );
                push_field(&mut rec, "catalog_kind", &record.catalog_kind().to_string());
                push_field(&mut rec, "name", &json_string(record.name));
                rec.push('}');
                rec
            }
            None => {
                format!("{{\"found\":false,\"source_id\":{id}}}")
            }
        };
        push_field(&mut out, "record", &record_json);
    }
    out.push('}');
    out.push('\n');
    out
}

fn run_check(arguments: &[String]) -> Result<String, String> {
    let mut input: Option<PathBuf> = None;
    let mut index = 0_usize;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-h" | "--help" => return Ok(USAGE.to_string()),
            "--in" => {
                let value = take_value(arguments, &mut index, "--in")?;
                if input.replace(PathBuf::from(value)).is_some() {
                    return Err("--in may be given only once".to_string());
                }
            }
            other => return Err(format!("unknown check option '{other}'\n\n{USAGE}")),
        }
        index += 1;
    }
    let input = input.ok_or_else(|| "--in FILE is required".to_string())?;
    let bytes = read_regular_file(&input, MAX_CHECK_BYTES)
        .map_err(|e| format!("{}: {e}", input.display()))?;
    let file_sha = sha256_hex(&sha256::hash(&bytes));
    let mut report = String::new();
    report.push_str(&format!("file: {}\n", input.display()));
    report.push_str(&format!("file bytes: {}\n", bytes.len()));
    report.push_str(&format!("file sha256: {file_sha}\n"));
    if bytes.starts_with(&crate::container4::MAGIC) {
        let verified =
            check::verify_container(&bytes).map_err(|e| format!("{}: {e}", input.display()))?;
        let view = &verified.payload;
        report.push_str("kind: v6 container\n");
        report.push_str("payload: OCTSTR1\n");
        report.push_str("status: OK\n");
        report.push_str(&format!("entries: {}\n", view.entry_count));
        report.push_str(&format!(
            "source_id range: {} .. {}\n",
            view.source_id_min, view.source_id_max
        ));
        report.push_str(&format!(
            "catalog counts: hipparcos={} gaia={} other={}\n",
            view.hipparcos_entries, view.gaia_entries, view.other_entries
        ));
        report.push_str(&format!(
            "flags: rv={} named={}\n",
            view.rv_entries, view.named_entries
        ));
        let (min_epoch, max_epoch) = view.epoch_bounds();
        report.push_str(&format!(
            "epoch_jd_tdb: {} .. {}\n",
            min_epoch.jd_tdb(),
            max_epoch.jd_tdb()
        ));
        report.push_str(&format!(
            "section validity: {:.9} .. {:.9}\n",
            verified.section_validity.0, verified.section_validity.1
        ));
        report.push_str(&format!("bank bytes: {}\n", verified.bank.len()));
        report.push_str(&format!("payload bytes: {}\n", view.payload.len()));
        report.push_str(&format!("metadata bytes: {}\n", verified.metadata_len));
    } else if bytes.starts_with(&STAR_PAYLOAD_MAGIC) {
        let view =
            check::verify_payload(&bytes).map_err(|e| format!("{}: {e}", input.display()))?;
        report.push_str("kind: raw OCTSTR1 payload\n");
        report.push_str("status: OK\n");
        report.push_str(&format!("entries: {}\n", view.entry_count));
        report.push_str(&format!(
            "source_id range: {} .. {}\n",
            view.source_id_min, view.source_id_max
        ));
        report.push_str(&format!(
            "catalog counts: hipparcos={} gaia={} other={}\n",
            view.hipparcos_entries, view.gaia_entries, view.other_entries
        ));
        report.push_str(&format!(
            "flags: rv={} named={}\n",
            view.rv_entries, view.named_entries
        ));
        let (min_epoch, max_epoch) = view.epoch_bounds();
        report.push_str(&format!(
            "epoch_jd_tdb: {} .. {}\n",
            min_epoch.jd_tdb(),
            max_epoch.jd_tdb()
        ));
        report.push_str(&format!(
            "astrometry: off={} len={}\n",
            view.astrometry_off, view.astrometry_len
        ));
        report.push_str(&format!(
            "name pool: off={} len={}\n",
            view.name_pool_off, view.name_pool_len
        ));
    } else if bytes.starts_with(b"OCTAUX1\0") {
        let verified =
            check::verify_raw_aux_bank(&bytes).map_err(|e| format!("{}: {e}", input.display()))?;
        let view = &verified.payload;
        report.push_str("kind: raw OCTAUX1 star bank\n");
        report.push_str("payload: OCTSTR1\n");
        report.push_str("status: OK\n");
        report.push_str(&format!("bank bytes: {}\n", bytes.len()));
        report.push_str(&format!("row_count: {}\n", verified.row_count));
        report.push_str(&format!("entries: {}\n", view.entry_count));
        report.push_str(&format!(
            "source_id range: {} .. {}\n",
            view.source_id_min, view.source_id_max
        ));
        report.push_str(&format!(
            "catalog counts: hipparcos={} gaia={} other={}\n",
            view.hipparcos_entries, view.gaia_entries, view.other_entries
        ));
        report.push_str(&format!(
            "flags: rv={} named={}\n",
            view.rv_entries, view.named_entries
        ));
        let (min_epoch, max_epoch) = view.epoch_bounds();
        report.push_str(&format!(
            "epoch_jd_tdb: {} .. {}\n",
            min_epoch.jd_tdb(),
            max_epoch.jd_tdb()
        ));
        report.push_str(&format!("payload bytes: {}\n", view.payload.len()));
    } else {
        return Err(format!(
            "{}: unrecognized file magic (expected OCTANT v6 container, OCTSTR1 payload or OCTAUX1 star bank)",
            input.display()
        ));
    }
    Ok(report)
}
