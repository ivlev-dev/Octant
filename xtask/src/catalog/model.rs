//! Normalized small-body catalog model, key normalization and merging.
//!
//! The in-memory model is independent of both the text sources (MPCORB/SBDB)
//! and the wire format (`OCTCAT1`). Records are keyed by the primary SPK id and
//! emitted in ascending SPK id order, which makes the output deterministic
//! regardless of input line order or source combination.

use std::collections::BTreeMap;

use crate::catalog::json;

/// Maximum accepted length of a display name or normalized key (bytes).
pub const MAX_STRING_LEN: usize = 4096;
/// Maximum number of catalog entries accepted by the builder.
pub const MAX_ENTRIES: usize = 10_000_000;
/// Maximum number of key/id index records accepted by the builder.
pub const MAX_INDEX_ENTRIES: usize = 50_000_000;

/// Orbit class identifiers (matching `OCTCAT1`).
pub mod orbit_class {
    pub const ASTEROID: u8 = 1;
    pub const COMET: u8 = 2;
    pub const TNO: u8 = 3;
    pub const CENTAUR: u8 = 4;
    pub const OTHER: u8 = 5;
}

/// Key-index kinds (matching `OCTCAT1`).
pub mod key_kind {
    pub const NAME: u8 = 0;
    pub const DESIGNATION: u8 = 1;
    pub const PACKED_MPC: u8 = 2;
    pub const ALIAS: u8 = 3;
}

/// Id-index kinds (matching `OCTCAT1`).
pub mod id_kind {
    pub const PRIMARY_SPK: u8 = 0;
    pub const LEGACY_SPK: u8 = 1;
    pub const MPC: u8 = 2;
    pub const OTHER: u8 = 3;
}

/// Deterministic resolution priorities (greater wins).
pub mod priority {
    pub const NAME_PRIMARY: u8 = 100;
    pub const NAME_DERIVED: u8 = 90;
    pub const DESIGNATION: u8 = 85;
    pub const ALIAS: u8 = 80;
    pub const NUMBER: u8 = 75;
    pub const PACKED_MPC: u8 = 60;
    pub const ID_PRIMARY: u8 = 100;
    pub const ID_LEGACY: u8 = 90;
    pub const ID_MPC: u8 = 80;
    pub const ID_OTHER: u8 = 60;
}

/// Orbital elements stored in the `OCTCAT1` SoA block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Elements {
    pub epoch_jd_tt: f64,
    pub semi_major_axis_au: f64,
    pub eccentricity: f64,
    pub inclination_rad: f64,
    pub ascending_node_rad: f64,
    pub arg_periapsis_rad: f64,
    pub mean_anomaly_rad: f64,
    pub mean_motion_rad_day: f64,
}

impl Elements {
    /// Validates finiteness and the eccentricity domain (`>= 0`).
    pub fn validate(&self) -> Result<(), String> {
        let values = [
            ("epoch_jd_tt", self.epoch_jd_tt),
            ("semi_major_axis_au", self.semi_major_axis_au),
            ("eccentricity", self.eccentricity),
            ("inclination_rad", self.inclination_rad),
            ("ascending_node_rad", self.ascending_node_rad),
            ("arg_periapsis_rad", self.arg_periapsis_rad),
            ("mean_anomaly_rad", self.mean_anomaly_rad),
            ("mean_motion_rad_day", self.mean_motion_rad_day),
        ];
        for (name, value) in values {
            if !value.is_finite() {
                return Err(format!("non-finite orbital element '{name}'"));
            }
        }
        if self.eccentricity < 0.0 {
            return Err("negative orbital eccentricity".to_string());
        }
        if self.epoch_jd_tt <= 0.0 {
            return Err("orbital epoch must be positive".to_string());
        }
        if self.inclination_rad < 0.0 || self.inclination_rad > std::f64::consts::PI + 1e-9 {
            return Err("inclination is outside [0, pi]".to_string());
        }
        Ok(())
    }

