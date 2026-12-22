//! JPL SBDB JSON/CSV adapter for catalog identities, aliases and elements.
//!
//! Accepted inputs:
//!
//! * real `sbdb.api` JSON responses: `{"object": {...}, "orbit": {...}}`
//!   (one object, an array of responses, `{"data": [...]}`, or
//!   `{"responses": [...]}` wrappers);
//! * `sbdb_query.api` JSON: `{"fields": [...], "data": [[...], ...]}`;
//! * flat JSON objects with `spkid`/`pdes`/`des`/`full_name`/`name`/
//!   `orbit_class`/`epoch`/`e`/`a`/`i`/`om`/`w`/`ma`/`n`/`condition_code`/
//!   `aliases`/`alt_des`/`legacy_id` fields;
//! * CSV with a header row containing the same flat field names.
//!
//! Aliases are taken only from source fields (`aliases`/`alias`/`alt-des`/
//! `alt_des`/`des_alt`/`alt_names`/`alternate_designations`) and from
//! parenthetical designations or name components present in `fullname`/
//! `shortname`/`name`. Angular elements (degrees) are converted to radians
//! and mean motion from degrees/day to radians/day; epochs are JD TT/TDB.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::catalog::json::{self, Value};
use crate::catalog::model::{
    CatalogBuilder, Draft, Elements, id_kind, key_kind, legacy_spk_id_for_number, orbit_class,
    parse_mpc_number, primary_spk_id_for_number, priority,
};

/// Maximum accepted SBDB input size (bytes).
pub const MAX_SBDB_FILE_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum number of CSV columns.
pub const MAX_CSV_COLUMNS: usize = 256;
/// Maximum CSV row length (bytes).
pub const MAX_CSV_ROW_BYTES: usize = 65_536;
/// Maximum CSV field length (bytes).
pub const MAX_CSV_FIELD_BYTES: usize = 4096;

