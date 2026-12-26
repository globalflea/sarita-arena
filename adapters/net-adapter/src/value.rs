// Copyright (c) 2026 the Sarita project authors

//! The adapter library's values and the run's, one for one: the bodies the built-in transports encode are the run's
//! values, so a body arrives here exactly as the run loop would have handed it to them.

use std::collections::BTreeMap;

use sarita_arena::value::Value;
use sarita_arena_adapter::Value as Wire;

/// A value from the session as the run's value. Bytes never arrive (this adapter does not declare `BINARY`, so Arena
/// sends a binary value as its `{ "encoding": "base64", "data": … }` object); were they to, they are taken as text.
pub(crate) fn to_run(value: Wire) -> Value {
    match value {
        Wire::Null => Value::Null,
        Wire::Bool(b) => Value::Boolean(b),
        Wire::Int(i) => Value::Integer(i),
        Wire::Real(r) => Value::Real(r),
        Wire::Text(text) => Value::String(text),
        Wire::Bytes(bytes) => Value::String(String::from_utf8_lossy(&bytes).into_owned()),
        Wire::List(items) => Value::Array(items.into_iter().map(to_run).collect()),
        Wire::Object(fields) => {
            Value::Object(fields.into_iter().map(|(k, v)| (k, to_run(v))).collect())
        }
    }
}

/// A run's value for the session.
pub(crate) fn to_wire(value: Value) -> Wire {
    match value {
        Value::Null => Wire::Null,
        Value::Boolean(b) => Wire::Bool(b),
        Value::Integer(i) => Wire::Int(i),
        Value::Real(r) => Wire::Real(r),
        Value::String(text) => Wire::Text(text),
        Value::Array(items) => Wire::List(items.into_iter().map(to_wire).collect()),
        Value::Object(fields) => Wire::Object(
            fields
                .into_iter()
                .map(|(k, v)| (k, to_wire(v)))
                .collect::<BTreeMap<_, _>>(),
        ),
    }
}

/// A config value as the text a built-in property would have (`5`, `true`, `"x"` → `x`); lists and objects have
/// none.
pub(crate) fn as_text(value: &Wire) -> Option<String> {
    match value {
        Wire::Text(text) => Some(text.clone()),
        Wire::Int(i) => Some(i.to_string()),
        Wire::Real(r) => Some(sarita_arena::value::real_text(*r)),
        Wire::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_cross_both_ways_unchanged() {
        let run = Value::Object(
            [
                ("n".to_owned(), Value::Integer(3)),
                ("r".to_owned(), Value::Real(3.0)),
                (
                    "l".to_owned(),
                    Value::Array(vec![Value::Null, Value::Boolean(true)]),
                ),
                ("t".to_owned(), Value::String("x".into())),
            ]
            .into(),
        );
        assert_eq!(to_run(to_wire(run.clone())), run);
        assert_eq!(as_text(&Wire::Int(5)).as_deref(), Some("5"));
        assert_eq!(as_text(&Wire::Text("a".into())).as_deref(), Some("a"));
    }
}
