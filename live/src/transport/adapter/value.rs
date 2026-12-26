// Copyright (c) 2026 the Sarita project authors

//! Arena's values on the wire. The protocol's own `Value` keeps integers apart from reals (Arena's `==` is
//! type-strict) and adds raw bytes: inside a scenario a binary value is the object
//! `{ "encoding": "base64", "data": "…" }`, sent as bytes only to an adapter that declared `BINARY`.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sarita_arena::value::Value;

use super::proto::value::Kind;
use super::proto::{self, ListValue, NullValue, ObjectValue};

/// An Arena value for the wire; with `binary`, a `{ "encoding": "base64", "data": … }` object whose data decodes
/// becomes bytes.
pub(crate) fn to_proto(value: &Value, binary: bool) -> proto::Value {
    let kind = match value {
        Value::Null => Kind::Null(NullValue::NullValue.into()),
        Value::Boolean(b) => Kind::Boolean(*b),
        Value::Integer(i) => Kind::Integer(*i),
        Value::Real(r) => Kind::Real(*r),
        Value::String(text) => Kind::Text(text.clone()),
        Value::Array(items) => Kind::List(ListValue {
            values: items.iter().map(|v| to_proto(v, binary)).collect(),
        }),
        Value::Object(fields) => match binary.then(|| bytes_of(value)).flatten() {
            Some(bytes) => Kind::Binary(bytes),
            None => Kind::Object(ObjectValue {
                fields: fields
                    .iter()
                    .map(|(k, v)| (k.clone(), to_proto(v, binary)))
                    .collect(),
            }),
        },
    };
    proto::Value { kind: Some(kind) }
}

/// A value from the wire: bytes become the base64 object; a value without a kind is `null`.
pub(crate) fn from_proto(value: proto::Value) -> Value {
    match value.kind {
        None | Some(Kind::Null(_)) => Value::Null,
        Some(Kind::Boolean(b)) => Value::Boolean(b),
        Some(Kind::Integer(i)) => Value::Integer(i),
        Some(Kind::Real(r)) => Value::Real(r),
        Some(Kind::Text(text)) => Value::String(text),
        Some(Kind::List(list)) => Value::Array(list.values.into_iter().map(from_proto).collect()),
        Some(Kind::Object(object)) => Value::Object(
            object
                .fields
                .into_iter()
                .map(|(k, v)| (k, from_proto(v)))
                .collect(),
        ),
        Some(Kind::Binary(bytes)) => binary_object(&bytes),
    }
}

/// `{ "encoding": "base64", "data": "…" }`.
pub(crate) fn binary_object(bytes: &[u8]) -> Value {
    Value::Object(
        [
            ("data".to_owned(), Value::String(STANDARD.encode(bytes))),
            ("encoding".to_owned(), Value::String("base64".to_owned())),
        ]
        .into(),
    )
}

/// The bytes of a binary object: exactly the keys `encoding` (`"base64"`) and `data` (standard base64).
fn bytes_of(value: &Value) -> Option<Vec<u8>> {
    let Value::Object(fields) = value else {
        return None;
    };
    if fields.len() != 2 || fields.get("encoding")?.as_str()? != "base64" {
        return None;
    }
    STANDARD.decode(fields.get("data")?.as_str()?).ok()
}

#[cfg(test)]
#[path = "value_tests.rs"]
mod tests;
