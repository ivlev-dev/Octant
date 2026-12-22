//! `cargo xtask catalog` — fetch-only small-body catalog build and inspection.
//!
//! Subcommands:
//!
//! * `build --mpcorb FILE --sbdb FILE --provenance FILE --out OUT` — parse
//!   MPCORB.DAT and/or SBDB JSON/CSV, merge records, and write a v6 container
//!   with one `OCTCAT1` service section (`bank_kind = 3`, `series_id = 1`).
//! * `verify --in FILE` — re-read a v6 catalog container, verify chunked
//!   SHA-256, section/header invariants, `OCTCAT1` layout, padding, element
//!   finiteness and sorted key/id indexes.
//! * `inspect --in FILE [--resolve QUERY]...` — print entry/alias counts,
//!   epoch range, checksum and sample resolutions (Chiron by default).
//!
//! Input format notes:
//!
//! * MPCORB is the fixed-width `MPCORB.DAT` export (ASCII/UTF-8, 43-line
//!   header is skipped, blank separator lines are ignored). Only numbered
//!   objects obtain a primary NAIF id from MPCORB (`20_000_000 + number`,
//!   legacy `2_000_000 + number`); unnumbered records are counted and skipped.
//! * SBDB accepts real `sbdb.api` JSON responses, arrays/wrappers of them,
//!   `sbdb_query.api` `{fields,data}` JSON, flat JSON objects, and flat CSV
//!   with a header (`spkid,pdes,des,full_name,shortname,name,orbit_class,
//!   epoch,e,a,i,om,w,ma,n,condition_code,legacy_id,aliases,alt_des`).
//!   Aliases come only from source fields.
//! * Provenance is an optional JSON manifest (from
//!   `scripts/fetch-small-body-catalog.sh`) copied into container metadata with
//!   canonical `format_version`/`term_schema`/`generator`/`source`/`license`/
//!   `fetched_at`/`upstream_sha256`/`catalog` fields. `SOURCE_DATE_EPOCH` fixes
//!   `fetched_at` (UTC RFC3339) for reproducible builds when the manifest has
//!   none; without either, `fetched_at` is omitted so output is deterministic.

pub mod json;
pub mod model;
pub mod mpcorb;
pub mod reader;
pub mod sbdb;
pub mod writer;

#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::catalog::json::Value;
use crate::catalog::model::{CatalogBuilder, Elements, Record};
use crate::catalog::reader::{CatalogView, ResolveError};

const USAGE: &str = "\
usage: cargo xtask catalog <command> [options]

commands:
  build     parse MPCORB/SBDB inputs and write a v6 .octant catalog container
  verify    verify a v6 .octant catalog container (checksums, layout, indexes)
  inspect   print catalog counts, epoch range, checksum and sample resolution

build options:
  --mpcorb FILE       fixed-width MPCORB.DAT (unnumbered objects are skipped)
  --sbdb FILE         SBDB JSON (sbdb.api/sbdb_query.api/flat) or CSV
  --provenance FILE   optional fetch manifest JSON copied into metadata
  --out FILE          output .octant path (written atomically via .part)
  At least one of --mpcorb/--sbdb is required.

verify options:
  --in FILE           catalog .octant container to verify

inspect options:
  --in FILE           catalog .octant container to inspect
  --resolve QUERY     resolve a name, designation, alias or numeric id
                      (repeatable; default prints Chiron examples)

notes:
  MPCORB uses ecliptic J2000 heliocentric elements; angles/rates are
  converted degrees -> radians, epochs are packed dates at 0h TT -> JD TT.
  SBDB elements are read from orbit.elements (or flat fields); angles are
  degrees -> radians, mean motion deg/day -> rad/day, epoch is JD TT.
  Aliases are taken from source fields (aliases/alt-des/des_alt/fullname/
  shortname/des/pdes); no aliases are invented. Catalog data is fetch-only:
  never commit MPCORB/SBDB outputs or the generated container to the repo.
";

