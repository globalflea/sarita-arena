// Copyright (c) 2026 the Sarita project authors

//! Nodes played by a [`NodeBehaviour`](super::NodeBehaviour) (mocks), their timers, and work arriving from
//! outside.

use super::NodeContext;
use super::engine::Engine;
use super::requests::response_input;
use super::state::{ActionCtx, Halt};
use super::{CheckpointKind, Inbound, Message, SourceTime};
use crate::lang::SourcePath;
use crate::report::{Failure, FailureKind};
use crate::value::Value;

/// The most drains of the run's last look at its inbox (a live source hands out at most 4 096 items per drain).
const FINAL_DRAINS: usize = 64;

impl Engine<'_, '_> {
    /// Reports the mocks that could not be loaded (at their declarations), then gives every behaviour its start
    /// input, in node-name order.
    pub(super) fn start_behaviours(&mut self) -> Result<(), Halt> {
        let plan = self.plan;
        for error in &plan.mocks.load_errors {
            let frame = self
                .st
                .record(&error.mock, "MOCK_ERROR", error.message.clone());
            self.located_failure(
                &error.mock,
                "mock",
                &error.mock,
                error.message.clone(),
                frame,
            );
        }
        let nodes: Vec<String> = self.ext.behaviours.keys().cloned().collect();
        for node in nodes {
            let at = NodeContext {
                now: self.st.now,
                scene: &self.st.active_scene,
                scenario: &plan.name,
                seed: self.options.seed,
            };
            let Some(behaviour) = self.ext.behaviours.get_mut(&node) else {
                continue;
            };
            let effects = behaviour.start(&at);
            self.st.event_count = self.st.event_count.saturating_add(1);
            self.apply_effects(&node, None, effects)?;
        }
        Ok(())
    }

    /// Delivers `message` to the behaviour playing its target and applies the effects.
    pub(super) fn run_behaviour(&mut self, message: &Message) -> Result<(), Halt> {
        let node = message.target.as_str();
        let at = NodeContext {
            now: self.st.now,
            scene: &self.st.active_scene,
            scenario: &self.plan.name,
            seed: self.options.seed,
        };
        let answer = self.own_answer(message);
        let Some(behaviour) = self.ext.behaviours.get_mut(node) else {
            return Ok(());
        };
        let effects = match &answer {
            // The answer to the node's own request: an input of its own kind, with the request's tag.
            Some(tag) => behaviour.on_message(response_input(message, tag), &at),
            None => behaviour.on_delivery(message, &at),
        };
        self.st.event_count = self.st.event_count.saturating_add(1);
        self.apply_effects(node, Some(message), effects)
    }

    /// A node timer is due: ignored if it was cancelled or restarted since, and dropped if the node is crashed.
    pub(super) fn fire_timer(
        &mut self,
        node: &str,
        name: &str,
        generation: u64,
    ) -> Result<(), Halt> {
        let key = (node.to_owned(), name.to_owned());
        match self.st.timers.get_mut(&key) {
            Some((current, armed)) if *current == generation && *armed => *armed = false,
            _ => return Ok(()),
        }
        if self.ext.faults.down_at_delivery(node, self.st.now) {
            return Ok(());
        }
        let kind = self.ext.behaviours.get(node).map_or("node", |b| b.kind());
        self.checkpoint(CheckpointKind::Trigger, None, || {
            format!("{kind}:{node}/timer:{name}")
        })?;
        let at = NodeContext {
            now: self.st.now,
            scene: &self.st.active_scene,
            scenario: &self.plan.name,
            seed: self.options.seed,
        };
        let Some(behaviour) = self.ext.behaviours.get_mut(node) else {
            return Ok(());
        };
        let effects = behaviour.on_timer(name, &at);
        self.st.event_count = self.st.event_count.saturating_add(1);
        self.apply_effects(node, None, effects)
    }

    /// A node's failure, located at the node's declaration (a mock's template) when the source map has it.
    pub(super) fn node_failure(&mut self, node: &str, message: String) {
        let kind = self.ext.behaviours.get(node).map_or("node", |b| b.kind());
        let frame = self.st.record(
            node,
            &format!("{}_ERROR", kind.to_ascii_uppercase()),
            message.clone(),
        );
        let template = self.plan.mocks.template_of(node).unwrap_or(node).to_owned();
        self.located_failure(node, kind, &template, message, frame);
    }

