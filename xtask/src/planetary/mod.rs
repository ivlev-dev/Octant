//! VSOP/TOP planetary converters (`term_schema = 6`, revision 2 by default).
//!
//! Commands:
//!
//! ```text
//! cargo xtask planetary convert --raw <dir> --out <dir> [--theory vsop2013] [--schema5]
//! cargo xtask planetary check   --raw <dir> --out <dir> [--theory vsop2013] [--quick]
//! cargo xtask planetary dump    <file.octant> [--terms <section>]
//! ```
//!
//! Four analytical theories are supported: VSOP2013, VSOP2010, TOP2013 and
//! TOP2010. Each container stores elliptic elements (`a`, `l`, `k`, `h`, `q`,
//! `p`) as linear-phase banks; `convert` writes the unified revision-2
//! `OCTBANK3` bank (`bank_version = 2`) by default. `--schema5` keeps the
//! legacy layout for rebuilding an old container; `ELLXYZ` is evaluated by the
//! library.
//!
//! **Licensing.** The raw files come from IMCCE and their use is restricted.
//! They are deliberately not vendored: provide `--raw` with a scratch directory
//! populated by `scripts/fetch-planetary-data.sh`, and keep `--out` outside the
//! repository. `convert` refuses to write inside the repository.

pub mod check;
pub mod convert;
pub mod dump;
pub mod eval;
pub mod inputs;
pub mod manifest_out;
pub mod parse;
pub mod theory;
pub mod writer;

use std::path::{Path, PathBuf};

use crate::planetary::theory::Theory;

/// Paths used by the planetary commands.
#[derive(Clone, Debug)]
pub struct Config {
    /// Raw IMCCE directory.
    pub raw_dir: PathBuf,
    /// Output directory for containers.
    pub out_dir: PathBuf,
    /// Keep the 17 multipliers as a provenance plane.
    pub with_args: bool,
    /// Term layout written by `convert`; detected from disk by `check`.
    pub layout: writer::Layout,
}

const USAGE: &str = "\
usage: cargo xtask planetary <command> --raw <dir> --out <dir> [options]

commands:
  convert                 build <theory>.octant + manifest.toml + SHA256SUMS
  check                   verify raw hashes, reproducibility, layout and .ctl
  dump <file.octant>      print the header, sections and optional terms

options:
  --raw <dir>             raw IMCCE directory (required; not in the repository)
  --out <dir>             output directory (required; must be outside the repo)
  --theory <name|all>     vsop2013, vsop2010, top2013, top2010 (default: all)
  --with-args             store the 17 multipliers as a provenance plane
                          (convert only; check and dump detect it automatically)
  --schema6               write the unified schema-6 revision 2 layout
                          (default): a 192-byte OCTBANK3 bank
                          (`bank_version = 2`, LINEAR|SHARED_TABLE) with one
                          phi0/phi1 table per body plus S, C and u32 argument
                          indices (20 B/term instead of 32 B/term)
  --schema5               legacy: write the schema-5 OCTBANK2 layout
                          (32 B/term); only for rebuilding an old container
  --quick                 check only: skip the numerical .ctl/long-range/LBR
                          comparisons (raw hashes, rebuild, layout, manifest)
  --terms <index>         dump all terms of one section (dump only)
  -h, --help              print this help

The raw files are licensed by IMCCE and must not be committed. Fetch them with
`scripts/fetch-planetary-data.sh <dir>`; the script also prints the conditions.
";

