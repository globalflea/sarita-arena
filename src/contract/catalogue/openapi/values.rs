// Copyright (c) 2026 the Sarita project authors

//! What a schema says of a value: its description, its bounds, its values.

use serde_json::{Value as Json, json};

use super::super::field::Field;
use super::super::{MAX_VALUE_BYTES, shortened};
use super::shape::Shape;
use crate::contract::ordered::Node;
use crate::value::Value;

/// Bounds of which the larger one counts when two parts of a schema state one.
const LEAST: [&str; 5] = [
    "minimum",
    "exclusiveMinimum",
    "minLength",
    "minItems",
    "minProperties",
];
/// Bounds of which the smaller one counts.
const MOST: [&str; 5] = [
    "maximum",
    "exclusiveMaximum",
    "maxLength",
    "maxItems",
    "maxProperties",
];
/// Keywords taken as they are; two parts that state different ones make the field raw.
const PLAIN: [&str; 6] = [
    "format",
    "pattern",
    "multipleOf",
    "uniqueItems",
    "contentEncoding",
    "contentMediaType",
];

/// Adds the bounds, formats and values that the schema states.
pub(super) fn bounds(shape: &Shape, field: &mut Field) {
    let number = |node: &Node| node.scalar().and_then(Value::as_f64);
    for (keys, sign) in [(LEAST, 1.0), (MOST, -1.0)] {
        for key in keys {
            let strictness = |node: &&Node| number(node).map(|n| n * sign);
            let stated = shape.all(key).filter(|node| number(node).is_some());
            let strictest = stated.reduce(|a, b| {
                let stricter = strictness(&b) > strictness(&a);
                if stricter { b } else { a }
            });
            if let Some(json) = strictest.and_then(|n| n.to_json_within(MAX_VALUE_BYTES)) {
                field.put(key, json);
            }
        }
    }
    // OpenAPI 3.0 says with a boolean that the bound itself is not allowed.
    for (flag, bound) in [
        ("exclusiveMinimum", "minimum"),
        ("exclusiveMaximum", "maximum"),
    ] {
        if shape.all(flag).any(|node| node.is(true))
            && let Some(value) = field.details.remove(bound)
        {
            field.put(flag, value);
        }
    }
    for key in PLAIN {
        if let Some(json) = agreed(shape, key, field) {
            field.put(key, json);
        }
    }
    let values = match agreed(shape, "const", field) {
        Some(one) => Some(vec![one]),
        None => match agreed(shape, "enum", field) {
            Some(Json::Array(values)) => Some(values),
            _ => None,
        },
    };
    if let Some(values) = values {
        let nulls = values.iter().filter(|v| v.is_null()).count();
        let values = values.into_iter().filter(|v| !v.is_null());
        let values: Vec<Json> = values.map(|v| json!({ "value": v })).collect();
        if nulls > 0 {
            field.put("nullable", true);
        }
        field.put("enum", values);
    }
}

/// What a schema says of a value without narrowing it.
pub(super) fn describe(shape: &Shape, field: &mut Field) {
    for key in ["title", "description"] {
        if let Some(text) = shape.get(key).and_then(Node::text) {
            field.put(key, shortened(text));
        }
    }
    for key in ["nullable", "readOnly", "writeOnly", "deprecated"] {
        if shape.get(key).is_some_and(|node| node.is(true)) {
            field.put(key, true);
        }
    }
    if let Some(default) = shape.get("default") {
        value(field, "default", default);
    }
    let first = |node: &Node| node.items().first().cloned();
    let example = shape.get("example").cloned();
    if let Some(example) = example.or_else(|| shape.get("examples").and_then(first)) {
        value(field, "example", &example);
    }
}

/// Adds a default or an example, or its name to `omitted` when it is too large.
pub(super) fn value(field: &mut Field, key: &str, node: &Node) {
    match node.to_json_within(MAX_VALUE_BYTES) {
        Some(json) => field.put(key, json),
        None => {
            let mut omitted = field
                .detail("omitted")
                .cloned()
                .unwrap_or_else(|| json!([]));
            if let Some(names) = omitted.as_array_mut() {
                names.push(json!(key));
            }
            field.put("omitted", omitted);
        }
    }
}

/// The value of `key` that every part of the schema that states one agrees on; the field is raw when they do not.
fn agreed(shape: &Shape, key: &str, field: &mut Field) -> Option<Json> {
    let mut stated = shape.all(key).map(|n| n.to_json_within(MAX_VALUE_BYTES));
    let first = stated.next()?;
    let Some(first) = first else {
        field.raw = Some(format!(
            "its '{key}' is larger than {MAX_VALUE_BYTES} bytes"
        ));
        return None;
    };
    if stated.any(|other| other.as_ref() != Some(&first)) {
        field.raw = Some(format!("two parts of the schema state a different '{key}'"));
        return None;
    }
    Some(first)
}

/// The type of a value.
pub(super) fn kind_of(node: &Node) -> &'static str {
    match node.scalar() {
        Some(Value::String(_)) => "string",
        Some(Value::Integer(_)) => "integer",
        Some(Value::Real(_)) => "number",
        Some(Value::Boolean(_)) => "boolean",
        _ if node.is_mapping() => "object",
        _ if node.is_sequence() => "array",
        _ => "any",
    }
}

/// About how many bytes the field takes.
pub(super) fn weight(field: &Field) -> usize {
    let details = field.details.iter().map(|(key, value)| {
        let value = match value {
            Json::String(text) => text.len(),
            Json::Array(_) | Json::Object(_) => value.to_string().len(),
            _ => 8,
        };
        key.len().saturating_add(value)
    });
    details.fold(field.path.len(), usize::saturating_add)
}
