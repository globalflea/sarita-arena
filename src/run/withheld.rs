// Copyright (c) 2026 the Sarita project authors

//! Requests left without an answer: a node's `NoAnswer` and `CloseConnection` (guide 13.1), and answers that were
//! lost on the way. Each takes the place of the request's one answer.
//!
//! - `NoAnswer`: nothing is sent; frame `NO_ANSWER` from the node that withheld the answer.
//! - `CloseConnection`: a `RESPONSE` with status 599, `{ "error": CLOSED }` and `"closed": true` leaves the node now
//!   and is routed like any answer. It is what Arena's own HTTP client answers a request whose connection was
//!   closed, so a node of the run that asked sees the same answer in a virtual and a live run; a live run's
//!   dispatcher closes the client's connection instead of sending it.
//! - Either way, and whenever an answer is lost (dropped by a fault, blocked), the node that asked is told
//!   ([`NodeBehaviour::on_unanswered`](super::NodeBehaviour::on_unanswered)): a real node of a live run then closes
//!   the waiting connection at the end of the run instead of answering it `503`.

use super::engine::Engine;
use super::queue::Work;
use super::requests::answered_exchange;
use super::{Message, Request};
use crate::value::{Object, Value};

/// The error text of the answer `CloseConnection` stands for.
pub const CLOSED: &str = "the connection was closed without an answer";

impl Engine<'_, '_> {
    /// Takes `request` as answered by `effect`: a node failure, and `None`, when the input is no request or the
    /// request already has its answer.
    pub(super) fn claim_answer<'r>(
        &mut self,
        node: &str,
        request: Option<&'r Request>,
        answered: &mut Option<&'static str>,
        effect: &'static str,
    ) -> Option<&'r Request> {
        let Some(request) = request else {
            let text = format!("{effect}: the current input expects no reply");
            self.node_failure(node, text);
            return None;
        };
        match *answered {
            None => {
                *answered = Some(effect);
                Some(request)
            }
            Some("Respond") if effect == "Respond" => {
                let text = format!(
                    "Respond: request #{} answered more than once",
                    request.exchange
                );
                self.node_failure(node, text);
                None
            }
            Some(first) => {
                let text = format!(
                    "{effect}: request #{} already has its answer ({first}); a request gets one of Respond, \
                     NoAnswer or CloseConnection",
                    request.exchange
                );
                self.node_failure(node, text);
                None
            }
        }
    }

    /// `NoAnswer`: the frame, and the node that asked is told.
    pub(super) fn no_answer(&mut self, node: &str, request: &Request) {
        let mut payload = request_line(request);
        payload.insert("to".into(), Value::String(request.origin.clone()));
        self.st
            .record(node, "NO_ANSWER", Value::Object(payload).canonical_json());
        self.answer_withheld(&request.origin, request.exchange);
    }

    /// `CloseConnection`: the closing answer leaves the node now.
    pub(super) fn close_connection(&mut self, node: &str, request: &Request) {
        let mut response = request_line(request);
        response.insert("status".into(), Value::Integer(599));
        response.insert("headers".into(), Value::Object(Object::new()));
        let error = Object::from([("error".to_owned(), Value::from(CLOSED))]);
        response.insert("body".into(), Value::Object(error));
        response.insert("closed".into(), Value::Boolean(true));
        let message = Message {
            source: node.to_owned(),
            target: request.origin.clone(),
            event_type: "RESPONSE".into(),
            payload: Value::Object(response),
            request: None,
            source_time: None,
            exchange: None,
            notes: Vec::new(),
            origin: None,
            bytes: None,
            frame: None,
        };
        self.st.queue.schedule(self.st.now, Work::Output(message));
    }

    /// A message that will not arrive: when it is an answer, the node it was for is told.
    pub(super) fn answer_lost(&mut self, message: &Message) {
        if let Some(exchange) = answered_exchange(message) {
            self.answer_withheld(&message.target, exchange);
        }
    }

    fn answer_withheld(&mut self, origin: &str, exchange: u64) {
        if let Some(behaviour) = self.ext.behaviours.get_mut(origin) {
            behaviour.on_unanswered(exchange);
        }
    }
}

/// `exchange`, `method` and `path` of `request`, as an answer carries them.
fn request_line(request: &Request) -> Object {
    Object::from([
        (
            "exchange".to_owned(),
            Value::Integer(i64::from_ne_bytes(request.exchange.to_ne_bytes())),
        ),
        ("method".to_owned(), Value::String(request.method.clone())),
        ("path".to_owned(), Value::String(request.path.clone())),
    ])
}
