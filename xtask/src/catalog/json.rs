//! Strict, bounded JSON reader/writer for catalog inputs and provenance.
//!
//! This module is deliberately dependency-free (`xtask` stays standalone) and
//! treats all inputs as untrusted: it enforces a nesting limit, rejects
//! duplicate object keys, rejects non-finite/oversized numbers and control
//! characters, validates UTF-8 and never panics on malformed input.

use std::collections::BTreeSet;

/// Maximum nesting depth accepted by [`parse`].
pub const MAX_JSON_DEPTH: usize = 32;
/// Maximum length of one decoded JSON string in bytes.
pub const MAX_JSON_STRING_LEN: usize = 65_536;
/// Maximum length of one raw JSON number token.
pub const MAX_JSON_NUMBER_LEN: usize = 128;
/// Maximum number of keys in one JSON object.
pub const MAX_JSON_OBJECT_KEYS: usize = 16_384;
/// Maximum number of elements in one JSON array.
pub const MAX_JSON_ARRAY_ITEMS: usize = 16_777_216;

/// A minimally owned JSON value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// JSON `null`.
    Null,
    /// JSON boolean.
    Bool(bool),
    /// JSON number, kept as its validated raw token.
    Number(String),
    /// JSON string (valid UTF-8, no control characters).
    String(String),
    /// JSON array.
    Array(Vec<Value>),
    /// JSON object with unique keys in source order.
    Object(Vec<(String, Value)>),
}

impl Value {
    /// Looks up an object member by exact key.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Self::Object(entries) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// Returns the string value when this is a JSON string.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    /// Returns array items when this is a JSON array.
    #[must_use]
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Returns object entries when this is a JSON object.
    #[must_use]
    pub fn as_object(&self) -> Option<&[(String, Value)]> {
        match self {
            Self::Object(entries) => Some(entries),
            _ => None,
        }
    }

    /// Returns a string or number (as its raw token) when present.
    #[must_use]
    pub fn as_scalar_string(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            Self::Number(raw) => Some(raw),
            _ => None,
        }
    }

    /// Serializes this value deterministically in compact JSON form.
    #[allow(dead_code)]
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        self.write_json(&mut out);
        out
    }

    /// Appends compact JSON to `out`.
    pub fn write_json(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Self::Number(raw) => out.push_str(raw),
            Self::String(value) => write_json_string(out, value),
            Self::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    item.write_json(out);
                }
                out.push(']');
            }
            Self::Object(entries) => {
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
}

