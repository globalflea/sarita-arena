// Copyright (c) 2026 the Sarita project authors

//! Requests made by nodes (`Effect::Request`, a mock's `Request`), and their answers.
//!
//! A node's request is the request-style message a scenario's `emit … path …` makes, with the node as its origin: it
//! takes the next exchange number of the run (the counter the scenario's requests use), leaves as a frame named by
//! its method, and is routed like every message. Its answer is the `RESPONSE` that carries that exchange number back
//! to the origin; the run keeps the request's tag by exchange number ([`NodeRequest`]), so the tag never leaves the
//! run, and gives each copy of the answer to the node as [`Input::Response`].

use std::collections::BTreeMap;

use super::engine::Engine;
use super::queue::Work;
use super::state::{ActionCtx, NodeRequest};
use super::{Input, Message, Request};
use crate::VirtualTime;
use crate::value::{Object, Value};

/// The headers of an answer that has none.
static NO_HEADERS: Object = BTreeMap::new();
/// The body or tag of an answer that has none.
static NULL: Value = Value::Null;

/// A node's request as its `Effect::Request` gave it.
pub(super) struct Asked {
    pub(super) target: String,
    pub(super) method: String,
    pub(super) path: String,
    pub(super) headers: BTreeMap<String, String>,
    pub(super) body: Value,
    pub(super) delay: VirtualTime,
    pub(super) tag: Value,
}

impl Engine<'_, '_> {
    /// Schedules `node`'s request to leave after its delay, or fails the node when the target is unknown.
    pub(super) fn node_request(&mut self, node: &str, asked: Asked) {
        let Asked {
            target,
            method,
            path,
            headers,
            body,
            delay,
            tag,
        } = asked;
        if !self.plan.node_names.contains(&target) && !self.ext.behaviours.contains_key(&target) {
            self.node_failure(node, format!("Request: unknown target '{target}'"));
            return;
        }
        self.st.next_exchange = self.st.next_exchange.saturating_add(1);
        let exchange = self.st.next_exchange;
        let origin = node.to_owned();
        let record = NodeRequest {
            origin: origin.clone(),
            tag,
        };
        self.st.node_requests.insert(exchange, record);
        let request = Request {
            method: method.clone(),
            path,
            headers,
            body: body.clone(),
            origin: origin.clone(),
            exchange,
            tls: Value::Null,
        };
        let message = Message {
            source: origin,
            target,
            event_type: method,
            payload: body,
            request: Some(request),
            source_time: None,
            exchange: None,
            notes: Vec::new(),
            origin: None,
            bytes: None,
            frame: None,
        };
        let due = self.st.now.saturating_add(delay);
        self.st.queue.schedule(due, Work::Output(message));
    }

    /// The tag of the request `message` answers, when it is a `RESPONSE` to a request its receiver made.
    pub(super) fn own_answer(&self, message: &Message) -> Option<Value> {
        let record = self.st.node_requests.get(&answered_exchange(message)?)?;
        (record.origin == message.target).then(|| record.tag.clone())
    }

    /// A real node's answer arrived from outside: when it says the node gave no answer at all (status 599 with an
    /// `error`, what Arena's HTTP client and adapters answer for a connection error or a time limit) to a request a
    /// node of the run made, that is a `LIVE_ERROR` from the real node (the run fails), recorded before the answer is
    /// delivered. A scenario's own requests keep their behaviour: the 599 answer alone, checked by its expectation.
    pub(super) fn arrived_answer(&mut self, message: &Message) {
        let Some(error) = no_answer(&message.payload) else {
            return;
        };
        if self.own_answer(message).is_none() || !self.no_answer_fails(&message.source) {
            return;
        }
        let (method, path) = (
            message.payload.get("method").and_then(Value::as_str),
            message.payload.get("path").and_then(Value::as_str),
        );
        let text = format!(
            "{}'s request {} {} to {} got no answer: {error}",
            message.target,
            method.unwrap_or_default(),
            path.unwrap_or_default(),
            message.source
        );
        let ctx = ActionCtx {
            actor: message.source.clone(),
            event: None,
            rule: None,
        };
        self.runtime_failure(
            text.clone(),
            &message.source,
            "LIVE_ERROR",
            text,
            &ctx,
            None,
        );
        if let Some(failure) = self.st.failures.last_mut() {
            failure.rule = Some(message.source.clone());
        }
    }

    /// Whether a node's request that got no answer from the real node `node` fails the run: always, unless the
    /// scenario itself stopped `node` (`chaos crash|stop`, until its `UUT_READY`).
    fn no_answer_fails(&mut self, node: &str) -> bool {
        !self.ext.faults.stopped(node, self.st.now)
    }
}

/// The exchange number a `RESPONSE` carries.
pub(super) fn answered_exchange(message: &Message) -> Option<u64> {
    if message.event_type != "RESPONSE" {
        return None;
    }
    let exchange = message.payload.get("exchange")?.as_integer()?;
    Some(u64::from_ne_bytes(exchange.to_ne_bytes()))
}

/// The error text of an answer that stands for no answer at all: status 599 and a body `{ "error": text }`.
fn no_answer(payload: &Value) -> Option<&str> {
    if payload.get("status")?.as_integer()? != 599 {
        return None;
    }
    payload.get("body")?.get("error")?.as_str()
}

/// A `RESPONSE` as the input of the node that asked: its sender, status, headers and body, and `tag`.
pub(super) fn response_input<'a>(message: &'a Message, tag: &'a Value) -> Input<'a> {
    let payload = &message.payload;
    Input::Response {
        source: &message.source,
        status: payload
            .get("status")
            .and_then(Value::as_integer)
            .unwrap_or(0),
        headers: match payload.get("headers") {
            Some(Value::Object(headers)) => headers,
            _ => &NO_HEADERS,
        },
        body: payload.get("body").unwrap_or(&NULL),
        tag,
    }
}
