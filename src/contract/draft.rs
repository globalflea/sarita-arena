// Copyright (c) 2026 the Sarita project authors

//! Exchanges seen in a trace, and a contract drafted from them (Swift `ObservedExchange`, `ContractDraft`): one
//! operation per method and path pattern (segments with a digit become parameters), schemas inferred from every
//! body seen. A draft is a starting point to tighten by hand.

use std::collections::{BTreeMap, BTreeSet};

use super::inference::schema;
use super::model::{ApiContract, ContractFormat, HttpOperation};
use super::readers::METHODS;
use crate::trace::Frame;
use crate::value::{Value, decode_json};

/// One request to a node and its response, from a run's trace.
#[derive(Debug, Clone, PartialEq)]
pub struct ObservedExchange {
    /// The requesting node.
    pub source: String,
    /// The node the request was delivered to.
    pub target: String,
    /// `GET`, `POST`, …
    pub method: String,
    /// The path without its query.
    pub path: String,
    /// The names of the query's parameters.
    pub query: Vec<String>,
    /// The request body.
    pub body: Value,
    /// The response's status (none: no response in the trace).
    pub status: Option<i64>,
    /// The response's body.
    pub response_body: Option<Value>,
}

impl ObservedExchange {
    /// Requests delivered to `node` (every node if `None`), in trace order, paired with their responses by
    /// exchange id.
    pub fn collect(frames: &[Frame], node: Option<&str>) -> Vec<ObservedExchange> {
        let mut requests: Vec<(i64, ObservedExchange)> = Vec::new();
        let mut responses: BTreeMap<i64, (i64, Value)> = BTreeMap::new();
        for frame in frames.iter().filter(|f| f.event_type == "DELIVERED") {
            // Every DELIVERED payload is canonical JSON; anything else is not a delivery to draft from.
            let Ok(delivered) = decode_json(frame.payload.as_bytes()) else {
                continue;
            };
            let kind = delivered.get("type").and_then(Value::as_str).unwrap_or("");
            if kind == "RESPONSE"
                && let Some(response) = delivered.get("payload")
                && let Some(id) = response.get("exchange").and_then(Value::as_integer)
            {
                let status = response
                    .get("status")
                    .and_then(Value::as_integer)
                    .unwrap_or(0);
                let body = response.get("body").cloned().unwrap_or(Value::Null);
                responses.insert(id, (status, body));
                continue;
            }
            let (Some(full), Some(id)) = (
                delivered.get("path").and_then(Value::as_str),
                delivered.get("exchange").and_then(Value::as_integer),
            ) else {
                continue;
            };
            if node.is_some_and(|n| n != frame.source_node) {
                continue;
            }
            let (path, query) = split_query(full);
            requests.push((
                id,
                ObservedExchange {
                    source: delivered
                        .get("from")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    target: frame.source_node.clone(),
                    method: kind.to_uppercase(),
                    path,
                    query,
                    body: delivered.get("payload").cloned().unwrap_or(Value::Null),
                    status: None,
                    response_body: None,
                },
            ));
        }
        requests
            .into_iter()
            .map(|(id, mut request)| {
                if let Some((status, body)) = responses.get(&id) {
                    request.status = Some(*status);
                    request.response_body = Some(body.clone());
                }
                request
            })
            .collect()
    }
}

/// Swift's `split(separator: "?", maxSplits: 1)` (empty parts dropped): the path (`/` if none) and the names of
/// the query's parameters.
fn split_query(full: &str) -> (String, Vec<String>) {
    let parts: Vec<&str> = full.splitn(2, '?').filter(|p| !p.is_empty()).collect();
    let path = parts.first().map_or("/", |p| *p).to_owned();
    let query = match parts.get(1) {
        Some(query) => query
            .split('&')
            .filter(|p| !p.is_empty())
            .map(|pair| {
                pair.split('=')
                    .find(|p| !p.is_empty())
                    .unwrap_or("")
                    .to_owned()
            })
            .collect(),
        None => Vec::new(),
    };
    (path, query)
}

/// A contract drafted from `exchanges`: operations sorted by path, then method.
pub fn draft(exchanges: &[ObservedExchange], title: &str) -> ApiContract {
    let mut contract = ApiContract::new(ContractFormat::OpenApi, "3.1.0", title);
    let mut groups: BTreeMap<String, Vec<&ObservedExchange>> = BTreeMap::new();
    for exchange in exchanges {
        let key = format!("{} {}", exchange.method, template(&exchange.path));
        groups.entry(key).or_default().push(exchange);
    }
    let mut keys: Vec<&String> = groups.keys().collect();
    keys.sort_by_key(|key| sort_key(key));
    for key in keys {
        let Some(samples) = groups.get(key) else {
            continue;
        };
        let Some(first) = samples.first() else {
            continue;
        };
        let path = key.split_once(' ').map_or("", |(_, p)| p);
        let bodies: Vec<Value> = samples
            .iter()
            .map(|s| s.body.clone())
            .filter(|b| *b != Value::Null)
            .collect();
        let statuses: BTreeSet<i64> = samples.iter().filter_map(|s| s.status).collect();
        let mut operation = HttpOperation::new(&first.method, path);
        for status in statuses {
            let seen: Vec<Value> = samples
                .iter()
                .filter(|s| s.status == Some(status))
                .filter_map(|s| s.response_body.clone())
                .filter(|b| *b != Value::Null)
                .collect();
            let inferred = if seen.is_empty() {
                Value::Null
            } else {
                schema(&seen, true)
            };
            operation.responses.insert(status.to_string(), inferred);
        }
        operation.request = (!bodies.is_empty()).then(|| schema(&bodies, true));
        contract.operations.push(operation);
    }
    contract
}

/// `/devices/1/store` → `/devices/{deviceId}/store`; `/orders/O-17` → `/orders/{orderId}`.
pub fn template(path: &str) -> String {
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut out = Vec::with_capacity(segments.len());
    for (i, segment) in segments.iter().enumerate() {
        if !segment.chars().any(char::is_numeric) {
            out.push((*segment).to_owned());
            continue;
        }
        let previous = i.checked_sub(1).and_then(|p| segments.get(p));
        let mut name = match previous {
            Some(word) if !word.chars().any(char::is_numeric) => format!("{}Id", singular(word)),
            _ => format!("p{i}"),
        };
        while names.contains(&name) {
            name.push('_');
        }
        names.insert(name.clone());
        out.push(format!("{{{name}}}"));
    }
    format!("/{}", out.join("/"))
}

fn singular(word: &str) -> String {
    let base = if let Some(stem) = word.strip_suffix("ies") {
        format!("{stem}y")
    } else {
        word.strip_suffix('s').unwrap_or(word).to_owned()
    };
    let mut parts = base
        .split(|c: char| !c.is_alphabetic() && !c.is_numeric())
        .filter(|p| !p.is_empty());
    let Some(first) = parts.next() else {
        return "p".to_owned();
    };
    let mut out = first.to_lowercase();
    for part in parts {
        let mut chars = part.chars();
        if let Some(c) = chars.next() {
            out.extend(c.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

/// `"<path> <rank of the method>"`: by path, then in the usual method order.
fn sort_key(key: &str) -> String {
    let (method, path) = key.split_once(' ').unwrap_or((key, ""));
    let rank = METHODS
        .iter()
        .position(|m| *m == method.to_lowercase())
        .unwrap_or(99);
    format!("{path} {rank}")
}
