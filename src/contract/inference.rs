// Copyright (c) 2026 the Sarita project authors

//! JSON Schema (2020-12) that every sample satisfies (Swift `SchemaInference`): the union of the types seen,
//! object properties from all samples with `required` = present in every sample, array items from all
//! elements, `format: date-time` when every string is an ISO 8601 timestamp.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::value::{Object, Value};

static TIMESTAMP: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:?\d{2})$").ok()
});

/// The schema of `samples`; with `example`, the first sample as `examples`.
pub fn schema(samples: &[Value], example: bool) -> Value {
    let all: Vec<&Value> = samples.iter().collect();
    let mut out = infer(&all);
    if example
        && let Some(first) = samples.first()
        && let Value::Object(fields) = &mut out
    {
        fields.insert("examples".into(), Value::Array(vec![first.clone()]));
    }
    out
}

fn infer(samples: &[&Value]) -> Value {
    let mut types: Vec<&str> = Vec::new();
    let mut objects: Vec<&Object> = Vec::new();
    let mut items: Vec<&Value> = Vec::new();
    let mut strings: Vec<&str> = Vec::new();
    let mut saw_array = false;
    for sample in samples.iter().copied() {
        let kind = match sample {
            Value::Null => "null",
            Value::Boolean(_) => "boolean",
            Value::Integer(_) => "integer",
            Value::Real(_) => "number",
            Value::String(s) => {
                strings.push(s);
                "string"
            }
            Value::Array(list) => {
                items.extend(list);
                saw_array = true;
                "array"
            }
            Value::Object(fields) => {
                objects.push(fields);
                "object"
            }
        };
        if !types.contains(&kind) {
            types.push(kind);
        }
    }
    if types.contains(&"number") {
        types.retain(|t| *t != "integer");
    }
    types.sort_unstable();
    let mut schema = Object::new();
    match types.as_slice() {
        [] => {}
        [one] => {
            schema.insert("type".into(), Value::from(*one));
        }
        many => {
            schema.insert(
                "type".into(),
                Value::Array(many.iter().map(|t| Value::from(*t)).collect()),
            );
        }
    }
    if !objects.is_empty() {
        let keys: BTreeSet<&String> = objects.iter().flat_map(|o| o.keys()).collect();
        let properties: Object = keys
            .iter()
            .map(|key| {
                let values: Vec<&Value> = objects.iter().filter_map(|o| o.get(*key)).collect();
                ((*key).clone(), infer(&values))
            })
            .collect();
        schema.insert("properties".into(), Value::Object(properties));
        let required: Vec<Value> = keys
            .iter()
            .filter(|key| objects.iter().all(|o| o.contains_key(**key)))
            .map(|key| Value::from(key.as_str()))
            .collect();
        if !required.is_empty() {
            schema.insert("required".into(), Value::Array(required));
        }
    }
    if saw_array {
        let item_schema = if items.is_empty() {
            Value::Object(Object::new())
        } else {
            infer(&items)
        };
        schema.insert("items".into(), item_schema);
    }
    if !strings.is_empty() && strings.iter().all(|s| is_timestamp(s)) {
        schema.insert("format".into(), Value::from("date-time"));
    }
    Value::Object(schema)
}

fn is_timestamp(text: &str) -> bool {
    text.chars().count() >= 20 && TIMESTAMP.as_ref().is_some_and(|r| r.is_match(text))
}