    /// A runtime failure of `node` (a `kind`) with evidence `frame`, located at the declaration of `declared`.
    fn located_failure(
        &mut self,
        node: &str,
        kind: &str,
        declared: &str,
        message: String,
        frame: u64,
    ) {
        let location = self.location(&SourcePath::Mock(declared.to_owned()));
        self.st
            .runtime_errors
            .push(format!("{}: {message}", self.st.now.clock_string()));
        let failure = Failure {
            location,
            rule: Some(format!("{kind} {node}")),
            scene: Some(self.st.active_scene.clone()),
            frames: vec![frame],
            ..Failure::new(
                FailureKind::Runtime,
                message,
                self.st.now,
                self.options.seed,
            )
        };
        self.st.failures.push(failure);
    }

    /// The run's last look at its inbox, at the end time: what arrived while the last instant was
    /// being settled, or did not fit into one drain, is taken and settled at the end time, until the inbox is empty
    /// (at most [`FINAL_DRAINS`] drains). What arrives after this is not part of the run. A virtual run's inbox is
    /// empty, so nothing changes for it.
    pub(super) fn final_drain(&mut self) -> Result<(), Halt> {
        for _ in 0..FINAL_DRAINS {
            if !self.drain_inbox()? {
                break;
            }
            self.settle()?;
        }
        Ok(())
    }

    /// Moves everything that arrived from outside into the run. Returns whether anything arrived.
    pub(super) fn drain_inbox(&mut self) -> Result<bool, Halt> {
        let inbound = self.ext.time.drain_inbox();
        let arrived = !inbound.is_empty();
        let now = self.st.now;
        for item in inbound {
            let (stamp, item) = unstamp(item);
            if let Inbound::Response(message) = &item {
                self.arrived_answer(message);
            }
            match item {
                // Requests from real nodes and their answers alike go through the message faults.
                Inbound::Message(mut message) | Inbound::Response(mut message) => {
                    if stamp.is_some() {
                        message.source_time = stamp;
                    }
                    let routed = self.ext.faults.copies(&message, now, self.oracle)?;
                    self.schedule_copies(&message, routed, now);
                }
                Inbound::Log { source, line } => {
                    self.st.stamp = stamp.map(|s| s.at);
                    self.st.record(&source, "UUT_LOG", line);
                }
                Inbound::Note { source, line } => {
                    self.st.stamp = stamp.map(|s| s.at);
                    self.st.record(&source, "LOG", line);
                }
                Inbound::Event(mut message) => {
                    self.mark_stopped_client(&mut message);
                    self.st.stamp = stamp.map(|s| s.at);
                    let text = with_origin(&message);
                    self.st.record(&message.source, &message.event_type, text);
                    if stamp.is_some() {
                        message.source_time = stamp;
                    }
                    let routed = super::Routed::unchanged(&message);
                    self.schedule_copies(&message, routed, now);
                }
                Inbound::Process(message) => {
                    self.ext
                        .faults
                        .process_changed(&message.source, &message.event_type, now);
                    self.st.stamp = stamp.map(|s| s.at);
                    self.process_event(message);
                }
                Inbound::Error { source, message } => {
                    let ctx = ActionCtx {
                        actor: source.clone(),
                        event: None,
                        rule: None,
                    };
                    self.st.stamp = stamp.map(|s| s.at);
                    self.runtime_failure(
                        message.clone(),
                        &source,
                        "LIVE_ERROR",
                        message,
                        &ctx,
                        None,
                    );
                    if let Some(failure) = self.st.failures.last_mut() {
                        failure.rule = Some(source);
                    }
                }
                Inbound::Written { frame, bytes } => self.st.recorder.add_bytes(frame, &bytes),
                Inbound::ActionDone(result) => self.action_done(result),
                Inbound::Stamped(..) => {}
            }
            self.st.stamp = None;
        }
        Ok(arrived)
    }
}

/// The payload of the frame that an event from outside is recorded as: its own, with where it came from as `origin`.
fn with_origin(message: &Message) -> String {
    match (&message.payload, &message.origin) {
        (Value::Object(fields), Some(origin)) => {
            let mut fields = fields.clone();
            fields.insert("origin".into(), origin.clone());
            Value::Object(fields).canonical_json()
        }
        (payload, _) => payload.payload_text(),
    }
}

/// The item and its source's own time (the outermost, when stamped more than once).
fn unstamp(item: Inbound) -> (Option<SourceTime>, Inbound) {
    let mut stamp = None;
    let mut item = item;
    while let Inbound::Stamped(time, inner) = item {
        stamp = stamp.or(Some(time));
        item = *inner;
    }
    (stamp, item)
}
