// Copyright (c) 2026 the Sarita project authors

//! Dynamic values: the data that scenario expressions read and produce, that `share` writes to the blackboard and
//! that message payloads decode to.
//!
//! A [`Value`] is JSON-shaped (null, boolean, integer, real, string, array, object). Objects are [`BTreeMap`]s, so
//! their keys are always in sorted order: two equal objects print, compare and serialise the same way however they
//! were built. The text forms used in traces ([`Value::canonical_json`], [`Value::payload_text`]) match the Swift
//! version byte for byte, including how reals print.

mod json;
mod path;
mod real;

use std::collections::BTreeMap;

pub use json::{JsonError, decode_json, decode_payload, encode_json};
pub(crate) use path::follow;
pub use path::{PathSegment, lookup_path, parse_path};
pub(crate) use real::literal_real_text;
pub use real::real_text;

/// An object: keys in sorted order, each with a value.
pub type Object = BTreeMap<String, Value>;

/// A JSON-shaped dynamic value.
///
/// Equality is strict about types: `Integer(3)` is not equal to `Real(3.0)`. Reals compare with IEEE rules, so a
/// `NaN` is not equal to itself.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Value {
    /// No value; what a missing field reads as.
    #[default]
    Null,
    /// `true` or `false`.
    Boolean(bool),
    /// A 64-bit signed integer.
    Integer(i64),
    /// A 64-bit floating-point number.
    Real(f64),
    /// Text.
    String(String),
    /// An ordered list of values.
    Array(Vec<Value>),
    /// Keys (sorted) with values.
    Object(Object),
}

impl Value {
    /// The value as an integer: integers as they are, reals only when they hold a whole number that an `i64` can
    /// hold exactly.
    pub fn as_integer(&self) -> Option<i64> {
        match self {
            Value::Integer(i) => Some(*i),
            Value::Real(r) => exact_integer(*r),
            _ => None,
        }
    }

    /// The value as a real: reals as they are, integers converted (large integers lose precision).
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Real(r) => Some(*r),
            Value::Integer(i) => Some(*i as f64),
            _ => None,
        }
    }

    /// The text of a string value.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    /// The flag of a boolean value.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Boolean(b) => Some(*b),
            _ => None,
        }
    }

    /// The elements of an array value.
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }

    /// The entries of an object value.
    pub fn as_object(&self) -> Option<&Object> {
        match self {
            Value::Object(fields) => Some(fields),
            _ => None,
        }
    }

    /// Whether this is exactly `true`. Scenario logic treats every other value (numbers, strings, `null`) as false.
    pub fn is_true(&self) -> bool {
        matches!(self, Value::Boolean(true))
    }

    /// The field `key` of an object; `None` for a missing key or a value that is not an object.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_object().and_then(|fields| fields.get(key))
    }

    /// The element at `index` of an array; `None` past the end or for a value that is not an array.
    pub fn at(&self, index: u64) -> Option<&Value> {
        let index = usize::try_from(index).ok()?;
        self.as_array().and_then(|items| items.get(index))
    }

    /// Canonical JSON text: object keys sorted, no whitespace, non-finite reals as `null`, reals written the way
    /// Swift writes a `Double` (`1.0`, `0.1`, `1e+16`, `1e-05`). Equal values always give equal text.
    pub fn canonical_json(&self) -> String {
        let mut out = String::new();
        json::write_canonical(self, &mut out);
        out
    }

    /// Payload text for telemetry and adapters: a string as it is, anything else as canonical JSON.
    pub fn payload_text(&self) -> String {
        match self {
            Value::String(s) => s.clone(),
            other => other.canonical_json(),
        }
    }
}

/// `value` as an `i64` if it is a whole number within range.
pub(crate) fn exact_integer(value: f64) -> Option<i64> {
    // 2^63 is exactly representable; every whole double in [-2^63, 2^63) converts without loss.
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    (value.is_finite() && value.fract() == 0.0 && (-LIMIT..LIMIT).contains(&value))
        .then_some(value as i64)
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Value::Boolean(value)
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Value::Integer(value)
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Value::Real(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Value::String(value.to_owned())
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Value::String(value)
    }
}

impl From<Vec<Value>> for Value {
    fn from(value: Vec<Value>) -> Self {
        Value::Array(value)
    }
}

impl From<Object> for Value {
    fn from(value: Object) -> Self {
        Value::Object(value)
    }
}
