//! VSOP87 schema-6 revision-2 converter (`cargo xtask vsop87`).
//!
//! Commands:
//!
//! ```text
//! cargo xtask vsop87 convert6 [--raw <dir>] [--out <dir>]
//! cargo xtask vsop87 check6   [--raw <dir>] [--out <dir>]
//! ```
//!
//! The v1 converter (`cargo xtask convert`) is frozen. These commands emit a
//! parallel set of five containers in the unified schema-6 revision-2 linear
//! per-term layout: `S = 0`, `C = A`, `phi0 = B`, `phi1 = C`,
//! `time_unit = millennium`, `bank_mode = 2` and no shared argument table.
//!
//! Generated containers must stay outside the repository; the default output
//! directory is `/tmp/opencode/vsop87-schema6`.

pub mod check6;
pub mod convert6;
pub mod manifest_out;

use std::path::{Path, PathBuf};

/// Default output directory for the schema-6 experiment.
pub const DEFAULT_OUT_DIR: &str = "/tmp/opencode/vsop87-schema6";

/// Paths used by the `vsop87` commands.
#[derive(Clone, Debug)]
pub struct Config {
    /// Raw VSOP87 directory (default `data/vsop87`).
    pub raw_dir: PathBuf,
    /// Output directory (default [`DEFAULT_OUT_DIR`]).
    pub out_dir: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            raw_dir: PathBuf::from("data").join("vsop87"),
            out_dir: PathBuf::from(DEFAULT_OUT_DIR),
        }
    }
}

const USAGE: &str = "\
usage: cargo xtask vsop87 <command> [options]

commands:
  convert6                build five schema-6 rev2 containers + manifest + SHA256SUMS
  check6                  verify raw hashes, rebuild, compare byte-for-byte and check terms

options:
  --raw <dir>             raw VSOP87 directory (default: data/vsop87)
  --out <dir>             output directory (default: /tmp/opencode/vsop87-schema6)
  -h, --help              print this help

The containers use term_schema 6, bank_mode 2 (linear per-term phases) and
time_unit 1 (Julian millennium). The v1 converter and its files are unchanged.
Generated data must not be committed; `convert6` refuses an output directory
inside a git repository.
";

/// Runs the `vsop87` command group. `arguments` excludes the `vsop87` token.
pub fn run_cli(arguments: &[String]) -> Result<String, String> {
    if arguments.is_empty() {
        return Ok(USAGE.to_string());
    }
    let mut command: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut config = Config::default();

    let mut index = 0;
    while index < arguments.len() {
        let argument = &arguments[index];
        match argument.as_str() {
            "-h" | "--help" => return Ok(USAGE.to_string()),
            "--raw" => {
                index += 1;
                config.raw_dir = PathBuf::from(require_value(arguments, index, "--raw")?);
            }
            "--out" => {
                index += 1;
                config.out_dir = PathBuf::from(require_value(arguments, index, "--out")?);
            }
            option if option.starts_with("--") => {
                return Err(format!("unknown option '{option}'\n\n{USAGE}"));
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

    let command = command.ok_or_else(|| format!("missing command\n\n{USAGE}"))?;
    if !positional.is_empty() {
        return Err(format!("unexpected argument '{}'", positional[0]));
    }
    match command.as_str() {
        "convert6" => {
            guard_outside_repository(&config.out_dir)?;
            convert6::run(&config)
        }
        "check6" => check6::run(&config),
        other => Err(format!("unknown command '{other}'\n\n{USAGE}")),
    }
}

fn require_value<'a>(
    arguments: &'a [String],
    index: usize,
    option: &str,
) -> Result<&'a str, String> {
    arguments
        .get(index)
        .map(String::as_str)
        .ok_or_else(|| format!("{option} requires a value"))
}

/// Rejects an output directory inside a git repository.
fn guard_outside_repository(out_dir: &Path) -> Result<(), String> {
    let current = std::env::current_dir().map_err(|error| format!("cwd: {error}"))?;
    let mut probe = Some(out_dir.to_path_buf());
    if !out_dir.is_absolute() {
        probe = Some(current.join(out_dir));
    }
    let mut probe = probe.as_deref();
    while let Some(path) = probe {
        if path.join(".git").exists() {
            return Err(format!(
                "refusing to write schema-6 data inside a repository ({});\n\
                 use --out /tmp/opencode/vsop87-schema6 — the experiment must not \
                 be committed",
                out_dir.display()
            ));
        }
        probe = path.parent();
    }
    Ok(())
}
