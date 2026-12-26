// Copyright (c) 2026 the Sarita project authors

//! What an OpenAPI or AsyncAPI document says (Swift `APIContract`): HTTP operations with their JSON body schemas
//! per status, and message operations with their payload schemas, `$ref`s resolved into the schemas.

use std::collections::BTreeMap;

use crate::value::Value;

/// OpenAPI (Swagger included) or AsyncAPI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContractFormat {
    /// OpenAPI 2.0 (Swagger) or 3.x.
    OpenApi,
    /// AsyncAPI 2.x or 3.x.
    AsyncApi,
}

impl ContractFormat {
    /// `OpenAPI` or `AsyncAPI`.
    pub const fn as_str(self) -> &'static str {
        match self {
            ContractFormat::OpenApi => "OpenAPI",
            ContractFormat::AsyncApi => "AsyncAPI",
        }
    }
}

/// A contract.
#[derive(Debug, Clone, PartialEq)]
pub struct ApiContract {
    /// The format.
    pub format: ContractFormat,
    /// `3.1.0`, `2.0` (Swagger), `2.6.0`, `3.0.0`, …
    pub version: String,
    /// `info.title`, or the file's name.
    pub title: String,
    /// HTTP operations, by path then method.
    pub operations: Vec<HttpOperation>,
    /// AsyncAPI messages.
    pub messages: Vec<MessageOperation>,
    /// The whole document, for schemas whose `$ref`s were not expanded (self-references).
    pub document: Option<Value>,
}

impl ApiContract {
    /// An empty contract.
    pub fn new(format: ContractFormat, version: &str, title: &str) -> ApiContract {
        ApiContract {
            format,
            version: version.to_owned(),
            title: title.to_owned(),
            operations: Vec::new(),
            messages: Vec::new(),
            document: None,
        }
    }

    /// The operation for a request, by method and path (the query is ignored).
    pub fn operation(&self, method: &str, path: &str) -> Option<&HttpOperation> {
        let method = method.to_uppercase();
        self.operations
            .iter()
            .find(|op| op.method == method && op.matches(path))
    }
}

/// An HTTP operation.
#[derive(Debug, Clone, PartialEq)]
pub struct HttpOperation {
    /// `GET`, `POST`, … (upper case).
    pub method: String,
    /// `/devices/{id}/store`
    pub path: String,
    /// `operationId`.
    pub operation_id: Option<String>,
    /// JSON Schema of the JSON request body, if any.
    pub request: Option<Value>,
    /// Status (`"202"`, `"4XX"`, `"default"`) → JSON Schema of the JSON body (`null`: no JSON body).
    pub responses: BTreeMap<String, Value>,
}

impl HttpOperation {
    /// `method path` with no body or responses.
    pub fn new(method: &str, path: &str) -> HttpOperation {
        HttpOperation {
            method: method.to_uppercase(),
            path: path.to_owned(),
            operation_id: None,
            request: None,
            responses: BTreeMap::new(),
        }
    }

    /// Whether `actual` (a request path, query ignored) is this path: `{name}` matches one non-empty segment.
    pub fn matches(&self, actual: &str) -> bool {
        let want: Vec<&str> = self.path.split('/').filter(|s| !s.is_empty()).collect();
        let path = without_query(actual);
        let have: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        want.len() == have.len()
            && want
                .iter()
                .zip(&have)
                .all(|(w, h)| (w.starts_with('{') && w.ends_with('}')) || w == h)
    }

    /// The documented status that covers `status`: exact, then `2XX`-style ranges, then `default`.
    pub fn response_for(&self, status: i64) -> Option<String> {
        let code = status.to_string();
        if self.responses.contains_key(&code) {
            return Some(code);
        }
        let range = format!("{}XX", status / 100);
        if let Some(key) = self.responses.keys().find(|k| k.to_uppercase() == range) {
            return Some(key.clone());
        }
        self.responses
            .contains_key("default")
            .then(|| "default".to_owned())
    }
}

/// From the point of view of the application the document describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageAction {
    /// The application sends it.
    Send,
    /// The application receives it.
    Receive,
}

impl MessageAction {
    /// `send` or `receive`.
    pub const fn as_str(self) -> &'static str {
        match self {
            MessageAction::Send => "send",
            MessageAction::Receive => "receive",
        }
    }
}

/// An AsyncAPI message operation.
#[derive(Debug, Clone, PartialEq)]
pub struct MessageOperation {
    /// Send or receive.
    pub action: MessageAction,
    /// Topic or channel address, possibly with `{parameters}`.
    pub address: String,
    /// The message's name.
    pub name: String,
    /// The payload's schema.
    pub payload: Option<Value>,
}

/// Whether topic `topic` is address `template`: `plant/{id}/cmd` matches `plant/7/cmd` (empty segments count).
pub fn address_matches(template: &str, topic: &str) -> bool {
    let want: Vec<&str> = template.split('/').collect();
    let have: Vec<&str> = topic.split('/').collect();
    want.len() == have.len()
        && want
            .iter()
            .zip(&have)
            .all(|(w, h)| (w.starts_with('{') && w.ends_with('}')) || w == h)
}

/// The path of `actual` without its query, as Swift's `split(separator: "?", maxSplits: 1).first` gives it (a
/// leading `?` is dropped, not taken as an empty path).
pub(crate) fn without_query(actual: &str) -> &str {
    match actual.strip_prefix('?') {
        Some(rest) => rest,
        None => actual.split('?').next().unwrap_or(""),
    }
}