/// Parses an SBDB file (JSON or CSV) into the builder.
pub fn parse_file(path: &Path, builder: &mut CatalogBuilder) -> Result<(), String> {
    let bytes = read_file_limited(path, MAX_SBDB_FILE_BYTES)?;
    if bytes.is_empty() {
        return Err(format!("{}: SBDB input is empty", path.display()));
    }
    let first = bytes
        .iter()
        .copied()
        .find(|byte| !matches!(byte, b' ' | b'\n' | b'\r' | b'\t'))
        .ok_or_else(|| format!("{}: SBDB input is blank", path.display()))?;
    if first == b'{' || first == b'[' {
        let root = json::parse(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;
        parse_json_root(&root, builder).map_err(|error| format!("{}: {error}", path.display()))
    } else {
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| format!("{}: SBDB CSV is not valid UTF-8", path.display()))?;
        parse_csv(text, builder).map_err(|error| format!("{}: {error}", path.display()))
    }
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

/// Parses an already decoded SBDB JSON root value.
pub fn parse_json_root(root: &Value, builder: &mut CatalogBuilder) -> Result<(), String> {
    match root {
        Value::Array(items) => {
            for item in items {
                process_json_item(item, builder)?;
            }
            Ok(())
        }
        Value::Object(_) => {
            if let (Some(Value::Array(fields)), Some(Value::Array(rows))) =
                (root.get("fields"), root.get("data"))
            {
                return parse_query_rows(fields, rows, builder);
            }
            if let Some(Value::Array(items)) = root.get("responses") {
                for item in items {
                    process_json_item(item, builder)?;
                }
                return Ok(());
            }
            if let Some(Value::Array(items)) = root.get("data") {
                for item in items {
                    process_json_item(item, builder)?;
                }
                return Ok(());
            }
            if let Some(Value::Array(items)) = root.get("objects") {
                for item in items {
                    process_json_item(item, builder)?;
                }
                return Ok(());
            }
            process_json_item(root, builder)
        }
        _ => Err("SBDB JSON root must be an object or array".to_string()),
    }
}

fn parse_query_rows(
    fields: &[Value],
    rows: &[Value],
    builder: &mut CatalogBuilder,
) -> Result<(), String> {
    let mut names = Vec::with_capacity(fields.len());
    for field in fields {
        let name = field
            .as_str()
            .ok_or_else(|| "SBDB query API field name must be a string".to_string())?;
        names.push(name.to_string());
    }
    for (row_index, row) in rows.iter().enumerate() {
        let columns = row
            .as_array()
            .ok_or_else(|| format!("SBDB query API row {row_index} is not an array"))?;
        if columns.len() != names.len() {
            return Err(format!(
                "SBDB query API row {row_index} has {} columns, expected {}",
                columns.len(),
                names.len()
            ));
        }
        let mut entries = Vec::with_capacity(names.len());
        for (name, value) in names.iter().zip(columns) {
            entries.push((name.clone(), value.clone()));
        }
        process_json_item(&Value::Object(entries), builder)?;
    }
    Ok(())
}

fn process_json_item(item: &Value, builder: &mut CatalogBuilder) -> Result<(), String> {
    if !matches!(item, Value::Object(_)) {
        return Err("SBDB item must be a JSON object".to_string());
    }
    if let Some(Value::Array(responses)) = item.get("responses") {
        for response in responses {
            process_json_item(response, builder)?;
        }
        return Ok(());
    }
    let extracted = extract_item(item)?;
    let has_elements = extracted.elements.is_some();
    match draft_from_extracted(extracted)? {
        Some(draft) => {
            if !has_elements {
                builder.sbdb_without_elements += 1;
            }
            builder.merge_sbdb(draft)
        }
        None => {
            builder.sbdb_skipped_without_id += 1;
            Ok(())
        }
    }
}

struct Extracted {
    spk_id: Option<i32>,
    legacy_id: Option<i32>,
    spk_alt: Vec<i32>,
    des: Option<String>,
    pdes: Option<String>,
    name: Option<String>,
    full_name: Option<String>,
    orbit_class: Option<u8>,
    condition_code: Option<u8>,
    elements: Option<Elements>,
    aliases: Vec<String>,
}

fn extract_item(item: &Value) -> Result<Extracted, String> {
    let object = match item.get("object") {
        Some(value @ Value::Object(_)) => value,
        Some(Value::Null) | None => item,
        Some(_) => return Err("SBDB 'object' field must be an object or null".to_string()),
    };
    let orbit = match item.get("orbit") {
        Some(value @ Value::Object(_)) => Some(value),
        Some(Value::Null) | None => None,
        Some(_) => return Err("SBDB 'orbit' field must be an object or null".to_string()),
    };
    let mut sources: Vec<&Value> = vec![object];
    if let Some(orbit) = orbit {
        sources.push(orbit);
    }
    if !std::ptr::eq(object, item) {
        sources.push(item);
    }

    let spk_id = optional_i32(&sources, &["spkid", "spk_id", "naif_id"])?;
    let legacy_id = optional_i32(&sources, &["legacy_id", "legacyid", "spkid_legacy"])?;
    let mut spk_alt = Vec::new();
    for key in ["spkid_alt", "spk_id_alt", "naif_id_alt"] {
        if let Some(value) = optional_i32(&sources, &[key])? {
            spk_alt.push(value);
        }
    }
    let des = optional_scalar(&sources, &["des", "designation", "pdes"])?;
    let pdes = optional_scalar(&sources, &["pdes"])?;
    let full_name = optional_string(&sources, &["fullname", "full_name"])?;
    let short_name = optional_string(&sources, &["shortname", "short_name", "name"])?;
    let name = short_name.clone().or_else(|| full_name.clone());
    let mut orbit_class_value = None;
    for key in [
        "orbit_class",
        "orbit_class_name",
        "orbit_class_code",
        "class",
        "class_name",
        "class_code",
    ] {
        if let Some(value) = find_value(&sources, key) {
            if !matches!(value, Value::Null) {
                orbit_class_value = map_orbit_class(value)?;
                if orbit_class_value.is_some() {
                    break;
                }
            }
        }
    }
    let condition_code = optional_condition(&sources, &["condition_code", "cond_code"])?;
    let mut aliases = Vec::new();
    for key in [
        "aliases",
        "alias",
        "alt-des",
        "alt_des",
        "des_alt",
        "alt_names",
        "alternate_designations",
        "other_designations",
    ] {
        if let Some(value) = find_value(&sources, key) {
            collect_aliases(value, &mut aliases)?;
        }
    }
    if let Some(full) = &full_name {
        for inner in parenthetical_parts(full) {
            aliases.push(inner.to_string());
        }
    }
    let elements = extract_elements(&sources, orbit, item)?;
    Ok(Extracted {
        spk_id,
        legacy_id,
        spk_alt,
        des,
        pdes,
        name,
        full_name,
        orbit_class: orbit_class_value,
        condition_code,
        elements,
        aliases,
    })
}

fn draft_from_extracted(extracted: Extracted) -> Result<Option<Draft>, String> {
    let number = extracted
        .des
        .as_deref()
        .and_then(parse_mpc_number)
        .or_else(|| {
            extracted
                .full_name
                .as_deref()
                .and_then(|full| full.split_whitespace().next())
                .and_then(parse_mpc_number)
        });
    let spk_id = match extracted.spk_id {
        Some(id) if id > 0 => id,
        Some(_) => return Ok(None),
        None => match number {
            Some(number) => primary_spk_id_for_number(number)?,
            None => return Ok(None),
        },
    };
    let legacy_id = match extracted.legacy_id {
        Some(id) if id > 0 => id,
        Some(_) => 0,
        None => match number {
            Some(number) => legacy_spk_id_for_number(number)?,
            None => 0,
        },
    };
    let mut draft = Draft::new(spk_id, extracted.orbit_class)?;
    if legacy_id != 0 {
        draft.legacy_id = legacy_id;
    }
    if let Some(code) = extracted.condition_code {
        draft = draft.with_condition(code)?;
    }
    if let Some(name) = &extracted.name {
        draft.set_name(name)?;
    } else if let Some(des) = &extracted.des {
        draft.set_name(des)?;
    }
    draft.elements = extracted.elements;
    if let Some(elements) = &draft.elements {
        elements.validate()?;
    }

    if let Some(name) = &extracted.name {
        draft.add_key(name, key_kind::NAME, priority::NAME_PRIMARY)?;
    }
    if let Some(full) = &extracted.full_name {
        if extracted.name.as_deref() != Some(full.as_str()) {
            draft.add_key(full, key_kind::NAME, priority::NAME_DERIVED)?;
        }
        let base = full.split('(').next().unwrap_or(full).trim();
        if !base.is_empty() {
            draft.add_key(base, key_kind::NAME, priority::NAME_DERIVED)?;
        }
        for inner in parenthetical_parts(full) {
            draft.add_key(inner, key_kind::DESIGNATION, priority::DESIGNATION)?;
        }
    }
    if let Some(des) = &extracted.des {
        draft.add_key(des, key_kind::DESIGNATION, priority::DESIGNATION)?;
    }
    if let Some(pdes) = &extracted.pdes {
        if extracted.des.as_deref() != Some(pdes.as_str()) {
            let kind = if pdes.len() == 7 && pdes.bytes().any(|byte| byte.is_ascii_alphabetic()) {
                key_kind::PACKED_MPC
            } else {
                key_kind::DESIGNATION
            };
            draft.add_key(pdes, kind, priority::PACKED_MPC)?;
        }
    }
    if let Some(name) = &extracted.name {
        if let Some(rest) = name_body(name) {
            draft.add_key(rest, key_kind::NAME, priority::NAME_DERIVED)?;
        }
    }
    if let Some(number) = number {
        if let Ok(mpc_id) = i32::try_from(number) {
            draft.add_key(&number.to_string(), key_kind::DESIGNATION, priority::NUMBER)?;
            draft.add_id(mpc_id, id_kind::MPC, priority::ID_MPC)?;
        }
    }
    for alias in &extracted.aliases {
        draft.add_key(alias, key_kind::ALIAS, priority::ALIAS)?;
    }
    draft.add_id(spk_id, id_kind::PRIMARY_SPK, priority::ID_PRIMARY)?;
    if legacy_id != 0 {
        draft.add_id(legacy_id, id_kind::LEGACY_SPK, priority::ID_LEGACY)?;
    }
    for alt in extracted.spk_alt {
        if alt > 0 {
            draft.add_id(alt, id_kind::OTHER, priority::ID_OTHER)?;
        }
    }
    Ok(Some(draft))
}

fn name_body(name: &str) -> Option<&str> {
    let trimmed = name.trim();
    let mut rest = trimmed;
    let bytes = rest.as_bytes();
    let digit_count = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digit_count == 0 {
        return None;
    }
    rest = rest.get(digit_count..)?;
    let rest = rest.strip_prefix(' ')?.trim_start();
    if rest.is_empty() {
        return None;
    }
    Some(rest.split(" (").next().unwrap_or(rest).trim())
}

fn parenthetical_parts(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('(') {
        let after = &rest[start + 1..];
        let Some(end) = after.find(')') else {
            break;
        };
        let inner = after[..end].trim();
        if !inner.is_empty() {
            out.push(inner);
        }
        rest = &after[end + 1..];
    }
    out
}

fn find_value<'a>(sources: &[&'a Value], key: &str) -> Option<&'a Value> {
    for source in sources {
        if let Some(value) = source.get(key) {
            if !matches!(value, Value::Null) {
                return Some(value);
            }
        }
    }
    None
}

