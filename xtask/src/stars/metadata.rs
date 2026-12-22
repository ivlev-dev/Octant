//! Deterministic container metadata, provenance loading and verification.

use std::path::Path;

use crate::catalog::json::{self, Value};
use crate::stars::{MAX_METADATA_BYTES, MAX_PROVENANCE_BYTES, StarsError, read_regular_file};

/// One actual input file hash to check against provenance.
#[derive(Clone, Debug)]
pub struct ProvenanceSource {
    /// Key under the manifest `sources` object (`hipparcos2` or `gaia`).
    pub key: &'static str,
    /// Human-readable label for diagnostics.
    pub label: &'static str,
    /// Lowercase SHA-256 of the bytes actually read by the converter.
    pub sha256: String,
}

/// Inputs of the container metadata builder.
pub struct MetadataInputs<'a> {
    /// Optional parsed provenance manifest embedded verbatim.
    pub provenance: Option<&'a Value>,
    /// Resolved `fetched_at` timestamp, if present.
    pub fetched_at: Option<&'a str>,
    /// Actual input file SHA-256 hashes in deterministic source order.
    pub upstream_sha256: &'a [String],
    /// Total number of entries.
    pub entries: usize,
    /// Number of Hipparcos entries.
    pub hipparcos_entries: usize,
    /// Number of Gaia entries.
    pub gaia_entries: usize,
    /// Number of named entries.
    pub named_entries: usize,
    /// Number of entries with radial velocity.
    pub rv_entries: usize,
    /// Number of Gaia incomplete rows skipped.
    pub skipped_incomplete: usize,
    /// `(min, max)` epoch bounds in JD TDB.
    pub epoch_jd_tdb: (f64, f64),
    /// Whether a Hipparcos input was provided.
    pub hipparcos_provided: bool,
    /// Whether a Gaia input was provided.
    pub gaia_provided: bool,
}

/// Loads and strictly validates an optional provenance manifest (≤ 1 MiB).
pub fn load_provenance(path: &Path) -> Result<Value, StarsError> {
    let bytes = match read_regular_file(path, MAX_PROVENANCE_BYTES as u64) {
        Ok(bytes) => bytes,
        Err(StarsError::InputTooLarge { bytes, .. }) => {
            return Err(StarsError::ProvenanceTooLarge {
                len: usize::try_from(bytes).unwrap_or(usize::MAX),
                limit: MAX_PROVENANCE_BYTES,
            });
        }
        Err(error) => return Err(error),
    };
    if bytes.len() > MAX_PROVENANCE_BYTES {
        return Err(StarsError::ProvenanceTooLarge {
            len: bytes.len(),
            limit: MAX_PROVENANCE_BYTES,
        });
    }
    let value = json::parse(&bytes).map_err(|reason| StarsError::InvalidProvenance {
        reason: format!("{}: {reason}", path.display()),
    })?;
    if !matches!(value, Value::Object(_)) {
        return Err(StarsError::InvalidProvenance {
            reason: format!("{}: provenance must be a JSON object", path.display()),
        });
    }
    Ok(value)
}

/// Reads and validates `SOURCE_DATE_EPOCH` (non-negative Unix seconds).
pub fn parse_source_date_epoch() -> Result<Option<i64>, StarsError> {
    let raw = match std::env::var("SOURCE_DATE_EPOCH") {
        Ok(value) => value,
        Err(std::env::VarError::NotPresent) => return Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err(StarsError::InvalidSourceDateEpoch {
                reason: "not valid UTF-8".to_string(),
            });
        }
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(StarsError::InvalidSourceDateEpoch {
            reason: format!("expected a non-negative integer Unix timestamp, got '{raw}'"),
        });
    }
    let seconds = trimmed
        .parse::<i64>()
        .map_err(|_| StarsError::InvalidSourceDateEpoch {
            reason: format!("integer out of range: '{raw}'"),
        })?;
    Ok(Some(seconds))
}

