// Copyright (c) 2026 the Sarita project authors

//! `expect` and `require` at run time. Delivery watchers match traffic when it is delivered (blocked or dropped
//! messages never match); one delivery may satisfy several watchers. A watcher still open when the run ends is
//! decided then. A failed `require` stops the run; invariants are still checked. Frames: `EXPECTATION_MET`,
//! `EXPECTATION_FAILED`.

use super::Message;
use super::actions::describe_actual;
use super::engine::Engine;
use super::queue::Work;
use super::state::{ActionCtx, ActionPath, Halt};
use super::watcher::{Outcome, Watcher};
use crate::VirtualTime;
use crate::lang::ast::Expectation;
use crate::lang::{describe_expectation, print_expression};
use crate::report::{Failure, FailureKind};
use crate::value::Object;

/// How long `expect response` waits without `within`.
const DEFAULT_RESPONSE_WAIT: VirtualTime = VirtualTime::from_ticks(30_000_000_000);

impl<'p> Engine<'p, '_> {
    pub(super) fn arm(
        &mut self,
        expectation: &'p Expectation,
        hard: bool,
        label: Option<&'p str>,
        ctx: &ActionCtx,
        path: ActionPath,
    ) -> Result<(), Halt> {
        self.st.next_watcher = self.st.next_watcher.saturating_add(1);
        let now = self.st.now;
        let window = match expectation {
            Expectation::Delivery { within, .. } => within.map(|w| w.to_virtual_time()),
            Expectation::Response { within, .. } => {
                Some(within.map_or(DEFAULT_RESPONSE_WAIT, |w| w.to_virtual_time()))
            }
            Expectation::That(_) => None,
        };
        let tolerance = self.options.deadline_tolerance;
        let watcher = Watcher {
            id: self.st.next_watcher,
            expectation,
            hard,
            label,
            path,
            rule: ctx.rule,
            deadline: window.map(|w| now.saturating_add(w).saturating_add(tolerance)),
            matched: 0,
            frames: Vec::new(),
            match_times: Vec::new(),
        };
        match expectation {
            Expectation::That(condition) => {
                if let Some(why) = self.missing(condition) {
                    let expected = print_expression(condition);
                    return self.fail(&watcher, &why, Some(expected), Some(why.clone()));
                }
                let context = self.context(ctx);
                let value = crate::expr::evaluate(condition, &context);
                if value.is_true() {
                    self.met(&watcher);
                    return Ok(());
                }
                let expected = print_expression(condition);
                let actual = describe_actual(condition, &value, &context);
                self.fail(&watcher, "it is false", Some(expected), Some(actual))
            }
            Expectation::Response { exchange, .. }
                if self
                    .st
                    .exchanges
                    .get(exchange)
                    .is_some_and(|e| e.response.is_some()) =>
            {
                self.check_response(&watcher)
            }
            Expectation::Response { .. } | Expectation::Delivery { .. } => {
                if let Some(deadline) = watcher.deadline {
                    self.st
                        .queue
                        .schedule(deadline, Work::WatcherDeadline(watcher.id));
                }
                self.st.watchers.push(watcher);
                Ok(())
            }
        }
    }

    /// Every delivered message, after the receiver and the event rules have handled it.
    pub(super) fn observe_delivery(
        &mut self,
        message: &Message,
        frame: u64,
        event: &Object,
    ) -> Result<(), Halt> {
        if let Some(name) = self.record_answer(message) {
            let (waiting, rest): (Vec<Watcher<'p>>, Vec<Watcher<'p>>) =
                std::mem::take(&mut self.st.watchers).into_iter().partition(|w| {
                    matches!(w.expectation, Expectation::Response { exchange, .. } if *exchange == name)
                });
            self.st.watchers = rest;
            for watcher in waiting {
                self.check_response(&watcher)?;
            }
        }
        let mut i = 0;
        while let Some(watcher) = self.st.watchers.get(i) {
            let hit = match watcher.current_pattern() {
                Some(pattern) => self.matches(pattern, message, event, watcher),
                None => Ok(false),
            };
            let hit = match hit {
                Ok(hit) => hit,
                Err(why) => {
                    let place = self.location(&self.action_source(&watcher.path));
                    let place = place.map_or_else(|| "?".to_owned(), |l| l.to_string());
                    self.note_missing(&format!("the where at {place}"), &why);
                    false
                }
            };
            if !hit {
                i = i.saturating_add(1);
                continue;
            }
            self.bind_first_match(i, message, frame);
            let now = self.st.now;
            let outcome = self
                .st
                .watchers
                .get_mut(i)
                .and_then(|w| w.record(frame, now));
            match outcome {
                None => i = i.saturating_add(1),
                Some(Outcome::Met) => {
                    let watcher = self.st.watchers.remove(i);
                    self.met(&watcher);
                }
                Some(Outcome::Failed(reason)) => {
                    let watcher = self.st.watchers.remove(i);
                    self.fail(&watcher, &reason, None, None)?;
                }
            }
        }
        Ok(())
    }

    /// Before the watcher at `index` records a match: its first match gives its `as` name a value.
    fn bind_first_match(&mut self, index: usize, message: &Message, frame: u64) {
        let Some(watcher) = self.st.watchers.get(index) else {
            return;
        };
        if let (
            Expectation::Delivery {
                name: Some(name), ..
            },
            0,
        ) = (watcher.expectation, watcher.matched)
        {
            self.bind_delivery(name, message, frame);
        }
    }

    /// The `within` window of watcher `id` ends.
    pub(super) fn close_watcher(&mut self, id: u64) -> Result<(), Halt> {
        let Some(index) = self.st.watchers.iter().position(|w| w.id == id) else {
            return Ok(());
        };
        let watcher = self.st.watchers.remove(index);
        match watcher.verdict_at_close() {
            Some(reason) => self.fail(&watcher, &format!("{reason} within the window"), None, None),
            None => {
                self.met(&watcher);
                Ok(())
            }
        }
    }

    /// At the end of a completed run: watchers still open are decided on what happened.
    pub(super) fn close_open_watchers(&mut self) {
        for watcher in std::mem::take(&mut self.st.watchers) {
            match watcher.verdict_at_close() {
                // The run has ended: a failed `require` is recorded but has nothing left to stop.
                Some(reason) => {
                    self.record_failed(
                        &watcher,
                        &format!("still open when the run ended: {reason}"),
                        None,
                        None,
                    );
                }
                None => self.met(&watcher),
            }
        }
    }

    pub(super) fn met(&mut self, watcher: &Watcher<'_>) {
        self.st.record(
            "Expect",
            "EXPECTATION_MET",
            describe_expectation(watcher.expectation),
        );
    }

    /// Records the failure; a failed `require` then stops the run.
    pub(super) fn fail(
        &mut self,
        watcher: &Watcher<'_>,
        reason: &str,
        expected: Option<String>,
        actual: Option<String>,
    ) -> Result<(), Halt> {
        self.record_failed(watcher, reason, expected, actual);
        if watcher.hard {
            Err(Halt::Require)
        } else {
            Ok(())
        }
    }

    fn record_failed(
        &mut self,
        watcher: &Watcher<'_>,
        reason: &str,
        expected: Option<String>,
        actual: Option<String>,
    ) {
        let description = describe_expectation(watcher.expectation);
        let message = match watcher.label {
            Some(label) => format!("{label}: {reason}"),
            None => format!(
                "{} {description}: {reason}",
                if watcher.hard { "require" } else { "expect" }
            ),
        };
        let frame = self
            .st
            .record("Expect", "EXPECTATION_FAILED", message.clone());
        let mut frames = watcher.frames.clone();
        frames.push(frame);
        let source = self.action_source(&watcher.path);
        let failure = Failure {
            location: self.location(&source),
            documentation: self.plan.check_documentation(&source),
            rule: watcher.rule.map(|r| self.plan.rule_label(r)),
            scene: Some(self.st.active_scene.clone()),
            expected: Some(expected.unwrap_or(description)),
            actual: Some(actual.unwrap_or_else(|| watcher.evidence())),
            frames,
            ..Failure::new(
                if watcher.hard {
                    FailureKind::Require
                } else {
                    FailureKind::Expectation
                },
                message,
                self.st.now,
                self.options.seed,
            )
        };
        self.st.failures.push(failure);
    }
}
