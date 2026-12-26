// Copyright (c) 2026 the Sarita project authors

//! A mock's own requests (guide 13.1): the GRL function `Request(target, method, path, body?, headers?, delayMs?,
//! tag?)`, the handler effect `request` of JavaScript and TypeScript mocks, and the checks both share. The answer
//! comes back to the mock as a `response` input carrying the tag.

use std::collections::BTreeMap;

use sarita_stream::model::{DataContext, FactValue};

use super::functions::{GrlResult, add, delay_argument, refuse};
use super::sink::{MockEffect, SharedSink, millis, with_sink};
use super::values::{string, text, value};
use crate::run::Effect;
use crate::value::Value;

/// How the GRL function is called, in its refusals.
const USAGE: &str = "Request(target, method, path, body?, headers?, delayMs?, tag?)";

/// A request a mock's rule or handler asked for, checked.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MockRequest {
    pub(crate) target: String,
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) headers: BTreeMap<String, String>,
    pub(crate) body: Value,
    pub(crate) delay_ms: f64,
    pub(crate) tag: Value,
}

impl MockRequest {
    /// The effect the run loop applies.
    pub(crate) fn into_effect(self) -> Effect {
        Effect::Request {
            target: self.target,
            method: self.method,
            path: self.path,
            headers: self.headers,
            body: self.body,
            delay: millis(self.delay_ms),
            tag: self.tag,
        }
    }
}

/// Registers `Request`.
pub(crate) fn register(ctx: &mut DataContext, sink: &SharedSink) {
    add(ctx, "Request", sink, request);
}

fn request(sink: &SharedSink, args: &[FactValue]) -> GrlResult {
    let target = string(args.first()).filter(|t| !t.is_empty());
    let (Some(target), Some(method), Some(path)) =
        (target, string(args.get(1)), string(args.get(2)))
    else {
        return Err(refuse(sink, "Request", USAGE));
    };
    if args.len() > 7 {
        return Err(refuse(sink, "Request", USAGE));
    }
    let headers = match args.get(4) {
        None | Some(FactValue::Null) => BTreeMap::new(),
        Some(FactValue::Object(given)) => given
            .iter()
            .map(|(k, v)| (k.clone(), string(Some(v)).unwrap_or_else(|| text(v))))
            .collect(),
        Some(_) => return Err(refuse(sink, "Request", USAGE)),
    };
    // A `nil` delay is no delay, so a tag can follow without one.
    let delay_ms = match args.get(5) {
        Some(FactValue::Null) => Some(0.0),
        _ => delay_argument(sink, args, 5, "Request"),
    };
    let Some(delay_ms) = delay_ms else {
        return Ok(FactValue::Null);
    };
    let asked = checked(MockRequest {
        target,
        method,
        path,
        headers,
        body: args.get(3).map_or(Value::Null, value),
        delay_ms,
        tag: args.get(6).map_or(Value::Null, value),
    });
    let effect = match asked {
        Ok(asked) => MockEffect::Request(asked),
        Err(why) => MockEffect::Invalid(format!("Request: {why}")),
    };
    with_sink(sink, |s| s.effects.push(effect));
    Ok(FactValue::Null)
}

/// A handler's `{ effect: "request", target, method, path, body?, headers?, delayMs?, tag? }` (the delay already
/// read and checked by the caller).
pub(crate) fn from_handler(item: &Value, delay_ms: f64) -> Result<MockRequest, String> {
    let text = |key: &str| item.get(key).and_then(Value::as_str).map(str::to_owned);
    let (Some(target), Some(method), Some(path)) = (text("target"), text("method"), text("path"))
    else {
        return Err("request needs a target, a method and a path".into());
    };
    let headers = match item.get("headers") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(Value::Object(fields)) => fields
            .iter()
            .map(|(k, v)| {
                let text = v.as_str().map_or_else(|| v.canonical_json(), str::to_owned);
                (k.clone(), text)
            })
            .collect(),
        Some(_) => return Err("request headers must be an object".into()),
    };
    checked(MockRequest {
        target,
        method,
        path,
        headers,
        body: item.get("body").cloned().unwrap_or(Value::Null),
        delay_ms,
        tag: item.get("tag").cloned().unwrap_or(Value::Null),
    })
    .map_err(|why| format!("request: {why}"))
}

/// The checks of both forms: a target, a method of letters (written in capitals), a path that starts with `/`, and
/// headers HTTP can carry.
fn checked(mut asked: MockRequest) -> Result<MockRequest, String> {
    if asked.target.is_empty() {
        return Err("the target must be a node".into());
    }
    let method = &asked.method;
    if method.is_empty() || method.len() > 32 || !method.bytes().all(|b| b.is_ascii_alphabetic()) {
        return Err(format!(
            "the method must be letters only (GET, POST, …), got '{method}'"
        ));
    }
    asked.method = method.to_ascii_uppercase();
    let path = &asked.path;
    if !path.starts_with('/') || path.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!(
            "the path must start with '/' and hold no spaces or control characters, got '{path}'"
        ));
    }
    for (name, value) in &asked.headers {
        if name.is_empty() || !name.bytes().all(is_token_byte) {
            return Err(format!("'{name}' is not a header name"));
        }
        if value.chars().any(|c| c.is_control() && c != '\t') {
            return Err(format!("the header '{name}' holds a control character"));
        }
    }
    Ok(asked)
}

/// A byte of an HTTP token (RFC 9110 `tchar`).
fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}
