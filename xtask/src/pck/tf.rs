//! Strict minimal SPICE text-kernel (`.tf` / KPL) parser and frame validator.
//!
//! Only `\begindata` blocks with `KEY = integer / 'string' / (numbers)`
//! assignments are accepted; text blocks are ignored as data and never
//! executed. The parser does not implement a kernel pool: it extracts the
//! `FRAME_*` and `TKFRAME_*` fields needed to validate PCK frame class ids,
//! body centers and identity alias chains.

use std::collections::BTreeMap;

use crate::pck::error::PckConvertError;

/// Maximum accepted `.tf` file size (1 MiB).
pub const MAX_TF_BYTES: usize = 1024 * 1024;
const MAX_TF_TUPLE_ITEMS: usize = 4096;
const MAX_TF_STRING_BYTES: usize = 65_536;
const MAX_ALIAS_CHAIN: usize = 16;
const IDENTITY_TOLERANCE: f64 = 1e-12;

/// One parsed KPL assignment value.
#[derive(Clone, Debug, PartialEq)]
pub enum TfValue {
    /// Integer literal.
    Integer(i64),
    /// Single-quoted string.
    String(String),
    /// Parenthesised numeric tuple.
    Tuple(Vec<f64>),
}

/// Parsed KPL assignments from all `\begindata` blocks.
#[derive(Clone, Debug, PartialEq)]
pub struct TfFile {
    assignments: BTreeMap<String, TfValue>,
}

impl TfFile {
    /// Returns an assignment by (case-insensitive) key.
    #[allow(dead_code)]
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&TfValue> {
        self.assignments.get(&key.to_ascii_uppercase())
    }
}

/// Validated alias entry for one frame class.
#[derive(Clone, Debug, PartialEq)]
pub struct TfAlias {
    /// Alias frame id.
    pub frame_id: i32,
    /// Alias frame name.
    pub name: String,
    /// Immediate `TKFRAME_*_RELATIVE` name.
    pub relative: String,
    /// Immediate relative frame id (or 1 for J2000).
    pub relative_id: i32,
    /// Final frame id the chain resolves to (class id or base frame 1).
    pub resolves_to: i32,
}

/// Validated `.tf` frame information for one PCK frame class.
#[derive(Clone, Debug, PartialEq)]
pub struct TfFrameInfo {
    /// PCK frame class id.
    pub frame_class_id: i32,
    /// Frame name from `FRAME_<id>_NAME`.
    pub name: String,
    /// Optional `FRAME_<id>_CLASS`.
    pub class: Option<i64>,
    /// Optional `FRAME_<id>_CLASS_ID`.
    pub class_id: Option<i64>,
    /// Body center from `FRAME_<id>_CENTER`.
    pub center: i32,
    /// Validated identity aliases for this frame.
    pub aliases: Vec<TfAlias>,
}

/// Result of `.tf` validation against the PCK frame class ids.
#[derive(Clone, Debug, PartialEq)]
pub struct TfValidation {
    /// Frame information in ascending class-id order.
    pub frames: Vec<TfFrameInfo>,
    /// Map from frame class id to body center id.
    pub centers: BTreeMap<i32, i32>,
}

#[derive(Clone, Debug, Default)]
struct FrameDef {
    name: Option<String>,
    center: Option<i32>,
    class: Option<i64>,
    class_id: Option<i64>,
}