fn optional_string(sources: &[&Value], keys: &[&str]) -> Result<Option<String>, String> {
    for key in keys {
        if let Some(value) = find_value(sources, key) {
            return value_as_string(value, key).map(Some);
        }
    }
    Ok(None)
}

fn optional_scalar(sources: &[&Value], keys: &[&str]) -> Result<Option<String>, String> {
    for key in keys {
        if let Some(value) = find_value(sources, key) {
            let text = value
                .as_scalar_string()
                .ok_or_else(|| format!("SBDB field '{key}' must be a string or number"))?;
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            return Ok(Some(trimmed.to_string()));
        }
    }
    Ok(None)
}

fn value_as_string(value: &Value, what: &str) -> Result<String, String> {
    let text = value
        .as_str()
        .ok_or_else(|| format!("SBDB field '{what}' must be a string"))?;
    Ok(text.to_string())
}

fn optional_i32(sources: &[&Value], keys: &[&str]) -> Result<Option<i32>, String> {
    for key in keys {
        if let Some(value) = find_value(sources, key) {
            let raw = value
                .as_scalar_string()
                .ok_or_else(|| format!("SBDB field '{key}' must be an id"))?
                .trim();
            if raw.is_empty() {
                continue;
            }
            let parsed: i64 = raw
                .parse()
                .map_err(|_| format!("SBDB field '{key}' is not an integer"))?;
            if parsed <= 0 || parsed > i64::from(i32::MAX) {
                return Err(format!("SBDB field '{key}' is outside positive i32 range"));
            }
            return Ok(Some(parsed as i32));
        }
    }
    Ok(None)
}

