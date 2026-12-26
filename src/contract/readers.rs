// Copyright (c) 2026 the Sarita project authors

//! Reading a contract: OpenAPI 2.0 (Swagger) and 3.x operations, AsyncAPI 2.x and 3.x messages (Swift
//! `OpenAPIReader`, `AsyncAPIReader`, `APIContract.load`).

use std::collections::BTreeMap;
use std::path::Path;

use super::error::ContractError;
use super::model::{ApiContract, ContractFormat, HttpOperation, MessageAction, MessageOperation};
use super::refs::RefResolver;
use super::spec::{load_spec, parse_spec};
use crate::value::Value;

/// HTTP methods in the order operations of one path are listed.
pub const METHODS: [&str; 7] = ["get", "put", "post", "delete", "patch", "head", "options"];

impl ApiContract {
    /// Reads an OpenAPI 2.0/3.x or AsyncAPI 2.x/3.x file (JSON or YAML); `$ref` files resolve against the file
    /// that refers to them.
    ///
    /// # Errors
    /// The file (or a file it refers to) cannot be read, or it is neither OpenAPI nor AsyncAPI.
    pub fn load(path: &Path) -> Result<ApiContract, ContractError> {
        let document = load_spec(path)?;
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let mut refs = RefResolver::new(document.clone(), Some(path), &name);
        read(document, &name, &mut refs)
    }

    /// Reads a contract from text (`$ref`s to files stay unresolved).
    ///
    /// # Errors
    /// The text does not parse, or it is neither OpenAPI nor AsyncAPI.
    pub fn parse(text: &str, name: &str) -> Result<ApiContract, ContractError> {
        let document = parse_spec(text, name)?;
        let mut refs = RefResolver::new(document.clone(), None, name);
        read(document, name, &mut refs)
    }
}

fn read(document: Value, name: &str, refs: &mut RefResolver) -> Result<ApiContract, ContractError> {
    let text = |v: Option<&Value>| v.and_then(Value::as_str).map(str::to_owned);
    let title =
        text(document.get("info").and_then(|i| i.get("title"))).unwrap_or_else(|| name.to_owned());
    let mut contract = if let Some(version) =
        text(document.get("openapi")).or_else(|| text(document.get("swagger")))
    {
        let mut contract = ApiContract::new(ContractFormat::OpenApi, &version, &title);
        contract.operations = operations(&document, document.get("swagger").is_some(), refs);
        contract
    } else if let Some(version) = text(document.get("asyncapi")) {
        let mut contract = ApiContract::new(ContractFormat::AsyncApi, &version, &title);
        contract.messages = if version.starts_with('3') {
            version3(&document, refs)
        } else {
            version2(&document, refs)
        };
        contract
    } else {
        return Err(ContractError::UnknownFormat(name.to_owned()));
    };
    if let Some(error) = refs.take_error() {
        return Err(error);
    }
    contract.document = Some(document);
    Ok(contract)
}

/// The HTTP operations of an OpenAPI document (`swagger`: 2.0), by path then method.
pub(crate) fn operations(
    document: &Value,
    swagger: bool,
    refs: &mut RefResolver,
) -> Vec<HttpOperation> {
    let Some(Value::Object(paths)) = document.get("paths") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (path, item) in paths {
        let Some(item) = refs.resolve(Some(item)) else {
            continue;
        };
        for method in METHODS {
            let Some(operation) = item.get(method) else {
                continue;
            };
            let mut responses = BTreeMap::new();
            if let Some(Value::Object(by_status)) = operation.get("responses") {
                for (status, response) in by_status {
                    let resolved = refs.resolve(Some(response));
                    let schema = if swagger {
                        refs.resolve(resolved.as_ref().and_then(|r| r.get("schema")))
                    } else {
                        json_schema(resolved.as_ref().and_then(|r| r.get("content")), refs)
                    };
                    responses.insert(status.clone(), schema.unwrap_or(Value::Null));
                }
            }
            let request = if swagger {
                body_parameter(operation.get("parameters"), refs)
            } else {
                let body = refs.resolve(operation.get("requestBody"));
                json_schema(body.as_ref().and_then(|b| b.get("content")), refs)
            };
            let mut found = HttpOperation::new(method, path);
            found.operation_id = operation
                .get("operationId")
                .and_then(Value::as_str)
                .map(str::to_owned);
            found.request = request;
            found.responses = responses;
            out.push(found);
        }
    }
    out
}

