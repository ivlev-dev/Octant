//! `cargo xtask pck convert`: DAF/PCK type 2/20 → v6 `.octant` with
//! `OCTAUX1`/`OCTPCK1` payload, provenance metadata and atomic write.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use crate::catalog::json::{self, Value};
use crate::pck::error::PckConvertError;
use crate::pck::tf::{self, TfValidation};
use crate::pck::writer::{self, BankBuild, ContainerBuild};
use crate::pck::{CanonicalSegment, et_to_jd, parse_pck, sort_and_validate_segments};
use crate::sha256;

/// Maximum manifest size (1 MiB).
pub const MAX_SOURCE_MANIFEST_BYTES: usize = 1024 * 1024;
const MAX_COMMENTS_CHARS: usize = 4096;

/// Parsed provenance sidecar manifest (`--source-manifest`).
#[derive(Clone, Debug)]
pub struct SourceManifestInfo {
    /// Canonical provenance JSON object members (without braces).
    pub canonical_json: String,
    /// Declared source description.
    pub source: String,
    /// Optional source URL.
    pub source_url: Option<String>,
    /// Optional license string.
    pub license: Option<String>,
    /// Optional fetch timestamp.
    pub fetched_at: Option<String>,
    /// Optional solution name.
    pub solution: Option<String>,
    /// Optional `.tf` SHA-256 declared by the manifest.
    pub tf_sha256: Option<String>,
    /// Optional TLS mode.
    pub tls_mode: Option<String>,
    /// Optional top-level SHA-256 of the input PCK.
    pub sha256: Option<String>,
    /// Optional top-level byte size of the input PCK.
    pub bytes: Option<u64>,
    /// Optional top-level NAIF body id (`body` or `body_id`).
    pub body: Option<i32>,
    /// Optional declared upstream SHA-256 values.
    pub upstream_sha256: Option<Vec<String>>,
    /// Declared files (for hash/size verification of the inputs).
    pub files: Vec<ManifestFileEntry>,
    /// Declared per-source provenance entries.
    pub sources: Vec<ManifestSourceEntry>,
    /// Declared response provenance entries.
    pub responses: Vec<ManifestResponseEntry>,
}

/// One file entry in a manifest `files` array or nested `files` list.
#[derive(Clone, Debug)]
pub struct ManifestFileEntry {
    /// File name (basename).
    pub file: String,
    /// Optional SHA-256.
    pub sha256: Option<String>,
    /// Optional byte size.
    pub bytes: Option<u64>,
}

/// One entry in a manifest `sources` object.
#[derive(Clone, Debug)]
pub struct ManifestSourceEntry {
    /// Source key in the `sources` object.
    pub key: String,
    /// Optional PCK file name.
    pub file: Option<String>,
    /// Optional PCK SHA-256.
    pub sha256: Option<String>,
    /// Optional PCK byte size.
    pub bytes: Option<u64>,
    /// Optional NAIF body id.
    pub body_id: Option<i32>,
    /// Optional `.tf` file name.
    pub tf_file: Option<String>,
    /// Optional `.tf` SHA-256.
    pub tf_sha256: Option<String>,
    /// Optional `.tf` byte size.
    pub tf_bytes: Option<u64>,
    /// Nested files listed under the source.
    pub files: Vec<ManifestFileEntry>,
}

/// One entry in a manifest `responses` array/object.
#[derive(Clone, Debug)]
pub struct ManifestResponseEntry {
    /// Optional response file/name.
    pub file: Option<String>,
    /// Optional SHA-256.
    pub sha256: Option<String>,
    /// Optional byte size.
    pub bytes: Option<u64>,
}

/// Result of an in-memory conversion.
#[derive(Clone, Debug)]
pub struct ConvertOutcome {
    /// Built v6 container.
    pub container: ContainerBuild,
    /// Built PCK bank.
    pub bank: BankBuild,
    /// Metadata JSON written into the container.
    pub metadata: String,
    /// Validated `.tf` information when `--tf` was provided.
    pub tf: Option<TfValidation>,
}

