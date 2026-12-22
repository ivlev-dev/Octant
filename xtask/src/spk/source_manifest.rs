//! Strict, dependency-free reader for Horizons source manifest JSON.
//!
//! The converter accepts an optional `--source-manifest manifest.json` sidecar
//! produced by `scripts/fetch-horizons-spk.sh`. The manifest is untrusted input:
//! it is bounded in size, parsed iteratively without recursion beyond a fixed
//! depth, rejects duplicate keys and non-finite numbers, and only a fixed set of
//! provenance fields is copied into the container metadata.

use std::collections::BTreeSet;

/// Maximum accepted source manifest size (1 MiB, matching the metadata limit).
pub const MAX_SOURCE_MANIFEST_BYTES: usize = 1024 * 1024;
/// Maximum JSON nesting depth accepted in a source manifest.
pub const MAX_SOURCE_MANIFEST_DEPTH: usize = 32;
/// Maximum decoded length of one JSON string in a source manifest.
pub const MAX_JSON_STRING_LEN: usize = 65_536;
/// Maximum length of one raw JSON number token in a source manifest.
pub const MAX_JSON_NUMBER_LEN: usize = 128;
/// Maximum number of elements in one JSON array in a source manifest.
pub const MAX_JSON_ARRAY_ITEMS: usize = 65_536;
/// Maximum number of keys in one JSON object in a source manifest.
pub const MAX_JSON_OBJECT_KEYS: usize = 4_096;

/// Validated provenance extracted from a Horizons manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceManifest {
    /// Canonical JSON object (without outer braces) copied into container metadata.
    pub provenance_json: String,
    /// Canonical provenance fields (without outer braces) suitable for merging at
    /// the top level of the converter metadata (`coverage` is emitted separately
    /// from the actual bank validity window).
    pub canonical_json: String,
    /// Declared target, if present.
    pub target: Option<i64>,
    /// Declared center, if present.
    pub center: Option<i64>,
    /// Declared NAIF frame id, if present.
    pub frame_id: Option<i64>,
    /// Declared SPK type, if present.
    pub spk_type: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(entries) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Number(raw) if !raw.contains(['.', 'e', 'E']) => raw.parse().ok(),
            _ => None,
        }
    }

    fn write_json(&self, out: &mut String) {
        match self {
            Value::Null => out.push_str("null"),
            Value::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Value::Number(raw) => out.push_str(raw),
            Value::String(value) => write_json_string(out, value),
            Value::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    item.write_json(out);
                }
                out.push(']');
            }
            Value::Object(entries) => {
                out.push('{');
                for (index, (key, value)) in entries.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    write_json_string(out, key);
                    out.push(':');
                    value.write_json(out);
                }
                out.push('}');
            }
        }
    }

    fn to_json(&self) -> String {
        let mut out = String::new();
        self.write_json(&mut out);
        out
    }
}

