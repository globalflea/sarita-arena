// Copyright (c) 2026 the Sarita project authors

//! The values a run carries: the scenario language's values (integers and reals kept apart, as Arena's `==` is
//! type-strict) plus raw bytes. [`Value`] is this crate's own small enum rather than `serde_json::Value`, so an
//! adapter needs no JSON library and bytes stay bytes; the feature `json` adds conversions to and from
//! `serde_json::Value`.

use std::collections::BTreeMap;
use std::fmt;

use crate::proto;
use crate::proto::value::Kind;

/// A value of the run.
///
/// ```
/// use sarita_arena_adapter::Value;
///
/// let body = Value::object([("count", Value::from(3)), ("unit", Value::from("pcs"))]);
/// assert_eq!(body.get("count").and_then(Value::as_int), Some(3));
/// assert_eq!(body.to_string(), r#"{"count":3,"unit":"pcs"}"#);
/// ```
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Value {
    /// No value (also what an absent body is).
    #[default]
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// An integer (never equal to a real in a scenario).
    Int(i64),
    /// A real number.
    Real(f64),
    /// Text.
    Text(String),
    /// Raw bytes (sent as bytes only to an adapter that declared `BINARY`; otherwise Arena sends the object
    /// `{ "encoding": "base64", "data": "…" }`).
    Bytes(Vec<u8>),
    /// A list, in order.
    List(Vec<Value>),
    /// An object; its keys are unique and their order carries no meaning.
    Object(BTreeMap<String, Value>),
}

impl Value {
    /// An object from key–value pairs.
    pub fn object<K: Into<String>>(fields: impl IntoIterator<Item = (K, Value)>) -> Value {
        Value::Object(fields.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    /// The field `key` of an object.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(fields) => fields.get(key),
            _ => None,
        }
    }

    /// The integer, if this is one.
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }

    /// The real number, if this is one (an integer is not).
    pub fn as_real(&self) -> Option<f64> {
        match self {
            Value::Real(r) => Some(*r),
            _ => None,
        }
    }

    /// The boolean, if this is one.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The text, if this is text.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }

    /// The bytes, if these are bytes.
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }

    /// The items, if this is a list.
    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    /// The fields, if this is an object.
    pub fn as_object(&self) -> Option<&BTreeMap<String, Value>> {
        match self {
            Value::Object(fields) => Some(fields),
            _ => None,
        }
    }

    /// Whether this is [`Value::Null`].
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }
}

/// A compact JSON-like text (bytes as `<n bytes>`), for log lines.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => f.write_str("null"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Int(i) => write!(f, "{i}"),
            Value::Real(r) => write!(f, "{r:?}"),
            Value::Text(t) => write!(f, "{t:?}"),
            Value::Bytes(b) => write!(f, "<{} bytes>", b.len()),
            Value::List(items) => {
                f.write_str("[")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    write!(f, "{item}")?;
                }
                f.write_str("]")
            }
            Value::Object(fields) => {
                f.write_str("{")?;
                for (i, (key, value)) in fields.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    write!(f, "{key:?}:{value}")?;
                }
                f.write_str("}")
            }
        }
    }
}

macro_rules! from_number {
    ($($t:ty => $variant:ident as $as:ty),*) => {$(
        impl From<$t> for Value {
            fn from(n: $t) -> Value {
                Value::$variant(<$as>::from(n))
            }
        }
    )*};
}

from_number!(i64 => Int as i64, i32 => Int as i64, u32 => Int as i64, i16 => Int as i64, u16 => Int as i64,
    u8 => Int as i64, i8 => Int as i64, f64 => Real as f64, f32 => Real as f64);

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Value {
        Value::Text(text.to_owned())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Value {
        Value::Text(text)
    }
}

impl From<Vec<Value>> for Value {
    fn from(items: Vec<Value>) -> Value {
        Value::List(items)
    }
}

impl From<BTreeMap<String, Value>> for Value {
    fn from(fields: BTreeMap<String, Value>) -> Value {
        Value::Object(fields)
    }
}

impl From<proto::Value> for Value {
    fn from(value: proto::Value) -> Value {
        match value.kind {
            None | Some(Kind::Null(_)) => Value::Null,
            Some(Kind::Boolean(b)) => Value::Bool(b),
            Some(Kind::Integer(i)) => Value::Int(i),
            Some(Kind::Real(r)) => Value::Real(r),
            Some(Kind::Text(t)) => Value::Text(t),
            Some(Kind::Binary(b)) => Value::Bytes(b),
            Some(Kind::List(list)) => {
                Value::List(list.values.into_iter().map(Value::from).collect())
            }
            Some(Kind::Object(object)) => Value::Object(
                object
                    .fields
                    .into_iter()
                    .map(|(k, v)| (k, Value::from(v)))
                    .collect(),
            ),
        }
    }
}

impl From<Value> for proto::Value {
    fn from(value: Value) -> proto::Value {
        let kind = match value {
            Value::Null => Kind::Null(proto::NullValue::NullValue as i32),
            Value::Bool(b) => Kind::Boolean(b),
            Value::Int(i) => Kind::Integer(i),
            Value::Real(r) => Kind::Real(r),
            Value::Text(t) => Kind::Text(t),
            Value::Bytes(b) => Kind::Binary(b),
            Value::List(items) => Kind::List(proto::ListValue {
                values: items.into_iter().map(proto::Value::from).collect(),
            }),
            Value::Object(fields) => Kind::Object(proto::ObjectValue {
                fields: fields
                    .into_iter()
                    .map(|(k, v)| (k, proto::Value::from(v)))
                    .collect(),
            }),
        };
        proto::Value { kind: Some(kind) }
    }
}

/// The body of a message as Arena sent it: absent is null.
pub(crate) fn body(value: Option<proto::Value>) -> Value {
    value.map(Value::from).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_survives_the_round_trip_through_the_protocol() {
        let value = Value::object([
            ("n", Value::Int(-3)),
            ("r", Value::Real(1.5)),
            ("t", Value::from("x")),
            ("b", Value::Bytes(vec![0, 255])),
            ("l", Value::List(vec![Value::Null, Value::Bool(true)])),
        ]);
        assert_eq!(Value::from(proto::Value::from(value.clone())), value);
        assert_eq!(Value::from(proto::Value::default()), Value::Null);
        assert_eq!(
            value.to_string(),
            r#"{"b":<2 bytes>,"l":[null,true],"n":-3,"r":1.5,"t":"x"}"#
        );
    }
}