fn optional_condition(sources: &[&Value], keys: &[&str]) -> Result<Option<u8>, String> {
    for key in keys {
        if let Some(value) = find_value(sources, key) {
            let raw = value
                .as_scalar_string()
                .ok_or_else(|| format!("SBDB field '{key}' must be a string or number"))?
                .trim();
            if raw.is_empty() {
                return Ok(Some(255));
            }
            let parsed: i64 = raw
                .parse()
                .map_err(|_| format!("SBDB field '{key}' is not an integer"))?;
            if !(0..=9).contains(&parsed) && parsed != 255 {
                return Err(format!("SBDB field '{key}' condition code out of range"));
            }
            return Ok(Some(parsed as u8));
        }
    }
    Ok(None)
}

fn collect_aliases(value: &Value, out: &mut Vec<String>) -> Result<(), String> {
    match value {
        Value::Null => Ok(()),
        Value::String(text) => {
            for part in text.split([';', '|']) {
                let trimmed = part.trim();
                if !trimmed.is_empty() {
                    out.push(trimmed.to_string());
                }
            }
            Ok(())
        }
        Value::Array(items) => {
            for item in items {
                let text = item
                    .as_str()
                    .ok_or_else(|| "SBDB alias entries must be strings".to_string())?;
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    out.push(trimmed.to_string());
                }
            }
            Ok(())
        }
        _ => Err("SBDB aliases field must be a string or array of strings".to_string()),
    }
}

fn map_orbit_class(value: &Value) -> Result<Option<u8>, String> {
    match value {
        Value::Null => Ok(None),
        Value::String(token) => Ok(Some(class_from_token(token))),
        Value::Object(_) => {
            for key in ["code", "name", "class"] {
                if let Some(inner) = value.get(key) {
                    if let Some(token) = inner.as_str() {
                        let class = class_from_token(token);
                        if class != orbit_class::OTHER {
                            return Ok(Some(class));
                        }
                    }
                }
            }
            Ok(Some(orbit_class::OTHER))
        }
        _ => Err("SBDB orbit_class must be a string, object or null".to_string()),
    }
}

