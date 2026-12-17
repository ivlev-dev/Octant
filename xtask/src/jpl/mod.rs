//! `cargo xtask jpl` — convert NAIF DAF/SPK JPL DE kernels into schema-7
//! `.octant` containers.
//!
//! Only SPK data types 2 (position Chebyshev; derivative velocity) and 3
//! (position and stored velocity Chebyshev) in frame 1 (J2000/ICRF) are
//! supported. One or more SPK files may be converted into one container; the
//! parts of DE441, for example, are merged per `(target, center)` with later
//! inputs taking precedence on overlapping records.

pub mod convert;
pub mod spk;

#[cfg(test)]
mod tests;

use std::path::PathBuf;

const USAGE: &str = "\
usage: cargo xtask jpl convert --raw <file-or-dir> [<file-or-dir> ...] --out <file.octant>
       cargo xtask jpl --help

commands:
  convert     convert DAF/SPK type-2/type-3 JPL DE kernels into one schema-7
              .octant container (one or more inputs are merged per target/center)

options:
  --raw <path>...   SPK file(s) or directory containing *.bsp files; may be
                    repeated. Inputs are processed in order and later inputs
                    supersede overlapping records from earlier inputs.
  --out <path>      output .octant container path
  -h, --help        print this help
";

/// Runs the `jpl` subcommand with the arguments following `jpl`.
///
/// # Errors
///
/// Returns a human-readable message for invalid arguments or conversion
/// failures.
pub fn run_cli(arguments: &[String]) -> Result<String, String> {
    let Some(command) = arguments.first().map(String::as_str) else {
        return Err(format!("missing jpl command\n\n{USAGE}"));
    };
    match command {
        "-h" | "--help" => Ok(USAGE.to_string()),
        "convert" => run_convert(&arguments[1..]),
        other => Err(format!("unknown jpl command '{other}'\n\n{USAGE}")),
    }
}

fn collect_raw(value: &str) -> Result<Vec<PathBuf>, String> {
    let path = PathBuf::from(value);
    let metadata = std::fs::metadata(&path)
        .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?;
    if !metadata.is_dir() {
        return Ok(vec![path]);
    }
    let mut files = Vec::new();
    let entries = std::fs::read_dir(&path)
        .map_err(|error| format!("cannot read directory {}: {error}", path.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("cannot read directory entry: {error}"))?;
        let entry_path = entry.path();
        if entry_path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("bsp"))
            && entry_path.is_file()
        {
            files.push(entry_path);
        }
    }
    files.sort();
    if files.is_empty() {
        return Err(format!("no *.bsp files found in {}", path.display()));
    }
    Ok(files)
}

fn run_convert(arguments: &[String]) -> Result<String, String> {
    let mut raw = Vec::new();
    let mut output: Option<PathBuf> = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-h" | "--help" => return Ok(USAGE.to_string()),
            "--out" => {
                index += 1;
                let value = arguments
                    .get(index)
                    .ok_or_else(|| "--out requires a path".to_string())?;
                output = Some(PathBuf::from(value));
            }
            "--raw" => {
                index += 1;
                let mut count = 0_usize;
                while index < arguments.len() && !arguments[index].starts_with("--") {
                    raw.extend(collect_raw(&arguments[index])?);
                    count += 1;
                    index += 1;
                }
                if count == 0 {
                    return Err("--raw requires at least one SPK file or directory".to_string());
                }
                continue;
            }
            other => return Err(format!("unknown jpl convert argument '{other}'\n\n{USAGE}")),
        }
        index += 1;
    }
    let output = output.ok_or_else(|| "--out <file.octant> is required".to_string())?;
    convert::convert(&raw, &output)
}