/// Parses a source manifest using the strict JSON parser.
pub fn parse_manifest(bytes: &[u8]) -> Result<SourceManifestInfo, PckConvertError> {
    if bytes.is_empty() {
        return Err(PckConvertError::ManifestInvalid {
            reason: "source manifest is empty".to_string(),
        });
    }
    if bytes.len() > MAX_SOURCE_MANIFEST_BYTES {
        return Err(PckConvertError::ManifestInvalid {
            reason: format!(
                "source manifest is {} bytes, exceeds the 1 MiB limit",
                bytes.len()
            ),
        });
    }
    let root = json::parse(bytes).map_err(|reason| PckConvertError::ManifestInvalid { reason })?;
    if !matches!(root, Value::Object(_)) {
        return Err(PckConvertError::ManifestInvalid {
            reason: "source manifest must be a JSON object".to_string(),
        });
    }
    let schema = optional_integer(&root, "schema")?;
    if schema != Some(1) {
        return Err(PckConvertError::ManifestInvalid {
            reason: format!("unsupported source manifest schema {schema:?}; expected 1"),
        });
    }
    let source =
        optional_string(&root, "source")?.ok_or_else(|| PckConvertError::ManifestInvalid {
            reason: "source manifest is missing 'source'".to_string(),
        })?;
    if source.is_empty() {
        return Err(PckConvertError::ManifestInvalid {
            reason: "source manifest field 'source' is empty".to_string(),
        });
    }
    let source_url = match optional_string(&root, "source_url")? {
        Some(value) => Some(value),
        None => optional_string(&root, "url")?,
    };
    let license = optional_string(&root, "license")?;
    let fetched_at = optional_string(&root, "fetched_at")?;
    let solution = optional_string(&root, "solution")?;
    let tf_sha256 = optional_string(&root, "tf_sha256")?;
    let tls_mode = optional_string(&root, "tls_mode")?;
    let sha256 = optional_string(&root, "sha256")?;
    let bytes_field = optional_u64(&root, "bytes")?;
    let body_field = optional_integer(&root, "body")?;
    let body_id_field = optional_integer(&root, "body_id")?;
    let body_raw = match (body_field, body_id_field) {
        (Some(body), Some(body_id)) if body != body_id => {
            return Err(PckConvertError::ManifestInvalid {
                reason: "source manifest fields 'body' and 'body_id' disagree".to_string(),
            });
        }
        (Some(body), _) | (_, Some(body)) => Some(body),
        _ => None,
    };
    let body = match body_raw {
        Some(value) => {
            Some(
                i32::try_from(value).map_err(|_| PckConvertError::ManifestInvalid {
                    reason: "source manifest field 'body' is outside i32".to_string(),
                })?,
            )
        }
        None => None,
    };
    let mut upstream_values = Vec::new();
    let upstream_sha256 = match root.get("upstream_sha256") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => {
            upstream_values.push(text.clone());
            Some(Value::String(text.clone()).to_json())
        }
        Some(Value::Array(items)) => {
            for item in items {
                let Value::String(text) = item else {
                    return Err(PckConvertError::ManifestInvalid {
                        reason:
                            "source manifest field 'upstream_sha256' array must contain strings"
                                .to_string(),
                    });
                };
                upstream_values.push(text.clone());
            }
            Some(Value::Array(items.clone()).to_json())
        }
        Some(_) => {
            return Err(PckConvertError::ManifestInvalid {
                reason: "source manifest field 'upstream_sha256' must be a string, array or null"
                    .to_string(),
            });
        }
    };
    let frame_names = match root.get("frame_names") {
        None | Some(Value::Null) => None,
        Some(value @ (Value::String(_) | Value::Object(_) | Value::Array(_))) => {
            Some(value.to_json())
        }
        Some(_) => {
            return Err(PckConvertError::ManifestInvalid {
                reason:
                    "source manifest field 'frame_names' must be a string, object, array or null"
                        .to_string(),
            });
        }
    };
    let coverage = match root.get("coverage") {
        None | Some(Value::Null) => None,
        Some(value @ Value::Object(_)) => Some(value.to_json()),
        Some(_) => {
            return Err(PckConvertError::ManifestInvalid {
                reason: "source manifest field 'coverage' must be an object or null".to_string(),
            });
        }
    };
    let sources_json = match root.get("sources") {
        None | Some(Value::Null) => None,
        Some(value @ Value::Object(_)) => Some(value.to_json()),
        Some(_) => {
            return Err(PckConvertError::ManifestInvalid {
                reason: "source manifest field 'sources' must be an object or null".to_string(),
            });
        }
    };
    let sources = parse_manifest_sources(&root)?;
    let responses = parse_manifest_responses(&root)?;
    let files = match root.get("files") {
        None | Some(Value::Null) => Vec::new(),
        Some(value) => parse_file_entries(value, "files")?,
    };

    let mut canonical = String::new();
    let mut push = |key: &str, value: &str| {
        if !canonical.is_empty() {
            canonical.push(',');
        }
        json::write_json_string(&mut canonical, key);
        canonical.push(':');
        canonical.push_str(value);
    };
    push("source", &Value::String(source.clone()).to_json());
    if let Some(url) = &source_url {
        push("source_url", &Value::String(url.clone()).to_json());
    }
    if let Some(upstream) = &upstream_sha256 {
        push("upstream_sha256", upstream);
    }
    if let Some(bytes_field) = bytes_field {
        push("bytes", &Value::Number(bytes_field.to_string()).to_json());
    }
    if let Some(sha256) = &sha256 {
        push("sha256", &Value::String(sha256.clone()).to_json());
    }
    if let Some(tf_sha256) = &tf_sha256 {
        push("tf_sha256", &Value::String(tf_sha256.clone()).to_json());
    }
    if let Some(tls_mode) = &tls_mode {
        push("tls_mode", &Value::String(tls_mode.clone()).to_json());
    }
    if let Some(license) = &license {
        push("license", &Value::String(license.clone()).to_json());
    }
    if let Some(fetched_at) = &fetched_at {
        push("fetched_at", &Value::String(fetched_at.clone()).to_json());
    }
    if let Some(solution) = &solution {
        push("solution", &Value::String(solution.clone()).to_json());
    }
    if let Some(body) = body {
        push("body", &Value::Number(body.to_string()).to_json());
    }
    if let Some(names) = &frame_names {
        push("frame_names", names);
    }
    if let Some(coverage) = &coverage {
        push("coverage", coverage);
    }
    if let Some(sources) = &sources_json {
        push("sources", sources);
    }

    Ok(SourceManifestInfo {
        canonical_json: canonical,
        source,
        source_url,
        license,
        fetched_at,
        solution,
        tf_sha256,
        tls_mode,
        sha256,
        bytes: bytes_field,
        body,
        upstream_sha256: upstream_sha256.map(|_| upstream_values),
        files,
        sources,
        responses,
    })
}

fn parse_file_entries(
    value: &Value,
    label: &str,
) -> Result<Vec<ManifestFileEntry>, PckConvertError> {
    let Value::Array(items) = value else {
        return Err(PckConvertError::ManifestInvalid {
            reason: format!("source manifest field '{label}' must be an array"),
        });
    };
    if items.len() > 4096 {
        return Err(PckConvertError::ManifestInvalid {
            reason: format!("source manifest '{label}' exceeds 4096 entries"),
        });
    }
    let mut entries = Vec::with_capacity(items.len());
    for item in items {
        if !matches!(item, Value::Object(_)) {
            return Err(PckConvertError::ManifestInvalid {
                reason: format!("source manifest '{label}' entries must be objects"),
            });
        }
        let file = match optional_string(item, "file")? {
            Some(name) => name,
            None => {
                optional_string(item, "name")?.ok_or_else(|| PckConvertError::ManifestInvalid {
                    reason: format!("source manifest '{label}' entry is missing 'file'/'name'"),
                })?
            }
        };
        let file_sha = optional_string(item, "sha256")?;
        let file_bytes = optional_u64(item, "bytes")?;
        entries.push(ManifestFileEntry {
            file,
            sha256: file_sha,
            bytes: file_bytes,
        });
    }
    Ok(entries)
}

