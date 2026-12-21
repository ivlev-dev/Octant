//! ELP/MPP02 converter (`fetch-only`).
//!
//! Commands:
//!
//! ```text
//! cargo xtask elpmpp02 convert --raw <dir> --out <dir|file.octant> [--variant llr|de405|all]
//! cargo xtask elpmpp02 check   --raw <dir> --out <dir> [--variant llr|de405|all]
//! ```
//!
//! The raw files are official IMCCE/SYRTE data with no explicit open licence;
//! they are fetched into a cache by `scripts/fetch-elpmpp02.sh` and must not
//! be committed or redistributed. `convert` refuses to write inside a git
//! repository.

pub mod check;
pub mod convert;
pub mod inputs;
pub mod manifest;
pub mod model;
pub mod parse;
pub mod reference;

use std::path::{Path, PathBuf};

use crate::elpmpp02::model::Variant;

const USAGE: &str = "\
usage: cargo xtask elpmpp02 <command> --raw <dir> --out <dir|file.octant> [options]

commands:
  convert                 build elpmpp02-<variant>.octant + manifest.toml + SHA256SUMS (v5)
  check                   verify raw hashes, byte-for-byte rebuild, layout and Table 8 controls

options:
  --raw <dir>             raw ELP/MPP02 directory (required; not in the repository)
  --out <path>            output directory (convert/check) or .octant file (convert, single variant)
  --variant <name>        llr, de405 or all (convert default: llr; check default: variants present)
  -h, --help              print this help

The series are official IMCCE/SYRTE data (fetch-only). Populate the raw
directory with `scripts/fetch-elpmpp02.sh --dest <dir>`; do not commit the
data or the converted containers. Layout: octant v5, term_schema 8, OCTBANK4
multi-argument banks (arg_set 2 ELP/MPP02, param_set 2 LLR / 3 DE405), units
arcsec+km, frame geocentric ecliptic J2000, time TDB in Julian centuries.
";

/// Runs the `elpmpp02` command group. `arguments` excludes the `elpmpp02` token.
pub fn run_cli(arguments: &[String]) -> Result<String, String> {
    if arguments.is_empty() {
        return Ok(USAGE.to_string());
    }
    let mut command: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut raw: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut variant_name: Option<String> = None;

    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-h" | "--help" => return Ok(USAGE.to_string()),
            "--raw" => {
                index += 1;
                raw = Some(PathBuf::from(
                    arguments
                        .get(index)
                        .ok_or_else(|| "--raw requires a directory".to_string())?,
                ));
            }
            "--out" => {
                index += 1;
                out = Some(PathBuf::from(
                    arguments
                        .get(index)
                        .ok_or_else(|| "--out requires a path".to_string())?,
                ));
            }
            "--variant" => {
                index += 1;
                variant_name = Some(
                    arguments
                        .get(index)
                        .ok_or_else(|| "--variant requires a name".to_string())?
                        .to_string(),
                );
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
    let raw = raw.ok_or_else(|| format!("--raw is required\n\n{USAGE}"))?;
    let out = out.ok_or_else(|| format!("--out is required\n\n{USAGE}"))?;

    match command.as_str() {
        "convert" => {
            let variants = select_variants_convert(variant_name.as_deref())?;
            guard_outside_repository(&out)?;
            convert::run(&convert::Config {
                raw_dir: raw,
                out,
                variants,
            })
        }
        "check" => {
            let variants = match variant_name.as_deref() {
                None => {
                    if out
                        .extension()
                        .is_some_and(|extension| extension == "octant")
                    {
                        vec![Variant::Llr]
                    } else {
                        check::detect_variants(&out)?
                    }
                }
                Some(name) => select_variants(name)?,
            };
            let config = convert::Config {
                raw_dir: raw,
                out,
                variants,
            };
            check::run(&config)
        }
        other => Err(format!("unknown command '{other}'\n\n{USAGE}")),
    }
}

fn select_variants(name: &str) -> Result<Vec<Variant>, String> {
    match name {
        "all" => Ok(Variant::ALL.to_vec()),
        "llr" => Ok(vec![Variant::Llr]),
        "de405" => Ok(vec![Variant::De405]),
        other => Err(format!(
            "unknown variant '{other}'; expected llr, de405 or all"
        )),
    }
}

fn select_variants_convert(name: Option<&str>) -> Result<Vec<Variant>, String> {
    match name {
        None => Ok(vec![Variant::Llr]),
        Some(name) => select_variants(name),
    }
}

/// Rejects output paths inside a git repository (fetch-only data).
fn guard_outside_repository(path: &Path) -> Result<(), String> {
    let current = std::env::current_dir().map_err(|error| format!("cwd: {error}"))?;
    let absolute = absolute(path, &current);
    let mut probe = Some(absolute.as_path());
    while let Some(candidate) = probe {
        if candidate.join(".git").exists() {
            return Err(format!(
                "refusing to write ELP/MPP02 data inside a repository ({});\n\
                 the series are IMCCE/SYRTE fetch-only data and must not be committed",
                absolute.display()
            ));
        }
        probe = candidate.parent();
    }
    Ok(())
}

fn absolute(path: &Path, current: &Path) -> PathBuf {
    if path.is_absolute() {
        normalise(path)
    } else {
        normalise(&current.join(path))
    }
}

fn normalise(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_and_usage() {
        assert_eq!(
            select_variants_convert(None).expect("default"),
            vec![Variant::Llr]
        );
        assert_eq!(
            select_variants("all").expect("all"),
            vec![Variant::Llr, Variant::De405]
        );
        assert!(select_variants("bogus").is_err());
        let help = run_cli(&["--help".to_string()]).expect("help");
        assert!(help.contains("convert") && help.contains("check"));
    }

    #[test]
    fn repository_guard_rejects_repo_output() {
        let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(guard_outside_repository(crate_dir).is_err());
        assert!(guard_outside_repository(Path::new("/tmp/elpmpp02-out")).is_ok());
    }

    #[test]
    fn missing_arguments_are_reported() {
        let error = run_cli(&["convert".to_string()]).expect_err("raw/out required");
        assert!(error.contains("--raw"), "{error}");
    }
}
