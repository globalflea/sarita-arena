// Copyright (c) 2026 the Sarita project authors

//! Conversions between [`Value`] and `serde_json::Value` (feature `json`), for adapters whose protocol carries JSON.
//! JSON has no bytes and no non-finite numbers: bytes become the object `{ "encoding": "base64", "data": "…" }`
//! (what a scenario sees for a binary value), NaN and the infinities become `null`.

use crate::Value;

/// ```
/// use sarita_arena_adapter::Value;
///
/// let value = Value::from(serde_json::json!({ "n": 1, "r": 1.0 }));
/// assert_eq!(value.get("n"), Some(&Value::Int(1)));
/// assert_eq!(value.get("r"), Some(&Value::Real(1.0)));
/// ```
impl From<serde_json::Value> for Value {
    fn from(json: serde_json::Value) -> Value {
        match json {
            serde_json::Value::Null => Value::Null,
            serde_json::Value::Bool(b) => Value::Bool(b),
            serde_json::Value::Number(n) => match n.as_i64() {
                Some(i) => Value::Int(i),
                None => n.as_f64().map_or(Value::Null, Value::Real),
            },
            serde_json::Value::String(s) => Value::Text(s),
            serde_json::Value::Array(items) => {
                Value::List(items.into_iter().map(Value::from).collect())
            }
            serde_json::Value::Object(fields) => Value::Object(
                fields
                    .into_iter()
                    .map(|(k, v)| (k, Value::from(v)))
                    .collect(),
            ),
        }
    }
}

/// ```
/// use sarita_arena_adapter::Value;
///
/// let json = serde_json::Value::from(Value::Bytes(vec![0, 1, 2, 255]));
/// assert_eq!(json, serde_json::json!({ "encoding": "base64", "data": "AAEC/w==" }));
/// ```
impl From<Value> for serde_json::Value {
    fn from(value: Value) -> serde_json::Value {
        match value {
            Value::Null => serde_json::Value::Null,
            Value::Bool(b) => serde_json::Value::Bool(b),
            Value::Int(i) => serde_json::Value::from(i),
            Value::Real(r) => serde_json::Number::from_f64(r)
                .map_or(serde_json::Value::Null, serde_json::Value::Number),
            Value::Text(t) => serde_json::Value::String(t),
            Value::Bytes(b) => serde_json::json!({ "encoding": "base64", "data": base64(&b) }),
            Value::List(items) => {
                serde_json::Value::Array(items.into_iter().map(serde_json::Value::from).collect())
            }
            Value::Object(fields) => serde_json::Value::Object(
                fields
                    .into_iter()
                    .map(|(k, v)| (k, serde_json::Value::from(v)))
                    .collect(),
            ),
        }
    }
}

/// Standard base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let symbol =
        |index: u32| char::from(ALPHABET.get((index & 63) as usize).copied().unwrap_or(b'='));
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let triple = (byte(0) << 16) | (byte(1) << 8) | byte(2);
        text.push(symbol(triple >> 18));
        text.push(symbol(triple >> 12));
        text.push(if chunk.len() > 1 {
            symbol(triple >> 6)
        } else {
            '='
        });
        text.push(if chunk.len() > 2 { symbol(triple) } else { '=' });
    }
    text
}