#[derive(Clone, Debug, Default)]
struct TkDef {
    spec: Option<String>,
    relative: Option<String>,
    matrix: Option<Vec<f64>>,
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn parse_key(&mut self) -> Result<String, PckConvertError> {
        let start = self.pos;
        while let Some(byte) = self.peek() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'/') {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(PckConvertError::BadTf {
                reason: format!("expected assignment key at byte {start}"),
            });
        }
        let slice = self
            .bytes
            .get(start..self.pos)
            .ok_or_else(|| PckConvertError::BadTf {
                reason: "internal key bounds error".to_string(),
            })?;
        let text = std::str::from_utf8(slice).map_err(|_| PckConvertError::BadTf {
            reason: "non-UTF-8 assignment key".to_string(),
        })?;
        Ok(text.to_ascii_uppercase())
    }

    fn parse_string(&mut self) -> Result<String, PckConvertError> {
        // Consume opening quote.
        self.pos += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(byte) = self.peek() else {
                return Err(PckConvertError::BadTf {
                    reason: "unterminated string literal".to_string(),
                });
            };
            self.pos += 1;
            match byte {
                b'\'' => {
                    if self.peek() == Some(b'\'') {
                        self.pos += 1;
                        out.push(b'\'');
                    } else {
                        break;
                    }
                }
                b'\n' | b'\r' | 0x00..=0x1f | 0x7f => {
                    return Err(PckConvertError::BadTf {
                        reason: "control character in string literal".to_string(),
                    });
                }
                other => {
                    if out.len() >= MAX_TF_STRING_BYTES {
                        return Err(PckConvertError::BadTf {
                            reason: "string literal exceeds limit".to_string(),
                        });
                    }
                    out.push(other);
                }
            }
        }
        String::from_utf8(out).map_err(|_| PckConvertError::BadTf {
            reason: "non-UTF-8 string literal".to_string(),
        })
    }

    fn parse_tuple(&mut self) -> Result<Vec<f64>, PckConvertError> {
        // Consume '('.
        self.pos += 1;
        let mut values = Vec::new();
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b')') => {
                    self.pos += 1;
                    return Ok(values);
                }
                Some(b',') => {
                    self.pos += 1;
                }
                Some(_) => {
                    if values.len() >= MAX_TF_TUPLE_ITEMS {
                        return Err(PckConvertError::BadTf {
                            reason: "numeric tuple exceeds item limit".to_string(),
                        });
                    }
                    let start = self.pos;
                    while let Some(byte) = self.peek() {
                        if matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b',' | b')') {
                            break;
                        }
                        self.pos += 1;
                    }
                    if self.pos == start {
                        return Err(PckConvertError::BadTf {
                            reason: "expected number in tuple".to_string(),
                        });
                    }
                    let slice =
                        self.bytes
                            .get(start..self.pos)
                            .ok_or_else(|| PckConvertError::BadTf {
                                reason: "internal tuple bounds error".to_string(),
                            })?;
                    let text = std::str::from_utf8(slice).map_err(|_| PckConvertError::BadTf {
                        reason: "non-UTF-8 number in tuple".to_string(),
                    })?;
                    let value = text.parse::<f64>().map_err(|_| PckConvertError::BadTf {
                        reason: format!("invalid tuple number '{text}'"),
                    })?;
                    if !value.is_finite() {
                        return Err(PckConvertError::BadTf {
                            reason: "non-finite tuple number".to_string(),
                        });
                    }
                    values.push(value);
                }
                None => {
                    return Err(PckConvertError::BadTf {
                        reason: "unterminated numeric tuple".to_string(),
                    });
                }
            }
        }
    }

    fn parse_integer(&mut self) -> Result<i64, PckConvertError> {
        let start = self.pos;
        while let Some(byte) = self.peek() {
            if matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
                break;
            }
            self.pos += 1;
        }
        let slice = self
            .bytes
            .get(start..self.pos)
            .ok_or_else(|| PckConvertError::BadTf {
                reason: "internal integer bounds error".to_string(),
            })?;
        if slice.is_empty() || slice.len() > 32 {
            return Err(PckConvertError::BadTf {
                reason: "invalid or oversized integer literal".to_string(),
            });
        }
        let text = std::str::from_utf8(slice).map_err(|_| PckConvertError::BadTf {
            reason: "non-UTF-8 integer literal".to_string(),
        })?;
        text.parse::<i64>().map_err(|_| PckConvertError::BadTf {
            reason: format!("invalid integer literal '{text}'"),
        })
    }

    fn parse_value(&mut self) -> Result<TfValue, PckConvertError> {
        self.skip_ws();
        match self.peek() {
            Some(b'\'') => Ok(TfValue::String(self.parse_string()?)),
            Some(b'(') => Ok(TfValue::Tuple(self.parse_tuple()?)),
            Some(byte) if byte == b'+' || byte == b'-' || byte.is_ascii_digit() => {
                Ok(TfValue::Integer(self.parse_integer()?))
            }
            Some(byte) => Err(PckConvertError::BadTf {
                reason: format!(
                    "unsupported value starting with byte 0x{byte:02x} at byte {}",
                    self.pos
                ),
            }),
            None => Err(PckConvertError::BadTf {
                reason: "unexpected end of KPL data block".to_string(),
            }),
        }
    }

    fn parse_assignments(&mut self) -> Result<BTreeMap<String, TfValue>, PckConvertError> {
        let mut out = BTreeMap::new();
        loop {
            self.skip_ws();
            if self.peek().is_none() {
                break;
            }
            let key = self.parse_key()?;
            self.skip_ws();
            if self.peek() != Some(b'=') {
                return Err(PckConvertError::BadTf {
                    reason: format!("expected '=' after key '{key}'"),
                });
            }
            self.pos += 1;
            let value = self.parse_value()?;
            if out.contains_key(&key) {
                return Err(PckConvertError::BadTf {
                    reason: format!("duplicate KPL key '{key}'"),
                });
            }
            out.insert(key, value);
        }
        Ok(out)
    }
}