fn parse_manifest_sources(root: &Value) -> Result<Vec<ManifestSourceEntry>, PckConvertError> {
    let Some(value) = root.get("sources") else {
        return Ok(Vec::new());
    };
    let Value::Object(entries) = value else {
        if matches!(value, Value::Null) {
            return Ok(Vec::new());
        }
        return Err(PckConvertError::ManifestInvalid {
            reason: "source manifest field 'sources' must be an object or null".to_string(),
        });
    };
    if entries.len() > 4096 {
        return Err(PckConvertError::ManifestInvalid {
            reason: "source manifest 'sources' exceeds 4096 entries".to_string(),
        });
    }
    let mut sources = Vec::with_capacity(entries.len());
    for (key, entry) in entries {
        if !matches!(entry, Value::Object(_)) {
            return Err(PckConvertError::ManifestInvalid {
                reason: "source manifest 'sources' entries must be objects".to_string(),
            });
        }
        let file = optional_string(entry, "file")?;
        let sha256 = optional_string(entry, "sha256")?;
        let bytes = optional_u64(entry, "bytes")?;
        let body_id = match optional_integer(entry, "body_id")? {
            Some(value) => {
                Some(
                    i32::try_from(value).map_err(|_| PckConvertError::ManifestInvalid {
                        reason: "source manifest source 'body_id' is outside i32".to_string(),
                    })?,
                )
            }
            None => None,
        };
        let tf_file = optional_string(entry, "tf_file")?;
        let tf_sha256 = optional_string(entry, "tf_sha256")?;
        let tf_bytes = optional_u64(entry, "tf_bytes")?;
        let files = match entry.get("files") {
            None | Some(Value::Null) => Vec::new(),
            Some(value) => parse_file_entries(value, "sources.files")?,
        };
        sources.push(ManifestSourceEntry {
            key: key.clone(),
            file,
            sha256,
            bytes,
            body_id,
            tf_file,
            tf_sha256,
            tf_bytes,
            files,
        });
    }
    Ok(sources)
}

fn parse_manifest_responses(root: &Value) -> Result<Vec<ManifestResponseEntry>, PckConvertError> {
    let Some(value) = root.get("responses") else {
        return Ok(Vec::new());
    };
    let parse_entry = |entry: &Value| -> Result<ManifestResponseEntry, PckConvertError> {
        if !matches!(entry, Value::Object(_)) {
            return Err(PckConvertError::ManifestInvalid {
                reason: "source manifest 'responses' entries must be objects".to_string(),
            });
        }
        let file = match optional_string(entry, "file")? {
            Some(name) => Some(name),
            None => optional_string(entry, "name")?,
        };
        let sha256 = optional_string(entry, "sha256")?;
        let bytes = optional_u64(entry, "bytes")?;
        Ok(ManifestResponseEntry {
            file,
            sha256,
            bytes,
        })
    };
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => {
            if items.len() > 4096 {
                return Err(PckConvertError::ManifestInvalid {
                    reason: "source manifest 'responses' exceeds 4096 entries".to_string(),
                });
            }
            items.iter().map(parse_entry).collect()
        }
        Value::Object(_) => Ok(vec![parse_entry(value)?]),
        _ => Err(PckConvertError::ManifestInvalid {
            reason: "source manifest field 'responses' must be an array, object or null"
                .to_string(),
        }),
    }
}

fn optional_string(root: &Value, key: &str) -> Result<Option<String>, PckConvertError> {
    match root.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(PckConvertError::ManifestInvalid {
            reason: format!("source manifest field '{key}' must be a string or null"),
        }),
    }
}

fn optional_integer(root: &Value, key: &str) -> Result<Option<i64>, PckConvertError> {
    match root.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(raw)) if !raw.contains(['.', 'e', 'E']) => raw
            .parse::<i64>()
            .map(Some)
            .map_err(|_| PckConvertError::ManifestInvalid {
                reason: format!("source manifest field '{key}' is outside i64"),
            }),
        Some(_) => Err(PckConvertError::ManifestInvalid {
            reason: format!("source manifest field '{key}' must be an integer"),
        }),
    }
}

fn optional_u64(root: &Value, key: &str) -> Result<Option<u64>, PckConvertError> {
    match root.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(raw)) if !raw.contains(['.', 'e', 'E']) => raw
            .parse::<u64>()
            .map(Some)
            .map_err(|_| PckConvertError::ManifestInvalid {
                reason: format!("source manifest field '{key}' is outside u64"),
            }),
        Some(_) => Err(PckConvertError::ManifestInvalid {
            reason: format!("source manifest field '{key}' must be a non-negative integer"),
        }),
    }
}

fn check_manifest_sha(expected: &str, actual: &str, what: &str) -> Result<(), PckConvertError> {
    if !expected.eq_ignore_ascii_case(actual) {
        return Err(PckConvertError::ManifestInvalid {
            reason: format!("manifest SHA-256 for {what} does not match"),
        });
    }
    Ok(())
}

fn check_manifest_bytes(expected: u64, actual: u64, what: &str) -> Result<(), PckConvertError> {
    if expected != actual {
        return Err(PckConvertError::ManifestInvalid {
            reason: format!("manifest byte size for {what} ({expected}) does not match {actual}"),
        });
    }
    Ok(())
}

fn check_manifest_body(
    expected: i32,
    body_opt: Option<i32>,
    bodies: &[i32],
    what: &str,
) -> Result<(), PckConvertError> {
    if body_opt.is_some_and(|body| body != expected)
        || !bodies.is_empty() && bodies.iter().any(|&body| body != expected)
        || bodies.is_empty()
    {
        return Err(PckConvertError::ManifestInvalid {
            reason: format!(
                "manifest body id {expected} for {what} does not match the selected body"
            ),
        });
    }
    Ok(())
}

struct EntryCheck<'a> {
    input_name: &'a str,
    input_sha: &'a str,
    input_bytes: usize,
    tf_name: Option<&'a str>,
    tf_sha: Option<&'a str>,
    tf_bytes: Option<usize>,
}

