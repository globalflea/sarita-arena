// Copyright (c) 2026 the Sarita project authors

//! A message of the run for the outside ([`Delivery`]) and the one answer a request needs ([`Responder`]).

use std::collections::BTreeMap;

use crate::arena::Arena;
use crate::error::AdapterError;
use crate::proto::{self, Direction, from_adapter};
use crate::value::{Value, body};

/// A message of the run (`Deliver`): to one of the adapter's `REAL` nodes, or sent by one of its `MOCK` nodes.
#[derive(Debug)]
pub struct Delivery {
    /// The receiver (for a mock's send, it may be a node this adapter does not serve).
    pub node: String,
    /// The sender.
    pub from: String,
    /// The message type (a request's method).
    pub kind: String,
    /// A request's method (empty for a message that expects no answer).
    pub method: String,
    /// A request's path with any query string.
    pub path: String,
    /// Header-like metadata.
    pub headers: BTreeMap<String, String>,
    /// The payload.
    pub body: Value,
    /// W3C trace context of the exchange (`00-<trace>-<span>-01`), for protocols that can carry it.
    pub traceparent: String,
    id: u64,
    responder: Option<Responder>,
}

impl Delivery {
    pub(crate) fn new(deliver: proto::Deliver, arena: &Arena) -> Delivery {
        let responder = (deliver.id != 0).then(|| Responder {
            id: deliver.id,
            node: deliver.node.clone(),
            arena: arena.clone(),
            answered: false,
        });
        Delivery {
            node: deliver.node,
            from: deliver.from,
            kind: deliver.r#type,
            method: deliver.method,
            path: deliver.path,
            headers: deliver.headers,
            body: body(deliver.body),
            traceparent: deliver.traceparent,
            id: deliver.id,
            responder,
        }
    }

    /// The `Deliver`'s id: the run's exchange number of a request (0 for a message that expects no answer).
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Whether Arena expects an answer (a request).
    pub fn is_request(&self) -> bool {
        self.responder.is_some()
    }

    /// Takes the request's [`Responder`] (`None` for a message that expects no answer, or once taken).
    pub fn responder(&mut self) -> Option<Responder> {
        self.responder.take()
    }
}

/// A real node's answer to a request (`Response`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Answer {
    /// The status (HTTP-like: 200 for success; 599 when the node gave no answer at all).
    pub status: i32,
    /// Header-like metadata.
    pub headers: BTreeMap<String, String>,
    /// The payload.
    pub body: Value,
}

impl Answer {
    /// Status 200 with `body`.
    pub fn ok(body: impl Into<Value>) -> Answer {
        Answer::new(200, body)
    }

    /// `status` with `body`.
    pub fn new(status: i32, body: impl Into<Value>) -> Answer {
        Answer {
            status,
            headers: BTreeMap::new(),
            body: body.into(),
        }
    }

    /// With one more header.
    #[must_use]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Answer {
        self.headers.insert(name.into(), value.into());
        self
    }

    /// The answer for a node that gave none: status 599 with `{ "error": reason }`, as Arena's own HTTP client.
    pub fn no_answer(reason: impl Into<String>) -> Answer {
        Answer::new(599, Value::object([("error", Value::Text(reason.into()))]))
    }
}

/// Answers one request exactly once. Fault windows on the node's outbound traffic apply to the answer. A responder
/// dropped without answering answers [`Answer::no_answer`] itself, so Arena never waits for nothing.
#[derive(Debug)]
pub struct Responder {
    id: u64,
    node: String,
    arena: Arena,
    answered: bool,
}

impl Responder {
    /// Sends `answer` (waits for room in the session's queue; cancellation safe: an answer not queued is replaced
    /// by `599` when the responder is dropped).
    pub async fn respond(mut self, answer: Answer) -> Result<(), AdapterError> {
        let message = response(self.id, answer);
        let delay = self.arena.hold_for(&self.node, Direction::Outbound);
        self.arena.outbox().send_after(message, delay).await?;
        self.answered = true;
        Ok(())
    }

    /// The node this request is for.
    pub fn node(&self) -> &str {
        &self.node
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        if !self.answered {
            let answer = Answer::no_answer("the adapter dropped the request without answering it");
            self.arena.outbox().send_detached(response(self.id, answer));
        }
    }
}

fn response(id: u64, answer: Answer) -> from_adapter::Message {
    from_adapter::Message::Response(proto::Response {
        id,
        status: answer.status,
        headers: answer.headers,
        body: Some(answer.body.into()),
    })
}
