// Copyright (c) 2026 the Sarita project authors

//! Nodes the scenario stops and starts again (`chaos crash|stop|start`).
//!
//! - **Frames.** `UUT_STOPPED`, `UUT_READY` and `UUT_EXITED` are recorded from the node, then delivered at once to
//!   [`PROCESS_TARGET`] (no fault applies, nothing travelled), so `expect delivery X -> *: "UUT_READY"`, scenario
//!   rules on `Event.Type` and invariants see them. A live run's processes report them through the inbox
//!   ([`Inbound::Process`](super::Inbound::Process)); for every other node the run loop records them itself for
//!   `chaos stop|start` (a virtual run's meaning: a stop at the action's time, the node ready again at the restart
//!   time). `chaos crash` keeps exactly its earlier meaning there and records neither.
//! - **Refused traffic.** A message to a node the scenario stopped is recorded as blocked ([`STOPPED`]); a request
//!   is answered `599` at once to its sender (a node of the run; a real node's request is left unanswered as with
//!   any blocked message), with no failure.

use super::engine::Engine;
use super::queue::Work;
use super::state::Halt;
use super::{Message, Request};
use crate::VirtualTime;
use crate::lang::ast::ChaosFault;
use crate::value::{Object, Value};

/// The receiver of process frames (`UUT_STOPPED`, `UUT_READY`, `UUT_EXITED`), as written in the `DELIVERED` frame.
pub const PROCESS_TARGET: &str = "Arena";

/// The reason recorded for a message to (or from) a node the scenario stopped, and the error of the `599` answer a
/// request gets.
pub const STOPPED: &str = "node stopped by the scenario";