fn class_from_token(raw: &str) -> u8 {
    let token = raw.trim().to_ascii_uppercase();
    if token.is_empty() {
        return orbit_class::OTHER;
    }
    if token.contains("CENTAUR") || token == "CEN" {
        return orbit_class::CENTAUR;
    }
    if token.contains("TRANS-NEPTUNIAN")
        || token.contains("KUIPER")
        || token.contains("PLUTINO")
        || token.contains("CUBEWANO")
        || token.contains("SCATTERED")
        || matches!(
            token.as_str(),
            "TNO" | "CUB" | "PLU" | "SDO" | "DAM" | "DDO"
        )
    {
        return orbit_class::TNO;
    }
    if token.contains("COMET")
        || matches!(
            token.as_str(),
            "COM" | "JFC" | "HTC" | "HYP" | "PAR" | "ENC"
        )
    {
        return orbit_class::COMET;
    }
    if token.contains("ASTEROID")
        || matches!(
            token.as_str(),
            "AST"
                | "MBA"
                | "IMB"
                | "OMB"
                | "MCA"
                | "APO"
                | "AMO"
                | "ATE"
                | "ATI"
                | "IEO"
                | "HYA"
                | "HIL"
                | "PHO"
                | "TRO"
                | "TJN"
                | "AST?"
        )
    {
        return orbit_class::ASTEROID;
    }
    orbit_class::OTHER
}

fn extract_elements(
    sources: &[&Value],
    orbit: Option<&Value>,
    item: &Value,
) -> Result<Option<Elements>, String> {
    let mut raw: BTreeMap<String, (f64, Option<String>)> = BTreeMap::new();
    let mut collect_container = |container: &Value| -> Result<(), String> {
        if let Some(value) = container.get("elements") {
            match value {
                Value::Null => {}
                Value::Array(items) => {
                    for item in items {
                        if let Value::Object(_) = item {
                            let name = item
                                .get("name")
                                .or_else(|| item.get("label"))
                                .and_then(Value::as_str)
                                .ok_or_else(|| "SBDB element entry lacks name".to_string())?;
                            let value = item
                                .get("value")
                                .ok_or_else(|| "SBDB element entry lacks value".to_string())?;
                            let number = value_as_f64(value, name)?;
                            let units = item
                                .get("units")
                                .and_then(Value::as_str)
                                .map(str::to_string);
                            raw.insert(normalize_element_name(name), (number, units));
                        } else {
                            return Err("SBDB elements array entries must be objects".to_string());
                        }
                    }
                }
                Value::Object(_) => {
                    for (name, value) in value.as_object().unwrap_or(&[]) {
                        let (number, units) = match value {
                            Value::Object(_) => {
                                let number = value
                                    .get("value")
                                    .ok_or_else(|| "SBDB element entry lacks value".to_string())?;
                                let number = value_as_f64(number, name)?;
                                let units = value
                                    .get("units")
                                    .and_then(Value::as_str)
                                    .map(str::to_string);
                                (number, units)
                            }
                            _ => (value_as_f64(value, name)?, None),
                        };
                        raw.insert(normalize_element_name(name), (number, units));
                    }
                }
                _ => return Err("SBDB elements field must be an array, object or null".to_string()),
            }
        }
        for key in ["e", "a", "i", "om", "node", "w", "peri", "ma", "m", "n"] {
            if let Some(value) = container.get(key) {
                if matches!(value, Value::Null) {
                    continue;
                }
                let number = value_as_f64(value, key)?;
                raw.insert(normalize_element_name(key), (number, None));
            }
        }
        Ok(())
    };
    collect_container(item)?;
    if let Some(orbit) = orbit {
        collect_container(orbit)?;
    }
    for source in sources {
        if !std::ptr::eq(*source, item) && orbit.is_none_or(|orbit| !std::ptr::eq(*source, orbit)) {
            collect_container(source)?;
        }
    }
    let epoch_value = find_value(sources, "epoch");
    let Some(epoch_value) = epoch_value else {
        return Ok(None);
    };
    let epoch = value_as_f64(epoch_value, "epoch")?;
    let get = |name: &str| raw.get(name).map(|(value, _)| *value);
    let Some(e) = get("e") else {
        return Ok(None);
    };
    let Some(a) = get("a") else {
        return Ok(None);
    };
    let Some(i_raw) = raw.get("i") else {
        return Ok(None);
    };
    let Some(om_raw) = raw.get("om") else {
        return Ok(None);
    };
    let Some(w_raw) = raw.get("w") else {
        return Ok(None);
    };
    let Some(ma_raw) = raw.get("ma") else {
        return Ok(None);
    };
    let Some(n_raw) = raw.get("n") else {
        return Ok(None);
    };
    let elements = Elements {
        epoch_jd_tt: epoch,
        semi_major_axis_au: a,
        eccentricity: e,
        inclination_rad: angle_to_radians(i_raw.0, i_raw.1.as_deref()),
        ascending_node_rad: angle_to_radians(om_raw.0, om_raw.1.as_deref()),
        arg_periapsis_rad: angle_to_radians(w_raw.0, w_raw.1.as_deref()),
        mean_anomaly_rad: angle_to_radians(ma_raw.0, ma_raw.1.as_deref()),
        mean_motion_rad_day: motion_to_radians_day(n_raw.0, n_raw.1.as_deref()),
    };
    elements.validate()?;
    Ok(Some(elements))
}

