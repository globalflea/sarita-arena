// Copyright (c) 2026 the Sarita project authors

//! The input of one engine run of a mock, as the facts its rules read (guide 11.3).

use std::collections::HashMap;

use sarita_stream::model::FactValue;

use super::values::fact;
use crate::run::Request;
use crate::value::{Object, Value};

/// One input to a mock. A mock sees exactly one per engine run.
#[derive(Debug, Clone, Copy)]
pub(crate) enum MockInput<'a> {
    /// The start of the run (fact `start` = `true`).
    Start,
    /// A plain message.
    Event {
        event_type: &'a str,
        source: &'a str,
        payload: &'a Value,
    },
    /// A request-style message, to be answered.
    Request(&'a Request),
    /// A timer of the mock ran out.
    Timer(&'a str),
    /// The answer to a request the mock made with `Request`.
    Response {
        source: &'a str,
        status: i64,
        headers: &'a Object,
        body: &'a Value,
        tag: &'a Value,
    },
}

impl MockInput<'_> {
    /// The name of the fact holding the input.
    pub(crate) fn fact_name(&self) -> &'static str {
        match self {
            MockInput::Start => "start",
            MockInput::Event { .. } => "event",
            MockInput::Request(_) => "request",
            MockInput::Timer(_) => "timer",
            MockInput::Response { .. } => "response",
        }
    }

    /// The fact holding the input.
    pub(crate) fn fact_value(&self) -> FactValue {
        match self {
            MockInput::Start => FactValue::Boolean(true),
            MockInput::Event {
                event_type,
                source,
                payload,
            } => object([
                ("type", FactValue::String((*event_type).to_owned())),
                ("source", FactValue::String((*source).to_owned())),
                ("payload", FactValue::String(payload.payload_text())),
                ("data", fact(payload)),
            ]),
            MockInput::Request(request) => request_fact(request),
            MockInput::Timer(name) => object([("name", FactValue::String((*name).to_owned()))]),
            MockInput::Response {
                source,
                status,
                headers,
                body,
                tag,
            } => object([
                ("status", FactValue::Integer(*status)),
                ("headers", fact(&Value::Object((*headers).clone()))),
                ("body", fact(body)),
                ("rawBody", FactValue::String(body.payload_text())),
                ("tag", fact(tag)),
                ("source", FactValue::String((*source).to_owned())),
            ]),
        }
    }

    /// The request to answer, if the input is one.
    pub(crate) fn request(&self) -> Option<&Request> {
        match self {
            MockInput::Request(request) => Some(request),
            MockInput::Start
            | MockInput::Event { .. }
            | MockInput::Timer(_)
            | MockInput::Response { .. } => None,
        }
    }
}

fn object<const N: usize>(fields: [(&str, FactValue); N]) -> FactValue {
    FactValue::Object(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

/// `request`: method, path (without the query), query (values as strings), headers, body (a value), rawBody (the
/// body as text), origin and tls (`null` unless it came over HTTPS, guide 18).
fn request_fact(request: &Request) -> FactValue {
    let (path, query_text) = match request.path.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (request.path.as_str(), None),
    };
    let mut query = HashMap::new();
    for pair in query_text
        .into_iter()
        .flat_map(|q| q.split('&'))
        .filter(|p| !p.is_empty())
    {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        query.insert(key.to_owned(), FactValue::String(value.to_owned()));
    }
    let headers = request
        .headers
        .iter()
        .map(|(k, v)| (k.clone(), FactValue::String(v.clone())))
        .collect();
    object([
        ("method", FactValue::String(request.method.clone())),
        ("path", FactValue::String(path.to_owned())),
        ("query", FactValue::Object(query)),
        ("headers", FactValue::Object(headers)),
        ("body", fact(&request.body)),
        ("rawBody", FactValue::String(request.body.payload_text())),
        ("origin", FactValue::String(request.origin.clone())),
        ("tls", fact(&request.tls)),
    ])
}