/// Entry point for `cargo xtask catalog ...` (arguments exclude `catalog`).
pub fn run_cli(arguments: &[String]) -> Result<String, String> {
    let Some(command) = arguments.first().map(String::as_str) else {
        return Err(format!("missing catalog command\n\n{USAGE}"));
    };
    match command {
        "-h" | "--help" | "help" => Ok(USAGE.to_string()),
        "build" => run_build(&arguments[1..]),
        "verify" => run_verify(&arguments[1..]),
        "inspect" => run_inspect(&arguments[1..]),
        other => Err(format!("unknown catalog command '{other}'\n\n{USAGE}")),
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

fn run_build(arguments: &[String]) -> Result<String, String> {
    let mut mpcorb: Option<PathBuf> = None;
    let mut sbdb: Option<PathBuf> = None;
    let mut provenance_path: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-h" | "--help" => return Ok(USAGE.to_string()),
            "--mpcorb" => {
                let value = take_value(arguments, &mut index, "--mpcorb")?;
                if mpcorb.replace(PathBuf::from(value)).is_some() {
                    return Err("--mpcorb may be given only once".to_string());
                }
            }
            "--sbdb" => {
                let value = take_value(arguments, &mut index, "--sbdb")?;
                if sbdb.replace(PathBuf::from(value)).is_some() {
                    return Err("--sbdb may be given only once".to_string());
                }
            }
            "--provenance" => {
                let value = take_value(arguments, &mut index, "--provenance")?;
                if provenance_path.replace(PathBuf::from(value)).is_some() {
                    return Err("--provenance may be given only once".to_string());
                }
            }
            "--out" => {
                let value = take_value(arguments, &mut index, "--out")?;
                if out.replace(PathBuf::from(value)).is_some() {
                    return Err("--out may be given only once".to_string());
                }
            }
            other => return Err(format!("unknown build option '{other}'\n\n{USAGE}")),
        }
        index += 1;
    }
    let out = out.ok_or_else(|| "--out FILE is required".to_string())?;
    if mpcorb.is_none() && sbdb.is_none() {
        return Err("at least one of --mpcorb/--sbdb is required".to_string());
    }
    let provenance = match &provenance_path {
        Some(path) => Some(load_provenance(path)?),
        None => None,
    };
    let source_date_epoch = match std::env::var("SOURCE_DATE_EPOCH") {
        Ok(raw) => Some(
            raw.trim()
                .parse::<i64>()
                .map_err(|_| "SOURCE_DATE_EPOCH must be an integer Unix timestamp".to_string())?,
        ),
        Err(std::env::VarError::NotPresent) => None,
        Err(_) => return Err("SOURCE_DATE_EPOCH is not valid UTF-8".to_string()),
    };
    let mut builder = CatalogBuilder::new();
    if let Some(path) = &mpcorb {
        mpcorb::parse_file(path, &mut builder)?;
    }
    if let Some(path) = &sbdb {
        sbdb::parse_file(path, &mut builder)?;
    }
    let stats = (
        builder.mpcorb_records,
        builder.mpcorb_unnumbered_skipped,
        builder.sbdb_records,
        builder.sbdb_skipped_without_id,
        builder.sbdb_without_elements,
    );
    let records = builder.finish()?;
    let (key_count, id_count, has_elements, epoch_range) = summarize_records(&records);
    let metadata = crate::catalog::model::build_metadata(
        provenance.as_ref(),
        source_date_epoch,
        mpcorb.is_some(),
        sbdb.is_some(),
        records.len(),
        key_count,
        id_count,
        has_elements,
        epoch_range,
    )?;
    let output = writer::build(&records, &metadata)?;
    writer::write_atomic(&out, &output.bytes)?;
    let epoch_line = match epoch_range {
        Some((start, end)) => format!("{start:.6} .. {end:.6} JD TT"),
        None => "none".to_string(),
    };
    let mut report = String::new();
    report.push_str(&format!("catalog build: {}\n", out.display()));
    report.push_str(&format!("entries: {}\n", output.entry_count));
    report.push_str(&format!("keys: {}\n", output.key_count));
    report.push_str(&format!("ids: {}\n", output.id_count));
    report.push_str(&format!(
        "elements: {} (epoch range: {epoch_line})\n",
        if output.has_elements { "yes" } else { "no" }
    ));
    report.push_str(&format!(
        "mpcorb records: {} (unnumbered skipped: {})\n",
        stats.0, stats.1
    ));
    report.push_str(&format!(
        "sbdb records: {} (without id skipped: {}, without complete elements: {})\n",
        stats.2, stats.3, stats.4
    ));
    report.push_str(&format!("bank bytes: {}\n", output.bank_len));
    report.push_str(&format!("file bytes: {}\n", output.bytes.len()));
    report.push_str(&format!("file sha256: {}\n", output.file_hash_hex()));
    report.push_str(&format!("payload sha256: {}\n", output.payload_hash_hex()));
    report.push_str(&format!("metadata bytes: {}\n", metadata.len()));
    Ok(report)
}