fn write_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            ch if ch < '\u{20}' => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn skip_ws(&mut self) {
        while matches!(self.bytes.get(self.pos), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_SOURCE_MANIFEST_DEPTH {
            return Err("source manifest JSON is nested too deeply".to_string());
        }
        self.skip_ws();
        match self.peek() {
            Some(b'n') => {
                self.expect_literal(b"null")?;
                Ok(Value::Null)
            }
            Some(b't') => {
                self.expect_literal(b"true")?;
                Ok(Value::Bool(true))
            }
            Some(b'f') => {
                self.expect_literal(b"false")?;
                Ok(Value::Bool(false))
            }
            Some(b'"') => Ok(Value::String(self.parse_string()?)),
            Some(b'[') => self.parse_array(depth),
            Some(b'{') => self.parse_object(depth),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            Some(other) => Err(format!(
                "unexpected byte 0x{other:02x} in source manifest JSON"
            )),
            None => Err("unexpected end of source manifest JSON".to_string()),
        }
    }

    fn expect_literal(&mut self, literal: &[u8]) -> Result<(), String> {
        if self.bytes.get(self.pos..self.pos + literal.len()) == Some(literal) {
            self.pos += literal.len();
            Ok(())
        } else {
            Err("invalid literal in source manifest JSON".to_string())
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err("expected string in source manifest JSON".to_string());
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let Some(byte) = self.peek() else {
                return Err("unterminated string in source manifest JSON".to_string());
            };
            self.pos += 1;
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let Some(escape) = self.peek() else {
                        return Err("unterminated escape in source manifest JSON".to_string());
                    };
                    self.pos += 1;
                    let ch = match escape {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{08}',
                        b'f' => '\u{0c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let first = self.parse_hex4()?;
                            let code = if (0xD800..=0xDBFF).contains(&first) {
                                if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                    return Err(
                                        "lone high surrogate in source manifest JSON".to_string()
                                    );
                                }
                                self.pos += 2;
                                let second = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&second) {
                                    return Err(
                                        "invalid low surrogate in source manifest JSON".to_string()
                                    );
                                }
                                0x10000
                                    + ((u32::from(first) - 0xD800) << 10)
                                    + (u32::from(second) - 0xDC00)
                            } else if (0xDC00..=0xDFFF).contains(&first) {
                                return Err(
                                    "lone low surrogate in source manifest JSON".to_string()
                                );
                            } else {
                                u32::from(first)
                            };
                            char::from_u32(code)
                                .ok_or_else(|| "invalid Unicode escape".to_string())?
                        }
                        other => {
                            return Err(format!(
                                "invalid escape \\{} in source manifest JSON",
                                char::from(other)
                            ));
                        }
                    };
                    push_json_char(&mut out, ch)?;
                }
                0x00..=0x1f | 0x7f => {
                    return Err("control character in source manifest JSON string".to_string());
                }
                0x20..=0x7e => push_json_char(&mut out, char::from(byte))?,
                _ => {
                    // Copy one UTF-8 scalar from the original byte slice.
                    let start = self.pos - 1;
                    let width = utf8_width(byte);
                    let end = start + width;
                    let slice = self
                        .bytes
                        .get(start..end)
                        .ok_or_else(|| "truncated UTF-8 in source manifest JSON".to_string())?;
                    let text = std::str::from_utf8(slice)
                        .map_err(|_| "invalid UTF-8 in source manifest JSON".to_string())?;
                    for ch in text.chars() {
                        push_json_char(&mut out, ch)?;
                    }
                    self.pos = end;
                }
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| "truncated \\u escape in source manifest JSON".to_string())?;
        let text = std::str::from_utf8(slice)
            .map_err(|_| "invalid \\u escape in source manifest JSON".to_string())?;
        let value = u16::from_str_radix(text, 16)
            .map_err(|_| "invalid \\u escape in source manifest JSON".to_string())?;
        self.pos += 4;
        Ok(value)
    }

    fn parse_number(&mut self) -> Result<Value, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err("leading zero in source manifest JSON number".to_string());
                }
            }
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err("invalid number in source manifest JSON".to_string()),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("invalid fraction in source manifest JSON".to_string());
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("invalid exponent in source manifest JSON".to_string());
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if self.pos - start > MAX_JSON_NUMBER_LEN {
            return Err(format!(
                "number token in source manifest JSON exceeds {MAX_JSON_NUMBER_LEN} bytes"
            ));
        }
        let raw = self
            .bytes
            .get(start..self.pos)
            .and_then(|slice| std::str::from_utf8(slice).ok())
            .ok_or_else(|| "invalid number in source manifest JSON".to_string())?;
        let numeric = raw
            .parse::<f64>()
            .map_err(|_| format!("invalid number '{raw}' in source manifest JSON"))?;
        if !numeric.is_finite() {
            return Err(format!(
                "non-finite or out-of-range number '{raw}' in source manifest JSON"
            ));
        }
        Ok(Value::Number(raw.to_string()))
    }

    fn parse_array(&mut self, depth: usize) -> Result<Value, String> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::Array(items));
        }
        loop {
            if items.len() >= MAX_JSON_ARRAY_ITEMS {
                return Err(format!(
                    "source manifest JSON array exceeds {MAX_JSON_ARRAY_ITEMS} items"
                ));
            }
            items.push(self.parse_value(depth + 1)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value::Array(items));
                }
                _ => return Err("expected ',' or ']' in source manifest JSON".to_string()),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<Value, String> {
        self.pos += 1; // '{'
        let mut entries: Vec<(String, Value)> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Object(entries));
        }
        loop {
            self.skip_ws();
            if entries.len() >= MAX_JSON_OBJECT_KEYS {
                return Err(format!(
                    "source manifest JSON object exceeds {MAX_JSON_OBJECT_KEYS} keys"
                ));
            }
            let key = self.parse_string()?;
            if !seen.insert(key.clone()) {
                return Err(format!("duplicate key '{key}' in source manifest JSON"));
            }
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err("expected ':' in source manifest JSON".to_string());
            }
            self.pos += 1;
            let value = self.parse_value(depth + 1)?;
            entries.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Value::Object(entries));
                }
                _ => return Err("expected ',' or '}' in source manifest JSON".to_string()),
            }
        }
    }
}

