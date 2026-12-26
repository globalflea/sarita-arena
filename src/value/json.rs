// Copyright (c) 2026 the Sarita project authors

//! JSON text to values and back.

use std::fmt;

use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use thiserror::Error;

use super::{Object, Value, exact_integer, real_text};

/// JSON text that could not be decoded.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("invalid JSON at line {line}, column {column}: {message}")]
pub struct JsonError {
    /// 1-based line of the problem.
    pub line: usize,
    /// 1-based column of the problem.
    pub column: usize,
    /// What is wrong.
    pub message: String,
}

impl From<serde_json::Error> for JsonError {
    fn from(error: serde_json::Error) -> Self {
        JsonError {
            line: error.line(),
            column: error.column(),
            message: error.to_string(),
        }
    }
}

/// Decodes any JSON document (object, array or scalar).
///
/// Numbers follow the Swift decoder: a number that is a whole value within `i64` is an integer (`1`, `1.0`, `1e2`
/// and `-0.0` all give integers); anything else is a real. When an object repeats a key, the first value is kept.
/// Nesting deeper than 128 levels is refused (serde_json's limit; Swift allows 512).
pub fn decode_json(bytes: &[u8]) -> Result<Value, JsonError> {
    Ok(serde_json::from_slice(bytes)?)
}

/// Decodes a message body into top-level fields: an object gives its fields, an array gives `{"items": [...]}`,
/// and any other document gives no fields.
pub fn decode_payload(bytes: &[u8]) -> Result<Object, JsonError> {
    Ok(match decode_json(bytes)? {
        Value::Object(fields) => fields,
        Value::Array(items) => Object::from([("items".to_owned(), Value::Array(items))]),
        _ => Object::new(),
    })
}

/// Encodes fields as canonical JSON text (keys sorted, no whitespace); see [`Value::canonical_json`].
pub fn encode_json(fields: &Object) -> String {
    let mut out = String::new();
    write_object(fields, &mut out);
    out
}

pub(super) fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Boolean(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Integer(i) => out.push_str(&i.to_string()),
        Value::Real(r) if r.is_finite() => out.push_str(&real_text(*r)),
        Value::Real(_) => out.push_str("null"),
        Value::String(s) => write_quoted(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        Value::Object(fields) => write_object(fields, out),
    }
}

fn write_object(fields: &Object, out: &mut String) {
    out.push('{');
    for (i, (key, item)) in fields.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_quoted(key, out);
        out.push(':');
        write_canonical(item, out);
    }
    out.push('}');
}

/// A JSON string literal: `"` `\` and the control characters escaped (`\n`, `\r`, `\t`, others as `\u00xx`).
fn write_quoted(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}

impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(ValueVisitor)
    }
}

struct ValueVisitor;

impl<'de> Visitor<'de> for ValueVisitor {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_none<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Boolean(v))
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Value, E> {
        Ok(Value::Integer(v))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Value, E> {
        Ok(i64::try_from(v).map_or(Value::Real(v as f64), Value::Integer))
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Value, E> {
        Ok(exact_integer(v).map_or(Value::Real(v), Value::Integer))
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Value, E> {
        Ok(Value::String(v.to_owned()))
    }

    fn visit_string<E: de::Error>(self, v: String) -> Result<Value, E> {
        Ok(Value::String(v))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut fields = Object::new();
        while let Some((key, item)) = map.next_entry::<String, Value>()? {
            fields.entry(key).or_insert(item);
        }
        Ok(Value::Object(fields))
    }
}
