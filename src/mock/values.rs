// Copyright (c) 2026 the Sarita project authors

//! Conversions between rule-engine facts and Arena values, and the argument helpers of Arena's GRL functions (Swift
//! `FactBridge`). Arena never uses the rule engine's own text output: object keys are always sorted here.

use std::collections::HashMap;

use sarita_stream::model::FactValue;

use crate::value::{Object, Value};

/// The deepest nesting a value may have when it crosses between the rule engine and Arena; deeper parts become
/// `null` (and a fact kept between inputs that is deeper is a mock error), so no conversion can exhaust the stack.
pub const MAX_FACT_DEPTH: usize = 128;

/// An Arena value as a fact.
pub fn fact(value: &Value) -> FactValue {
    fact_at(value, 0)
}

fn fact_at(value: &Value, depth: usize) -> FactValue {
    if depth > MAX_FACT_DEPTH {
        return FactValue::Null;
    }
    let next = depth.saturating_add(1);
    match value {
        Value::Null => FactValue::Null,
        Value::Boolean(b) => FactValue::Boolean(*b),
        Value::Integer(i) => FactValue::Integer(*i),
        Value::Real(r) => FactValue::Real(*r),
        Value::String(s) => FactValue::String(s.clone()),
        Value::Array(items) => FactValue::Array(items.iter().map(|v| fact_at(v, next)).collect()),
        Value::Object(fields) => FactValue::Object(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), fact_at(v, next)))
                .collect::<HashMap<_, _>>(),
        ),
    }
}

/// A fact as an Arena value: dates become ISO 8601 text, object keys are sorted.
pub fn value(fact: &FactValue) -> Value {
    value_at(fact, 0)
}

fn value_at(fact: &FactValue, depth: usize) -> Value {
    if depth > MAX_FACT_DEPTH {
        return Value::Null;
    }
    let next = depth.saturating_add(1);
    match fact {
        FactValue::Null => Value::Null,
        FactValue::Boolean(b) => Value::Boolean(*b),
        FactValue::Integer(i) => Value::Integer(*i),
        FactValue::Real(r) => Value::Real(*r),
        FactValue::String(s) => Value::String(s.clone()),
        FactValue::Date(ms) => Value::String(iso8601(*ms)),
        FactValue::Array(items) => Value::Array(items.iter().map(|v| value_at(v, next)).collect()),
        FactValue::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), value_at(v, next)))
                .collect::<Object>(),
        ),
    }
}

/// Whether `fact` nests deeper than `limit` levels (looks no deeper than `limit + 1`).
pub fn nests_deeper_than(fact: &FactValue, limit: usize) -> bool {
    let Some(rest) = limit.checked_sub(1) else {
        return matches!(fact, FactValue::Array(_) | FactValue::Object(_));
    };
    match fact {
        FactValue::Array(items) => items.iter().any(|v| nests_deeper_than(v, rest)),
        FactValue::Object(fields) => fields.values().any(|v| nests_deeper_than(v, rest)),
        _ => false,
    }
}

/// Canonical JSON of a fact (Arena's `ToJSON`).
pub fn canonical_json(fact: &FactValue) -> String {
    value(fact).canonical_json()
}

/// A number argument: integers and reals.
pub fn number(fact: Option<&FactValue>) -> Option<f64> {
    match fact? {
        FactValue::Integer(i) => Some(*i as f64),
        FactValue::Real(r) => Some(*r),
        _ => None,
    }
}

/// A text argument: strings, and numbers and booleans as text.
pub fn string(fact: Option<&FactValue>) -> Option<String> {
    match fact? {
        FactValue::String(s) => Some(s.clone()),
        FactValue::Integer(i) => Some(i.to_string()),
        FactValue::Real(r) => Some(Value::Real(*r).canonical_json()),
        FactValue::Boolean(b) => Some(if *b { "true" } else { "false" }.to_owned()),
        _ => None,
    }
}

/// Text for `Log`: strings as they are, everything else as canonical JSON.
pub fn text(fact: &FactValue) -> String {
    match fact {
        FactValue::String(s) => s.clone(),
        other => canonical_json(other),
    }
}

/// `2026-01-01T00:00:00.000Z` for milliseconds since 1970, UTC; `Invalid Date` outside JavaScript's date range.
pub fn iso8601(millis: i64) -> String {
    // Within ±8.64e15 ms every step below stays far inside i64.
    if millis.unsigned_abs() > 8_640_000_000_000_000 {
        return "Invalid Date".to_owned();
    }
    let seconds = millis.div_euclid(1000);
    let ms = millis.rem_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let second_of_day = seconds.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        second_of_day / 3600,
        (second_of_day % 3600) / 60,
        second_of_day % 60
    )
}

/// Days since 1970-01-01 → proleptic Gregorian (year, month, day); Howard Hinnant's `civil_from_days`. The caller
/// keeps `z0` within ±10^8, so nothing overflows.
fn civil_from_days(z0: i64) -> (i64, i64, i64) {
    let z = z0 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}