impl Engine<'_, '_> {
    /// The node a `chaos crash|stop|start` acts on.
    pub(super) fn process_target<'f>(&self, fault: &'f ChaosFault) -> Option<&'f str> {
        match fault {
            ChaosFault::Crash { target, .. }
            | ChaosFault::Stop { target, .. }
            | ChaosFault::Start { target } => Some(target),
            _ => None,
        }
    }

    /// Whether `node` is down now: stopped or crashed.
    pub(super) fn is_down(&mut self, node: &str) -> bool {
        let now = self.st.now;
        self.ext.faults.stopped(node, now) || self.ext.faults.down_at_delivery(node, now)
    }

    /// After the hooks took `fault` (a crash, stop or start of a node): a new generation for the node, and, unless the
    /// hooks control its process, the frames of a virtual run.
    pub(super) fn process_action(&mut self, fault: &ChaosFault, was_down: bool) {
        let Some(node) = self.process_target(fault) else {
            return;
        };
        let generation = self
            .st
            .process_generation
            .get(node)
            .map_or(1, |g| g.saturating_add(1));
        self.st
            .process_generation
            .insert(node.to_owned(), generation);
        if self.ext.faults.controls_process(node) {
            return;
        }
        let now = self.st.now;
        match fault {
            ChaosFault::Stop { restart_after, .. } => {
                if was_down {
                    self.st
                        .record(node, "LOG", format!("{node} is already down"));
                } else {
                    let payload = Object::from([
                        ("action".to_owned(), Value::from("stop")),
                        (
                            "took".to_owned(),
                            Value::from(VirtualTime::ZERO.clock_string()),
                        ),
                        ("tookMs".to_owned(), Value::Integer(0)),
                    ]);
                    self.process_event(process_message(node, "UUT_STOPPED", payload));
                }
                if let Some(delay) = restart_after {
                    let message = process_message(node, "UUT_READY", ready_payload());
                    let due = now.saturating_add(delay.to_virtual_time());
                    let work = Work::Process {
                        message,
                        generation,
                    };
                    self.st.queue.schedule(due, work);
                }
            }
            ChaosFault::Start { .. } if was_down => {
                self.process_event(process_message(node, "UUT_READY", ready_payload()));
            }
            ChaosFault::Start { .. } => {
                self.st
                    .record(node, "LOG", format!("{node} is already running"));
            }
            _ => {}
        }
    }

    /// A virtual `UUT_READY` is due: recorded unless a later action of its node came first.
    pub(super) fn process_due(&mut self, message: Message, generation: u64) -> Result<(), Halt> {
        if self.st.process_generation.get(&message.source) == Some(&generation) {
            self.process_event(message);
        }
        Ok(())
    }

    /// A process frame: recorded from its node, then delivered now to [`PROCESS_TARGET`].
    pub(super) fn process_event(&mut self, mut message: Message) {
        let text = message.payload.payload_text();
        self.st.record(&message.source, &message.event_type, text);
        PROCESS_TARGET.clone_into(&mut message.target);
        self.st.queue.schedule(self.st.now, Work::Delivery(message));
    }

    /// A `CLIENT_GAVE_UP` from a client the scenario stopped: the client did not give up, it was stopped while its
    /// request waited, so the payload says so (`"stopped": true`); the frame and message keep their shape.
    pub(super) fn mark_stopped_client(&mut self, message: &mut Message) {
        if message.event_type != crate::mock::CLIENT_GAVE_UP
            || !self.ext.faults.stopped(&message.source, self.st.now)
        {
            return;
        }
        if let Value::Object(fields) = &mut message.payload {
            fields.insert("stopped".into(), Value::Boolean(true));
        }
    }

    /// Whether `message` goes to a node the scenario stopped (and is refused). An answer to a request a process the
    /// hooks control made is not: that process is running (a restarted one may ask before it is ready), and the
    /// connections of a stopped one are gone.
    pub(super) fn refuses(&mut self, message: &Message) -> bool {
        let target = message.target.as_str();
        if !self.ext.faults.stopped(target, self.st.now) {
            return false;
        }
        super::requests::answered_exchange(message).is_none()
            || !self.ext.faults.controls_process(target)
    }

    /// A message to a node the scenario stopped: blocked; a request from a node of the run that is not a real node
    /// is answered `599` now (`{ "error": STOPPED }`, `"stopped": true`).
    pub(super) fn refused(&mut self, message: &Message) {
        self.blocked(message, STOPPED);
        let Some(request) = &message.request else {
            return;
        };
        let real = self
            .ext
            .behaviours
            .get(&request.origin)
            .is_some_and(|b| b.kind() == "real");
        if real {
            return;
        }
        let answer = Message {
            source: message.target.clone(),
            target: request.origin.clone(),
            event_type: "RESPONSE".into(),
            payload: Value::Object(stopped_answer(request)),
            request: None,
            source_time: None,
            exchange: None,
            notes: Vec::new(),
            origin: None,
            bytes: None,
            frame: None,
        };
        self.st.queue.schedule(self.st.now, Work::Delivery(answer));
    }
}

fn process_message(node: &str, event_type: &str, payload: Object) -> Message {
    Message {
        source: node.to_owned(),
        target: PROCESS_TARGET.to_owned(),
        event_type: event_type.to_owned(),
        payload: Value::Object(payload),
        request: None,
        source_time: None,
        exchange: None,
        notes: Vec::new(),
        origin: None,
        bytes: None,
        frame: None,
    }
}

fn ready_payload() -> Object {
    Object::from([
        (
            "took".to_owned(),
            Value::from(VirtualTime::ZERO.clock_string()),
        ),
        ("tookMs".to_owned(), Value::Integer(0)),
    ])
}

/// The `599` answer to `request`, sent to a node the scenario stopped.
fn stopped_answer(request: &Request) -> Object {
    let error = Object::from([("error".to_owned(), Value::from(STOPPED))]);
    Object::from([
        (
            "exchange".to_owned(),
            Value::Integer(i64::from_ne_bytes(request.exchange.to_ne_bytes())),
        ),
        ("method".to_owned(), Value::String(request.method.clone())),
        ("path".to_owned(), Value::String(request.path.clone())),
        ("status".to_owned(), Value::Integer(599)),
        ("headers".to_owned(), Value::Object(Object::new())),
        ("body".to_owned(), Value::Object(error)),
        ("stopped".to_owned(), Value::Boolean(true)),
    ])
}