impl EntryCheck<'_> {
    fn verify_entries(
        &self,
        entries: &[ManifestFileEntry],
        label: &str,
    ) -> Result<(bool, bool), PckConvertError> {
        let mut matched_input = false;
        let mut matched_tf = false;
        for entry in entries {
            if entry.file == self.input_name {
                matched_input = true;
                if let Some(expected) = &entry.sha256 {
                    check_manifest_sha(
                        expected,
                        self.input_sha,
                        &format!("{label} input PCK '{}'", entry.file),
                    )?;
                }
                if let Some(expected) = entry.bytes {
                    check_manifest_bytes(
                        expected,
                        self.input_bytes as u64,
                        &format!("{label} input PCK '{}'", entry.file),
                    )?;
                }
            }
            if self.tf_name.is_some_and(|name| entry.file == name) {
                matched_tf = true;
                if let Some(expected) = &entry.sha256 {
                    check_manifest_sha(
                        expected,
                        self.tf_sha.unwrap_or(""),
                        &format!("{label} input .tf '{}'", entry.file),
                    )?;
                }
                if let Some(expected) = entry.bytes {
                    check_manifest_bytes(
                        expected,
                        self.tf_bytes.unwrap_or(0) as u64,
                        &format!("{label} input .tf '{}'", entry.file),
                    )?;
                }
            }
        }
        Ok((matched_input, matched_tf))
    }
}

#[allow(clippy::too_many_arguments)]
fn verify_manifest_inputs(
    manifest: &SourceManifestInfo,
    input_name: &str,
    input_sha: &str,
    input_bytes: usize,
    tf_name: Option<&str>,
    tf_sha: Option<&str>,
    tf_bytes: Option<usize>,
    body_opt: Option<i32>,
    bodies: &[i32],
) -> Result<(), PckConvertError> {
    let check = EntryCheck {
        input_name,
        input_sha,
        input_bytes,
        tf_name,
        tf_sha,
        tf_bytes,
    };

    if let Some(&expected) = manifest.bytes.as_ref() {
        check_manifest_bytes(expected, input_bytes as u64, "input PCK")?;
    }
    if let Some(expected) = &manifest.sha256 {
        check_manifest_sha(expected, input_sha, "input PCK")?;
    }
    if let Some(body) = manifest.body {
        check_manifest_body(body, body_opt, bodies, "input PCK")?;
    }
    if let Some(hashes) = &manifest.upstream_sha256 {
        if !hashes
            .iter()
            .any(|hash| hash.eq_ignore_ascii_case(input_sha))
        {
            return Err(PckConvertError::ManifestInvalid {
                reason: "manifest upstream_sha256 does not include the input PCK SHA-256"
                    .to_string(),
            });
        }
        if let Some(tf_sha) = tf_sha {
            if !hashes.iter().any(|hash| hash.eq_ignore_ascii_case(tf_sha)) {
                return Err(PckConvertError::ManifestInvalid {
                    reason: "manifest upstream_sha256 does not include the input .tf SHA-256"
                        .to_string(),
                });
            }
        }
    }
    if let (Some(expected_tf), Some(actual_tf)) = (&manifest.tf_sha256, tf_sha) {
        check_manifest_sha(expected_tf, actual_tf, "input .tf")?;
    }

    let (matched_input, _) = check.verify_entries(&manifest.files, "manifest files")?;
    if !manifest.files.is_empty() && !matched_input {
        return Err(PckConvertError::ManifestInvalid {
            reason: format!("manifest files do not list the input PCK '{input_name}'"),
        });
    }

    let mut any_source_matched = false;
    let unnamed_single_source = manifest.sources.len() == 1 && manifest.sources[0].file.is_none();
    for source in &manifest.sources {
        let source_lists_input = source.file.as_deref() == Some(input_name)
            || source.files.iter().any(|entry| entry.file == input_name);
        let source_lists_tf = tf_name.is_some_and(|name| {
            source.tf_file.as_deref() == Some(name)
                || source.files.iter().any(|entry| entry.file == name)
        });
        let matches_source = source_lists_input || source_lists_tf || unnamed_single_source;
        if !matches_source {
            continue;
        }
        any_source_matched = true;
        if source_lists_input || unnamed_single_source {
            if source.file.as_deref() == Some(input_name) || source.file.is_none() {
                if let Some(expected) = &source.sha256 {
                    check_manifest_sha(
                        expected,
                        input_sha,
                        &format!("source '{}' input PCK", source.key),
                    )?;
                }
                if let Some(expected) = source.bytes {
                    check_manifest_bytes(
                        expected,
                        input_bytes as u64,
                        &format!("source '{}' input PCK", source.key),
                    )?;
                }
            }
            if let Some(body_id) = source.body_id {
                check_manifest_body(
                    body_id,
                    body_opt,
                    bodies,
                    &format!("source '{}'", source.key),
                )?;
            }
        }
        if tf_sha.is_some() {
            if let Some(expected) = &source.tf_sha256 {
                check_manifest_sha(
                    expected,
                    tf_sha.unwrap_or(""),
                    &format!("source '{}' input .tf", source.key),
                )?;
            }
            if let Some(expected) = source.tf_bytes {
                check_manifest_bytes(
                    expected,
                    tf_bytes.unwrap_or(0) as u64,
                    &format!("source '{}' input .tf", source.key),
                )?;
            }
        }
        let _ = check.verify_entries(&source.files, "manifest source files")?;
    }
    if !manifest.sources.is_empty() && !any_source_matched {
        return Err(PckConvertError::ManifestInvalid {
            reason: format!("manifest sources do not reference the input PCK '{input_name}'"),
        });
    }

    for response in &manifest.responses {
        let matches_input = response.file.as_deref() == Some(input_name)
            || (response.file.is_none() && manifest.responses.len() == 1);
        let matches_tf = tf_name.is_some_and(|name| response.file.as_deref() == Some(name));
        if matches_input {
            if let Some(expected) = &response.sha256 {
                check_manifest_sha(expected, input_sha, "manifest response input PCK")?;
            }
            if let Some(expected) = response.bytes {
                check_manifest_bytes(expected, input_bytes as u64, "manifest response input PCK")?;
            }
        } else if matches_tf {
            if let Some(expected) = &response.sha256 {
                check_manifest_sha(
                    expected,
                    tf_sha.unwrap_or(""),
                    "manifest response input .tf",
                )?;
            }
            if let Some(expected) = response.bytes {
                check_manifest_bytes(
                    expected,
                    tf_bytes.unwrap_or(0) as u64,
                    "manifest response input .tf",
                )?;
            }
        }
    }
    Ok(())
}