    /// Returns the eight SoA element columns in wire order.
    #[must_use]
    pub const fn columns(&self) -> [f64; 8] {
        [
            self.epoch_jd_tt,
            self.semi_major_axis_au,
            self.eccentricity,
            self.inclination_rad,
            self.ascending_node_rad,
            self.arg_periapsis_rad,
            self.mean_anomaly_rad,
            self.mean_motion_rad_day,
        ]
    }
}

/// Source record accumulated in a [`Draft`].
#[derive(Clone, Debug)]
pub struct Draft {
    pub spk_id: i32,
    pub legacy_id: i32,
    pub orbit_class: Option<u8>,
    pub condition_code: Option<u8>,
    pub name: Option<String>,
    pub elements: Option<Elements>,
    keys: BTreeMap<(String, u8), u8>,
    ids: BTreeMap<(i32, u8), u8>,
}

impl Draft {
    /// Creates an empty draft for a validated primary SPK id.
    pub fn new(spk_id: i32, orbit_class: Option<u8>) -> Result<Self, String> {
        if spk_id <= 0 {
            return Err(format!("invalid primary SPK id {spk_id}"));
        }
        Ok(Self {
            spk_id,
            legacy_id: 0,
            orbit_class,
            condition_code: None,
            name: None,
            elements: None,
            keys: BTreeMap::new(),
            ids: BTreeMap::new(),
        })
    }

    /// Sets the legacy seven-digit id after validation.
    pub fn with_legacy(mut self, legacy_id: i32) -> Result<Self, String> {
        if legacy_id < 0 {
            return Err(format!("invalid legacy SPK id {legacy_id}"));
        }
        self.legacy_id = legacy_id;
        Ok(self)
    }

    /// Sets the MPC condition code (`0..=9` or `255`).
    pub fn with_condition(mut self, code: u8) -> Result<Self, String> {
        if code > 9 && code != 255 {
            return Err(format!("invalid condition code {code}"));
        }
        self.condition_code = Some(code);
        Ok(self)
    }

    /// Adds a search key; normalization failures are rejected.
    pub fn add_key(&mut self, raw: &str, kind: u8, priority: u8) -> Result<(), String> {
        if kind > key_kind::ALIAS {
            return Err(format!("invalid catalog key kind {kind}"));
        }
        let Some(key) = normalize_key(raw) else {
            return Ok(());
        };
        if key.len() > MAX_STRING_LEN {
            return Err("catalog key exceeds 4096 bytes".to_string());
        }
        let slot = self.keys.entry((key, kind)).or_insert(0);
        if priority > *slot {
            *slot = priority;
        }
        Ok(())
    }

    /// Adds an identifier index entry.
    pub fn add_id(&mut self, id: i32, kind: u8, priority: u8) -> Result<(), String> {
        if id <= 0 {
            return Err(format!("invalid catalog identifier {id}"));
        }
        if kind > id_kind::OTHER {
            return Err(format!("invalid catalog id kind {kind}"));
        }
        let slot = self.ids.entry((id, kind)).or_insert(0);
        if priority > *slot {
            *slot = priority;
        }
        Ok(())
    }

    /// Sets the display name after validating it.
    pub fn set_name(&mut self, raw: &str) -> Result<(), String> {
        let name = clean_name(raw)?;
        if !name.is_empty() {
            self.name = Some(name);
        }
        Ok(())
    }

    fn merge_from_sbdb(&mut self, other: &Draft) -> Result<(), String> {
        if other.legacy_id != 0 {
            self.legacy_id = other.legacy_id;
        }
        if other.name.as_deref().is_some_and(|name| !name.is_empty()) {
            self.name = other.name.clone();
        }
        if other.orbit_class.is_some() {
            self.orbit_class = other.orbit_class;
        }
        if other.elements.is_some() {
            self.elements = other.elements;
        }
        if let Some(code) = other.condition_code {
            if code != 255 || self.condition_code.is_none() {
                self.condition_code = Some(code);
            }
        }
        for ((key, kind), priority) in &other.keys {
            let slot = self.keys.entry((key.clone(), *kind)).or_insert(0);
            if *priority > *slot {
                *slot = *priority;
            }
        }
        for ((id, kind), priority) in &other.ids {
            let slot = self.ids.entry((*id, *kind)).or_insert(0);
            if *priority > *slot {
                *slot = *priority;
            }
        }
        Ok(())
    }
}

