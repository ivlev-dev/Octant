//! `cargo xtask erfa` — vendor check and Rust table generator for ERFA v2.0.1.
//!
//! Commands:
//!
//! ```text
//! cargo xtask erfa gen
//! cargo xtask erfa check
//! ```
//!
//! `gen` verifies `data/erfa/SHA256SUMS`, parses the vendored C tables and
//! atomically writes `crates/octant-time/src/tables.rs`,
//! `crates/octant-frames/src/tables.rs` and
//! `crates/octant-frames/src/tables_2000a.rs`. `check` performs the same build
//! in memory and compares the result byte-for-byte with the committed files.

pub mod parse;
pub mod tables;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::erfa::tables::SourceHashes;
use crate::{sha256, sums};

/// Files listed in `data/erfa/SHA256SUMS`.
const SOURCE_FILES: [&str; 6] = [
    "LICENSE", "dat.c", "dtdb.c", "nut00a.c", "nut00b.c", "s06.c",
];

const USAGE: &str = "\
usage: cargo xtask erfa <command> [options]

commands:
  gen                     verify data/erfa hashes and generate Rust tables
  check                   verify data/erfa hashes and compare tables byte-for-byte

options:
  --root <dir>            repository root (default: .)
  -h, --help              print this help
";

/// Paths used by the `erfa` commands.
#[derive(Clone, Debug)]
pub struct Config {
    /// Repository root.
    pub root: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            root: PathBuf::from("."),
        }
    }
}

/// Runs the `erfa` command group. `arguments` excludes the `erfa` token.
pub fn run_cli(arguments: &[String]) -> Result<String, String> {
    if arguments.is_empty() {
        return Err(format!("missing erfa command\n\n{USAGE}"));
    }
    let mut command: Option<String> = None;
    let mut positional = Vec::new();
    let mut config = Config::default();
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-h" | "--help" => return Ok(USAGE.to_string()),
            "--root" => {
                index += 1;
                let value = arguments
                    .get(index)
                    .ok_or_else(|| "--root requires a directory".to_string())?;
                config.root = PathBuf::from(value);
            }
            option if option.starts_with("--") => {
                return Err(format!("unknown erfa option '{option}'\n\n{USAGE}"));
            }
            value => {
                if command.is_none() {
                    command = Some(value.to_string());
                } else {
                    positional.push(value.to_string());
                }
            }
        }
        index += 1;
    }
    let command = command.ok_or_else(|| format!("missing erfa command\n\n{USAGE}"))?;
    if !positional.is_empty() {
        return Err(format!("unexpected argument '{}'", positional[0]));
    }
    match command.as_str() {
        "gen" => run_gen(&config),
        "check" => run_check(&config),
        other => Err(format!("unknown erfa command '{other}'\n\n{USAGE}")),
    }
}

struct Sources {
    bytes: BTreeMap<String, Vec<u8>>,
    hashes: SourceHashes,
}

fn load_sources(root: &Path) -> Result<Sources, String> {
    let data_dir = root.join("data").join("erfa");
    let sums_path = data_dir.join("SHA256SUMS");
    let text = fs::read_to_string(&sums_path)
        .map_err(|error| format!("{}: {error}", sums_path.display()))?;
    let entries = sums::parse(&text, &sums_path)?;
    if entries.len() != SOURCE_FILES.len() {
        return Err(format!(
            "{}: expected {} checksum entries, found {}",
            sums_path.display(),
            SOURCE_FILES.len(),
            entries.len()
        ));
    }

    let mut bytes = BTreeMap::new();
    for name in SOURCE_FILES {
        let expected = entries.get(name).ok_or_else(|| {
            format!(
                "{}: missing checksum entry for '{name}'",
                sums_path.display()
            )
        })?;
        let path = data_dir.join(name);
        let data = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let actual = sha256::to_hex(&sha256::hash(&data));
        if actual != *expected {
            return Err(format!(
                "{}: SHA-256 mismatch: expected {expected}, actual {actual}",
                path.display()
            ));
        }
        bytes.insert(name.to_string(), data);
    }

    let hashes = SourceHashes {
        dat: entries
            .get("dat.c")
            .ok_or_else(|| format!("{}: missing dat.c", sums_path.display()))?
            .clone(),
        dtdb: entries
            .get("dtdb.c")
            .ok_or_else(|| format!("{}: missing dtdb.c", sums_path.display()))?
            .clone(),
        nut00a: entries
            .get("nut00a.c")
            .ok_or_else(|| format!("{}: missing nut00a.c", sums_path.display()))?
            .clone(),
        nut00b: entries
            .get("nut00b.c")
            .ok_or_else(|| format!("{}: missing nut00b.c", sums_path.display()))?
            .clone(),
        s06: entries
            .get("s06.c")
            .ok_or_else(|| format!("{}: missing s06.c", sums_path.display()))?
            .clone(),
    };
    Ok(Sources { bytes, hashes })
}