fn normalize_element_name(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "node" | "ascending node" | "longitude of the ascending node" => "om".to_string(),
        "peri" | "perihelion" | "argument of perihelion" | "arg_periapsis" => "w".to_string(),
        "ma" | "m" | "mean anomaly" => "ma".to_string(),
        "eccentricity" => "e".to_string(),
        "semi-major axis" | "semimajor axis" | "semi_major_axis" => "a".to_string(),
        "inclination" => "i".to_string(),
        "mean motion" | "n" => "n".to_string(),
        "epoch" => "epoch".to_string(),
        other => other.to_string(),
    }
}

fn value_as_f64(value: &Value, what: &str) -> Result<f64, String> {
    let raw = value
        .as_scalar_string()
        .ok_or_else(|| format!("SBDB element '{what}' must be a string or number"))?
        .trim();
    let parsed: f64 = raw
        .parse()
        .map_err(|_| format!("SBDB element '{what}' is not a number"))?;
    if !parsed.is_finite() {
        return Err(format!("SBDB element '{what}' is not finite"));
    }
    Ok(parsed)
}

fn angle_to_radians(value: f64, units: Option<&str>) -> f64 {
    match units.map(|units| units.trim().to_ascii_lowercase()) {
        Some(units) if units.contains("rad") && !units.contains("deg") => value,
        _ => value.to_radians(),
    }
}

fn motion_to_radians_day(value: f64, units: Option<&str>) -> f64 {
    match units.map(|units| units.trim().to_ascii_lowercase()) {
        Some(units) if units.contains("rad") && !units.contains("deg") => value,
        _ => value.to_radians(),
    }
}

/// Parses flat SBDB CSV with a header row.
pub fn parse_csv(text: &str, builder: &mut CatalogBuilder) -> Result<(), String> {
    let mut rows = CsvRows::new(text);
    let Some(header) = rows.next_row()? else {
        return Err("empty SBDB CSV".to_string());
    };
    if header.is_empty() || header.iter().all(|cell| cell.trim().is_empty()) {
        return Err("SBDB CSV has an empty header".to_string());
    }
    if header.len() > MAX_CSV_COLUMNS {
        return Err(format!(
            "SBDB CSV has {} columns, exceeds {MAX_CSV_COLUMNS}",
            header.len()
        ));
    }
    let mut names = Vec::with_capacity(header.len());
    let mut seen = std::collections::BTreeSet::new();
    for cell in &header {
        let name = cell
            .trim_start_matches('\u{feff}')
            .trim()
            .to_ascii_lowercase();
        if name.is_empty() {
            return Err("SBDB CSV has an empty header column".to_string());
        }
        if !seen.insert(name.clone()) {
            return Err(format!("SBDB CSV has duplicate header '{name}'"));
        }
        names.push(name);
    }
    let has_identity = names.iter().any(|name| {
        matches!(
            name.as_str(),
            "spkid" | "spk_id" | "des" | "pdes" | "full_name" | "fullname" | "name" | "shortname"
        )
    });
    if !has_identity {
        return Err("SBDB CSV header must contain spkid, des/pdes, full_name or name".to_string());
    }
    let mut line = 1_usize;
    while let Some(row) = rows.next_row()? {
        line += 1;
        if row.len() != names.len() {
            // Tolerate a completely empty trailing line only.
            if row.len() == 1 && row[0].is_empty() {
                continue;
            }
            return Err(format!(
                "SBDB CSV row {line} has {} columns, expected {}",
                row.len(),
                names.len()
            ));
        }
        let mut entries = Vec::new();
        for (name, cell) in names.iter().zip(row) {
            let cell = cell.trim();
            if !cell.is_empty() {
                entries.push((name.clone(), Value::String(cell.to_string())));
            }
        }
        let item = Value::Object(entries);
        let extracted = extract_item(&item).map_err(|error| format!("CSV row {line}: {error}"))?;
        let has_elements = extracted.elements.is_some();
        match draft_from_extracted(extracted).map_err(|error| format!("CSV row {line}: {error}"))? {
            Some(draft) => {
                if !has_elements {
                    builder.sbdb_without_elements += 1;
                }
                builder
                    .merge_sbdb(draft)
                    .map_err(|error| format!("CSV row {line}: {error}"))?;
            }
            None => builder.sbdb_skipped_without_id += 1,
        }
    }
    Ok(())
}

