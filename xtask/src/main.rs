//! Build automation for the Octant data layer.
//!
//! Commands:
//!
//! - `convert` — raw VSOP87 → v6 `.octant` + `manifest.toml` + `SHA256SUMS`;
//! - `check`   — verify raw hashes and byte-for-byte reproducibility;
//! - `dump`    — inspect a generated container;
//! - `elp82b`  — ELP2000-82B converter;
//! - `elpmpp02` — ELP/MPP02 converter (fetch-only);
//! - `planetary` — VSOP2013/2010 and TOP2013/2010 converters;
//! - `spk`       — streaming NAIF DAF/SPK → v6 `.octant` (`jpl` is an alias);
//! - `catalog`   — fetch-only small-body catalog (`OCTCAT1`) build/verify/inspect;
//! - `erfa`      — ERFA v2.0.1 vendored-data check and Rust table generator.
//!
//! The tool is deliberately independent from the library crates so it can run
//! before they exist.

#![deny(unsafe_code)]

mod catalog;
mod config;
mod container4;
mod dump;
mod elp82b;
mod elpmpp02;
mod erfa;
mod inputs;
mod parse;
mod pck;
mod planetary;
mod sha256;
mod spec;
mod spk;
mod stars;
mod sums;
mod validate;
mod vsop87;

use std::path::PathBuf;

use config::Config;

const USAGE: &str = "\
usage: cargo xtask <command> [options]

commands:
  convert                 convert raw VSOP87 data into v6 containers
  check                   verify raw hashes and byte-for-byte reproducibility
  dump <file.octant>      print the header and section table
  elp82b <command>        ELP2000-82B converter (convert, check, convert6, check6, dump)
  elpmpp02 <command>      ELP/MPP02 converter (fetch-only; convert, check)
  planetary <command>     VSOP/TOP converter (convert, check, dump)
  vsop87 <command>        VSOP87 octant v6 converter (convert6, check6)
  spk <command>           streaming DAF/SPK → v6 converter (convert, inspect, dump)
  jpl <command>           alias of spk (convert)
  catalog <command>       small-body catalog OCTCAT1 (build, verify, inspect)
  pck <command>           lunar PCK converter (inspect, convert, check)
  stars <command>         star catalog OCTSTR1 converter (inspect, convert, check)
  erfa <command>          ERFA v2.0.1 table generator (gen, check)

options:
  --root <dir>            repository root (default: .)
  --raw <dir>             raw data directory (default: <root>/data/vsop87)
  --out <dir>             generated container directory (default: <root>/data/vsop87/octant)
  --terms <index>         dump the terms of one section (dump only)
  -h, --help              print this help
";

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.is_empty() {
        print!("{USAGE}");
        return Ok(());
    }

    if arguments.first().map(String::as_str) == Some("elp82b") {
        let report = elp82b::run_cli(&arguments[1..])?;
        print!("{report}");
        return Ok(());
    }

    if arguments.first().map(String::as_str) == Some("elpmpp02") {
        let report = elpmpp02::run_cli(&arguments[1..])?;
        print!("{report}");
        return Ok(());
    }

    if arguments.first().map(String::as_str) == Some("planetary") {
        let report = planetary::run_cli(&arguments[1..])?;
        print!("{report}");
        return Ok(());
    }

    if arguments.first().map(String::as_str) == Some("vsop87") {
        let report = vsop87::run_cli(&arguments[1..])?;
        print!("{report}");
        return Ok(());
    }

    if matches!(
        arguments.first().map(String::as_str),
        Some("spk") | Some("jpl")
    ) {
        let report = spk::run_cli(&arguments[1..])?;
        print!("{report}");
        return Ok(());
    }

    if arguments.first().map(String::as_str) == Some("catalog") {
        let report = catalog::run_cli(&arguments[1..])?;
        print!("{report}");
        return Ok(());
    }

    if arguments.first().map(String::as_str) == Some("pck") {
        let report = pck::run_cli(&arguments[1..])?;
        print!("{report}");
        return Ok(());
    }

    if arguments.first().map(String::as_str) == Some("stars") {
        let report = stars::run_cli(&arguments[1..])?;
        print!("{report}");
        return Ok(());
    }

    if arguments.first().map(String::as_str) == Some("erfa") {
        let report = erfa::run_cli(&arguments[1..])?;
        print!("{report}");
        return Ok(());
    }

    let mut config = Config::default();
    let mut command: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut terms_section: Option<usize> = None;

    let mut index = 0;
    while index < arguments.len() {
        let argument = &arguments[index];
        match argument.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(());
            }
            "--terms" => {
                index += 1;
                let value = arguments
                    .get(index)
                    .ok_or_else(|| "--terms requires a section index".to_string())?;
                terms_section = Some(
                    value
                        .parse::<usize>()
                        .map_err(|_| format!("'{value}' is not a section index"))?,
                );
            }
            option if option.starts_with("--") => {
                index += 1;
                let value = arguments
                    .get(index)
                    .ok_or_else(|| format!("{option} requires a value"))?;
                if !config.set_option(option, value)? {
                    return Err(format!("unknown option '{option}'\n\n{USAGE}"));
                }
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
    match command.as_str() {
        "convert" => {
            ensure_no_positional(&positional)?;
            let vsop = vsop87::Config {
                raw_dir: config.raw_dir.clone(),
                out_dir: config.out_dir.clone(),
            };
            print!("{}", vsop87::convert6::run(&vsop)?);
        }
        "check" => {
            ensure_no_positional(&positional)?;
            let vsop = vsop87::Config {
                raw_dir: config.raw_dir.clone(),
                out_dir: config.out_dir.clone(),
            };
            print!("{}", vsop87::check6::run(&vsop)?);
        }
        "dump" => {
            let file = match positional.as_slice() {
                [file] => PathBuf::from(file),
                [] => return Err("dump requires a container path".to_string()),
                _ => return Err("dump accepts exactly one container path".to_string()),
            };
            print!("{}", dump::run(&file, terms_section)?);
        }
        other => return Err(format!("unknown command '{other}'\n\n{USAGE}")),
    }
    Ok(())
}

fn ensure_no_positional(positional: &[String]) -> Result<(), String> {
    if positional.is_empty() {
        Ok(())
    } else {
        Err(format!("unexpected argument '{}'", positional[0]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_mentions_v6_commands() {
        assert!(USAGE.contains("v6"));
        assert!(USAGE.contains("planetary"));
        assert!(USAGE.contains("vsop87"));
        assert!(USAGE.contains("elp82b"));
        assert!(USAGE.contains("elpmpp02"));
        assert!(USAGE.contains("jpl"));
        assert!(USAGE.contains("catalog"));
        assert!(USAGE.contains("pck"));
        assert!(USAGE.contains("stars"));
        assert!(USAGE.contains("erfa"));
    }
}