fn source_text<'a>(sources: &'a Sources, name: &str) -> Result<&'a str, String> {
    let data = sources
        .bytes
        .get(name)
        .ok_or_else(|| format!("data/erfa/{name}: not loaded"))?;
    std::str::from_utf8(data).map_err(|error| format!("data/erfa/{name}: invalid UTF-8: {error}"))
}

struct OutputFile {
    path: PathBuf,
    bytes: String,
    summary: String,
}

struct Output {
    source_count: usize,
    files: Vec<OutputFile>,
}

fn build_outputs(root: &Path) -> Result<Output, String> {
    let sources = load_sources(root)?;

    let dat = parse::parse_dat(source_text(&sources, "dat.c")?)
        .map_err(|error| format!("data/erfa/dat.c: {error}"))?;
    let dtdb = parse::parse_dtdb(source_text(&sources, "dtdb.c")?)
        .map_err(|error| format!("data/erfa/dtdb.c: {error}"))?;
    let nut00a = parse::parse_nut00a(source_text(&sources, "nut00a.c")?)
        .map_err(|error| format!("data/erfa/nut00a.c: {error}"))?;
    let nut00b = parse::parse_nut00b(source_text(&sources, "nut00b.c")?)
        .map_err(|error| format!("data/erfa/nut00b.c: {error}"))?;
    let s06 = parse::parse_s06(source_text(&sources, "s06.c")?)
        .map_err(|error| format!("data/erfa/s06.c: {error}"))?;

    let time_tables = tables::render_time_tables(&dat, &dtdb, &sources.hashes);
    let frames_tables = tables::render_frames_tables(&nut00b, &s06, &sources.hashes);
    let frames_2000a_tables = tables::render_2000a_tables(&nut00a, &sources.hashes);
    let s06_count = s06.s0.len() + s06.s1.len() + s06.s2.len() + s06.s3.len() + s06.s4.len();

    Ok(Output {
        source_count: sources.bytes.len(),
        files: vec![
            OutputFile {
                path: root
                    .join("crates")
                    .join("octant-time")
                    .join("src")
                    .join("tables.rs"),
                bytes: time_tables,
                summary: format!("{} DTDB terms, {} leap entries", dtdb.len(), dat.len()),
            },
            OutputFile {
                path: root
                    .join("crates")
                    .join("octant-frames")
                    .join("src")
                    .join("tables.rs"),
                bytes: frames_tables,
                summary: format!(
                    "{} nut00b terms, {} s06 terms, {} sp coefficients",
                    nut00b.terms.len(),
                    s06_count,
                    s06.sp.len()
                ),
            },
            OutputFile {
                path: root
                    .join("crates")
                    .join("octant-frames")
                    .join("src")
                    .join("tables_2000a.rs"),
                bytes: frames_2000a_tables,
                summary: format!(
                    "{} nut00a luni-solar terms, {} planetary terms",
                    nut00a.lunisolar.len(),
                    nut00a.planetary.len()
                ),
            },
        ],
    })
}

/// `gen` command.
pub fn run_gen(config: &Config) -> Result<String, String> {
    let output = build_outputs(&config.root)?;
    let files: Vec<(&Path, &[u8])> = output
        .files
        .iter()
        .map(|file| (file.path.as_path(), file.bytes.as_bytes()))
        .collect();
    write_atomic_batch(&files)?;
    let mut report = format!(
        "erfa gen OK\n  data/erfa: {} files, SHA-256 verified\n",
        output.source_count
    );
    for file in &output.files {
        let digest = sha256::to_hex(&sha256::hash(file.bytes.as_bytes()));
        report.push_str(&format!(
            "  {}: {} bytes, sha256 {}\n    {}\n",
            file.path.display(),
            file.bytes.len(),
            digest,
            file.summary
        ));
    }
    Ok(report)
}

/// `check` command.
pub fn run_check(config: &Config) -> Result<String, String> {
    let output = build_outputs(&config.root)?;
    for file in &output.files {
        compare_committed(&file.path, file.bytes.as_bytes())?;
    }
    let mut report = format!(
        "erfa check OK\n  data/erfa: {} files, SHA-256 verified\n",
        output.source_count
    );
    for file in &output.files {
        report.push_str(&format!(
            "  {}: {} bytes match generated output\n    {}\n",
            file.path.display(),
            file.bytes.len(),
            file.summary
        ));
    }
    Ok(report)
}

fn first_difference(expected: &[u8], actual: &[u8]) -> usize {
    let common = expected.len().min(actual.len());
    for offset in 0..common {
        if expected[offset] != actual[offset] {
            return offset;
        }
    }
    common
}

