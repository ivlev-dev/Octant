//! ELP2000-82B → v2 `.octant` converter.
//!
//! Commands:
//!
//! ```text
//! cargo xtask elp82b convert
//! cargo xtask elp82b check
//! cargo xtask elp82b convert6 --out <dir>
//! cargo xtask elp82b check6  --out <dir>
//! cargo xtask elp82b dump [file.octant] [--terms <section>]
//! ```
//!
//! `convert`/`check` own the committed schema-3 `elp82b.octant`. The `*6`
//! commands build and verify the schema-6 revision-2 staging container outside
//! the repository (multi-argument main problem + linear per-term perturbations).

pub mod args;
pub mod calibration;
pub mod check;
pub mod check6;
pub mod container;
pub mod convert;
pub mod convert6;
pub mod dump;
pub mod inputs;
pub mod manifest6_out;
pub mod manifest_out;
pub mod parse;
#[cfg(test)]
mod reference;
pub mod spec;

use std::path::PathBuf;

/// Paths used by the ELP commands.
#[derive(Clone, Debug)]
pub struct Config {
    /// Repository root.
    pub root: PathBuf,
    /// Raw ELP directory (default `<root>/data/elp82b`).
    pub raw_dir: PathBuf,
    /// Generated container directory (default `<root>/data/elp82b/octant`).
    pub out_dir: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        let root = PathBuf::from(".");
        Self {
            raw_dir: root.join("data").join("elp82b"),
            out_dir: root.join("data").join("elp82b").join("octant"),
            root,
        }
    }
}

impl Config {
    /// Sets the repository root and re-derives the default raw/output paths.
    fn set_root(&mut self, root: PathBuf) {
        self.raw_dir = root.join("data").join("elp82b");
        self.out_dir = root.join("data").join("elp82b").join("octant");
        self.root = root;
    }
}

const USAGE: &str = "\
usage: cargo xtask elp82b <command> [options]

commands:
  convert                 build elp82b.octant + manifest.toml + SHA256SUMS (schema 3)
  check                   verify raw hashes and byte-for-byte reproducibility (schema 3)
  convert6                build the schema-6 rev2 staging container (requires --out)
  check6                  verify the schema-6 rev2 staging container (requires --out)
  dump [file.octant]      print the v2 header, sections and optional terms

options:
  --root <dir>            repository root (default: .)
  --raw <dir>             raw ELP directory (default: <root>/data/elp82b)
  --out <dir>             output directory (default: <root>/data/elp82b/octant)
  --terms <index>         dump all terms of one section (dump only)
  -h, --help              print this help
";

/// Runs the `elp82b` command group. `arguments` excludes the `elp82b` token.
pub fn run_cli(arguments: &[String]) -> Result<String, String> {
    if arguments.is_empty() {
        return Ok(USAGE.to_string());
    }

    let mut command: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut root: Option<PathBuf> = None;
    let mut raw: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut terms: Option<usize> = None;

    let mut index = 0;
    while index < arguments.len() {
        let argument = &arguments[index];
        match argument.as_str() {
            "-h" | "--help" => return Ok(USAGE.to_string()),
            "--terms" => {
                index += 1;
                let value = arguments
                    .get(index)
                    .ok_or_else(|| "--terms requires a section index".to_string())?;
                terms = Some(
                    value
                        .parse::<usize>()
                        .map_err(|_| format!("'{value}' is not a section index"))?,
                );
            }
            "--root" => {
                index += 1;
                let value = arguments
                    .get(index)
                    .ok_or_else(|| "--root requires a directory".to_string())?;
                root = Some(PathBuf::from(value));
            }
            "--raw" => {
                index += 1;
                let value = arguments
                    .get(index)
                    .ok_or_else(|| "--raw requires a directory".to_string())?;
                raw = Some(PathBuf::from(value));
            }
            "--out" => {
                index += 1;
                let value = arguments
                    .get(index)
                    .ok_or_else(|| "--out requires a directory".to_string())?;
                out = Some(PathBuf::from(value));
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
    let mut config = Config::default();
    if let Some(root) = root.clone() {
        config.set_root(root);
    }
    if let Some(raw) = raw {
        config.raw_dir = raw;
    }
    let staging = matches!(command.as_str(), "convert6" | "check6");
    if staging && out.is_none() {
        return Err(format!(
            "'{command}' is a staging command: pass --out <dir> outside the repository \
             (for example /tmp/opencode/elp82b-schema6)"
        ));
    }
    if let Some(out) = out {
        config.out_dir = out;
    }

    match command.as_str() {
        "convert" => {
            ensure_no_positional(&positional)?;
            if terms.is_some() {
                return Err("--terms is only valid for dump".to_string());
            }
            convert::run(&config)
        }
        "check" => {
            ensure_no_positional(&positional)?;
            if terms.is_some() {
                return Err("--terms is only valid for dump".to_string());
            }
            check::run(&config)
        }
        "convert6" => {
            ensure_no_positional(&positional)?;
            if terms.is_some() {
                return Err("--terms is only valid for dump".to_string());
            }
            convert6::run(&config)
        }
        "check6" => {
            ensure_no_positional(&positional)?;
            if terms.is_some() {
                return Err("--terms is only valid for dump".to_string());
            }
            check6::run(&config)
        }
        "dump" => {
            let file = match positional.as_slice() {
                [] => config.out_dir.join(convert::CONTAINER_FILE),
                [file] => PathBuf::from(file),
                _ => return Err("dump accepts at most one container path".to_string()),
            };
            dump::run(&file, terms)
        }
        other => Err(format!("unknown command '{other}'\n\n{USAGE}")),
    }
}

fn ensure_no_positional(positional: &[String]) -> Result<(), String> {
    if positional.is_empty() {
        Ok(())
    } else {
        Err(format!("unexpected argument '{}'", positional[0]))
    }
}
