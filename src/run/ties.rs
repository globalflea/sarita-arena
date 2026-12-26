// Copyright (c) 2026 the Sarita project authors

//! Ties: with `RunOptions::explore_ties`, the order of work due at the same instant is a choice
//! point.

use sarita_sim::{ChoiceKind, ChoicePoint};

use super::engine::Engine;
use super::queue::Work;
use super::state::Halt;
use crate::report::{MessageChoice, MessageChoiceCause};

/// One of the tied items: its queue key, its label (source, target, event type) and its summary.
struct Tied {
    key: (crate::VirtualTime, u64),
    label: (String, String, String),
    summary: String,
}

impl<'p> Engine<'p, '_> {
    /// Removes and returns the next work due now: the earliest, first in first out among equal times.
    ///
    /// With ties explored, when the earliest work is reorderable, the run of reorderable work at the head of its
    /// due time (first-in-first-out order, up to the first item that is not reorderable) is a `tieBreak` choice
    /// point with site `t=<µs>µs/n=<count>`: outcome k takes the k-th, 0 is natural. The plain generator takes 0 and
    /// draws nothing, so seeds and traces are unchanged. Taking one leaves the rest for the next call, so n tied
    /// items give every order through n − 1 points.
    pub(super) fn next_work(&mut self) -> Result<Option<Work<'p>>, Halt> {
        let now = self.st.now;
        if !self.options.explore_ties {
            return Ok(self.st.queue.pop_due(now));
        }
        let Some((due, reorderable)) = self.st.queue.head_due(now) else {
            return Ok(None);
        };
        if !reorderable {
            return Ok(self.st.queue.pop_due(now));
        }
        let run: Vec<Tied> = self
            .st
            .queue
            .reorderable_run(due)
            .into_iter()
            .map(|(key, work)| Tied {
                key,
                label: self.label(work),
                summary: self.summary(work),
            })
            .collect();
        if run.len() < 2 {
            return Ok(self.st.queue.pop_due(now));
        }
        let site = format!("t={}µs/n={}", due.as_micros(), run.len());
        let point = ChoicePoint::new(ChoiceKind::TieBreak, site, run.len());
        let before = self.oracle.choice_index();
        let k = self.oracle.choose(&point, 0)?;
        let Some(Tied {
            key,
            label: (source, target, event_type),
            ..
        }) = run.get(k)
        else {
            // `choose` validates the outcome against the arity, so this is not reached.
            return Ok(self.st.queue.pop_due(now));
        };
        if let (Some(before), Some(after)) = (before, self.oracle.choice_index())
            && after > before
        {
            let overtook = run
                .iter()
                .take(k)
                .map(|tied| tied.summary.clone())
                .collect();
            self.st.message_choices.push(MessageChoice {
                index: before,
                cause: MessageChoiceCause::Order,
                source: source.clone(),
                target: target.clone(),
                event_type: event_type.clone(),
                time: due,
                dropped: false,
                overtook: Some(overtook),
            });
        }
        Ok(self.st.queue.remove(*key))
    }

    /// Source, target and event type of a work item, for a reordering's `MessageChoice` (Swift `PendingWork.label`).
    fn label(&self, work: &Work<'p>) -> (String, String, String) {
        match work {
            Work::Delivery(message) | Work::Output(message) | Work::Process { message, .. } => (
                message.source.clone(),
                message.target.clone(),
                message.event_type.clone(),
            ),
            Work::Timer { node, name, .. } => (node.clone(), node.clone(), format!("timer {name}")),
            Work::Trigger(index) => {
                let name = self
                    .plan
                    .rules
                    .get(*index)
                    .map_or_else(String::new, |rule| rule.name.clone());
                (String::new(), String::new(), format!("rule {name}"))
            }
            Work::Actions { base, .. } => (
                String::new(),
                String::new(),
                format!("after block {}", self.action_source(base)),
            ),
            Work::Reconnect(node) => (node.clone(), node.clone(), "reconnect".to_owned()),
            Work::WatcherDeadline(id) => (String::new(), String::new(), format!("deadline {id}")),
        }
    }

    /// `A -> B: TYPE`, or the work's description when it is not a message.
    fn summary(&self, work: &Work<'p>) -> String {
        let (source, target, event_type) = self.label(work);
        if source.is_empty() {
            event_type
        } else {
            format!("{source} -> {target}: {event_type}")
        }
    }
}