fn unix_to_rfc3339(seconds: u64) -> Result<String, PckConvertError> {
    if seconds > 253_402_300_799 {
        return Err(PckConvertError::ManifestInvalid {
            reason: "SOURCE_DATE_EPOCH is outside the RFC3339 year 0000..9999 range".to_string(),
        });
    }
    let days = (seconds / 86_400) as i64;
    let day_seconds = seconds % 86_400;
    let hour = day_seconds / 3600;
    let minute = (day_seconds % 3600) / 60;
    let second = day_seconds % 60;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = year + if month <= 2 { 1 } else { 0 };
    Ok(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
    ))
}

fn json_number(value: f64) -> Result<String, PckConvertError> {
    if !value.is_finite() {
        return Err(PckConvertError::NonFiniteValue {
            where_: "metadata number".to_string(),
        });
    }
    Ok(value.to_string())
}

fn push_metadata_field(out: &mut String, key: &str, value_json: &str) {
    if !out.is_empty() && !out.ends_with('{') {
        out.push(',');
    }
    json::write_json_string(out, key);
    out.push(':');
    out.push_str(value_json);
}

fn metadata_string(value: &str) -> String {
    let mut out = String::new();
    json::write_json_string(&mut out, value);
    out
}

fn truncate_comments(comments: &str) -> String {
    let mut out = String::new();
    for ch in comments.chars() {
        if out.len() >= MAX_COMMENTS_CHARS {
            break;
        }
        out.push(ch);
    }
    out.trim().to_string()
}

