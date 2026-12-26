// Copyright (c) 2026 the Sarita project authors

//! Applying what a node asked for, and scheduling the copies of a routed message.

use super::engine::Engine;
use super::exchange::answering;
use super::queue::Work;
use super::requests::Asked;
use super::state::Halt;
use super::{Effect, Message, Routed};
use crate::VirtualTime;
use crate::value::{Object, Value};

impl Engine<'_, '_> {
    /// Applies a node's effects in order. `input` is the message that the node handled, if it handled one: a request is
    /// answered by `Respond`, and one that asks as a plain message by what is sent back to its sender.
    pub(super) fn apply_effects(
        &mut self,
        node: &str,
        input: Option<&Message>,
        effects: Vec<Effect>,
    ) -> Result<(), Halt> {
        let now = self.st.now;
        let request = input.and_then(|message| message.request.as_ref());
        let mut answered = None;
        for effect in effects {
            match effect {
                Effect::Respond {
                    status,
                    headers,
                    body,
                    delay,
                } => {
                    let Some(request) = self.claim_answer(node, request, &mut answered, "Respond")
                    else {
                        continue;
                    };
                    let headers: Object = headers
                        .into_iter()
                        .map(|(k, v)| (k, Value::String(v)))
                        .collect();
                    let response: Object = [
                        (
                            "exchange".to_owned(),
                            Value::Integer(i64::from_ne_bytes(request.exchange.to_ne_bytes())),
                        ),
                        ("status".to_owned(), Value::Integer(status)),
                        ("headers".to_owned(), Value::Object(headers)),
                        ("body".to_owned(), body),
                        ("method".to_owned(), Value::String(request.method.clone())),
                        ("path".to_owned(), Value::String(request.path.clone())),
                    ]
                    .into();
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
                    self.st
                        .queue
                        .schedule(now.saturating_add(delay), Work::Output(message));
                }
                Effect::NoAnswer => {
                    if let Some(request) =
                        self.claim_answer(node, request, &mut answered, "NoAnswer")
                    {
                        self.no_answer(node, request);
                    }
                }
                Effect::CloseConnection => {
                    if let Some(request) =
                        self.claim_answer(node, request, &mut answered, "CloseConnection")
                    {
                        self.close_connection(node, request);
                    }
                }
                Effect::Send {
                    target,
                    event_type,
                    payload,
                    delay,
                } => {
                    if !self.plan.node_names.contains(&target)
                        && !self.ext.behaviours.contains_key(&target)
                    {
                        self.node_failure(node, format!("Send: unknown target '{target}'"));
                        continue;
                    }
                    let message = Message {
                        source: node.to_owned(),
                        exchange: input.and_then(|asked| answering(asked, &target)),
                        target,
                        event_type,
                        payload,
                        request: None,
                        source_time: None,
                        notes: Vec::new(),
                        origin: None,
                        bytes: None,
                        frame: None,
                    };
                    self.st
                        .queue
                        .schedule(now.saturating_add(delay), Work::Output(message));
                }
                Effect::Request {
                    target,
                    method,
                    path,
                    headers,
                    body,
                    delay,
                    tag,
                } => {
                    let asked = Asked {
                        target,
                        method,
                        path,
                        headers,
                        body,
                        delay,
                        tag,
                    };
                    self.node_request(node, asked);
                }
                Effect::StartTimer { name, delay } => {
                    let entry = self
                        .st
                        .timers
                        .entry((node.to_owned(), name.clone()))
                        .or_insert((0, false));
                    entry.0 = entry.0.saturating_add(1);
                    entry.1 = true;
                    let work = Work::Timer {
                        node: node.to_owned(),
                        name,
                        generation: entry.0,
                    };
                    self.st.queue.schedule(now.saturating_add(delay), work);
                }
                Effect::CancelTimer(name) => {
                    if let Some(entry) = self.st.timers.get_mut(&(node.to_owned(), name)) {
                        entry.1 = false;
                    }
                }
                Effect::Arrive(barrier) => match self.st.barriers.arrive(self.plan, &barrier, node)
                {
                    Ok(_) => {
                        self.st.record(node, "BARRIER_ARRIVAL", barrier);
                    }
                    Err(error) => {
                        self.node_failure(
                            node,
                            format!("{node} could not arrive at barrier '{barrier}': {error}"),
                        );
                    }
                },
                Effect::Record {
                    event_type,
                    payload,
                } => {
                    self.st.record(node, &event_type, payload);
                }
                Effect::Log(text) => {
                    self.st.record(node, "LOG", text);
                }
                Effect::Fail(message) => self.node_failure(node, message),
                Effect::Fired { rule, source } => {
                    let mut payload =
                        Object::from([("rule".to_owned(), Value::String(rule.clone()))]);
                    if let Some(source) = source {
                        // A `defineMachine` rule: the module's file and line of its transition.
                        payload.insert("source".to_owned(), Value::String(source));
                    }
                    self.st
                        .record(node, "RULE_FIRED", Value::Object(payload).canonical_json());
                    if let Some(template) = self.plan.mocks.template_of(node) {
                        self.st.coverage.fired(template, &rule);
                    }
                }
                Effect::StateChanged { from, to } => {
                    let payload = Object::from([
                        ("from".to_owned(), Value::String(from.clone())),
                        ("to".to_owned(), Value::String(to.clone())),
                    ]);
                    self.st.record(
                        node,
                        "STATE_CHANGE",
                        Value::Object(payload).canonical_json(),
                    );
                    if let Some(template) = self.plan.mocks.template_of(node) {
                        self.st.coverage.changed(template, &from, &to);
                    }
                }
                Effect::Unhandled(summary) => {
                    self.st.record(node, "UNHANDLED_INPUT", summary);
                    if let Some(template) = self.plan.mocks.template_of(node) {
                        self.st.coverage.unhandled(template);
                    }
                }
            }
        }
        Ok(())
    }

    /// Records the frames the faults left on a routed message, then schedules its copies `base` + each copy's delay.
    pub(super) fn schedule_copies(&mut self, message: &Message, routed: Routed, base: VirtualTime) {
        for note in routed.notes {
            self.st.record(&note.source, &note.event_type, note.payload);
        }
        if routed.copies.is_empty() {
            self.answer_lost(message);
        }
        for copy in routed.copies {
            let mut delivery = message.clone();
            // A request's body is its payload: what a fault made of the payload is the body the receiver gets.
            if let Some(request) = &mut delivery.request
                && copy.payload != message.payload
            {
                request.body = copy.payload.clone();
            }
            delivery.payload = copy.payload;
            self.st
                .queue
                .schedule(base.saturating_add(copy.delay), Work::Delivery(delivery));
        }
    }
}
