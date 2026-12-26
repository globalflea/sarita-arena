// Copyright (c) 2026 the Sarita project authors

//! An `http` action: one request, with the `uut`'s own client settings (`tls { }`) when the URL is that
//! `uut`'s, otherwise a plain client with the public authorities. Its result: `status`, `headers` (names in lower
//! case), `body` (JSON when it is JSON, else text), `took`, `tookMs`. No answer at all (a refused connection, a
//! failed handshake) is status 599 with `{ "error": text }`, as for a scenario's request; no complete answer within
//! the limit is an overrun.

use std::collections::BTreeMap;
use std::time::Duration;

use reqwest::header::{HeaderName, HeaderValue};
use sarita_arena::run::ActionOutcome;
use sarita_arena::value::{Object, Value};

use crate::body;
use crate::env::ClientTls;
use crate::http_out;

/// One request of an `http` action.
pub(super) struct Call {
    pub(super) method: String,
    pub(super) url: String,
    pub(super) headers: BTreeMap<String, String>,
    pub(super) body: Value,
    pub(super) limit: Duration,
    pub(super) tls: Option<ClientTls>,
}

/// Sends the request and reads the whole answer within the limit.
pub(super) async fn run_http(call: Call) -> ActionOutcome {
    let began = tokio::time::Instant::now();
    // The client's own limit is longer than the action's, so the action's limit decides (an overrun).
    let slack = call.limit.saturating_add(Duration::from_secs(1));
    let client = match http_out::client_with(slack, false, call.tls.as_ref()) {
        Ok(client) => client,
        Err(error) => return ActionOutcome::Failed(error),
    };
    let method = match reqwest::Method::from_bytes(call.method.as_bytes()) {
        Ok(method) => method,
        Err(error) => return ActionOutcome::Failed(error.to_string()),
    };
    let mut request = client.request(method, &call.url);
    let mut typed = false;
    for (name, value) in &call.headers {
        let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) else {
            return ActionOutcome::Failed(format!("header '{name}' cannot be sent"));
        };
        typed |= name == reqwest::header::CONTENT_TYPE;
        request = request.header(name, value);
    }
    let (text, content_type) = body::encode(&call.body);
    if let (Some(content_type), false) = (content_type, typed) {
        request = request.header("content-type", content_type);
    }
    if !matches!(call.body, Value::Null) {
        request = request.body(text);
    }
    let exchange = async {
        let response = request.send().await.map_err(|e| http_out::describe(&e))?;
        let status = response.status().as_u16();
        let mut headers = Object::new();
        for (name, value) in response.headers() {
            let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
            headers
                .entry(name.as_str().to_owned())
                .and_modify(|v| {
                    if let Value::String(text) = v {
                        text.push_str(", ");
                        text.push_str(&value);
                    }
                })
                .or_insert_with(|| Value::String(value.clone()));
        }
        let bytes = http_out::read_body(response).await?;
        Ok::<_, String>((status, headers, body::decode(&bytes)))
    };
    let answered = match tokio::time::timeout(call.limit, exchange).await {
        Ok(answered) => answered,
        Err(_) => return ActionOutcome::Overrun,
    };
    let (status, headers, body) = match answered {
        Ok(answer) => answer,
        Err(error) => (
            599,
            Object::new(),
            Value::Object(Object::from([("error".to_owned(), Value::String(error))])),
        ),
    };
    let mut value = Object::from([
        ("status".to_owned(), Value::Integer(i64::from(status))),
        ("headers".to_owned(), Value::Object(headers)),
        ("body".to_owned(), body),
    ]);
    super::add_took(&mut value, began.elapsed());
    ActionOutcome::Done(value)
}
