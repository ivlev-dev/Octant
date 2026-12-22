//! `cargo xtask spk` — streaming DAF/SPK → Octant v6 converter and tools.
//!
//! `jpl` is retained as an alias of `spk`; `cargo xtask jpl convert` behaves
//! identically to `cargo xtask spk convert`.

pub mod convert;
pub mod daf;
mod mmap;
mod source_manifest;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

const USAGE: &str = "\
usage: cargo xtask spk <command> [options]

commands:
  convert                 stream one or more DAF/SPK files into a v6 .octant
  inspect <file|dir>...   print DAF summaries/names and MDA type 1/21 metadata
  dump <file.octant>      print the sections and numeric banks of a container

convert options:
  --raw <spk|dir>...      SPK file(s) or directory containing *.bsp; repeatable.
                          Inputs are processed in order; later inputs have
                          higher priority on overlapping records.
  --out <file.octant>     output container path (written atomically)
  --fixed-frame SPEC      user fixed frame: ID:identity or ID:rotx:ARCSEC
                          (roty/rotz also accepted); repeatable
  --skip-unsupported-frames
                          skip segments whose frame is dynamic/unknown instead
                          of returning UnsupportedDynamicFrame
  --source-manifest FILE  optional JSON provenance manifest (Horizons fetch
                          script); its key fields are copied into metadata
  -h, --help              print this help

Supported SPK types: 1, 2, 3, 5, 8, 9, 12, 13, 14, 15, 17, 18, 19, 20, 21.
Types 4, 6, 7, 10, 16 and unknown types are rejected with UnsupportedSpkType.
Frames: NAIF 1 (J2000 identity), 17 (ECLIPJ2000), 1900017
(ECLIPJ2000_DE405), and user --fixed-frame entries; dynamic/body-fixed frames
are rejected with UnsupportedDynamicFrame.
";

/// Runs the `spk` command group. `arguments` excludes the `spk` token.
///
/// # Errors
///
/// Returns a human-readable message for invalid arguments or conversion
/// failures.
pub fn run_cli(arguments: &[String]) -> Result<String, String> {
    let Some(command) = arguments.first().map(String::as_str) else {
        return Err(format!("missing spk command\n\n{USAGE}"));
    };
    match command {
        "-h" | "--help" => Ok(USAGE.to_string()),
        "convert" => run_convert(&arguments[1..]),
        "inspect" => run_inspect(&arguments[1..]),
        "dump" => run_dump(&arguments[1..]),
        other => Err(format!("unknown spk command '{other}'\n\n{USAGE}")),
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
    let mut fixed_frames = Vec::new();
    let mut skip_frames = false;
    let mut source_manifest: Option<PathBuf> = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-h" | "--help" => return Ok(USAGE.to_string()),
            "--skip-unsupported-frames" => skip_frames = true,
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
            "--fixed-frame" => {
                index += 1;
                let value = arguments
                    .get(index)
                    .ok_or_else(|| "--fixed-frame requires a specification".to_string())?;
                fixed_frames.push(convert::parse_fixed_frame(value)?);
            }
            "--source-manifest" => {
                index += 1;
                let value = arguments
                    .get(index)
                    .ok_or_else(|| "--source-manifest requires a path".to_string())?;
                if source_manifest.is_some() {
                    return Err("--source-manifest was given more than once".to_string());
                }
                source_manifest = Some(PathBuf::from(value));
            }
            other => return Err(format!("unknown spk convert argument '{other}'\n\n{USAGE}")),
        }
        index += 1;
    }
    let output = output.ok_or_else(|| "--out <file.octant> is required".to_string())?;
    convert::convert(
        &raw,
        &output,
        &fixed_frames,
        skip_frames,
        source_manifest.as_deref(),
    )
}

fn run_inspect(arguments: &[String]) -> Result<String, String> {
    let mut paths = Vec::new();
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-h" | "--help" => return Ok(USAGE.to_string()),
            "--raw" => {
                index += 1;
                let mut count = 0_usize;
                while index < arguments.len() && !arguments[index].starts_with("--") {
                    paths.extend(collect_raw(&arguments[index])?);
                    count += 1;
                    index += 1;
                }
                if count == 0 {
                    return Err("--raw requires at least one SPK file or directory".to_string());
                }
                continue;
            }
            option if option.starts_with("--") => {
                return Err(format!("unknown spk inspect option '{option}'\n\n{USAGE}"));
            }
            value => paths.extend(collect_raw(value)?),
        }
        index += 1;
    }
    if paths.is_empty() {
        return Err("inspect requires at least one SPK file or directory".to_string());
    }
    let mut out = String::new();
    for path in paths {
        let (_file, map) =
            mmap::map_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let info = daf::parse(&map).map_err(|error| format!("{}: {error}", path.display()))?;
        out.push_str(&format!(
            "file: {} ({} bytes, endian {})\n",
            path.display(),
            map.len(),
            match info.endian {
                daf::Endian::Little => "little",
                daf::Endian::Big => "big",
            }
        ));
        out.push_str(&format!(
            "  fward={} bward={} free={} summaries={}\n",
            info.fward,
            info.bward,
            info.free_word,
            info.summaries.len()
        ));
        out.push_str("  idx  target     center     frame    type  start_sec           end_sec             words               name\n");
        for (index, summary) in info.summaries.iter().enumerate() {
            out.push_str(&format!(
                "  {:>3}  {:>8}  {:>8}  {:>7}  {:>4}  {:>18.6}  {:>18.6}  {:>8}..{:<8}  {}\n",
                index,
                summary.target,
                summary.center,
                summary.frame,
                summary.spk_type,
                summary.start_sec,
                summary.end_sec,
                summary.start_word + 1,
                summary.end_word + 1,
                summary.name,
            ));
            let layout = match summary.spk_type {
                1 => daf::parse_type1(&map, info.endian, summary),
                21 => daf::parse_type21(&map, info.endian, summary),
                _ => continue,
            }
            .map_err(|error| {
                format!(
                    "{}: target {} center {} type {}: {error}",
                    path.display(),
                    summary.target,
                    summary.center,
                    summary.spk_type
                )
            })?;
            let start_jd = 2_451_545.0 + summary.start_sec / 86_400.0;
            let end_jd = 2_451_545.0 + summary.end_sec / 86_400.0;
            out.push_str(&format!(
                "       mda: spk_type={} maxdim={} dlsize={} n={} coverage_jd={start_jd:.6}..{end_jd:.6}\n",
                layout.spk_type, layout.maxdim, layout.dlsize, layout.records,
            ));
        }
    }
    Ok(out)
}

fn run_dump(arguments: &[String]) -> Result<String, String> {
    let mut file: Option<PathBuf> = None;
    let mut terms: Option<usize> = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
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
            option if option.starts_with("--") => {
                return Err(format!("unknown spk dump option '{option}'\n\n{USAGE}"));
            }
            value => {
                if file.is_some() {
                    return Err("dump accepts exactly one container path".to_string());
                }
                file = Some(PathBuf::from(value));
            }
        }
        index += 1;
    }
    let file = file.ok_or_else(|| "dump requires a container path".to_string())?;
    crate::dump::run(&file, terms)
}