fn push_json_char(out: &mut String, ch: char) -> Result<(), String> {
    if ch < '\u{20}' || ch == '\u{7f}' {
        return Err("control character in source manifest JSON string".to_string());
    }
    if out.len() + ch.len_utf8() > MAX_JSON_STRING_LEN {
        return Err(format!(
            "string in source manifest JSON exceeds {MAX_JSON_STRING_LEN} bytes"
        ));
    }
    out.push(ch);
    Ok(())
}

fn utf8_width(first: u8) -> usize {
    if first < 0x80 {
        1
    } else if first >> 5 == 0b110 {
        2
    } else if first >> 4 == 0b1110 {
        3
    } else {
        4
    }
}

fn optional_string<'a>(root: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match root.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(format!(
            "source manifest field '{key}' must be a string or null"
        )),
    }
}

fn optional_integer(root: &Value, key: &str) -> Result<Option<i64>, String> {
    match root.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(_)) => root
            .get(key)
            .and_then(Value::as_i64)
            .map(Some)
            .ok_or_else(|| format!("source manifest field '{key}' must be an integer")),
        Some(_) => Err(format!("source manifest field '{key}' must be an integer")),
    }
}

fn optional_upstream_sha256(root: &Value) -> Result<Option<String>, String> {
    match root.get("upstream_sha256") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(Value::String(value.clone()).to_json())),
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::String(value) => values.push(Value::String(value.clone())),
                    _ => {
                        return Err(
                            "source manifest field 'upstream_sha256' array must contain only strings"
                                .to_string(),
                        );
                    }
                }
            }
            Ok(Some(Value::Array(values).to_json()))
        }
        Some(_) => Err(
            "source manifest field 'upstream_sha256' must be a string, an array of strings or null"
                .to_string(),
        ),
    }
}

fn push_hash(hashes: &mut Vec<String>, sha: &str) {
    if !sha.is_empty() && !hashes.iter().any(|existing| existing == sha) {
        hashes.push(sha.to_string());
    }
}