/// Parses a `.tf`/KPL file, collecting only `\begindata` assignments.
pub fn parse(bytes: &[u8]) -> Result<TfFile, PckConvertError> {
    if bytes.len() > MAX_TF_BYTES {
        return Err(PckConvertError::TfTooLarge { len: bytes.len() });
    }
    if bytes.contains(&0) {
        return Err(PckConvertError::BadTf {
            reason: ".tf file contains NUL bytes".to_string(),
        });
    }
    let text = std::str::from_utf8(bytes).map_err(|_| PckConvertError::BadTf {
        reason: ".tf file is not valid UTF-8".to_string(),
    })?;
    let mut in_data = false;
    let mut data = String::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("\\begindata") {
            in_data = true;
            continue;
        }
        if trimmed.eq_ignore_ascii_case("\\begintext") {
            in_data = false;
            continue;
        }
        if in_data {
            data.push_str(line);
            data.push('\n');
        }
    }
    if data.trim().is_empty() {
        return Err(PckConvertError::BadTf {
            reason: "no KPL \\begindata assignments found".to_string(),
        });
    }
    let mut parser = Parser::new(data.as_bytes());
    let assignments = parser.parse_assignments()?;
    if assignments.is_empty() {
        return Err(PckConvertError::BadTf {
            reason: "no KPL assignments found".to_string(),
        });
    }
    Ok(TfFile { assignments })
}

fn value_string(value: &TfValue, key: &str) -> Result<String, PckConvertError> {
    match value {
        TfValue::String(text) => Ok(text.clone()),
        _ => Err(PckConvertError::BadTf {
            reason: format!("KPL key '{key}' must be a string"),
        }),
    }
}

fn value_i64(value: &TfValue, key: &str) -> Result<i64, PckConvertError> {
    match value {
        TfValue::Integer(number) => Ok(*number),
        _ => Err(PckConvertError::BadTf {
            reason: format!("KPL key '{key}' must be an integer"),
        }),
    }
}

fn value_i32(value: &TfValue, key: &str) -> Result<i32, PckConvertError> {
    let number = value_i64(value, key)?;
    i32::try_from(number).map_err(|_| PckConvertError::BadTf {
        reason: format!("KPL key '{key}' is outside the i32 range"),
    })
}

fn parse_id_key(rest: &str) -> Option<(i32, &str)> {
    let digits_end = rest
        .bytes()
        .position(|byte| !byte.is_ascii_digit())
        .unwrap_or(rest.len());
    if digits_end == 0 || digits_end == rest.len() {
        return None;
    }
    let (digits, tail) = rest.split_at(digits_end);
    if !tail.starts_with('_') {
        return None;
    }
    let id = digits.parse::<i32>().ok()?;
    let field = tail.get(1..)?;
    if field.is_empty() {
        return None;
    }
    Some((id, field))
}

fn is_identity_matrix(values: &[f64]) -> bool {
    if values.len() != 9 {
        return false;
    }
    for (index, &value) in values.iter().enumerate() {
        let row = index / 3;
        let column = index % 3;
        let expected = if row == column { 1.0 } else { 0.0 };
        if !value.is_finite() || (value - expected).abs() > IDENTITY_TOLERANCE {
            return false;
        }
    }
    true
}

