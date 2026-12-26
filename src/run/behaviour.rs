// Copyright (c) 2026 the Sarita project authors

//! What plays a node besides a role's rules: a mock or (stage 14) a real system. Inputs go in, [`Effect`]s come
//! out, and the run loop applies them in order.

use std::collections::BTreeMap;

use super::{Message, Request};
use crate::VirtualTime;
use crate::value::{Object, Value};

/// Where the run is when a node gets an input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeContext<'a> {
    /// The current time.
    pub now: VirtualTime,
    /// The active scene.
    pub scene: &'a str,
    /// The scenario's name.
    pub scenario: &'a str,
    /// The run's seed.
    pub seed: u64,
}

/// What a node is given.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input<'a> {
    /// A plain message.
    Event {
        /// The message type.
        event_type: &'a str,
        /// The sender.
        source: &'a str,
        /// The payload.
        payload: &'a Value,
    },
    /// A request-style message; answer it with [`Effect::Respond`].
    Request(&'a Request),
    /// The answer to a request the node made with [`Effect::Request`] (a `RESPONSE` message to it, matched by its
    /// exchange number). Each copy that arrives is one input (a duplicated request is answered twice).
    Response {
        /// The node that answered.
        source: &'a str,
        /// The status code.
        status: i64,
        /// The headers (text from a real node; a mock's answer holds what its rule gave).
        headers: &'a Object,
        /// The body.
        body: &'a Value,
        /// The tag the request was made with (`null` when none).
        tag: &'a Value,
    },
}

/// What a node does in answer to an input, applied by the run loop in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Answers the current request (once): a `RESPONSE` message back to its origin after `delay`.
    Respond {
        /// The status code.
        status: i64,
        /// The headers.
        headers: BTreeMap<String, String>,
        /// The body.
        body: Value,
        /// When, from now.
        delay: VirtualTime,
    },
    /// Leaves the current request without an answer on purpose: no `RESPONSE` is ever sent (frame `NO_ANSWER`).
    /// In a live run the client's connection stays open until the client gives up or the run ends (it is then
    /// closed, not answered). Counts as the request's one answer.
    NoAnswer,
    /// Ends the current request's connection without an answer. In a live run the connection is closed at once; the
    /// run records a `RESPONSE` with status 599, `{ "error": … }` and `"closed": true` (what Arena's own HTTP client
    /// gives a request whose connection was closed), delivered to the origin like any answer. Counts as the
    /// request's one answer.
    CloseConnection,
    /// Sends a message after `delay` (recorded as a frame named by its type when it leaves).
    Send {
        /// The receiver (a node the plan knows).
        target: String,
        /// The message type.
        event_type: String,
        /// The payload.
        payload: Value,
        /// When, from now.
        delay: VirtualTime,
    },
    /// Sends a request-style message after `delay`, as a scenario's `emit … path …` does, with the node as its
    /// origin (recorded as a frame named by its method when it leaves). Its answer comes back to the node as
    /// [`Input::Response`] with `tag`, which stays in the run and is never sent.
    Request {
        /// The receiver (a node the plan knows).
        target: String,
        /// The method (`GET`, `POST`, …).
        method: String,
        /// The path, with any query string.
        path: String,
        /// The headers.
        headers: BTreeMap<String, String>,
        /// The body (`null`: none).
        body: Value,
        /// When, from now.
        delay: VirtualTime,
        /// What the answer carries back (`null`: none).
        tag: Value,
    },
    /// Starts (or restarts) the node's timer `name`.
    StartTimer {
        /// The timer.
        name: String,
        /// When it fires, from now.
        delay: VirtualTime,
    },
    /// Cancels the node's timer `name`.
    CancelTimer(String),
    /// The node arrives at a barrier.
    Arrive(String),
    /// Records a frame for the node.
    Record {
        /// The frame's event type.
        event_type: String,
        /// The frame's payload text.
        payload: String,
    },
    /// Records a `LOG` frame for the node.
    Log(String),
    /// The node failed: an error frame and a runtime failure.
    Fail(String),
    /// A rule of the node fired (frame `RULE_FIRED`, counted in coverage).
    Fired {
        /// The rule's name.
        rule: String,
        /// Where the rule came from, when it was generated (`door.machine.mjs:9` for a `defineMachine` mock).
        source: Option<String>,
    },
    /// The node's state changed (frame `STATE_CHANGE`, counted in coverage).
    StateChanged {
        /// The state before.
        from: String,
        /// The state after.
        to: String,
    },
    /// No rule handled the input (frame `UNHANDLED_INPUT` with this payload, counted in coverage).
    Unhandled(String),
}

/// A node played by something other than a role's rules. Each method is one input; the effects are applied in
/// order.
pub trait NodeBehaviour {
    /// The kind of node, in failures and error frames: `mock` gives rule `mock Name` and frame `MOCK_ERROR`.
    fn kind(&self) -> &'static str {
        "node"
    }
    /// Whether the node answers plain messages (those without a path) with plain messages: an `emit` to it then opens an
    /// exchange, whose answer `expect response` sees.
    fn answers_messages(&self) -> bool {
        false
    }
    /// The run starts (nodes are started in name order).
    fn start(&mut self, _at: &NodeContext<'_>) -> Vec<Effect> {
        Vec::new()
    }
    /// A message was delivered to the node.
    fn on_message(&mut self, input: Input<'_>, at: &NodeContext<'_>) -> Vec<Effect>;
    /// A message was delivered to the node, as it arrived (with the payload the faults left it). The default hands
    /// [`on_message`](Self::on_message) the request, or the event's type, sender and payload; a real node of a live
    /// run forwards the whole message. An answer to the node's own [`Effect::Request`] does not come here: the run
    /// loop gives it to [`on_message`](Self::on_message) as [`Input::Response`].
    fn on_delivery(&mut self, message: &Message, at: &NodeContext<'_>) -> Vec<Effect> {
        let input = match &message.request {
            Some(request) => Input::Request(request),
            None => Input::Event {
                event_type: &message.event_type,
                source: &message.source,
                payload: &message.payload,
            },
        };
        self.on_message(input, at)
    }
    /// One of the node's timers fired.
    fn on_timer(&mut self, _name: &str, _at: &NodeContext<'_>) -> Vec<Effect> {
        Vec::new()
    }
    /// The request this node made with exchange number `exchange` will get no answer: the node that received it
    /// used [`Effect::NoAnswer`], or the answer was lost (dropped by a fault, blocked). Nothing to do in a virtual
    /// run; a real node of a live run closes the waiting connection at the end of the run instead of answering it.
    fn on_unanswered(&mut self, _exchange: u64) {}
}