fn summarize_records(records: &[Record]) -> (usize, usize, bool, Option<(f64, f64)>) {
    let mut key_count = 0_usize;
    let mut id_count = 0_usize;
    let mut has_elements = false;
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    for record in records {
        key_count += record.keys.len();
        id_count += record.ids.len();
        if let Some(elements) = &record.elements {
            has_elements = true;
            min = min.min(elements.epoch_jd_tt);
            max = max.max(elements.epoch_jd_tt);
        }
    }
    let range = (has_elements && min.is_finite() && max.is_finite()).then_some((min, max));
    (key_count, id_count, has_elements, range)
}

fn load_provenance(path: &Path) -> Result<Value, String> {
    let bytes = read_file_limited(path, 1024 * 1024)?;
    let value = json::parse(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    if !matches!(value, Value::Object(_)) {
        return Err(format!(
            "{}: provenance manifest must be a JSON object",
            path.display()
        ));
    }
    Ok(value)
}

fn read_file_limited(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let metadata = file
        .metadata()
        .map_err(|error| format!("{}: {error}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("{}: not a regular file", path.display()));
    }
    if metadata.len() > limit {
        return Err(format!(
            "{}: {} bytes exceeds limit {limit} bytes",
            path.display(),
            metadata.len()
        ));
    }
    let mut bytes = Vec::with_capacity(metadata.len().min(16 * 1024 * 1024) as usize);
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    if bytes.len() as u64 > limit {
        return Err(format!(
            "{}: input exceeds limit {limit} bytes",
            path.display()
        ));
    }
    Ok(bytes)
}

fn run_verify(arguments: &[String]) -> Result<String, String> {
    let mut input: Option<PathBuf> = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-h" | "--help" => return Ok(USAGE.to_string()),
            "--in" => {
                let value = take_value(arguments, &mut index, "--in")?;
                if input.replace(PathBuf::from(value)).is_some() {
                    return Err("--in may be given only once".to_string());
                }
            }
            other => return Err(format!("unknown verify option '{other}'\n\n{USAGE}")),
        }
        index += 1;
    }
    let input = input.ok_or_else(|| "--in FILE is required".to_string())?;
    let bytes = read_file_limited(&input, 4 * 1024 * 1024 * 1024)?;
    let view =
        reader::verify_bytes(&bytes).map_err(|error| format!("{}: {error}", input.display()))?;
    let summary = view.summary();
    let mut report = String::new();
    report.push_str(&format!("file: {}\n", input.display()));
    report.push_str("status: OK\n");
    report.push_str(&format!("entries: {}\n", summary.entry_count));
    report.push_str(&format!("keys: {}\n", summary.key_count));
    report.push_str(&format!("ids: {}\n", summary.id_count));
    report.push_str(&format!(
        "elements: {}\n",
        if summary.has_elements { "yes" } else { "no" }
    ));
    report.push_str(&format!("bank bytes: {}\n", summary.key_len));
    report.push_str(&format!("metadata bytes: {}\n", summary.metadata_len));
    report.push_str(&format!("file bytes: {}\n", summary.bytes));
    report.push_str(&format!(
        "file sha256: {}\n",
        crate::sha256::to_hex(&summary.file_sha256)
    ));
    Ok(report)
}