fn validate_chain(
    start_id: i32,
    class_id: i32,
    center: i32,
    frames: &BTreeMap<i32, FrameDef>,
    tkframes: &BTreeMap<i32, TkDef>,
    name_to_id: &BTreeMap<String, i32>,
) -> Result<TfAlias, PckConvertError> {
    let start_frame = frames.get(&start_id);
    let alias_name = start_frame
        .and_then(|frame| frame.name.clone())
        .unwrap_or_else(|| format!("FRAME_{start_id}"));
    let first_tk = tkframes.get(&start_id);
    let first_relative =
        first_tk
            .and_then(|tk| tk.relative.clone())
            .ok_or(PckConvertError::UnsupportedTfChain {
                frame_id: start_id,
                reason: "missing TKFRAME RELATIVE",
            })?;
    let mut visited: Vec<i32> = Vec::new();
    let mut current = start_id;
    let mut immediate_id = None;
    let mut resolves_to = None;
    for _ in 0..MAX_ALIAS_CHAIN {
        if visited.contains(&current) {
            return Err(PckConvertError::UnsupportedTfChain {
                frame_id: start_id,
                reason: "alias chain cycle",
            });
        }
        visited.push(current);
        if current == class_id {
            resolves_to = Some(class_id);
            break;
        }
        if current == 1 {
            resolves_to = Some(1);
            break;
        }
        let tk = tkframes
            .get(&current)
            .ok_or(PckConvertError::UnsupportedTfChain {
                frame_id: current,
                reason: "missing TKFRAME definition in chain",
            })?;
        let spec = tk
            .spec
            .as_deref()
            .ok_or(PckConvertError::UnsupportedTfChain {
                frame_id: current,
                reason: "missing TKFRAME SPEC",
            })?;
        if !spec.eq_ignore_ascii_case("MATRIX") {
            return Err(PckConvertError::UnsupportedTfChain {
                frame_id: current,
                reason: "only SPEC='MATRIX' is supported",
            });
        }
        let matrix = tk
            .matrix
            .as_deref()
            .ok_or(PckConvertError::UnsupportedTfChain {
                frame_id: current,
                reason: "missing TKFRAME MATRIX",
            })?;
        if !is_identity_matrix(matrix) {
            return Err(PckConvertError::UnsupportedTfChain {
                frame_id: current,
                reason: "only the identity MATRIX is supported",
            });
        }
        let relative = tk
            .relative
            .as_deref()
            .ok_or(PckConvertError::UnsupportedTfChain {
                frame_id: current,
                reason: "missing TKFRAME RELATIVE",
            })?;
        let next = if let Some(&id) = name_to_id.get(&relative.to_ascii_uppercase()) {
            id
        } else if relative.eq_ignore_ascii_case("J2000") {
            1
        } else if let Ok(id) = relative.parse::<i32>() {
            id
        } else {
            return Err(PckConvertError::UnsupportedTfChain {
                frame_id: current,
                reason: "unresolved TKFRAME RELATIVE name",
            });
        };
        if next != class_id && next != 1 {
            if let Some(frame) = frames.get(&next) {
                if let Some(next_center) = frame.center {
                    if next_center != center {
                        return Err(PckConvertError::TfMismatch {
                            reason: format!(
                                "alias frame {start_id} center {center} differs from relative frame {next} center {next_center}"
                            ),
                        });
                    }
                }
            }
        }
        if current == start_id {
            immediate_id = Some(next);
        }
        current = next;
    }
    let Some(target) = resolves_to else {
        return Err(PckConvertError::UnsupportedTfChain {
            frame_id: start_id,
            reason: "alias chain exceeds maximum depth",
        });
    };
    let immediate = immediate_id.unwrap_or(target);
    Ok(TfAlias {
        frame_id: start_id,
        name: alias_name,
        relative: first_relative,
        relative_id: immediate,
        resolves_to: target,
    })
}