struct CsvRows<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> CsvRows<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            bytes: text.as_bytes(),
            pos: 0,
        }
    }

    fn next_row(&mut self) -> Result<Option<Vec<String>>, String> {
        if self.pos >= self.bytes.len() {
            return Ok(None);
        }
        let mut row = Vec::new();
        let mut field = Vec::new();
        let mut quoted = false;
        let mut field_started = false;
        let mut row_bytes = 0_usize;
        loop {
            let Some(byte) = self.bytes.get(self.pos).copied() else {
                if quoted {
                    return Err("unterminated quoted CSV field".to_string());
                }
                if field_started || !row.is_empty() {
                    let text = String::from_utf8(field.clone())
                        .map_err(|_| "CSV field is not valid UTF-8".to_string())?;
                    row.push(text);
                }
                self.pos += 1;
                return Ok(Some(row));
            };
            self.pos += 1;
            row_bytes += 1;
            if row_bytes > MAX_CSV_ROW_BYTES {
                return Err(format!("CSV row exceeds {MAX_CSV_ROW_BYTES} bytes"));
            }
            if quoted {
                if byte == b'"' {
                    if self.bytes.get(self.pos) == Some(&b'"') {
                        self.pos += 1;
                        if field.len() >= MAX_CSV_FIELD_BYTES {
                            return Err(format!("CSV field exceeds {MAX_CSV_FIELD_BYTES} bytes"));
                        }
                        field.push(b'"');
                    } else {
                        quoted = false;
                    }
                } else {
                    if field.len() >= MAX_CSV_FIELD_BYTES {
                        return Err(format!("CSV field exceeds {MAX_CSV_FIELD_BYTES} bytes"));
                    }
                    field.push(byte);
                }
                continue;
            }
            match byte {
                b'"' if field.is_empty() && !field_started => {
                    quoted = true;
                    field_started = true;
                }
                b',' => {
                    let text = String::from_utf8(std::mem::take(&mut field))
                        .map_err(|_| "CSV field is not valid UTF-8".to_string())?;
                    row.push(text);
                    field_started = false;
                    if row.len() > MAX_CSV_COLUMNS {
                        return Err(format!("CSV has more than {MAX_CSV_COLUMNS} columns"));
                    }
                }
                b'\n' => {
                    if field.last() == Some(&b'\r') {
                        field.pop();
                    }
                    let text = String::from_utf8(field.clone())
                        .map_err(|_| "CSV field is not valid UTF-8".to_string())?;
                    row.push(text);
                    if row.len() > MAX_CSV_COLUMNS {
                        return Err(format!("CSV has more than {MAX_CSV_COLUMNS} columns"));
                    }
                    return Ok(Some(row));
                }
                b'\r' => {
                    if self.bytes.get(self.pos) == Some(&b'\n') {
                        self.pos += 1;
                    }
                    let text = String::from_utf8(field.clone())
                        .map_err(|_| "CSV field is not valid UTF-8".to_string())?;
                    row.push(text);
                    if row.len() > MAX_CSV_COLUMNS {
                        return Err(format!("CSV has more than {MAX_CSV_COLUMNS} columns"));
                    }
                    return Ok(Some(row));
                }
                byte if byte < 0x20 || byte == 0x7f => {
                    return Err("control character in unquoted CSV field".to_string());
                }
                _ => {
                    if field.len() >= MAX_CSV_FIELD_BYTES {
                        return Err(format!("CSV field exceeds {MAX_CSV_FIELD_BYTES} bytes"));
                    }
                    field.push(byte);
                    field_started = true;
                }
            }
        }
    }
}