/// The schema of `application/json` (or of the first media type, by name, whose name holds `json`).
fn json_schema(content: Option<&Value>, refs: &mut RefResolver) -> Option<Value> {
    let Some(Value::Object(media)) = content else {
        return None;
    };
    let key = if media.contains_key("application/json") {
        Some("application/json")
    } else {
        media
            .keys()
            .map(String::as_str)
            .find(|k| k.contains("json"))
    }?;
    let schema = media.get(key).and_then(|m| m.get("schema"));
    refs.resolve(schema)
}

/// Swagger 2.0: the schema of the `in: body` parameter.
fn body_parameter(parameters: Option<&Value>, refs: &mut RefResolver) -> Option<Value> {
    let Some(Value::Array(list)) = parameters else {
        return None;
    };
    for parameter in list {
        let resolved = refs.resolve(Some(parameter));
        if resolved
            .as_ref()
            .and_then(|p| p.get("in"))
            .and_then(Value::as_str)
            == Some("body")
        {
            return refs.resolve(resolved.as_ref().and_then(|p| p.get("schema")));
        }
    }
    None
}

/// AsyncAPI 2.x: `publish` (the application receives) and `subscribe` (it sends) of each channel.
fn version2(document: &Value, refs: &mut RefResolver) -> Vec<MessageOperation> {
    let Some(Value::Object(channels)) = document.get("channels") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (address, channel) in channels {
        let channel = refs.resolve(Some(channel));
        for (verb, action) in [
            ("publish", MessageAction::Receive),
            ("subscribe", MessageAction::Send),
        ] {
            let Some(operation) = channel.as_ref().and_then(|c| c.get(verb)) else {
                continue;
            };
            let message = refs.resolve(operation.get("message"));
            for message in alternatives(message) {
                let name = message
                    .get("name")
                    .and_then(Value::as_str)
                    .or_else(|| operation.get("operationId").and_then(Value::as_str))
                    .unwrap_or(address);
                out.push(MessageOperation {
                    action,
                    address: address.clone(),
                    name: name.to_owned(),
                    payload: refs.resolve(message.get("payload")),
                });
            }
        }
    }
    out
}

/// AsyncAPI 3.x: `operations` with an `action`, a channel and its messages.
fn version3(document: &Value, refs: &mut RefResolver) -> Vec<MessageOperation> {
    let Some(Value::Object(operations)) = document.get("operations") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (id, operation) in operations {
        let Some(operation) = refs.resolve(Some(operation)) else {
            continue;
        };
        let action = match operation.get("action").and_then(Value::as_str) {
            Some("send") => MessageAction::Send,
            _ => MessageAction::Receive,
        };
        let channel = operation.get("channel");
        let address = channel
            .and_then(|c| c.get("address"))
            .and_then(Value::as_str)
            .unwrap_or(id);
        let mut messages: Vec<Value> = match (
            operation.get("messages"),
            channel.and_then(|c| c.get("messages")),
        ) {
            (Some(Value::Array(list)), _) => list.clone(),
            (_, Some(Value::Object(all))) => all.values().cloned().collect(),
            _ => Vec::new(),
        };
        if messages.is_empty() {
            messages.push(Value::Object(crate::value::Object::new()));
        }
        for message in messages {
            let name = message.get("name").and_then(Value::as_str).unwrap_or(id);
            out.push(MessageOperation {
                action,
                address: address.to_owned(),
                name: name.to_owned(),
                payload: refs.resolve(message.get("payload")),
            });
        }
    }
    out
}

/// A message, or each message of its `oneOf`.
fn alternatives(message: Option<Value>) -> Vec<Value> {
    match message {
        Some(Value::Object(fields)) => match fields.get("oneOf") {
            Some(Value::Array(list)) => list.clone(),
            _ => vec![Value::Object(fields)],
        },
        Some(other) => vec![other],
        None => Vec::new(),
    }
}