/// Fully validated catalog record with deterministic key/id order.
#[derive(Clone, Debug)]
pub struct Record {
    pub spk_id: i32,
    pub legacy_id: i32,
    pub orbit_class: u8,
    pub condition_code: u8,
    pub name: String,
    pub elements: Option<Elements>,
    /// `(normalized key, key_kind, priority)` sorted by `(key, kind)`.
    pub keys: Vec<(String, u8, u8)>,
    /// `(id, id_kind, priority)` sorted by `(id, kind)`.
    pub ids: Vec<(i32, u8, u8)>,
}

/// Accumulates and merges MPCORB and SBDB records.
#[derive(Default)]
pub struct CatalogBuilder {
    entries: BTreeMap<i32, Draft>,
    pub mpcorb_records: usize,
    pub mpcorb_unnumbered_skipped: usize,
    pub sbdb_records: usize,
    pub sbdb_skipped_without_id: usize,
    pub sbdb_without_elements: usize,
}

impl CatalogBuilder {
    /// Creates an empty builder.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts one MPCORB record; duplicate SPK ids are an input error.
    pub fn insert_mpcorb(&mut self, draft: Draft) -> Result<(), String> {
        if self.entries.len() >= MAX_ENTRIES {
            return Err("catalog entry count exceeds 10,000,000 limit".to_string());
        }
        match self.entries.get(&draft.spk_id) {
            Some(_) => Err(format!(
                "duplicate MPCORB record for SPK id {}",
                draft.spk_id
            )),
            None => {
                self.mpcorb_records += 1;
                self.entries.insert(draft.spk_id, draft);
                Ok(())
            }
        }
    }

    /// Merges one SBDB record, preferring SBDB classification/elements and
    /// aliases while keeping existing MPCORB fields as fallback.
    pub fn merge_sbdb(&mut self, draft: Draft) -> Result<(), String> {
        self.sbdb_records += 1;
        if let Some(existing) = self.entries.get_mut(&draft.spk_id) {
            existing.merge_from_sbdb(&draft)
        } else {
            if self.entries.len() >= MAX_ENTRIES {
                return Err("catalog entry count exceeds 10,000,000 limit".to_string());
            }
            self.entries.insert(draft.spk_id, draft);
            Ok(())
        }
    }

    /// Validates all entries and returns them in ascending SPK id order.
    pub fn finish(self) -> Result<Vec<Record>, String> {
        if self.entries.is_empty() {
            return Err("catalog has no entries with a valid SPK id".to_string());
        }
        if self.entries.len() > MAX_ENTRIES {
            return Err("catalog entry count exceeds 10,000,000 limit".to_string());
        }
        let mut records = Vec::with_capacity(self.entries.len());
        let mut total_keys = 0_usize;
        let mut total_ids = 0_usize;
        for (spk_id, draft) in self.entries {
            let orbit_class = draft.orbit_class.unwrap_or(orbit_class::OTHER);
            if orbit_class > orbit_class::OTHER {
                return Err(format!(
                    "SPK id {spk_id}: invalid orbit class {orbit_class}"
                ));
            }
            let condition_code = draft.condition_code.unwrap_or(255);
            if condition_code > 9 && condition_code != 255 {
                return Err(format!(
                    "SPK id {spk_id}: invalid condition code {condition_code}"
                ));
            }
            if draft.legacy_id < 0 {
                return Err(format!("SPK id {spk_id}: negative legacy id"));
            }
            if let Some(elements) = &draft.elements {
                elements
                    .validate()
                    .map_err(|error| format!("SPK id {spk_id}: {error}"))?;
            }
            let name = draft.name.unwrap_or_default();
            validate_display_name(&name)?;
            let keys: Vec<(String, u8, u8)> = draft
                .keys
                .into_iter()
                .map(|((key, kind), priority)| (key, kind, priority))
                .collect();
            let ids: Vec<(i32, u8, u8)> = draft
                .ids
                .into_iter()
                .map(|((id, kind), priority)| (id, kind, priority))
                .collect();
            if keys.is_empty() {
                return Err(format!("SPK id {spk_id}: no searchable keys"));
            }
            if ids.is_empty() {
                return Err(format!("SPK id {spk_id}: no identifiers"));
            }
            total_keys = total_keys
                .checked_add(keys.len())
                .ok_or_else(|| "catalog key count overflow".to_string())?;
            total_ids = total_ids
                .checked_add(ids.len())
                .ok_or_else(|| "catalog id count overflow".to_string())?;
            if total_keys > MAX_INDEX_ENTRIES || total_ids > MAX_INDEX_ENTRIES {
                return Err("catalog index exceeds 50,000,000 entries".to_string());
            }
            records.push(Record {
                spk_id,
                legacy_id: draft.legacy_id,
                orbit_class,
                condition_code,
                name,
                elements: draft.elements,
                keys,
                ids,
            });
        }
        Ok(records)
    }
}