/// Resolves `fetched_at` from provenance or `SOURCE_DATE_EPOCH`.
pub fn resolve_fetched_at(
    provenance: Option<&Value>,
    source_date_epoch: Option<i64>,
) -> Result<Option<String>, StarsError> {
    if let Some(provenance) = provenance {
        if let Some(value) = provenance.get("fetched_at") {
            return match value {
                Value::String(text) => Ok(Some(text.clone())),
                _ => Err(StarsError::InvalidProvenance {
                    reason: "fetched_at must be a string".to_string(),
                }),
            };
        }
    }
    Ok(source_date_epoch.map(crate::catalog::model::format_rfc3339_utc))
}

/// Verifies provenance hashes against the actual input bytes.
///
/// Checks `sources.<key>.sha256` when present, requires the actual input hash
/// to be listed in a top-level `upstream_sha256` array when present, and
/// checks a top-level `sha256` for single-source manifests.
pub fn verify_provenance_hashes(
    provenance: &Value,
    actual_sources: &[ProvenanceSource],
) -> Result<(), StarsError> {
    if !matches!(provenance, Value::Object(_)) {
        return Err(StarsError::InvalidProvenance {
            reason: "provenance must be a JSON object".to_string(),
        });
    }
    if let Some(sources) = provenance.get("sources") {
        let entries = match sources {
            Value::Object(entries) => entries,
            _ => {
                return Err(StarsError::InvalidProvenance {
                    reason: "sources must be a JSON object".to_string(),
                });
            }
        };
        for source in actual_sources {
            let Some((_, entry)) = entries.iter().find(|(name, _)| name == source.key) else {
                continue;
            };
            let entry_entries = match entry {
                Value::Object(fields) => fields,
                _ => {
                    return Err(StarsError::InvalidProvenance {
                        reason: format!("sources.{} must be a JSON object", source.key),
                    });
                }
            };
            let Some((_, hash_value)) = entry_entries.iter().find(|(name, _)| name == "sha256")
            else {
                continue;
            };
            let expected = match hash_value {
                Value::String(text) => text,
                _ => {
                    return Err(StarsError::InvalidProvenance {
                        reason: format!("sources.{}.sha256 must be a string", source.key),
                    });
                }
            };
            if !expected.eq_ignore_ascii_case(&source.sha256) {
                return Err(StarsError::ProvenanceMismatch {
                    detail: format!(
                        "{}: provenance sha256 {expected} != actual {}",
                        source.label, source.sha256
                    ),
                });
            }
        }
    }
    if let Some(upstream) = provenance.get("upstream_sha256") {
        let items = match upstream {
            Value::Array(items) => items,
            _ => {
                return Err(StarsError::InvalidProvenance {
                    reason: "upstream_sha256 must be an array of strings".to_string(),
                });
            }
        };
        let mut listed: Vec<String> = Vec::new();
        for item in items {
            let text = match item {
                Value::String(text) => text,
                _ => {
                    return Err(StarsError::InvalidProvenance {
                        reason: "upstream_sha256 must contain only strings".to_string(),
                    });
                }
            };
            listed.push(text.to_ascii_lowercase());
        }
        for source in actual_sources {
            if !listed
                .iter()
                .any(|entry| entry.eq_ignore_ascii_case(&source.sha256))
            {
                return Err(StarsError::ProvenanceMismatch {
                    detail: format!(
                        "{}: actual sha256 {} is not listed in upstream_sha256",
                        source.label, source.sha256
                    ),
                });
            }
        }
    }
    if actual_sources.len() == 1 {
        if let Some(Value::String(expected)) = provenance.get("sha256") {
            let source = actual_sources.first();
            if let Some(source) = source {
                if !expected.eq_ignore_ascii_case(&source.sha256) {
                    return Err(StarsError::ProvenanceMismatch {
                        detail: format!(
                            "{}: provenance sha256 {expected} != actual {}",
                            source.label, source.sha256
                        ),
                    });
                }
            }
        }
    }
    Ok(())
}

fn push_key(out: &mut String, first: &mut bool, key: &str) {
    if !*first {
        out.push(',');
    }
    *first = false;
    json::write_json_string(out, key);
    out.push(':');
}

