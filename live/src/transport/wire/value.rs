// Copyright (c) 2026 the Sarita project authors

//! The run's values and the codec's (JSON), both ways.

use sarita_arena::value::Value;
use serde_json::{Number, Value as Json};

/// A value of the run as the codec takes it. A real that JSON lacks is the string the codec has for it.
pub(super) fn to_json(value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Boolean(set) => Json::Bool(*set),
        Value::Integer(number) => Json::from(*number),
        Value::Real(number) => match Number::from_f64(*number) {
            Some(number) => Json::Number(number),
            None if number.is_nan() => Json::from("NaN"),
            None if *number > 0.0 => Json::from("Infinity"),
            None => Json::from("-Infinity"),
        },
        Value::String(text) => Json::from(text.as_str()),
        Value::Array(items) => Json::Array(items.iter().map(to_json).collect()),
        Value::Object(fields) => {
            let fields = fields.iter().map(|(name, v)| (name.clone(), to_json(v)));
            Json::Object(fields.collect())
        }
    }
}

/// A decoded value as one of the run. The run's integers have 64 bits with a sign: a larger one becomes a real, as it
/// does in any JSON the run reads.
pub(super) fn from_json(value: Json) -> Value {
    match value {
        Json::Null => Value::Null,
        Json::Bool(set) => Value::Boolean(set),
        Json::Number(number) => match (number.as_i64(), number.as_f64()) {
            (Some(number), _) => Value::Integer(number),
            (None, Some(number)) => Value::Real(number),
            (None, None) => Value::Null,
        },
        Json::String(text) => Value::String(text),
        Json::Array(items) => Value::Array(items.into_iter().map(from_json).collect()),
        Json::Object(fields) => {
            let fields = fields.into_iter().map(|(name, v)| (name, from_json(v)));
            Value::Object(fields.collect())
        }
    }
}