fn compare_committed(path: &Path, expected: &[u8]) -> Result<(), String> {
    let actual = fs::read(path).map_err(|error| {
        format!(
            "{}: {error}\nrun `cargo xtask erfa gen` to regenerate the tables",
            path.display()
        )
    })?;
    if actual != expected {
        let offset = first_difference(expected, &actual);
        let expected_byte = expected
            .get(offset)
            .map_or_else(|| "EOF".to_string(), |byte| format!("0x{byte:02x}"));
        let actual_byte = actual
            .get(offset)
            .map_or_else(|| "EOF".to_string(), |byte| format!("0x{byte:02x}"));
        return Err(format!(
            "{}: generated table differs at byte {offset}: expected {expected_byte}, found {actual_byte} \
             (expected {} bytes, found {} bytes)\nrun `cargo xtask erfa gen` to regenerate the tables",
            path.display(),
            expected.len(),
            actual.len()
        ));
    }
    Ok(())
}

fn temporary_path(path: &Path) -> PathBuf {
    path.with_extension(format!("tmp{}", std::process::id()))
}

fn remove_temporaries(temporaries: &[PathBuf]) {
    for temporary in temporaries {
        let _ = fs::remove_file(temporary);
    }
}

/// Stages all outputs as temporary files, syncs them, then renames them into
/// place. If creating, writing, syncing or renaming fails, every temporary
/// file is removed.
fn write_atomic_batch(files: &[(&Path, &[u8])]) -> Result<(), String> {
    let mut staged: Vec<(&Path, PathBuf)> = Vec::with_capacity(files.len());
    let mut temporaries: Vec<PathBuf> = Vec::with_capacity(files.len());
    for &(path, bytes) in files {
        if let Some(parent) = path.parent() {
            if let Err(error) = fs::create_dir_all(parent) {
                remove_temporaries(&temporaries);
                return Err(format!("{}: {error}", parent.display()));
            }
        }
        let temporary = temporary_path(path);
        let write_result = (|| -> std::io::Result<()> {
            let mut file = fs::File::create(&temporary)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            Ok(())
        })();
        if let Err(error) = write_result {
            let _ = fs::remove_file(&temporary);
            remove_temporaries(&temporaries);
            return Err(format!("{}: {error}", temporary.display()));
        }
        temporaries.push(temporary.clone());
        staged.push((path, temporary));
    }
    for (path, temporary) in &staged {
        if let Err(error) = fs::rename(temporary, path) {
            remove_temporaries(&temporaries);
            return Err(format!("{}: {error}", path.display()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("xtask has repository root as parent")
            .to_path_buf()
    }

    #[test]
    fn generated_tables_are_committed_current() {
        let output = build_outputs(&repo_root()).unwrap();
        assert_eq!(output.source_count, SOURCE_FILES.len());
        assert_eq!(output.files.len(), 3);
        for file in &output.files {
            let committed = fs::read(&file.path)
                .unwrap_or_else(|error| panic!("{}: {error}", file.path.display()));
            assert_eq!(
                committed,
                file.bytes.as_bytes(),
                "{} is stale; run `cargo xtask erfa gen`",
                file.path.display()
            );
        }
    }

    #[test]
    fn first_difference_finds_byte_and_length_changes() {
        assert_eq!(first_difference(b"abc", b"abd"), 2);
        assert_eq!(first_difference(b"abc", b"ab"), 2);
        assert_eq!(first_difference(b"ab", b"abc"), 2);
        assert_eq!(first_difference(b"abc", b"abc"), 3);
    }

    #[test]
    fn cli_help_mentions_commands() {
        let usage = run_cli(&["--help".to_string()]).unwrap();
        assert!(usage.contains("gen"));
        assert!(usage.contains("check"));
    }

    #[test]
    fn batch_write_cleans_temporaries_on_failure() {
        let base =
            std::env::temp_dir().join(format!("octant-erfa-write-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let first = base.join("first.rs");
        let blocker = base.join("not-a-directory");
        fs::write(&blocker, b"x").unwrap();
        let second = blocker.join("second.rs");
        let result = write_atomic_batch(&[(&first, b"one"), (&second, b"two")]);
        assert!(result.is_err());
        assert!(!first.exists());
        assert!(!temporary_path(&first).exists());
        assert!(!temporary_path(&second).exists());

        // Rename failure also removes staged temporaries.
        let file_target = base.join("target.rs");
        let dir_target = base.join("target-dir.rs");
        fs::create_dir_all(&dir_target).unwrap();
        let result = write_atomic_batch(&[(&file_target, b"one"), (&dir_target, b"two")]);
        assert!(result.is_err());
        assert!(!temporary_path(&dir_target).exists());
        let _ = fs::remove_dir_all(&base);
    }
}