#[allow(clippy::too_many_arguments)]
fn build_metadata(
    input_name: &str,
    input_bytes: usize,
    input_sha: &str,
    tf_name: Option<&str>,
    tf_bytes: Option<usize>,
    tf_sha: Option<&str>,
    comments: &str,
    tf_validation: Option<&TfValidation>,
    manifest: Option<&SourceManifestInfo>,
    segments: &[CanonicalSegment],
    class_bodies: &BTreeMap<i32, i32>,
    bank: &BankBuild,
) -> Result<String, PckConvertError> {
    let fetched_at_resolved = if let Some(manifest) = manifest {
        manifest.fetched_at.clone()
    } else {
        match std::env::var("SOURCE_DATE_EPOCH") {
            Ok(raw) if !raw.is_empty() => {
                if !raw.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Err(PckConvertError::ManifestInvalid {
                        reason: "SOURCE_DATE_EPOCH must be a non-negative integer".to_string(),
                    });
                }
                let seconds = raw
                    .parse::<u64>()
                    .map_err(|_| PckConvertError::ManifestInvalid {
                        reason: "SOURCE_DATE_EPOCH is out of range".to_string(),
                    })?;
                Some(unix_to_rfc3339(seconds)?)
            }
            _ => None,
        }
    };
    let mut metadata = String::from("{");
    push_metadata_field(
        &mut metadata,
        "format",
        &metadata_string("octant-v6/pck-orientation"),
    );
    push_metadata_field(
        &mut metadata,
        "generator",
        &metadata_string("octant xtask pck convert"),
    );
    push_metadata_field(&mut metadata, "container", &metadata_string("v6"));
    push_metadata_field(
        &mut metadata,
        "format_version",
        &crate::container4::FORMAT_VERSION.to_string(),
    );
    push_metadata_field(
        &mut metadata,
        "term_schema",
        &crate::container4::TERM_SCHEMA.to_string(),
    );
    push_metadata_field(&mut metadata, "bank_kind", "4");
    push_metadata_field(&mut metadata, "bank_magic", &metadata_string("OCTAUX1"));
    push_metadata_field(&mut metadata, "aux_kind", "3");
    push_metadata_field(&mut metadata, "aux_schema", "1");
    push_metadata_field(&mut metadata, "payload_magic", &metadata_string("OCTPCK1"));
    push_metadata_field(
        &mut metadata,
        "representation",
        &metadata_string("chebyshev-euler-angles"),
    );
    push_metadata_field(
        &mut metadata,
        "angle_convention",
        &metadata_string("SPICE 3-1-3 R=Rz(psi)Rx(theta)Rz(phi)"),
    );
    push_metadata_field(&mut metadata, "time_scale", &metadata_string("TDB"));
    push_metadata_field(&mut metadata, "angle_unit", &metadata_string("radians"));

    let source = manifest
        .map(|value| value.source.as_str())
        .unwrap_or("local DAF/PCK file");
    push_metadata_field(&mut metadata, "source", &metadata_string(source));
    if let Some(url) = manifest.and_then(|value| value.source_url.as_deref()) {
        push_metadata_field(&mut metadata, "source_url", &metadata_string(url));
    }
    push_metadata_field(&mut metadata, "source_file", &metadata_string(input_name));
    push_metadata_field(&mut metadata, "source_bytes", &input_bytes.to_string());
    push_metadata_field(
        &mut metadata,
        "upstream_sha256",
        &metadata_string(input_sha),
    );
    if let Some(name) = tf_name {
        push_metadata_field(&mut metadata, "tf_file", &metadata_string(name));
    }
    if let Some(bytes) = tf_bytes {
        push_metadata_field(&mut metadata, "tf_bytes", &bytes.to_string());
    }
    if let Some(sha) = tf_sha {
        push_metadata_field(&mut metadata, "tf_sha256", &metadata_string(sha));
    }
    if let Some(license) = manifest.and_then(|value| value.license.as_deref()) {
        push_metadata_field(&mut metadata, "license", &metadata_string(license));
    }
    if let Some(fetched_at) = &fetched_at_resolved {
        push_metadata_field(&mut metadata, "fetched_at", &metadata_string(fetched_at));
    }
    if let Some(solution) = manifest.and_then(|value| value.solution.as_deref()) {
        push_metadata_field(&mut metadata, "solution", &metadata_string(solution));
    }
    if let Some(tls_mode) = manifest.and_then(|value| value.tls_mode.as_deref()) {
        push_metadata_field(&mut metadata, "tls_mode", &metadata_string(tls_mode));
    }

    let mut bodies: Vec<i32> = class_bodies.values().copied().collect();
    bodies.sort_unstable();
    bodies.dedup();
    if bodies.len() == 1 {
        if let Some(&body) = bodies.first() {
            push_metadata_field(&mut metadata, "body_id", &body.to_string());
        }
    } else {
        let body_list = bodies
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        push_metadata_field(&mut metadata, "bodies", &format!("[{body_list}]"));
    }

    // Frames: use validated .tf names/aliases when available; class ids come
    // from the bank descriptors.
    let mut classes: Vec<i32> = bank
        .segments
        .iter()
        .map(|segment| segment.frame_class_id)
        .collect();
    classes.sort_unstable();
    classes.dedup();
    let mut frames_json = String::from("[");
    for (index, &class_id) in classes.iter().enumerate() {
        if index > 0 {
            frames_json.push(',');
        }
        let body_id = class_bodies.get(&class_id).copied().unwrap_or(0);
        let tf_frame = tf_validation.and_then(|tf| {
            tf.frames
                .iter()
                .find(|frame| frame.frame_class_id == class_id)
        });
        frames_json.push('{');
        let mut frame = String::new();
        push_metadata_field(&mut frame, "frame_class_id", &class_id.to_string());
        push_metadata_field(
            &mut frame,
            "frame_id",
            &tf_frame
                .and_then(|frame| frame.class_id)
                .unwrap_or(i64::from(class_id))
                .to_string(),
        );
        push_metadata_field(&mut frame, "base_frame_id", "1");
        push_metadata_field(&mut frame, "body_id", &body_id.to_string());
        if let Some(frame_info) = tf_frame {
            push_metadata_field(&mut frame, "name", &metadata_string(&frame_info.name));
            if let Some(class) = frame_info.class {
                push_metadata_field(&mut frame, "class", &class.to_string());
            }
            let mut aliases = String::from("[");
            for (alias_index, alias) in frame_info.aliases.iter().enumerate() {
                if alias_index > 0 {
                    aliases.push(',');
                }
                aliases.push('{');
                let mut entry = String::new();
                push_metadata_field(&mut entry, "frame_id", &alias.frame_id.to_string());
                push_metadata_field(&mut entry, "name", &metadata_string(&alias.name));
                push_metadata_field(&mut entry, "relative", &metadata_string(&alias.relative));
                push_metadata_field(&mut entry, "relative_id", &alias.relative_id.to_string());
                push_metadata_field(&mut entry, "resolves_to", &alias.resolves_to.to_string());
                push_metadata_field(&mut entry, "matrix", &metadata_string("identity"));
                aliases.push_str(&entry);
                aliases.push('}');
            }
            aliases.push(']');
            push_metadata_field(&mut frame, "aliases", &aliases);
        }
        frames_json.push_str(&frame);
        frames_json.push('}');
    }
    frames_json.push(']');
    push_metadata_field(&mut metadata, "frames", &frames_json);

    let mut coverage = String::from("{");
    push_metadata_field(
        &mut coverage,
        "start_et",
        &json_number(bank.coverage_start_et)?,
    );
    push_metadata_field(&mut coverage, "end_et", &json_number(bank.coverage_end_et)?);
    push_metadata_field(
        &mut coverage,
        "start_jd",
        &json_number(et_to_jd(bank.coverage_start_et))?,
    );
    push_metadata_field(
        &mut coverage,
        "end_jd",
        &json_number(et_to_jd(bank.coverage_end_et))?,
    );
    coverage.push('}');
    push_metadata_field(&mut metadata, "coverage", &coverage);

    let mut pck_types: Vec<i32> = segments.iter().map(|segment| segment.pck_type).collect();
    pck_types.sort_unstable();
    pck_types.dedup();
    if pck_types.len() == 1 {
        if let Some(&pck_type) = pck_types.first() {
            push_metadata_field(&mut metadata, "pck_type", &pck_type.to_string());
        }
    } else {
        let list = pck_types
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        push_metadata_field(&mut metadata, "pck_types", &format!("[{list}]"));
    }

    let mut segments_json = String::from("[");
    for (index, segment) in bank.segments.iter().enumerate() {
        if index > 0 {
            segments_json.push(',');
        }
        let mut entry = String::from("{");
        push_metadata_field(
            &mut entry,
            "frame_class_id",
            &segment.frame_class_id.to_string(),
        );
        push_metadata_field(&mut entry, "body_id", &segment.body_id.to_string());
        push_metadata_field(
            &mut entry,
            "base_frame_id",
            &segment.base_frame_id.to_string(),
        );
        push_metadata_field(&mut entry, "pck_type", &segment.pck_type.to_string());
        push_metadata_field(&mut entry, "records", &segment.record_count.to_string());
        push_metadata_field(&mut entry, "degree", &segment.degree.to_string());
        push_metadata_field(
            &mut entry,
            "source_degree",
            &segment.source_degree.to_string(),
        );
        push_metadata_field(
            &mut entry,
            "interval_et",
            &json_number(segment.interval_et)?,
        );
        push_metadata_field(&mut entry, "start_et", &json_number(segment.start_et)?);
        push_metadata_field(&mut entry, "end_et", &json_number(segment.end_et)?);
        if !segment.name.is_empty() {
            push_metadata_field(&mut entry, "name", &metadata_string(&segment.name));
        }
        entry.push('}');
        segments_json.push_str(&entry);
    }
    segments_json.push(']');
    push_metadata_field(&mut metadata, "segments", &segments_json);

    let comments = truncate_comments(comments);
    if !comments.is_empty() {
        push_metadata_field(&mut metadata, "comments", &metadata_string(&comments));
    }
    if let Some(manifest) = manifest {
        if !manifest.canonical_json.is_empty() {
            let provenance = format!("{{{}}}", manifest.canonical_json);
            push_metadata_field(&mut metadata, "provenance", &provenance);
        }
    }
    metadata.push('}');
    if metadata.len() > writer::MAX_METADATA_BYTES {
        return Err(PckConvertError::MetadataTooLarge {
            len: metadata.len(),
        });
    }
    let parsed_meta =
        json::parse(metadata.as_bytes()).map_err(|reason| PckConvertError::ContainerBuild {
            reason: format!("internal metadata JSON is invalid: {reason}"),
        })?;
    if !matches!(parsed_meta, Value::Object(_)) {
        return Err(PckConvertError::ContainerBuild {
            reason: "internal metadata JSON is not an object".to_string(),
        });
    }
    Ok(metadata)
}