/// Validates `.tf` frames against the PCK frame class ids and optional body.
pub fn validate(
    tf: &TfFile,
    class_ids: &[i32],
    body_opt: Option<i32>,
) -> Result<TfValidation, PckConvertError> {
    if class_ids.is_empty() {
        return Err(PckConvertError::TfMismatch {
            reason: "no PCK frame class ids to validate".to_string(),
        });
    }
    let mut name_to_id: BTreeMap<String, i32> = BTreeMap::new();
    let mut frames: BTreeMap<i32, FrameDef> = BTreeMap::new();
    let mut tkframes: BTreeMap<i32, TkDef> = BTreeMap::new();

    for (key, value) in &tf.assignments {
        if let Some(rest) = key.strip_prefix("FRAME_") {
            if let Some((id, field)) = parse_id_key(rest) {
                let entry = frames.entry(id).or_default();
                match field {
                    "NAME" => entry.name = Some(value_string(value, key)?),
                    "CENTER" => entry.center = Some(value_i32(value, key)?),
                    "CLASS" => entry.class = Some(value_i64(value, key)?),
                    "CLASS_ID" => entry.class_id = Some(value_i64(value, key)?),
                    _ => {}
                }
            } else if rest.parse::<i32>().is_err() && !rest.is_empty() {
                // `FRAME_<NAME> = <id>`
                let id = value_i32(value, key)?;
                if let Some(previous) = name_to_id.insert(rest.to_ascii_uppercase(), id) {
                    if previous != id {
                        return Err(PckConvertError::TfMismatch {
                            reason: format!("frame name '{rest}' maps to multiple ids"),
                        });
                    }
                }
            }
        } else if let Some(rest) = key.strip_prefix("TKFRAME_") {
            if let Some((id, field)) = parse_id_key(rest) {
                let entry = tkframes.entry(id).or_default();
                match field {
                    "SPEC" => entry.spec = Some(value_string(value, key)?),
                    "RELATIVE" => entry.relative = Some(value_string(value, key)?),
                    "MATRIX" => match value {
                        TfValue::Tuple(values) => entry.matrix = Some(values.clone()),
                        _ => {
                            return Err(PckConvertError::BadTf {
                                reason: format!("KPL key '{key}' must be a numeric tuple"),
                            });
                        }
                    },
                    _ => {}
                }
            }
        }
    }

    let mut unique_classes: Vec<i32> = Vec::new();
    for &class_id in class_ids {
        if !unique_classes.contains(&class_id) {
            unique_classes.push(class_id);
        }
    }
    unique_classes.sort_unstable();
    let mut frames_out = Vec::with_capacity(unique_classes.len());
    let mut centers = BTreeMap::new();
    for class_id in unique_classes {
        let frame = frames
            .get(&class_id)
            .ok_or_else(|| PckConvertError::TfMismatch {
                reason: format!(".tf does not define FRAME_{class_id}_*"),
            })?;
        let name = frame
            .name
            .clone()
            .ok_or_else(|| PckConvertError::TfMismatch {
                reason: format!(".tf is missing FRAME_{class_id}_NAME"),
            })?;
        if name.is_empty() {
            return Err(PckConvertError::TfMismatch {
                reason: format!("FRAME_{class_id}_NAME is empty"),
            });
        }
        let center = frame.center.ok_or_else(|| PckConvertError::TfMismatch {
            reason: format!(".tf is missing FRAME_{class_id}_CENTER"),
        })?;
        if let Some(class_id_value) = frame.class_id {
            if class_id_value != i64::from(class_id) {
                return Err(PckConvertError::TfMismatch {
                    reason: format!(
                        "FRAME_{class_id}_CLASS_ID is {class_id_value}, expected {class_id}"
                    ),
                });
            }
        }
        if let Some(body) = body_opt {
            if center != body {
                return Err(PckConvertError::BodyMismatch {
                    class_id,
                    expected: body,
                    found: center,
                });
            }
        }
        let mut aliases = Vec::new();
        for (&other_id, other_frame) in &frames {
            if other_id == class_id {
                continue;
            }
            if other_frame.center != Some(center) {
                continue;
            }
            if !tkframes.contains_key(&other_id) {
                continue;
            }
            let alias =
                validate_chain(other_id, class_id, center, &frames, &tkframes, &name_to_id)?;
            aliases.push(alias);
        }
        centers.insert(class_id, center);
        frames_out.push(TfFrameInfo {
            frame_class_id: class_id,
            name,
            class: frame.class,
            class_id: frame.class_id,
            center,
            aliases,
        });
    }
    Ok(TfValidation {
        frames: frames_out,
        centers,
    })
}