fn run_inspect(arguments: &[String]) -> Result<String, String> {
    let mut input: Option<PathBuf> = None;
    let mut queries: Vec<String> = Vec::new();
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-h" | "--help" => return Ok(USAGE.to_string()),
            "--in" => {
                let value = take_value(arguments, &mut index, "--in")?;
                if input.replace(PathBuf::from(value)).is_some() {
                    return Err("--in may be given only once".to_string());
                }
            }
            "--resolve" => {
                let value = take_value(arguments, &mut index, "--resolve")?;
                queries.push(value.to_string());
            }
            other => return Err(format!("unknown inspect option '{other}'\n\n{USAGE}")),
        }
        index += 1;
    }
    let input = input.ok_or_else(|| "--in FILE is required".to_string())?;
    let bytes = read_file_limited(&input, 4 * 1024 * 1024 * 1024)?;
    let view =
        reader::verify_bytes(&bytes).map_err(|error| format!("{}: {error}", input.display()))?;
    let summary = view.summary();
    let mut report = String::new();
    report.push_str(&format!("file: {}\n", input.display()));
    report.push_str(&format!("file bytes: {}\n", summary.bytes));
    report.push_str(&format!(
        "file sha256: {}\n",
        crate::sha256::to_hex(&summary.file_sha256)
    ));
    report.push_str(&format!("entries: {}\n", summary.entry_count));
    report.push_str(&format!("keys/aliases: {}\n", summary.key_count));
    report.push_str(&format!("ids: {}\n", summary.id_count));
    report.push_str(&format!(
        "elements: {}\n",
        if summary.has_elements { "yes" } else { "no" }
    ));
    match view.epoch_range() {
        Some((start, end)) => {
            report.push_str(&format!("epoch range: {start:.6} .. {end:.6} JD TT\n"))
        }
        None => report.push_str("epoch range: none\n"),
    }
    report.push_str(&format!("bank bytes: {}\n", summary.key_len));
    report.push_str(&format!("metadata bytes: {}\n", summary.metadata_len));
    if let Some(metadata) = view.metadata() {
        if let Ok(text) = std::str::from_utf8(metadata) {
            let preview: String = text.chars().take(512).collect();
            if text.chars().count() > 512 {
                report.push_str(&format!("metadata: {preview}...\n"));
            } else {
                report.push_str(&format!("metadata: {preview}\n"));
            }
        }
    }
    // Orbit class histogram.
    let mut classes = [0_usize; 6];
    for index in 0..view.entry_count() {
        if let Some(entry) = view.entry(index) {
            if let Some(slot) = classes.get_mut(entry.orbit_class as usize) {
                *slot += 1;
            }
        }
    }
    report.push_str(&format!(
        "orbit classes: unknown={} asteroid={} comet={} tno={} centaur={} other={}\n",
        classes[0], classes[1], classes[2], classes[3], classes[4], classes[5]
    ));
    // Print a bounded sample of key-index entries.
    report.push_str("keys sample:\n");
    for (key, kind, priority, body) in view.keys(16) {
        report.push_str(&format!(
            "  key='{key}' kind={kind} priority={priority} body_index={body}\n"
        ));
    }
    if queries.is_empty() {
        for default in [
            "Chiron",
            "95P/Chiron",
            "95P",
            "2060",
            "1977 UB",
            "20002060",
            "2002060",
        ] {
            queries.push(default.to_string());
        }
    }
    for query in &queries {
        match resolve_query(&view, query) {
            Ok(entry) => {
                let elements = match entry.elements {
                    Some(elements) => format_elements(&elements),
                    None => "none".to_string(),
                };
                report.push_str(&format!(
                    "resolve '{query}': body_index={} spk_id={} legacy_id={} name='{}' orbit_class={} condition_code={} elements={elements}\n",
                    entry.index,
                    entry.spk_id,
                    entry.legacy_id,
                    entry.name,
                    orbit_class_name(entry.orbit_class),
                    entry.condition_code,
                ));
            }
            Err(ResolveError::NotFound) => {
                report.push_str(&format!("resolve '{query}': not found\n"));
            }
            Err(ResolveError::Ambiguous { candidates }) => {
                report.push_str(&format!(
                    "resolve '{query}': ambiguous id ({candidates} bodies)\n"
                ));
            }
            Err(ResolveError::AmbiguousName { candidates }) => {
                report.push_str(&format!(
                    "resolve '{query}': ambiguous name ({candidates} bodies)\n"
                ));
            }
        }
    }
    Ok(report)
}

fn resolve_query<'a>(
    view: &CatalogView<'a>,
    query: &str,
) -> Result<reader::EntryView<'a>, ResolveError> {
    if let Ok(id) = query.trim().parse::<i32>() {
        if let Ok(entry) = view.resolve_id(id) {
            return Ok(entry);
        }
    }
    view.resolve_name(query)
}

fn format_elements(elements: &Elements) -> String {
    format!(
        "epoch={:.6}JD_TT a={}au e={} i={}rad node={}rad peri={}rad M={}rad n={}rad/d",
        elements.epoch_jd_tt,
        elements.semi_major_axis_au,
        elements.eccentricity,
        elements.inclination_rad,
        elements.ascending_node_rad,
        elements.arg_periapsis_rad,
        elements.mean_anomaly_rad,
        elements.mean_motion_rad_day,
    )
}

fn orbit_class_name(id: u8) -> &'static str {
    match id {
        0 => "unknown",
        1 => "asteroid",
        2 => "comet",
        3 => "tno",
        4 => "centaur",
        5 => "other",
        _ => "invalid",
    }
}