/// Converts raw DAF/PCK bytes in memory into a v6 container.
pub fn convert_raw(
    raw: &[u8],
    input_name: &str,
    tf_bytes: Option<&[u8]>,
    tf_name: Option<&str>,
    manifest_bytes: Option<&[u8]>,
    body_opt: Option<i32>,
) -> Result<ConvertOutcome, PckConvertError> {
    let parsed = parse_pck(raw)?;
    let comments = parsed.daf.comments.clone();
    let input_sha_hex = sha256::to_hex(&sha256::hash(raw));
    let mut class_ids: Vec<i32> = parsed
        .segments
        .iter()
        .map(|segment| segment.frame_class_id)
        .collect();
    class_ids.sort_unstable();
    class_ids.dedup();
    let mut segments = parsed.segments;
    sort_and_validate_segments(&mut segments)?;

    let tf_validation = match tf_bytes {
        Some(bytes) => {
            let tf = tf::parse(bytes)?;
            Some(tf::validate(&tf, &class_ids, body_opt)?)
        }
        None => None,
    };
    let class_bodies: BTreeMap<i32, i32> = match &tf_validation {
        Some(validation) => validation.centers.clone(),
        None => {
            let body = body_opt.ok_or(PckConvertError::BodyRequired)?;
            if body == 0 {
                return Err(PckConvertError::BodyRequired);
            }
            let mut map = BTreeMap::new();
            for &class_id in &class_ids {
                map.insert(class_id, body);
            }
            map
        }
    };

    let raw_tf_sha = tf_bytes.map(|bytes| sha256::to_hex(&sha256::hash(bytes)));
    let mut bodies: Vec<i32> = class_bodies.values().copied().collect();
    bodies.sort_unstable();
    bodies.dedup();
    let manifest = match manifest_bytes {
        Some(bytes) => {
            let manifest = parse_manifest(bytes)?;
            verify_manifest_inputs(
                &manifest,
                input_name,
                &input_sha_hex,
                raw.len(),
                tf_name,
                raw_tf_sha.as_deref(),
                tf_bytes.map(|bytes| bytes.len()),
                body_opt,
                &bodies,
            )?;
            Some(manifest)
        }
        None => None,
    };

    let bank = writer::build_bank(&segments, &class_bodies)?;
    let metadata = build_metadata(
        input_name,
        raw.len(),
        &input_sha_hex,
        tf_name,
        tf_bytes.map(|bytes| bytes.len()),
        raw_tf_sha.as_deref(),
        &comments,
        tf_validation.as_ref(),
        manifest.as_ref(),
        &segments,
        &class_bodies,
        &bank,
    )?;
    let container = writer::build_container(&bank, &metadata)?;
    Ok(ConvertOutcome {
        container,
        bank,
        metadata,
        tf: tf_validation,
    })
}

fn read_file(
    path: &Path,
    max_bytes: Option<usize>,
    what: &str,
) -> Result<Vec<u8>, PckConvertError> {
    let metadata = fs::metadata(path).map_err(|error| PckConvertError::Io {
        path: path.display().to_string(),
        reason: error.to_string(),
    })?;
    if !metadata.is_file() {
        return Err(PckConvertError::Io {
            path: path.display().to_string(),
            reason: format!("{what} is not a regular file"),
        });
    }
    if let Some(max) = max_bytes {
        let len = usize::try_from(metadata.len()).unwrap_or(usize::MAX);
        if len > max {
            return Err(PckConvertError::Io {
                path: path.display().to_string(),
                reason: format!("{what} is {len} bytes, exceeds limit {max}"),
            });
        }
    }
    fs::read(path).map_err(|error| PckConvertError::Io {
        path: path.display().to_string(),
        reason: error.to_string(),
    })
}

fn file_name_string(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "input.bpc".to_string())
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

/// Rejects output paths inside a git repository, the workspace tree, or
/// `data/`/`dist/` directories: converted PCK containers are derived from
/// fetch-only kernels and must never be committed to the repository.
pub(crate) fn guard_output_path(path: &Path) -> Result<(), String> {
    let current = std::env::current_dir().map_err(|error| format!("cwd: {error}"))?;
    let absolute = absolute_path(path, &current);
    let caches = cache_locations();
    let in_cache = caches.iter().any(|root| absolute.starts_with(root));

    if has_git_ancestor(&absolute) || git_toplevel_contains(&absolute) {
        return Err(format!(
            "refusing to write PCK container inside a git repository ({});\n\
             use --out /tmp/<dir> or ~/.cache/<dir> — converted containers are \
             derived from fetch-only data and must not be committed",
            absolute.display()
        ));
    }
    if let Some(workspace_root) = Path::new(env!("CARGO_MANIFEST_DIR")).parent() {
        let workspace_root = normalise_path(workspace_root);
        if absolute.starts_with(&workspace_root) {
            return Err(format!(
                "refusing to write PCK container inside the Octant repository ({});\n\
                 use --out /tmp/<dir> or ~/.cache/<dir>",
                absolute.display()
            ));
        }
    }
    if !in_cache
        && absolute.components().any(|component| {
            matches!(
                component,
                Component::Normal(name) if name == "data" || name == "dist"
            )
        })
    {
        return Err(format!(
            "refusing to write PCK container into a data/ or dist/ directory ({});\n\
             use --out /tmp/<dir> or ~/.cache/<dir>",
            absolute.display()
        ));
    }
    Ok(())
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
                        let top = normalise_path(Path::new(&top));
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

fn cache_locations() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    roots.push(normalise_path(&std::env::temp_dir()));
    if let Some(cache) = std::env::var_os("XDG_CACHE_HOME") {
        roots.push(normalise_path(Path::new(&cache)));
    }
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(normalise_path(&Path::new(&home).join(".cache")));
    }
    roots
}

