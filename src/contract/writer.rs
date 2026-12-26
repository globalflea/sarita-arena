// Copyright (c) 2026 the Sarita project authors

//! A contract written as an OpenAPI 3.1 document, and a draft merged into an existing document (Swift
//! `OpenAPIWriter`).

use super::model::{ApiContract, HttpOperation};
use super::readers::operations;
use super::refs::RefResolver;
use crate::value::{Object, Value};

/// Key order for YAML output: the usual reading order of an OpenAPI document.
pub const KEY_ORDER: [&str; 21] = [
    "openapi",
    "info",
    "title",
    "version",
    "paths",
    "summary",
    "operationId",
    "parameters",
    "name",
    "in",
    "requestBody",
    "responses",
    "description",
    "content",
    "schema",
    "type",
    "properties",
    "required",
    "items",
    "format",
    "examples",
];

fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Object(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

/// `contract` as an OpenAPI 3.1 document.
pub fn document(contract: &ApiContract) -> Value {
    let mut paths = Object::new();
    for op in &contract.operations {
        let entry = paths
            .entry(op.path.clone())
            .or_insert_with(|| Value::Object(Object::new()));
        if let Value::Object(item) = entry {
            item.insert(op.method.to_lowercase(), operation(op));
        }
    }
    object([
        ("openapi", Value::from("3.1.0")),
        (
            "info",
            object([
                ("title", Value::from(contract.title.as_str())),
                ("version", Value::from("draft")),
            ]),
        ),
        ("paths", Value::Object(paths)),
    ])
}

fn operation(op: &HttpOperation) -> Value {
    let mut out = Object::new();
    if let Some(id) = &op.operation_id {
        out.insert("operationId".into(), Value::from(id.as_str()));
    }
    let names: Vec<&str> = op
        .path
        .split('/')
        .filter(|s| s.len() >= 2 && s.starts_with('{') && s.ends_with('}'))
        .filter_map(|s| s.get(1..s.len().saturating_sub(1)))
        .collect();
    if !names.is_empty() {
        let parameters = names.into_iter().map(|name| {
            object([
                ("name", Value::from(name)),
                ("in", Value::from("path")),
                ("required", Value::Boolean(true)),
                ("schema", object([("type", Value::from("string"))])),
            ])
        });
        out.insert("parameters".into(), Value::Array(parameters.collect()));
    }
    if let Some(request) = &op.request {
        let media = object([("application/json", object([("schema", request.clone())]))]);
        out.insert("requestBody".into(), object([("content", media)]));
    }
    let mut responses = Object::new();
    for (status, schema) in &op.responses {
        let mut response = Object::from([("description".to_owned(), Value::from("observed"))]);
        if *schema != Value::Null {
            let media = object([("application/json", object([("schema", schema.clone())]))]);
            response.insert("content".into(), media);
        }
        responses.insert(status.clone(), Value::Object(response));
    }
    out.insert("responses".into(), Value::Object(responses));
    Value::Object(out)
}

/// Adds the draft's operations and statuses that `document` lacks; everything already there is kept as written.
/// Returns the new document and what was added (`POST /x`, `POST /x 409`).
pub fn merge(draft: &ApiContract, document: &Value) -> (Value, Vec<String>) {
    let Value::Object(root) = document else {
        return (document.clone(), Vec::new());
    };
    let mut root = root.clone();
    let mut paths = match root.get("paths") {
        Some(Value::Object(paths)) => paths.clone(),
        _ => Object::new(),
    };
    let mut refs = RefResolver::new(document.clone(), None, "document");
    let existing = operations(document, document.get("swagger").is_some(), &mut refs);
    let mut added = Vec::new();
    for op in &draft.operations {
        let concrete_path = concrete(&op.path);
        let method = op.method.to_lowercase();
        if let Some(known) = existing
            .iter()
            .find(|k| k.method == op.method && k.matches(&concrete_path))
        {
            let mut missing: Vec<&String> = op
                .responses
                .keys()
                .filter(|s| known.response_for(s.parse().unwrap_or(0)).is_none())
                .collect();
            missing.sort();
            let known_method = known.method.to_lowercase();
            let Some(Value::Object(item)) = paths.get_mut(&known.path) else {
                continue;
            };
            if missing.is_empty() {
                continue;
            }
            let Some(Value::Object(found)) = item.get_mut(&known_method) else {
                continue;
            };
            let written = operation(op);
            let mut responses = match found.get("responses") {
                Some(Value::Object(r)) => r.clone(),
                _ => Object::new(),
            };
            for status in missing {
                if let Some(response) = written.get("responses").and_then(|r| r.get(status)) {
                    responses.insert(status.clone(), response.clone());
                }
                added.push(format!("{} {} {status}", known.method, known.path));
            }
            found.insert("responses".into(), Value::Object(responses));
        } else {
            // Under the document's own template for the same route, if it has one (`/devices/{id}`).
            let probe = HttpOperation::new(&op.method, &op.path);
            let key = paths
                .keys()
                .find(|p| {
                    HttpOperation::new("GET", p).matches(&concrete_path)
                        && probe.matches(&concrete(p))
                })
                .cloned()
                .unwrap_or_else(|| op.path.clone());
            let mut renamed = op.clone();
            renamed.path.clone_from(&key);
            let entry = paths
                .entry(key.clone())
                .or_insert_with(|| Value::Object(Object::new()));
            if let Value::Object(item) = entry {
                item.insert(method, operation(&renamed));
            } else {
                *entry = object([(method.as_str(), operation(&renamed))]);
            }
            added.push(format!("{} {key}", op.method));
        }
    }
    root.insert("paths".into(), Value::Object(paths));
    (Value::Object(root), added)
}

/// `/devices/{deviceId}/store` → `/devices/x/store`, to match it against another document's templates.
fn concrete(template: &str) -> String {
    let parts: Vec<&str> = template
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| if s.starts_with('{') { "x" } else { s })
        .collect();
    format!("/{}", parts.join("/"))
}
