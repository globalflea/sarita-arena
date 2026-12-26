// Copyright (c) 2026 the Sarita project authors

//! An OpenAPI or AsyncAPI document as a value tree (Swift `SpecDocument`), read from JSON or YAML and written as
//! YAML (a contract draft) or pretty JSON.

use std::path::Path;

use serde_json::Value as Json;

use super::error::ContractError;
use super::yaml::parse_yaml;
use super::yaml_emit::{Node, emit};
use crate::report::swift_json;
use crate::value::{Value, decode_json, real_text};

/// The largest contract file read (a bigger one is an error, not an allocation).
pub const MAX_SPEC_BYTES: u64 = 32 << 20;

/// Reads `path`: JSON when the text starts with `{`, otherwise YAML.
///
/// # Errors
/// The file cannot be read, is too large, is not UTF-8, or does not parse.
pub fn load_spec(path: &Path) -> Result<Value, ContractError> {
    // Swift names the file by its absolute path here.
    let shown = std::path::absolute(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .display()
        .to_string();
    let unreadable = |why: String| ContractError::Unreadable {
        file: shown.clone(),
        why,
    };
    let size = std::fs::metadata(path)
        .map_err(|e| unreadable(e.to_string()))?
        .len();
    if size > MAX_SPEC_BYTES {
        return Err(unreadable(format!("larger than {MAX_SPEC_BYTES} bytes")));
    }
    let bytes = std::fs::read(path).map_err(|e| unreadable(e.to_string()))?;
    let text = String::from_utf8(bytes).map_err(|_| unreadable("not UTF-8 text".into()))?;
    let name = path
        .file_name()
        .map_or_else(|| shown.clone(), |n| n.to_string_lossy().into_owned());
    parse_spec(&text, &name)
}

/// Parses `text` (named `name` in errors): JSON when it starts with `{`, otherwise YAML (a superset of JSON).
///
/// # Errors
/// The text does not parse, or holds no document.
pub fn parse_spec(text: &str, name: &str) -> Result<Value, ContractError> {
    let unreadable = |why: String| ContractError::Unreadable {
        file: name.to_owned(),
        why,
    };
    if text.trim_start().starts_with('{') {
        return decode_json(text.as_bytes()).map_err(|e| unreadable(e.to_string()));
    }
    match parse_yaml(text) {
        Ok(Some(value)) => Ok(value),
        Ok(None) => Err(ContractError::NotADocument(name.to_owned())),
        Err(error) => Err(unreadable(error.to_string())),
    }
}

/// Block-style YAML, keys in the order of `key_order` first, then sorted (Swift `SpecDocument.yaml`).
pub fn spec_yaml(value: &Value, key_order: &[&str]) -> String {
    emit(&node(value, key_order))
}

/// Pretty JSON as `JSONSerialization` writes it (sorted keys in Foundation's numeric order, unescaped slashes),
/// and a final line break (Swift `SpecDocument.json`).
pub fn spec_json(value: &Value) -> String {
    let mut text = swift_json::pretty_serialization(&to_json(value));
    text.push('\n');
    text
}

/// A value as `serde_json` JSON (non-finite reals become `null`).
pub fn to_json(value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Boolean(b) => Json::Bool(*b),
        Value::Integer(i) => Json::from(*i),
        Value::Real(r) => serde_json::Number::from_f64(*r).map_or(Json::Null, Json::Number),
        Value::String(s) => Json::String(s.clone()),
        Value::Array(items) => Json::Array(items.iter().map(to_json).collect()),
        Value::Object(fields) => Json::Object(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), to_json(v)))
                .collect(),
        ),
    }
}

fn node(value: &Value, key_order: &[&str]) -> Node {
    let scalar = |text: String| Node::Scalar {
        quoted: looks_typed(&text),
        text,
    };
    match value {
        Value::Null => plain("null"),
        Value::Boolean(b) => plain(if *b { "true" } else { "false" }),
        Value::Integer(i) => plain(&i.to_string()),
        Value::Real(r) if r.is_finite() => plain(&real_text(*r)),
        Value::Real(_) => plain(".nan"),
        Value::String(s) => scalar(s.clone()),
        Value::Array(items) => Node::Sequence(items.iter().map(|v| node(v, key_order)).collect()),
        Value::Object(fields) => {
            let rank = |key: &str| {
                key_order
                    .iter()
                    .position(|k| *k == key)
                    .unwrap_or(usize::MAX)
            };
            let mut keys: Vec<&String> = fields.keys().collect();
            keys.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
            Node::Mapping(
                keys.into_iter()
                    .map(|k| {
                        let item = fields
                            .get(k)
                            .map_or(Node::Sequence(Vec::new()), |v| node(v, key_order));
                        (scalar(k.clone()), item)
                    })
                    .collect(),
            )
        }
    }
}

fn plain(text: &str) -> Node {
    Node::Scalar {
        text: text.to_owned(),
        quoted: false,
    }
}

/// Text YAML would read as something else: a number, a boolean, null, or empty (Swift's `looksTyped`).
fn looks_typed(text: &str) -> bool {
    text.is_empty()
        || swift_double(text)
        || text.parse::<i64>().is_ok()
        || [
            "true", "false", "yes", "no", "on", "off", "null", "~", "y", "n",
        ]
        .contains(&text.to_lowercase().as_str())
}

/// Whether Swift's `Double(text)` reads `text`: a decimal or hexadecimal number, `inf`, `infinity` or `nan`,
/// with an optional sign and nothing else.
fn swift_double(text: &str) -> bool {
    let body = text.strip_prefix(['+', '-']).unwrap_or(text);
    let lower = body.to_lowercase();
    if let Some(hex) = lower.strip_prefix("0x") {
        let (mantissa, exponent) = hex
            .split_once('p')
            .map_or((hex, None), |(m, e)| (m, Some(e)));
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let digits = |s: &str| s.chars().all(|c| c.is_ascii_hexdigit());
        let exponent_ok = exponent.is_none_or(|e| {
            let e = e.strip_prefix(['+', '-']).unwrap_or(e);
            !e.is_empty() && e.chars().all(|c| c.is_ascii_digit())
        });
        return !(whole.is_empty() && fraction.is_empty())
            && digits(whole)
            && digits(fraction)
            && exponent_ok;
    }
    let decimal = body
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'));
    (decimal || ["inf", "infinity", "nan"].contains(&lower.as_str())) && body.parse::<f64>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::looks_typed;

    #[test]
    fn text_that_yaml_would_read_as_another_type_is_quoted() {
        for typed in [
            "", "1", "-2", "1.5", "1e3", "0x1F", "inf", "NaN", "Yes", "~", "n",
        ] {
            assert!(looks_typed(typed), "{typed}");
        }
        for text in ["A-1", "2026-11-09", "1.2.3", "draft", "0x", "e5", "1_000"] {
            assert!(!looks_typed(text), "{text}");
        }
    }
}