/// Normalizes a search key: trims leading/trailing ASCII spaces, collapses
/// internal ASCII space runs to one space, lowercases ASCII letters and keeps
/// non-ASCII bytes verbatim. Returns `None` for empty/control-only input.
#[must_use]
pub fn normalize_key(raw: &str) -> Option<String> {
    let trimmed = raw.trim_matches(' ');
    if trimmed.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(trimmed.len());
    let mut pending_space = false;
    for ch in trimmed.chars() {
        let code = ch as u32;
        if code < 0x20 || code == 0x7f {
            return None;
        }
        if ch == ' ' {
            pending_space = true;
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        if ch.is_ascii_uppercase() {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

/// Rejects control characters in display names and trims ASCII spaces.
pub fn clean_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim_matches(' ');
    if trimmed.len() > MAX_STRING_LEN {
        return Err("display name exceeds 4096 bytes".to_string());
    }
    for ch in trimmed.chars() {
        let code = ch as u32;
        if code < 0x20 || code == 0x7f {
            return Err("display name contains a control character".to_string());
        }
    }
    Ok(trimmed.to_string())
}

/// Validates a display name that is already stored.
pub fn validate_display_name(name: &str) -> Result<(), String> {
    if name.len() > MAX_STRING_LEN {
        return Err("display name exceeds 4096 bytes".to_string());
    }
    if name.contains('\0') {
        return Err("display name contains NUL".to_string());
    }
    for ch in name.chars() {
        let code = ch as u32;
        if code < 0x20 || code == 0x7f {
            return Err("display name contains a control character".to_string());
        }
    }
    Ok(())
}

/// Extracts a numeric MPC designation such as `2060` if the field is purely
/// decimal digits.
#[must_use]
pub fn parse_mpc_number(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if trimmed.len() > 10 {
        return None;
    }
    let number: u32 = trimmed.parse().ok()?;
    if number == 0 { None } else { Some(number) }
}

/// Converts an MPC permanent number into the NAIF eight-digit primary SPK id
/// (`20_000_000 + number`).
pub fn primary_spk_id_for_number(number: u32) -> Result<i32, String> {
    if number == 0 {
        return Err("MPC number must be positive".to_string());
    }
    let value = 20_000_000_i64 + i64::from(number);
    i32::try_from(value).map_err(|_| format!("MPC number {number} overflows SPK id"))
}

/// Converts an MPC permanent number into the legacy seven-digit SPK id
/// (`2_000_000 + number`).
pub fn legacy_spk_id_for_number(number: u32) -> Result<i32, String> {
    if number == 0 {
        return Err("MPC number must be positive".to_string());
    }
    let value = 2_000_000_i64 + i64::from(number);
    i32::try_from(value).map_err(|_| format!("MPC number {number} overflows legacy id"))
}

/// Builds canonical metadata JSON for the catalog container.
///
/// `provenance` is the validated fetch manifest (or `None` for a manual
/// build); `source_date_epoch` fixes `fetched_at` when the manifest lacks it.
#[allow(clippy::too_many_arguments)]
pub fn build_metadata(
    provenance: Option<&json::Value>,
    source_date_epoch: Option<i64>,
    has_mpcorb: bool,
    has_sbdb: bool,
    record_count: usize,
    key_count: usize,
    id_count: usize,
    has_elements: bool,
    epoch_range: Option<(f64, f64)>,
) -> Result<String, String> {
    const MAX_METADATA_BYTES: usize = 1024 * 1024;
    let mut out = String::new();
    out.push('{');
    out.push_str("\"format_version\":6,\"term_schema\":9,");
    out.push_str("\"generator\":");
    json::write_json_string(&mut out, "xtask catalog build");
    out.push_str(",\"source\":");
    let source = provenance
        .and_then(|value| value.get("source"))
        .and_then(json::Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| match (has_mpcorb, has_sbdb) {
            (true, true) => "MPCORB (Minor Planet Center) + JPL Small-Body Database".to_string(),
            (true, false) => "MPCORB (Minor Planet Center)".to_string(),
            (false, true) => "JPL Small-Body Database".to_string(),
            (false, false) => "unknown".to_string(),
        });
    json::write_json_string(&mut out, &source);
    if let Some(license) = provenance
        .and_then(|value| value.get("license"))
        .and_then(json::Value::as_str)
    {
        out.push_str(",\"license\":");
        json::write_json_string(&mut out, license);
    }
    let fetched_at = provenance
        .and_then(|value| value.get("fetched_at"))
        .and_then(json::Value::as_str)
        .map(str::to_string)
        .or_else(|| source_date_epoch.map(format_rfc3339_utc));
    if let Some(fetched_at) = fetched_at {
        out.push_str(",\"fetched_at\":");
        json::write_json_string(&mut out, &fetched_at);
    }
    if let Some(upstream) = provenance.and_then(collect_upstream_hashes) {
        out.push_str(",\"upstream_sha256\":");
        upstream.write_json(&mut out);
    }
    out.push_str(",\"catalog\":{\"format\":\"OCTCAT1\",\"schema\":1");
    out.push_str(&format!(
        ",\"entries\":{record_count},\"keys\":{key_count},\"ids\":{id_count},\"has_elements\":{}",
        if has_elements { "true" } else { "false" }
    ));
    if let Some((start, end)) = epoch_range {
        out.push_str(&format!(",\"epoch_jd_tt\":[{start:?},{end:?}]"));
    }
    out.push('}');
    if let Some(provenance) = provenance {
        out.push_str(",\"provenance\":");
        provenance.write_json(&mut out);
    }
    out.push('}');
    if out.len() > MAX_METADATA_BYTES {
        return Err(format!(
            "container metadata is {} bytes, exceeds 1 MiB limit",
            out.len()
        ));
    }
    Ok(out)
}

fn collect_upstream_hashes(provenance: &json::Value) -> Option<json::Value> {
    if let Some(value) = provenance.get("upstream_sha256") {
        return Some(value.clone());
    }
    let sources = provenance.get("sources")?;
    let mut hashes = std::collections::BTreeSet::new();
    collect_hashes_from_value(sources, &mut hashes, 0);
    if hashes.is_empty() {
        None
    } else {
        Some(json::Value::Array(
            hashes
                .into_iter()
                .map(json::Value::String)
                .collect::<Vec<_>>(),
        ))
    }
}

fn collect_hashes_from_value(
    value: &json::Value,
    hashes: &mut std::collections::BTreeSet<String>,
    depth: usize,
) {
    if depth > 16 {
        return;
    }
    match value {
        json::Value::Object(entries) => {
            for (key, inner) in entries {
                if key == "sha256" {
                    if let Some(sha) = inner.as_str() {
                        if is_sha256_hex(sha) {
                            hashes.insert(sha.to_ascii_lowercase());
                        }
                    }
                } else {
                    collect_hashes_from_value(inner, hashes, depth + 1);
                }
            }
        }
        json::Value::Array(items) => {
            for item in items {
                collect_hashes_from_value(item, hashes, depth + 1);
            }
        }
        _ => {}
    }
}

fn is_sha256_hex(raw: &str) -> bool {
    raw.len() == 64 && raw.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Formats Unix seconds as `YYYY-MM-DDTHH:MM:SSZ`.
#[must_use]
pub fn format_rfc3339_utc(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let rem = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

/// Converts a Gregorian calendar date at 00:00 to Julian Date (TT).
#[must_use]
pub fn calendar_to_jd(year: i64, month: u32, day: u32) -> f64 {
    let (y, m) = if month <= 2 {
        (year - 1, i64::from(month) + 12)
    } else {
        (year, i64::from(month))
    };
    let a = y.div_euclid(100);
    let b = 2 - a + a.div_euclid(4);
    let jd_noon = (365.25 * (y + 4716) as f64).floor()
        + (30.6001 * (m + 1) as f64).floor()
        + day as f64
        + b as f64
        - 1524.0;
    jd_noon - 0.5
}

/// Decodes an MPC packed epoch (`K2669` = 2026-06-09.0 TT) to JD TT.
pub fn decode_packed_epoch(raw: &str) -> Result<f64, String> {
    let bytes = raw.trim().as_bytes();
    if bytes.len() != 5 {
        return Err(format!("invalid packed MPC epoch '{raw}'"));
    }
    let century = match bytes[0] {
        b'I' => 1800_i64,
        b'J' => 1900_i64,
        b'K' => 2000_i64,
        b'L' => 2100_i64,
        _ => {
            return Err(format!(
                "invalid century letter in packed MPC epoch '{raw}'"
            ));
        }
    };
    if !bytes[1].is_ascii_digit() || !bytes[2].is_ascii_digit() {
        return Err(format!("invalid year in packed MPC epoch '{raw}'"));
    }
    let year = century + i64::from((bytes[1] - b'0') * 10 + (bytes[2] - b'0'));
    let month = match bytes[3] {
        b'1'..=b'9' => u32::from(bytes[3] - b'0'),
        b'A' => 10,
        b'B' => 11,
        b'C' => 12,
        _ => return Err(format!("invalid month in packed MPC epoch '{raw}'")),
    };
    let day = match bytes[4] {
        b'1'..=b'9' => u32::from(bytes[4] - b'0'),
        b'A'..=b'V' => 10 + u32::from(bytes[4] - b'A'),
        _ => return Err(format!("invalid day in packed MPC epoch '{raw}'")),
    };
    let max_day = days_in_month(year, month);
    if day == 0 || day > max_day {
        return Err(format!("day out of range in packed MPC epoch '{raw}'"));
    }
    Ok(calendar_to_jd(year, month, day))
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_ascii_keys_and_preserves_non_ascii() {
        assert_eq!(normalize_key("  Chiron  ").as_deref(), Some("chiron"));
        assert_eq!(
            normalize_key("2060   Chiron").as_deref(),
            Some("2060 chiron")
        );
        assert_eq!(
            normalize_key("  (1)   Ceres ").as_deref(),
            Some("(1) ceres")
        );
        assert_eq!(normalize_key("  Éris  ").as_deref(), Some("Éris"));
        assert_eq!(normalize_key("   "), None);
        assert_eq!(normalize_key("bad\tname"), None);
        assert_eq!(normalize_key("bad\nname"), None);
    }

    #[test]
    fn decodes_packed_epochs() {
        assert!((decode_packed_epoch("K2669").expect("epoch") - 2_461_200.5).abs() < 1e-9);
        assert!((decode_packed_epoch("K155I").expect("epoch") - 2_457_160.5).abs() < 1e-9);
        assert!(decode_packed_epoch("K266").is_err());
        assert!(decode_packed_epoch("Z2669").is_err());
        assert!(decode_packed_epoch("K26A0").is_err());
        assert!(decode_packed_epoch("K26D9").is_err());
    }

    #[test]
    fn formats_rfc3339_utc() {
        assert_eq!(format_rfc3339_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_rfc3339_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    }
}