fn absolute_path(path: &Path, current: &Path) -> PathBuf {
    if path.is_absolute() {
        normalise_path(path)
    } else {
        normalise_path(&current.join(path))
    }
}

fn normalise_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// CLI entry point for `cargo xtask pck convert ...`.
pub fn run_cli(arguments: &[String]) -> Result<String, String> {
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut body: Option<i32> = None;
    let mut tf_path: Option<PathBuf> = None;
    let mut manifest_path: Option<PathBuf> = None;
    let mut index = 0_usize;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-h" | "--help" => {
                return crate::pck::run_cli(&["--help".to_string()]);
            }
            "--in" | "--raw" => {
                let option = arguments[index].clone();
                let value = take_value(arguments, &mut index, &option)?;
                if input.is_some() {
                    return Err("use only one --in/--raw input file".to_string());
                }
                input = Some(PathBuf::from(value));
            }
            "--out" => {
                let value = take_value(arguments, &mut index, "--out")?;
                if output.is_some() {
                    return Err("--out specified more than once".to_string());
                }
                output = Some(PathBuf::from(value));
            }
            "--body" => {
                let value = take_value(arguments, &mut index, "--body")?;
                let parsed = value
                    .parse::<i32>()
                    .map_err(|_| format!("invalid --body '{value}'"))?;
                if body.is_some() {
                    return Err("--body specified more than once".to_string());
                }
                body = Some(parsed);
            }
            "--tf" => {
                let value = take_value(arguments, &mut index, "--tf")?;
                if tf_path.is_some() {
                    return Err("--tf specified more than once".to_string());
                }
                tf_path = Some(PathBuf::from(value));
            }
            "--source-manifest" => {
                let value = take_value(arguments, &mut index, "--source-manifest")?;
                if manifest_path.is_some() {
                    return Err("--source-manifest specified more than once".to_string());
                }
                manifest_path = Some(PathBuf::from(value));
            }
            other => return Err(format!("unknown pck convert option '{other}'")),
        }
        index += 1;
    }
    let input = input.ok_or_else(|| "pck convert requires --in FILE.bpc".to_string())?;
    let output = output.ok_or_else(|| "pck convert requires --out FILE.octant".to_string())?;
    guard_output_path(&output)?;
    let raw = read_file(&input, None, "input PCK").map_err(|error| error.to_string())?;
    let tf_bytes = match &tf_path {
        Some(path) => Some(
            read_file(path, Some(tf::MAX_TF_BYTES), ".tf kernel")
                .map_err(|error| error.to_string())?,
        ),
        None => None,
    };
    let manifest_bytes = match &manifest_path {
        Some(path) => Some(
            read_file(path, Some(MAX_SOURCE_MANIFEST_BYTES), "source manifest")
                .map_err(|error| error.to_string())?,
        ),
        None => None,
    };
    let input_name = file_name_string(&input);
    let tf_name = tf_path.as_deref().map(file_name_string);
    let outcome = convert_raw(
        &raw,
        &input_name,
        tf_bytes.as_deref(),
        tf_name.as_deref(),
        manifest_bytes.as_deref(),
        body,
    )
    .map_err(|error| error.to_string())?;
    writer::write_atomic_verified(
        &output,
        &outcome.container.bytes,
        outcome.container.file_sha256,
    )
    .map_err(|error| error.to_string())?;

    let mut report = String::new();
    report.push_str("pck convert: ok\n");
    report.push_str(&format!(
        "  input: {} bytes={} sha256={}\n",
        input.display(),
        raw.len(),
        sha256::to_hex(&sha256::hash(&raw))
    ));
    if let Some(path) = &tf_path {
        let bytes = tf_bytes.as_deref().unwrap_or(&[]);
        report.push_str(&format!(
            "  tf: {} bytes={} sha256={}\n",
            path.display(),
            bytes.len(),
            sha256::to_hex(&sha256::hash(bytes))
        ));
        if let Some(validation) = &outcome.tf {
            for frame in &validation.frames {
                report.push_str(&format!(
                    "  frame: class={} name={} center={} aliases={}\n",
                    frame.frame_class_id,
                    frame.name,
                    frame.center,
                    frame.aliases.len()
                ));
            }
        }
    }
    report.push_str(&format!(
        "  output: {} bytes={} sha256={}\n",
        output.display(),
        outcome.container.bytes.len(),
        outcome.container.file_hash_hex()
    ));
    report.push_str(&format!(
        "  coverage: ET {:.6}..{:.6} JD {:.6}..{:.6}\n",
        outcome.bank.coverage_start_et,
        outcome.bank.coverage_end_et,
        et_to_jd(outcome.bank.coverage_start_et),
        et_to_jd(outcome.bank.coverage_end_et)
    ));
    for segment in &outcome.bank.segments {
        report.push_str(&format!(
            "  segment: class={} body={} base={} type={} records={} degree={} interval_et={} bytes={}\n",
            segment.frame_class_id,
            segment.body_id,
            segment.base_frame_id,
            segment.pck_type,
            segment.record_count,
            segment.degree,
            segment.interval_et,
            segment.edges_len
        ));
    }
    report.push_str(&format!(
        "  bank: bytes={} data_len={} descriptors={} records_len={} metadata={} bytes\n",
        outcome.bank.bank_len,
        outcome.bank.data_len,
        outcome.bank.segment_count,
        outcome.bank.records_len,
        outcome.metadata.len()
    ));
    Ok(report)
}
