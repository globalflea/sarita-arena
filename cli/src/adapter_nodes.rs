// Copyright (c) 2026 the Sarita project authors

//! `adapter check --config <nodes.json>`: the nodes of `Configure`, as a JSON object of node name → `{ "role": "real"
//! | "mock", "config": { … } }` (role `real` when left out; config an empty object when left out).

#![cfg(feature = "adapter")]

use sarita_arena::value::{Value, decode_json};
use sarita_arena_live::env::{AdapterNode, NodeRole};

/// The nodes in `path`, in name order.
pub fn load(path: &str) -> Result<Vec<AdapterNode>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let value = decode_json(&bytes).map_err(|e| format!("{path}: {e}"))?;
    let Value::Object(nodes) = value else {
        return Err(format!(
            "{path}: expected an object of node name → {{ \"role\": …, \"config\": {{ … }} }}"
        ));
    };
    nodes
        .into_iter()
        .map(|(name, node)| {
            let Value::Object(mut fields) = node else {
                return Err(format!("{path}: node {name} must be an object"));
            };
            let role = match fields.remove("role") {
                None => NodeRole::Real,
                Some(Value::String(role)) if role == "real" => NodeRole::Real,
                Some(Value::String(role)) if role == "mock" => NodeRole::Mock,
                Some(_) => {
                    return Err(format!(
                        "{path}: the role of {name} must be \"real\" or \"mock\""
                    ));
                }
            };
            let config = match fields.remove("config") {
                None => Value::Object(Default::default()),
                Some(config @ Value::Object(_)) => config,
                Some(_) => return Err(format!("{path}: the config of {name} must be an object")),
            };
            if let Some(other) = fields.keys().next() {
                return Err(format!(
                    "{path}: node {name} has an unknown field '{other}' (role, config)"
                ));
            }
            Ok(AdapterNode {
                name,
                role,
                config,
                reset: false,
                awaited: false,
                template: None,
            })
        })
        .collect()
}