fn collect_hashes_from_value(value: &Value, hashes: &mut Vec<String>, depth: usize) {
    if depth > 16 {
        return;
    }
    match value {
        Value::Object(entries) => {
            for (key, inner) in entries {
                if key == "sha256" {
                    if let Value::String(sha) = inner {
                        push_hash(hashes, sha);
                    }
                } else {
                    collect_hashes_from_value(inner, hashes, depth + 1);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_hashes_from_value(item, hashes, depth + 1);
            }
        }
        _ => {}
    }
}

fn derive_upstream_sha256(root: &Value) -> Option<String> {
    let mut hashes = Vec::new();
    if let Some(Value::Array(chunks)) = root.get("chunks") {
        for chunk in chunks {
            if let Some(Value::String(sha)) = chunk.get("sha256") {
                push_hash(&mut hashes, sha);
            }
        }
    }
    if hashes.is_empty() {
        if let Some(sources) = root.get("sources") {
            collect_hashes_from_value(sources, &mut hashes, 0);
        }
    }
    if hashes.is_empty() {
        if let Some(responses) = root.get("responses") {
            collect_hashes_from_value(responses, &mut hashes, 0);
        }
    }
    if hashes.is_empty() {
        None
    } else {
        Some(Value::Array(hashes.into_iter().map(Value::String).collect::<Vec<_>>()).to_json())
    }
}

/// Parses and validates a Horizons source manifest.
pub fn parse(bytes: &[u8], manifest_sha256: &str) -> Result<SourceManifest, String> {
    if bytes.is_empty() {
        return Err("source manifest is empty".to_string());
    }
    if bytes.len() > MAX_SOURCE_MANIFEST_BYTES {
        return Err(format!(
            "source manifest is {} bytes, exceeds the {} byte limit",
            bytes.len(),
            MAX_SOURCE_MANIFEST_BYTES
        ));
    }
    let text =
        std::str::from_utf8(bytes).map_err(|_| "source manifest is not valid UTF-8".to_string())?;
    let mut parser = Parser::new(text.as_bytes());
    let root = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err("trailing data after source manifest JSON".to_string());
    }
    if !matches!(root, Value::Object(_)) {
        return Err("source manifest must be a JSON object".to_string());
    }
    let schema = optional_integer(&root, "schema")?;
    if schema != Some(1) {
        return Err(format!(
            "unsupported source manifest schema {schema:?}; expected 1"
        ));
    }
    let source = optional_string(&root, "source")?
        .ok_or_else(|| "source manifest is missing 'source'".to_string())?;
    let license = optional_string(&root, "license")?;
    let fetched_at = optional_string(&root, "fetched_at")?;
    let solution = optional_string(&root, "solution")?;
    let name = optional_string(&root, "name")?;
    let api_url = optional_string(&root, "api_url")?;
    let generator = optional_string(&root, "generator")?;
    if let Some(value) = root.get("model_pars") {
        if !matches!(
            value,
            Value::Null | Value::Object(_) | Value::Array(_) | Value::String(_)
        ) {
            return Err(
                "source manifest field 'model_pars' must be an object, string or null".to_string(),
            );
        }
    }
    if let Some(value) = root.get("coverage") {
        if !matches!(value, Value::Null | Value::Object(_)) {
            return Err("source manifest field 'coverage' must be an object or null".to_string());
        }
    }
    if let Some(value) = root.get("request") {
        if !matches!(value, Value::Null | Value::Object(_)) {
            return Err("source manifest field 'request' must be an object or null".to_string());
        }
    }
    let target = optional_integer(&root, "target")?;
    let center = optional_integer(&root, "center")?;
    let frame_id = optional_integer(&root, "frame_id")?;
    let spk_type = optional_integer(&root, "spk_type")?;
    if target.is_some_and(|value| !i32::try_from(value).is_ok()) {
        return Err("source manifest target is outside the i32 range".to_string());
    }
    if center.is_some_and(|value| !i32::try_from(value).is_ok()) {
        return Err("source manifest center is outside the i32 range".to_string());
    }
    if frame_id.is_some_and(|value| !i32::try_from(value).is_ok()) {
        return Err("source manifest frame_id is outside the i32 range".to_string());
    }
    if spk_type.is_some_and(|value| !i32::try_from(value).is_ok()) {
        return Err("source manifest spk_type is outside the i32 range".to_string());
    }
    let chunk_count = match root.get("chunks") {
        None => None,
        Some(Value::Array(items)) => Some(items.len()),
        Some(_) => return Err("source manifest field 'chunks' must be an array".to_string()),
    };
    let upstream_sha256 = match optional_upstream_sha256(&root)? {
        Some(value) => Some(value),
        None => derive_upstream_sha256(&root),
    };

    let mut fields: Vec<(&str, String)> = Vec::new();
    fields.push(("source", Value::String(source.to_string()).to_json()));
    if let Some(value) = name {
        fields.push(("name", Value::String(value.to_string()).to_json()));
    }
    if let Some(value) = &upstream_sha256 {
        fields.push(("upstream_sha256", value.clone()));
    }
    if let Some(value) = solution {
        fields.push(("solution", Value::String(value.to_string()).to_json()));
    }
    if let Some(value) = root.get("model_pars") {
        fields.push(("model_pars", value.to_json()));
    }
    if let Some(value) = license {
        fields.push(("license", Value::String(value.to_string()).to_json()));
    }
    if let Some(value) = root.get("coverage") {
        fields.push(("coverage", value.to_json()));
    }
    if let Some(value) = fetched_at {
        fields.push(("fetched_at", Value::String(value.to_string()).to_json()));
    }
    if let Some(value) = api_url {
        fields.push(("api_url", Value::String(value.to_string()).to_json()));
    }
    if let Some(value) = generator {
        fields.push(("generator", Value::String(value.to_string()).to_json()));
    }
    if let Some(value) = root.get("request") {
        fields.push(("request", value.to_json()));
    }
    if let Some(value) = target {
        fields.push(("target", Value::Number(value.to_string()).to_json()));
    }
    if let Some(value) = center {
        fields.push(("center", Value::Number(value.to_string()).to_json()));
    }
    if let Some(value) = frame_id {
        fields.push(("frame_id", Value::Number(value.to_string()).to_json()));
    }
    if let Some(value) = spk_type {
        fields.push(("spk_type", Value::Number(value.to_string()).to_json()));
    }
    if let Some(value) = chunk_count {
        fields.push(("chunk_count", Value::Number(value.to_string()).to_json()));
    }
    fields.push((
        "manifest_sha256",
        Value::String(manifest_sha256.to_string()).to_json(),
    ));

    let mut provenance_json = String::new();
    for (index, (key, value)) in fields.iter().enumerate() {
        if index > 0 {
            provenance_json.push(',');
        }
        write_json_string(&mut provenance_json, key);
        provenance_json.push(':');
        provenance_json.push_str(value);
    }
    let canonical_keys = [
        "source",
        "upstream_sha256",
        "solution",
        "model_pars",
        "license",
        "fetched_at",
        "target",
        "center",
    ];
    let mut canonical_json = String::new();
    let mut push_canonical = |key: &str, value: &str| {
        if !canonical_json.is_empty() {
            canonical_json.push(',');
        }
        write_json_string(&mut canonical_json, key);
        canonical_json.push(':');
        canonical_json.push_str(value);
    };
    for (key, value) in &fields {
        if canonical_keys.contains(key) {
            push_canonical(key, value);
        }
    }
    if let Some(value) = api_url {
        push_canonical("source_url", &Value::String(value.to_string()).to_json());
    }
    Ok(SourceManifest {
        provenance_json,
        canonical_json,
        target,
        center,
        frame_id,
        spk_type,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_minimal_horizons_manifest_and_extracts_provenance() {
        let text = r#"{
            "schema": 1,
            "source": "JPL Horizons",
            "target": 20002060,
            "center": 10,
            "frame_id": 1,
            "spk_type": 21,
            "name": "Chiron",
            "solution": "JPL#171",
            "model_pars": {"center_source": "DE-0441", "sb": "SB441-N16"},
            "license": "NASA/JPL",
            "coverage": {"start_jd": 2461041.5, "end_jd": 2461100.5},
            "fetched_at": "2026-12-22T11:21:20Z",
            "chunks": [{"file": "chunk-0001.bsp"}]
        }"#;
        let parsed = parse(text.as_bytes(), "abc").expect("manifest");
        assert_eq!(parsed.target, Some(20_002_060));
        assert_eq!(parsed.center, Some(10));
        assert_eq!(parsed.frame_id, Some(1));
        assert_eq!(parsed.spk_type, Some(21));
        assert!(parsed.provenance_json.contains("\"solution\":\"JPL#171\""));
        assert!(
            parsed
                .provenance_json
                .contains("\"model_pars\":{\"center_source\":\"DE-0441\",\"sb\":\"SB441-N16\"}")
        );
        assert!(parsed.provenance_json.contains("\"chunk_count\":1"));
        assert!(
            parsed
                .provenance_json
                .contains("\"manifest_sha256\":\"abc\"")
        );
    }

    #[test]
    fn rejects_malformed_duplicate_deep_and_oversized_manifests() {
        assert!(parse(b"", "x").is_err());
        assert!(parse(b"[]", "x").is_err());
        assert!(parse(br#"{"schema":1,"source":"x","source":"y"}"#, "x").is_err());
        assert!(parse(br#"{"schema":1,"source":"x"} trailing"#, "x").is_err());
        assert!(parse(br#"{"schema":2,"source":"x"}"#, "x").is_err());
        assert!(parse(br#"{"schema":1}"#, "x").is_err());
        assert!(parse(br#"{"schema":1,"source":"x","target":1.5}"#, "x").is_err());
        let deep = format!(
            "{{\"schema\":1,\"source\":\"x\",\"model_pars\":{}{}}}",
            "[".repeat(MAX_SOURCE_MANIFEST_DEPTH + 2),
            "]".repeat(MAX_SOURCE_MANIFEST_DEPTH + 2)
        );
        assert!(parse(deep.as_bytes(), "x").is_err());
        let oversized = vec![b' '; MAX_SOURCE_MANIFEST_BYTES + 1];
        assert!(parse(&oversized, "x").is_err());
        // Invalid UTF-8 and bad escapes/control characters.
        assert!(parse(b"{\"schema\":1,\"source\":\"\xff\"}", "x").is_err());
        assert!(parse(br#"{"schema":1,"source":"\q"}"#, "x").is_err());
        assert!(parse("{\"schema\":1,\"source\":\"a\nb\"}".as_bytes(), "x").is_err());
    }
    #[test]
    fn upstream_sha256_accepts_arrays_strings_and_derives_from_chunks() {
        let array = br#"{
            "schema": 1,
            "source": "JPL Horizons",
            "upstream_sha256": ["aa", "bb"]
        }"#;
        let parsed = parse(array, "m").expect("array upstream");
        assert!(
            parsed
                .provenance_json
                .contains(r#""upstream_sha256":["aa","bb"]"#)
        );
        assert!(
            parsed
                .canonical_json
                .contains(r#""upstream_sha256":["aa","bb"]"#)
        );
        assert!(parsed.canonical_json.contains(r#""source":"JPL Horizons""#));

        let string = br#"{
            "schema": 1,
            "source": "JPL Horizons",
            "upstream_sha256": "abc"
        }"#;
        let parsed = parse(string, "m").expect("string upstream");
        assert!(
            parsed
                .provenance_json
                .contains(r#""upstream_sha256":"abc""#)
        );

        let null_with_chunks = br#"{
            "schema": 1,
            "source": "JPL Horizons",
            "upstream_sha256": null,
            "chunks": [
                {"file": "chunk-0001.bsp", "sha256": "11"},
                {"file": "chunk-0002.bsp", "sha256": "22"},
                {"file": "chunk-0003.bsp", "sha256": "11"}
            ]
        }"#;
        let parsed = parse(null_with_chunks, "m").expect("derived chunks");
        assert!(
            parsed
                .provenance_json
                .contains(r#""upstream_sha256":["11","22"]"#)
        );
        assert!(
            parsed
                .canonical_json
                .contains(r#""upstream_sha256":["11","22"]"#)
        );

        let derived_sources = br#"{
            "schema": 1,
            "source": "MPCORB + SBDB",
            "sources": {
                "mpcorb": {"sha256": "aa"},
                "sbdb": {"sha256": "bb", "responses": [{"sha256": "cc"}]}
            }
        }"#;
        let parsed = parse(derived_sources, "m").expect("derived sources");
        assert!(
            parsed
                .provenance_json
                .contains(r#""upstream_sha256":["aa","bb","cc"]"#),
            "{}",
            parsed.provenance_json
        );

        let derived_responses = br#"{
            "schema": 1,
            "source": "SBDB",
            "responses": [{"sha256": "dd"}]
        }"#;
        let parsed = parse(derived_responses, "m").expect("derived responses");
        assert!(
            parsed
                .provenance_json
                .contains(r#""upstream_sha256":["dd"]"#)
        );

        for bad in [
            br#"{"schema":1,"source":"x","upstream_sha256":42}"#.as_slice(),
            br#"{"schema":1,"source":"x","upstream_sha256":["aa",42]}"#.as_slice(),
            br#"{"schema":1,"source":"x","upstream_sha256":{"a":"b"}}"#.as_slice(),
        ] {
            assert!(parse(bad, "m").is_err());
        }
    }

    #[test]
    fn rejects_invalid_numbers_controls_and_oversized_tokens() {
        // Leading zeros.
        assert!(parse(br#"{"schema":1,"source":"x","target":01}"#, "m").is_err());
        assert!(parse(br#"{"schema":1,"source":"x","target":-00}"#, "m").is_err());
        // Overflow/non-finite numbers at any nesting level.
        assert!(
            parse(
                br#"{"schema":1,"source":"x","model_pars":{"a":1e99999}}"#,
                "m"
            )
            .is_err()
        );
        assert!(
            parse(
                br#"{"schema":1,"source":"x","model_pars":{"a":-1e99999}}"#,
                "m"
            )
            .is_err()
        );
        assert!(parse(br#"{"schema":1,"source":"x","target":1e99999}"#, "m").is_err());
        // Oversized numeric token.
        let long_number = format!(
            "{{\"schema\":1,\"source\":\"x\",\"model_pars\":{{\"a\":{}}}}}",
            "1".repeat(MAX_JSON_NUMBER_LEN + 1)
        );
        assert!(parse(long_number.as_bytes(), "m").is_err());
        // Escaped control characters (including NUL and DEL) are rejected.
        assert!(parse(br#"{"schema":1,"source":"a\u0000b"}"#, "m").is_err());
        assert!(parse(br#"{"schema":1,"source":"a\u001fb"}"#, "m").is_err());
        assert!(parse(br#"{"schema":1,"source":"a\u007fb"}"#, "m").is_err());
        assert!(parse(br#"{"schema":1,"source":"a\nb"}"#, "m").is_err());
        // Oversized strings.
        let long_string = format!(
            "{{\"schema\":1,\"source\":\"{}\"}}",
            "x".repeat(MAX_JSON_STRING_LEN + 1)
        );
        assert!(parse(long_string.as_bytes(), "m").is_err());
        // Oversized arrays/objects.
        let long_array = format!(
            "{{\"schema\":1,\"source\":\"x\",\"request\":{{\"items\":[{}]}}}}",
            vec!["0"; MAX_JSON_ARRAY_ITEMS + 1].join(",")
        );
        assert!(parse(long_array.as_bytes(), "m").is_err());
        let mut object = String::from("{\"schema\":1,\"source\":\"x\",\"request\":{");
        for index in 0..=MAX_JSON_OBJECT_KEYS {
            if index > 0 {
                object.push(',');
            }
            object.push_str(&format!("\"k{index}\":0"));
        }
        object.push_str("}}");
        assert!(parse(object.as_bytes(), "m").is_err());
    }
}
