// Copyright (c) 2026 the Sarita project authors

//! The run's messages and the protocol's, both ways: a delivery as `Deliver`, a mock's answer as `Reply`, an
//! `Incoming` as a request to a mock, a `Response` as the real node's `RESPONSE` (the payload Arena's HTTP client
//! gives: exchange, status, headers, body, method, path).

use std::collections::BTreeMap;

use sarita_arena::run::{Inbound, Message, SourceTime};
use sarita_arena::value::Value;

use super::proto::{self, from_arena};
use super::value::{from_proto, to_proto};
use crate::bridge::{Incoming, MockReply, Reply};

/// Where a mock's answer to an `Incoming` goes: the adapter, and the `Incoming`'s id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ticket {
    /// The adapter's name.
    pub(crate) adapter: String,
    /// The `Incoming`'s id.
    pub(crate) id: u64,
}

/// A request sent with `Deliver`, waiting for its `Response`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Expect {
    /// The `Deliver`'s id (the run's exchange number).
    pub(crate) id: u64,
    /// The real node.
    pub(crate) node: String,
    /// The node the answer goes back to.
    pub(crate) origin: String,
    /// The request's method.
    pub(crate) method: String,
    /// The request's path.
    pub(crate) path: String,
}

impl Expect {
    /// The real node's answer as a `RESPONSE` to the requester.
    pub(crate) fn answered(self, response: proto::Response) -> Inbound {
        let headers = response
            .headers
            .into_iter()
            .map(|(k, v)| (k.to_lowercase(), Value::String(v)))
            .collect();
        let body = response.body.map(from_proto).unwrap_or_default();
        self.response(i64::from(response.status), headers, body)
    }

    fn response(self, status: i64, headers: BTreeMap<String, Value>, body: Value) -> Inbound {
        let exchange = i64::from_ne_bytes(self.id.to_ne_bytes());
        let payload = Value::Object(
            [
                ("exchange".to_owned(), Value::Integer(exchange)),
                ("status".to_owned(), Value::Integer(status)),
                ("headers".to_owned(), Value::Object(headers)),
                ("body".to_owned(), body),
                ("method".to_owned(), Value::String(self.method)),
                ("path".to_owned(), Value::String(self.path)),
            ]
            .into(),
        );
        Inbound::Response(Message {
            source: self.node,
            target: self.origin,
            event_type: "RESPONSE".into(),
            payload,
            request: None,
            source_time: None,
            exchange: None,
            notes: Vec::new(),
            origin: None,
            bytes: None,
            frame: None,
        })
    }
}

/// `599 { "error": … }`: the answer to a request whose adapter is down, as an unreachable HTTP node's.
pub(crate) fn unreachable(expect: &Expect, adapter: &str, reason: &str) -> Inbound {
    let error = format!("adapter {adapter} is down: {reason}");
    let body = Value::Object([("error".to_owned(), Value::String(error))].into());
    expect.clone().response(599, BTreeMap::new(), body)
}

/// A message of the run as `Deliver`, and what to expect back when it is a request.
pub(crate) fn deliver(
    message: Message,
    traceparent: String,
    binary: bool,
) -> (from_arena::Message, Option<Expect>) {
    let (id, method, path, headers, expect) = match &message.request {
        Some(request) => {
            let expect = Expect {
                id: request.exchange,
                node: message.target.clone(),
                origin: message.source.clone(),
                method: request.method.clone(),
                path: request.path.clone(),
            };
            let (method, path) = (request.method.clone(), request.path.clone());
            (
                request.exchange,
                method,
                path,
                request.headers.clone(),
                Some(expect),
            )
        }
        None => (0, String::new(), String::new(), BTreeMap::new(), None),
    };
    let deliver = proto::Deliver {
        id,
        node: message.target,
        from: message.source,
        r#type: message.event_type,
        method,
        path,
        headers,
        body: Some(to_proto(&message.payload, binary)),
        traceparent,
    };
    (from_arena::Message::Deliver(deliver), expect)
}

/// A mock's answer (or, `unanswered`, the run's refusal) as `Reply`.
pub(crate) fn reply(
    id: u64,
    answer: MockReply,
    unanswered: bool,
    binary: bool,
) -> from_arena::Message {
    from_arena::Message::Reply(proto::Reply {
        id,
        status: i32::try_from(answer.status).unwrap_or(500),
        headers: answer.headers,
        body: Some(to_proto(&answer.body, binary)),
        unanswered,
        close: false,
    })
}

/// The `Reply` that ends request `id` without an answer (to an adapter that declared `CAPABILITY_CLOSE`).
pub(crate) fn close(id: u64) -> from_arena::Message {
    from_arena::Message::Reply(proto::Reply {
        id,
        close: true,
        ..proto::Reply::default()
    })
}

/// An `Incoming` as a request to its mock (`from` empty: `default_source`), with the adapter's time.
pub(crate) fn incoming(
    request: proto::Incoming,
    adapter: &str,
    default_source: &str,
    source_time: Option<SourceTime>,
) -> Incoming {
    let source = match request.from.as_str() {
        "" => default_source.to_owned(),
        from => from.to_owned(),
    };
    Incoming {
        source,
        target: request.node,
        method: request.method.to_uppercase(),
        path: request.path,
        headers: request
            .headers
            .into_iter()
            .map(|(k, v)| (k.to_lowercase(), v))
            .collect(),
        body: request.body.map(from_proto).unwrap_or_default(),
        reply: Reply::Adapter(Ticket {
            adapter: adapter.to_owned(),
            id: request.id,
        }),
        tls: Value::Null,
        source_time,
    }
}

/// One of the requests waiting with `id`, taken out.
pub(super) fn take(pending: &mut BTreeMap<u64, Vec<Expect>>, id: u64) -> Option<Expect> {
    let waiting = pending.get_mut(&id)?;
    let expect = waiting.pop();
    if waiting.is_empty() {
        pending.remove(&id);
    }
    expect
}
