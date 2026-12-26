// Copyright (c) 2026 the Sarita project authors

//! Partial matching for `contains`.

use crate::value::Value;

/// `whole contains part`:
/// - string, string: `part` is a substring of `whole` (an empty `part` is not, as in Swift);
/// - object, object: every key of `part` is in `whole` with a matching value ([`structure_matches`]);
/// - array, array: every element of `part` matches some element of `whole`;
/// - array, anything else: some element of `whole` matches `part`;
/// - otherwise false.
pub fn contains(whole: &Value, part: &Value) -> bool {
    match (whole, part) {
        (Value::String(whole), Value::String(part)) => {
            !part.is_empty() && whole.contains(part.as_str())
        }
        (Value::Object(_), Value::Object(_)) => structure_matches(whole, part),
        (Value::Array(items), Value::Array(expected)) => expected
            .iter()
            .all(|e| items.iter().any(|item| structure_matches(item, e))),
        (Value::Array(items), _) => items.iter().any(|item| structure_matches(item, part)),
        _ => false,
    }
}

/// Structural match: objects partially (every expected key present and matching), arrays by containment, numbers
/// across integer and real (`2` matches `2.0`), everything else by equality.
pub fn structure_matches(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => expected
            .iter()
            .all(|(key, value)| actual.get(key).is_some_and(|a| structure_matches(a, value))),
        (Value::Array(actual), Value::Array(expected)) => expected
            .iter()
            .all(|e| actual.iter().any(|a| structure_matches(a, e))),
        _ => match (actual.as_f64(), expected.as_f64()) {
            (Some(a), Some(e)) => a == e,
            _ => actual == expected,
        },
    }
}