/// Writes a JSON string literal.
pub fn write_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Parses one UTF-8 JSON document with strict validation.
///
/// # Errors
///
/// Returns a message on invalid UTF-8, malformed JSON, duplicate keys, invalid
/// numeric literals, excessive nesting/lengths or control characters.
pub fn parse(bytes: &[u8]) -> Result<Value, String> {
    if bytes.is_empty() {
        return Err("empty JSON document".to_string());
    }
    let text =
        std::str::from_utf8(bytes).map_err(|_| "JSON input is not valid UTF-8".to_string())?;
    let mut parser = Parser {
        bytes: text.as_bytes(),
        pos: 0,
    };
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!(
            "trailing data after JSON value at byte {}",
            parser.pos
        ));
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn skip_ws(&mut self) {
        while matches!(self.bytes.get(self.pos), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_JSON_DEPTH {
            return Err("JSON nesting depth exceeds limit".to_string());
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
            Some(byte) => Err(format!(
                "unexpected byte 0x{byte:02x} in JSON at byte {}",
                self.pos
            )),
            None => Err("unexpected end of JSON input".to_string()),
        }
    }

    fn expect_literal(&mut self, literal: &[u8]) -> Result<(), String> {
        if self.bytes.get(self.pos..self.pos + literal.len()) == Some(literal) {
            self.pos += literal.len();
            Ok(())
        } else {
            Err(format!("invalid literal in JSON at byte {}", self.pos))
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err(format!("expected string in JSON at byte {}", self.pos));
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let Some(byte) = self.peek() else {
                return Err("unterminated JSON string".to_string());
            };
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(escape) = self.peek() else {
                        return Err("unterminated escape in JSON string".to_string());
                    };
                    self.pos += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let first = self.parse_hex4()?;
                            let code = if (0xD800..=0xDBFF).contains(&first) {
                                if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                    return Err("lone high surrogate in JSON string".to_string());
                                }
                                self.pos += 2;
                                let second = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&second) {
                                    return Err("invalid low surrogate in JSON string".to_string());
                                }
                                0x10000
                                    + ((u32::from(first) - 0xD800) << 10)
                                    + (u32::from(second) - 0xDC00)
                            } else if (0xDC00..=0xDFFF).contains(&first) {
                                return Err("lone low surrogate in JSON string".to_string());
                            } else {
                                u32::from(first)
                            };
                            let ch = char::from_u32(code)
                                .ok_or_else(|| "invalid Unicode escape in JSON".to_string())?;
                            if (ch as u32) < 0x20 || ch as u32 == 0x7f {
                                return Err("control character in JSON string".to_string());
                            }
                            out.push(ch);
                        }
                        other => {
                            return Err(format!(
                                "invalid escape \\{} in JSON string",
                                char::from(other)
                            ));
                        }
                    }
                    if out.len() > MAX_JSON_STRING_LEN {
                        return Err("JSON string exceeds length limit".to_string());
                    }
                }
                byte if byte < 0x20 || byte == 0x7f => {
                    return Err("control character in JSON string".to_string());
                }
                _ => {
                    let start = self.pos;
                    while let Some(byte) = self.peek() {
                        if byte == b'"' || byte == b'\\' || byte < 0x20 || byte == 0x7f {
                            break;
                        }
                        self.pos += 1;
                    }
                    let chunk = std::str::from_utf8(&self.bytes[start..self.pos])
                        .map_err(|_| "invalid UTF-8 in JSON string".to_string())?;
                    out.push_str(chunk);
                    if out.len() > MAX_JSON_STRING_LEN {
                        return Err("JSON string exceeds length limit".to_string());
                    }
                }
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| "truncated Unicode escape in JSON".to_string())?;
        self.pos += 4;
        let mut value = 0_u16;
        for byte in slice {
            let digit = match byte {
                b'0'..=b'9' => u16::from(byte - b'0'),
                b'a'..=b'f' => u16::from(byte - b'a') + 10,
                b'A'..=b'F' => u16::from(byte - b'A') + 10,
                _ => return Err("invalid hex digit in Unicode escape".to_string()),
            };
            value = (value << 4) | digit;
        }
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
                    return Err("leading zero in JSON number".to_string());
                }
            }
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err("invalid JSON number".to_string()),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("invalid fraction in JSON number".to_string());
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
                return Err("invalid exponent in JSON number".to_string());
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let raw = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "invalid JSON number".to_string())?;
        if raw.len() > MAX_JSON_NUMBER_LEN {
            return Err("JSON number exceeds length limit".to_string());
        }
        let value: f64 = raw
            .parse()
            .map_err(|_| format!("invalid JSON number '{raw}'"))?;
        if !value.is_finite() {
            return Err(format!("non-finite JSON number '{raw}'"));
        }
        Ok(Value::Number(raw.to_string()))
    }

    fn parse_array(&mut self, depth: usize) -> Result<Value, String> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::Array(items));
        }
        loop {
            if items.len() >= MAX_JSON_ARRAY_ITEMS {
                return Err("JSON array exceeds length limit".to_string());
            }
            items.push(self.parse_value(depth + 1)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value::Array(items));
                }
                Some(other) => {
                    return Err(format!(
                        "expected ',' or ']' in JSON array at byte {} (found 0x{other:02x})",
                        self.pos
                    ));
                }
                None => return Err("unterminated JSON array".to_string()),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<Value, String> {
        self.pos += 1;
        let mut entries: Vec<(String, Value)> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Object(entries));
        }
        loop {
            if entries.len() >= MAX_JSON_OBJECT_KEYS {
                return Err("JSON object exceeds key limit".to_string());
            }
            self.skip_ws();
            let key = self.parse_string()?;
            if !seen.insert(key.clone()) {
                return Err(format!("duplicate JSON object key '{key}'"));
            }
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' in JSON object at byte {}", self.pos));
            }
            self.pos += 1;
            let value = self.parse_value(depth + 1)?;
            entries.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Value::Object(entries));
                }
                Some(other) => {
                    return Err(format!(
                        "expected ',' or '}}' in JSON object at byte {} (found 0x{other:02x})",
                        self.pos
                    ));
                }
                None => return Err("unterminated JSON object".to_string()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_serializes_values() {
        let value = parse(br#"{"a":[1,2.5,-3e2,true,null,"x\u00e9"],"b":{}}"#).expect("json");
        assert_eq!(
            value.get("a").and_then(Value::as_array).map(<[Value]>::len),
            Some(6)
        );
        assert_eq!(
            value
                .get("a")
                .and_then(Value::as_array)
                .and_then(|items| items.get(5))
                .and_then(Value::as_str),
            Some("xé")
        );
        let roundtrip = parse(value.to_json().as_bytes()).expect("roundtrip");
        assert_eq!(value, roundtrip);
    }

    #[test]
    fn rejects_hostile_inputs() {
        assert!(parse(b"").is_err());
        assert!(parse(b"{").is_err());
        assert!(parse(b"{\"a\":1,\"a\":2}").is_err());
        assert!(parse(b"{\"a\":1} trailing").is_err());
        assert!(parse(b"{\"a\":\"\xff\"}").is_err());
        assert!(parse(b"{\"a\":01}").is_err());
        assert!(parse(b"{\"a\":1e9999}").is_err());
        assert!(parse(b"{\"a\":\"line\nbreak\"}").is_err());
        assert!(parse(b"{\"a\":\"\\u0000\"}").is_err());
        let deep = format!(
            "{}{}",
            "[".repeat(MAX_JSON_DEPTH + 2),
            "]".repeat(MAX_JSON_DEPTH + 2)
        );
        assert!(parse(deep.as_bytes()).is_err());
        let long = format!("{{\"a\":\"{}\"}}", "x".repeat(MAX_JSON_STRING_LEN + 1));
        assert!(parse(long.as_bytes()).is_err());
    }
}
