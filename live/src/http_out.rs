// Copyright (c) 2026 the Sarita project authors

//! Requests Arena sends to real nodes: a scenario's request (`emit Tester -> Service: "POST" path …`), a proxied
//! request passed on upstream, and a mock's `Send` (`POST <events path>` with `{type, source, payload}`). Every
//! request carries `traceparent`, has a timeout, and reads at most [`BODY_LIMIT`] of the answer.

use std::collections::BTreeMap;
use std::time::Duration;

use reqwest::header::{HeaderName, HeaderValue};
use sarita_arena::run::{Inbound, Message, Request};
use sarita_arena::value::Value;

use crate::body::{self, BODY_LIMIT, TraceContext, is_per_connection};

/// The time limit of one request (Swift's 30 s).
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Arena's HTTP client for real nodes: no proxy from the environment (as Swift's client), up to 5 redirects.
pub(crate) fn client(timeout: Duration, pooled: bool) -> Result<reqwest::Client, String> {
    client_with(timeout, pooled, None)
}

/// [`client`], with a node's `tls { }` settings (an authority besides the public ones, an identity).
pub(crate) fn client_with(
    timeout: Duration,
    pooled: bool,
    tls: Option<&crate::env::ClientTls>,
) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .timeout(timeout)
        .connect_timeout(timeout.min(Duration::from_secs(10)))
        .redirect(reqwest::redirect::Policy::limited(5));
    if !pooled {
        // A fresh connection per request: a probe must see the node's current state, never an old error.
        builder = builder.pool_max_idle_per_host(0);
    }
    if let Some(tls) = tls {
        builder = crate::tls::configure(builder, tls)?;
    }
    builder.build().map_err(|e| describe(&e))
}

/// An error with its causes (`error sending request …: … Connection refused (os error 61)`); a failed TLS handshake
/// ends with its cause in plain words (`…: TLS: unknown authority (…)`).
pub(crate) fn describe(error: &(dyn std::error::Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let line = cause.to_string();
        if !text.contains(&line) {
            text.push_str(": ");
            text.push_str(&line);
        }
        source = cause.source();
    }
    if let Some(cause) = crate::tls::cause_of(error).or_else(|| crate::tls::cause_in_text(&text)) {
        text.push_str(": TLS: ");
        text.push_str(&cause);
    }
    text
}

/// Reads at most `BODY_LIMIT` bytes of a response's body.
pub(crate) async fn read_body(mut response: reqwest::Response) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| describe(&e))? {
        if bytes.len().saturating_add(chunk.len()) > BODY_LIMIT {
            return Err(format!("the body is larger than {BODY_LIMIT} bytes"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// Sends a request-style message to the real node at `base` and returns its answer as a `RESPONSE` back to the
/// sender: status 599 with `{error}` when there was no HTTP answer at all (connection refused, timeout, a body over
/// the limit).
pub(crate) async fn perform(
    http: reqwest::Client,
    trace: TraceContext,
    base: String,
    message: Message,
    request: Request,
) -> Inbound {
    // Status, headers and body are taken together: if reading the body fails, the whole exchange failed.
    let (status, headers, body) = match send(&http, &trace, &base, &message, &request).await {
        Ok((code, answered, bytes)) => (i64::from(code), answered, body::decode(&bytes)),
        Err(error) => {
            let body = Value::Object([("error".to_owned(), Value::String(error))].into());
            (599, BTreeMap::new(), body)
        }
    };
    let headers = headers
        .into_iter()
        .map(|(k, v)| (k, Value::String(v)))
        .collect();
    let exchange = i64::from_ne_bytes(request.exchange.to_ne_bytes());
    let response = Value::Object(
        [
            ("exchange".to_owned(), Value::Integer(exchange)),
            ("status".to_owned(), Value::Integer(status)),
            ("headers".to_owned(), Value::Object(headers)),
            ("body".to_owned(), body),
            ("method".to_owned(), Value::String(request.method.clone())),
            ("path".to_owned(), Value::String(request.path.clone())),
        ]
        .into(),
    );
    Inbound::Response(Message {
        source: message.target,
        target: message.source,
        event_type: "RESPONSE".into(),
        payload: response,
        request: None,
        source_time: None,
        exchange: None,
        notes: Vec::new(),
        origin: None,
        bytes: None,
        frame: None,
    })
}

type Answer = (u16, BTreeMap<String, String>, Vec<u8>);

async fn send(
    http: &reqwest::Client,
    trace: &TraceContext,
    base: &str,
    message: &Message,
    request: &Request,
) -> Result<Answer, String> {
    let method = reqwest::Method::from_bytes(request.method.to_uppercase().as_bytes())
        .map_err(|e| describe(&e))?;
    let url = format!("{base}{}", request.path);
    let mut outgoing = http.request(method, &url);
    // A proxied request carries the caller's headers: passed on, except per-connection ones.
    let mut has_trace = false;
    let mut has_type = false;
    for (name, value) in &request.headers {
        if is_per_connection(name) {
            continue;
        }
        let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) else {
            continue;
        };
        has_trace |= name == "traceparent";
        has_type |= name == "content-type";
        outgoing = outgoing.header(name, value);
    }
    if !has_trace {
        outgoing = outgoing.header("traceparent", trace.traceparent(request.exchange));
    }
    if message.payload != Value::Null {
        let (text, content_type) = body::encode(&message.payload);
        if !has_type {
            outgoing = outgoing.header("content-type", content_type.unwrap_or("application/json"));
        }
        outgoing = outgoing.body(text);
    }
    let response = outgoing.send().await.map_err(|e| describe(&e))?;
    let status = response.status().as_u16();
    let mut headers = BTreeMap::new();
    for (name, value) in response.headers() {
        let text = String::from_utf8_lossy(value.as_bytes()).into_owned();
        headers.insert(name.as_str().to_lowercase(), text);
    }
    let bytes = read_body(response).await?;
    Ok((status, headers, bytes))
}

/// A mock's `Send` to a real node: `POST <url>` with `{type, source, payload}`; an error or a 4xx/5xx answer is
/// returned as a `LIVE_ERROR`.
pub(crate) async fn post(
    http: reqwest::Client,
    traceparent: String,
    url: String,
    message: Message,
) -> Option<Inbound> {
    let envelope = Value::Object(
        [
            ("type".to_owned(), Value::String(message.event_type.clone())),
            ("source".to_owned(), Value::String(message.source.clone())),
            ("payload".to_owned(), message.payload.clone()),
        ]
        .into(),
    );
    let sent = http
        .post(&url)
        .header("content-type", "application/json")
        .header("traceparent", traceparent)
        .body(envelope.canonical_json())
        .send()
        .await;
    let problem = match sent {
        Ok(response) => {
            let status = response.status().as_u16();
            match read_body(response).await {
                Err(error) => Some(failed(&message, &error)),
                Ok(_) if status >= 400 => Some(format!(
                    "{} answered {status} to {} from {}",
                    message.target, message.event_type, message.source
                )),
                Ok(_) => None,
            }
        }
        Err(error) => Some(failed(&message, &describe(&error))),
    };
    problem.map(|message_text| Inbound::Error {
        source: message.source,
        message: message_text,
    })
}

fn failed(message: &Message, error: &str) -> String {
    format!(
        "could not send {} to {}: {error}",
        message.event_type, message.target
    )
}