/// Runs the `planetary` command group. `arguments` excludes the `planetary` token.
pub fn run_cli(arguments: &[String]) -> Result<String, String> {
    if arguments.is_empty() {
        return Ok(USAGE.to_string());
    }
    let mut command: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut raw: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut theory_name: Option<String> = None;
    let mut terms: Option<usize> = None;
    let mut with_args = false;
    let mut quick = false;
    let mut schema5 = false;
    let mut schema6 = false;

    let mut index = 0;
    while index < arguments.len() {
        let argument = &arguments[index];
        match argument.as_str() {
            "-h" | "--help" => return Ok(USAGE.to_string()),
            "--with-args" => with_args = true,
            "--quick" => quick = true,
            "--schema5" => schema5 = true,
            "--schema6" => schema6 = true,
            "--raw" => {
                index += 1;
                raw = Some(PathBuf::from(require_value(arguments, index, "--raw")?));
            }
            "--out" => {
                index += 1;
                out = Some(PathBuf::from(require_value(arguments, index, "--out")?));
            }
            "--theory" => {
                index += 1;
                theory_name = Some(require_value(arguments, index, "--theory")?.to_string());
            }
            "--terms" => {
                index += 1;
                let value = require_value(arguments, index, "--terms")?;
                terms = Some(
                    value
                        .parse::<usize>()
                        .map_err(|_| format!("'{value}' is not a section index"))?,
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
    let theories = select_theories(theory_name.as_deref())?;

    match command.as_str() {
        "convert" | "check" => {
            if !positional.is_empty() {
                return Err(format!("unexpected argument '{}'", positional[0]));
            }
            if terms.is_some() {
                return Err("--terms is only valid for dump".to_string());
            }
            if schema5 && schema6 {
                return Err("--schema5 and --schema6 are mutually exclusive".to_string());
            }
            let config = Config {
                raw_dir: require_dir(raw.clone(), "--raw", USAGE)?,
                out_dir: require_dir(out.clone(), "--out", USAGE)?,
                with_args,
                // Revision 2 is the canonical layout; `--schema5` is a legacy
                // escape hatch for rebuilding an old container.
                layout: if schema5 {
                    writer::Layout::Schema5
                } else {
                    writer::Layout::Schema6
                },
            };
            guard_outside_repository(&config.out_dir)?;
            match command.as_str() {
                "convert" => convert::run(&config, &theories),
                _ => check::run(&config, &theories, quick),
            }
        }
        "dump" => {
            let file = match positional.as_slice() {
                [file] => PathBuf::from(file),
                [] => return Err("dump requires a container path".to_string()),
                _ => return Err("dump accepts exactly one container path".to_string()),
            };
            dump::run(&file, terms)
        }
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

fn require_dir(path: Option<PathBuf>, option: &str, usage: &str) -> Result<PathBuf, String> {
    path.ok_or_else(|| format!("{option} is required\n\n{usage}"))
}

/// Rejects output directories inside the repository: the containers are
/// derived from IMCCE data and must not be committed.
fn guard_outside_repository(out_dir: &Path) -> Result<(), String> {
    let current = std::env::current_dir().map_err(|error| format!("cwd: {error}"))?;
    let out = absolute(out_dir, &current);
    let mut probe = Some(out.as_path());
    while let Some(path) = probe {
        if path.join(".git").exists() {
            return Err(format!(
                "refusing to write planetary data inside a repository ({});\n\
                 use --out /tmp/<dir> — the containers are derived from IMCCE data\n\
                 and must not be committed",
                out.display()
            ));
        }
        probe = path.parent();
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

/// Resolves `--theory` into the list of theories to build.
fn select_theories(name: Option<&str>) -> Result<Vec<&'static Theory>, String> {
    match name {
        None | Some("all") => Ok(theory::ALL.to_vec()),
        Some(name) => theory::by_name(name)
            .map(|theory| vec![theory])
            .ok_or_else(|| {
                format!(
                    "unknown theory '{name}'; expected vsop2013, vsop2010, top2013, top2010 or all"
                )
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theory_selection() {
        assert_eq!(select_theories(None).expect("all").len(), 4);
        assert_eq!(select_theories(Some("all")).expect("all").len(), 4);
        let one = select_theories(Some("top2010")).expect("one");
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].theory_id, 8);
        assert!(select_theories(Some("vsop87")).is_err());
    }

    #[test]
    fn repository_guard() {
        // The xtask crate itself lives inside a repository, so pointing the
        // output at its own directory must be rejected.
        let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(guard_outside_repository(crate_dir).is_err());
        assert!(guard_outside_repository(Path::new("/tmp/octant-planetary-out")).is_ok());
    }

    #[test]
    fn quick_flag_is_accepted() {
        let error = run_cli(&["check".to_string(), "--quick".to_string()])
            .expect_err("raw and out are required");
        assert!(error.contains("--raw"), "{error}");
        assert!(!error.contains("unknown option"), "{error}");
    }

    #[test]
    fn terms_is_rejected_for_check() {
        let error = run_cli(&[
            "check".to_string(),
            "--raw".to_string(),
            "/tmp/x".to_string(),
            "--out".to_string(),
            "/tmp/y".to_string(),
            "--terms".to_string(),
            "0".to_string(),
        ])
        .expect_err("--terms is dump-only");
        assert!(error.contains("--terms"), "{error}");
    }

    #[test]
    fn help_text() {
        assert!(
            run_cli(&["--help".to_string()])
                .expect("help")
                .contains("convert")
        );
        assert!(run_cli(&[]).expect("usage").contains("usage"));
    }
}