/// Builds deterministic container metadata JSON.
pub fn build_metadata(inputs: &MetadataInputs<'_>) -> Result<String, StarsError> {
    let (source, license) = match (inputs.hipparcos_provided, inputs.gaia_provided) {
        (true, true) => (
            "Hipparcos-2 (CDS I/311) + Gaia subset",
            "Hipparcos-2: van Leeuwen 2007, A&A 474, 653 / CDS I/311; license unclear; fetch-only; \
             Gaia: CC BY-NC 3.0 IGO (ESA/Gaia/DPAC); fetch-only",
        ),
        (true, false) => (
            "Hipparcos-2 (CDS I/311)",
            "Hipparcos-2: van Leeuwen 2007, A&A 474, 653 / CDS I/311; license unclear; fetch-only",
        ),
        (false, true) => (
            "Gaia subset",
            "Gaia: CC BY-NC 3.0 IGO (ESA/Gaia/DPAC); fetch-only",
        ),
        (false, false) => ("unknown", "unknown"),
    };
    let mut out = String::new();
    out.push('{');
    let mut first = true;
    push_key(&mut out, &mut first, "format_version");
    out.push('6');
    push_key(&mut out, &mut first, "term_schema");
    out.push('9');
    push_key(&mut out, &mut first, "generator");
    json::write_json_string(&mut out, "xtask stars convert");
    push_key(&mut out, &mut first, "source");
    json::write_json_string(&mut out, source);
    push_key(&mut out, &mut first, "license");
    json::write_json_string(&mut out, license);
    if let Some(fetched_at) = inputs.fetched_at {
        push_key(&mut out, &mut first, "fetched_at");
        json::write_json_string(&mut out, fetched_at);
    }
    push_key(&mut out, &mut first, "upstream_sha256");
    out.push('[');
    for (index, hash) in inputs.upstream_sha256.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        json::write_json_string(&mut out, hash);
    }
    out.push(']');
    push_key(&mut out, &mut first, "star_catalog");
    out.push('{');
    let mut catalog_first = true;
    push_key(&mut out, &mut catalog_first, "format");
    json::write_json_string(&mut out, "octant-v6/stars");
    push_key(&mut out, &mut catalog_first, "bank");
    json::write_json_string(&mut out, "OCTSTR1");
    push_key(&mut out, &mut catalog_first, "schema");
    out.push('1');
    push_key(&mut out, &mut catalog_first, "entries");
    out.push_str(&inputs.entries.to_string());
    push_key(&mut out, &mut catalog_first, "hipparcos_entries");
    out.push_str(&inputs.hipparcos_entries.to_string());
    push_key(&mut out, &mut catalog_first, "gaia_entries");
    out.push_str(&inputs.gaia_entries.to_string());
    push_key(&mut out, &mut catalog_first, "named_entries");
    out.push_str(&inputs.named_entries.to_string());
    push_key(&mut out, &mut catalog_first, "rv_entries");
    out.push_str(&inputs.rv_entries.to_string());
    push_key(&mut out, &mut catalog_first, "skipped_incomplete");
    out.push_str(&inputs.skipped_incomplete.to_string());
    push_key(&mut out, &mut catalog_first, "columns");
    out.push('[');
    let columns = [
        "source_id",
        "ra_rad",
        "dec_rad",
        "pm_ra_cosdec_rad_per_year",
        "pm_dec_rad_per_year",
        "parallax_arcsec",
        "radial_velocity_km_per_s",
        "ref_epoch_day_tdb",
        "ref_epoch_sec_tdb",
        "flags",
        "name_off",
        "name_len",
    ];
    for (index, column) in columns.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        json::write_json_string(&mut out, column);
    }
    out.push(']');
    push_key(&mut out, &mut catalog_first, "epoch_jd_tdb");
    out.push('[');
    if inputs.epoch_jd_tdb.0.is_finite() && inputs.epoch_jd_tdb.1.is_finite() {
        out.push_str(&format!(
            "{:?},{:?}",
            inputs.epoch_jd_tdb.0, inputs.epoch_jd_tdb.1
        ));
    } else {
        out.push_str("null,null");
    }
    out.push(']');
    out.push('}');
    if let Some(provenance) = inputs.provenance {
        push_key(&mut out, &mut first, "provenance");
        provenance.write_json(&mut out);
    }
    out.push('}');
    if out.len() > MAX_METADATA_BYTES {
        return Err(StarsError::MetadataTooLarge { len: out.len() });
    }
    Ok(out)
}
