// Copyright (c) 2026 the Sarita project authors

//! The end of a `shell` or `http` action: its result arrives (`ACTION_DONE`), or the run ends first
//! (`ACTION_STOPPED`).

use super::engine::Engine;
use super::outside::{ActionOutcome, ActionResult, FRAME_EXCERPT};
use crate::VirtualTime;
use crate::report::{Failure, FailureKind};
use crate::value::{Object, Value};

impl Engine<'_, '_> {
    /// Records the result of an action (frame `ACTION_DONE` from the node that ran the rule) and writes its named
    /// value. Over its limit: a `hook` failure, and the name gets no value. Not started: `LIVE_ERROR`.
    pub(super) fn action_done(&mut self, result: ActionResult) {
        let Some(running) = self.st.outside.remove(&result.id) else {
            return;
        };
        let (word, name) = (running.word, running.name.clone());
        let took = VirtualTime::from_ticks(result.took_micros.saturating_mul(1_000));
        let mut payload = Object::from([
            ("kind".to_owned(), Value::String(word.into())),
            ("name".to_owned(), Value::String(name.clone())),
            ("took".to_owned(), Value::String(took.clock_string())),
            (
                "tookMs".to_owned(),
                Value::Integer(i64::try_from(result.took_micros / 1_000).unwrap_or(i64::MAX)),
            ),
        ]);
        let actor = running.ctx.actor.clone();
        match result.outcome {
            ActionOutcome::Done(value) => {
                for key in ["exit", "status"] {
                    if let Some(field) = value.get(key) {
                        payload.insert(key.into(), field.clone());
                    }
                }
                let shown = value.get("output").or_else(|| value.get("body"));
                if let Some(shown) = shown {
                    let text = shown.payload_text();
                    let mut excerpt: String = text.chars().take(FRAME_EXCERPT).collect();
                    if excerpt.len() < text.len() {
                        excerpt.push('…');
                    }
                    let key = if word == "shell" { "output" } else { "body" };
                    payload.insert(key.into(), Value::String(excerpt));
                }
                let frame = self.st.record(
                    &actor,
                    "ACTION_DONE",
                    Value::Object(payload).canonical_json(),
                );
                self.st.named.ended.remove(&name);
                self.st
                    .named
                    .values
                    .insert(name, (Value::Object(value), frame));
            }
            ActionOutcome::Overrun => {
                let reason = format!(
                    "still running after {} (stopped)",
                    running.timeout.clock_string()
                );
                payload.insert("stopped".into(), Value::String(reason.clone()));
                let frame = self.st.record(
                    &actor,
                    "ACTION_DONE",
                    Value::Object(payload).canonical_json(),
                );
                let message = format!("{word} action '{name}' failed: {reason}");
                let failure = Failure {
                    location: self.location(&self.action_source(&running.path)),
                    rule: running.ctx.rule.map(|r| self.plan.rule_label(r)),
                    scene: Some(self.st.active_scene.clone()),
                    frames: vec![frame],
                    ..Failure::new(FailureKind::Hook, message, self.st.now, self.options.seed)
                };
                self.st.failures.push(failure);
                let how = "was stopped at its time limit".to_owned();
                self.st.named.ended.insert(name, how);
            }
            ActionOutcome::Failed(reason) => {
                let message = format!("{word} action '{name}' could not be started: {reason}");
                self.runtime_failure(
                    message.clone(),
                    &actor,
                    "LIVE_ERROR",
                    message,
                    &running.ctx,
                    Some(&running.path),
                );
                let how = "could not be started".to_owned();
                self.st.named.ended.insert(name, how);
            }
        }
    }

    /// The run ends with actions still running: each is recorded as `ACTION_STOPPED` (the live side ends its
    /// process group or drops its request); its name gets no value. Not a failure by itself.
    pub(super) fn end_outside(&mut self) {
        for running in std::mem::take(&mut self.st.outside).into_values() {
            let reason = if running.word == "shell" {
                "still running when the run ended: its process group is ended"
            } else {
                "no answer when the run ended: the request is abandoned"
            };
            let payload = Object::from([
                ("kind".to_owned(), Value::String(running.word.into())),
                ("name".to_owned(), Value::String(running.name.clone())),
                ("reason".to_owned(), Value::String(reason.into())),
            ]);
            self.st.record(
                &running.ctx.actor,
                "ACTION_STOPPED",
                Value::Object(payload).canonical_json(),
            );
            let how = "was still running when the run ended".to_owned();
            self.st.named.ended.insert(running.name, how);
        }
    }
}
