// Copyright (c) 2026 the Sarita project authors

//! Barriers as plain run-loop state: who has arrived, and the timeout checks.
//!
//! A barrier's `validate:` guard is parsed but, as in Swift, never evaluated (the analyzer warns about it).

use std::collections::{BTreeMap, BTreeSet};

use thiserror::Error;

use super::engine::Engine;
use crate::VirtualTime;
use crate::lang::SourcePath;
use crate::plan::{BarrierSpec, Plan};
use crate::report::{Failure, FailureKind};

/// Why an arrival was refused. The text is Swift's `BarrierError` as Swift prints it.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BarrierError {
    /// No barrier has that name.
    #[error("barrierNotFound({0:?})")]
    NotFound(String),
    /// The node is not a participant.
    #[error("unauthorizedParticipant(participant: {participant:?}, barrier: {barrier:?})")]
    Unauthorized {
        /// The node.
        participant: String,
        /// The barrier.
        barrier: String,
    },
}

/// Arrivals so far, by barrier name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Barriers {
    arrived: BTreeMap<String, BTreeSet<String>>,
    /// Barriers whose timeout was checked.
    checked: BTreeSet<String>,
}

/// The declaration in force for a name: the last one, as Swift's registration replaces earlier ones.
fn spec<'p>(plan: &'p Plan, name: &str) -> Option<&'p BarrierSpec> {
    plan.barriers.iter().rev().find(|b| b.name == name)
}

impl Barriers {
    /// Records `participant` at `barrier`; `Ok(true)` when this completed it.
    pub(super) fn arrive(
        &mut self,
        plan: &Plan,
        barrier: &str,
        participant: &str,
    ) -> Result<bool, BarrierError> {
        let spec = spec(plan, barrier).ok_or_else(|| BarrierError::NotFound(barrier.to_owned()))?;
        if !spec.participants.iter().any(|p| p == participant) {
            return Err(BarrierError::Unauthorized {
                participant: participant.to_owned(),
                barrier: barrier.to_owned(),
            });
        }
        self.arrived
            .entry(barrier.to_owned())
            .or_default()
            .insert(participant.to_owned());
        Ok(self.pending(plan, barrier).is_empty())
    }

    /// Participants not yet arrived, sorted (empty for an unknown barrier).
    pub(super) fn pending(&self, plan: &Plan, barrier: &str) -> Vec<String> {
        let Some(spec) = spec(plan, barrier) else {
            return Vec::new();
        };
        let arrived = self.arrived.get(barrier);
        let pending: BTreeSet<&String> = spec
            .participants
            .iter()
            .filter(|p| !arrived.is_some_and(|a| a.contains(*p)))
            .collect();
        pending.into_iter().cloned().collect()
    }

    /// Whether every participant has arrived (an unknown barrier never is).
    pub(super) fn is_satisfied(&self, plan: &Plan, barrier: &str) -> bool {
        spec(plan, barrier).is_some() && self.pending(plan, barrier).is_empty()
    }

    pub(super) fn is_checked(&self, barrier: &str) -> bool {
        self.checked.contains(barrier)
    }
}

impl Engine<'_, '_> {
    /// The earliest unchecked barrier timeout after `now`.
    pub(super) fn next_barrier_timeout(&self, now: VirtualTime) -> Option<VirtualTime> {
        self.plan
            .barriers
            .iter()
            .filter(|b| !self.st.barriers.is_checked(&b.name) && b.timeout > now)
            .map(|b| b.timeout)
            .min()
    }

    /// A barrier fails if it is not satisfied when its timeout (from the start of the run) elapses.
    pub(super) fn check_barrier_timeouts(&mut self) {
        let plan = self.plan;
        let now = self.st.now;
        for spec in &plan.barriers {
            if spec.timeout > now || self.st.barriers.is_checked(&spec.name) {
                continue;
            }
            self.st.barriers.checked.insert(spec.name.clone());
            if self.st.barriers.is_satisfied(plan, &spec.name) {
                continue;
            }
            let pending = self.st.barriers.pending(plan, &spec.name).join(", ");
            let message = format!(
                "barrier '{}' timed out after {}, still waiting for {pending}",
                spec.name,
                spec.timeout.clock_string()
            );
            self.st.barrier_failures.push(message.clone());
            let frame = self
                .st
                .record("Arena", "BARRIER_TIMEOUT", spec.name.clone());
            let failure = Failure {
                location: plan
                    .source_map
                    .get(&SourcePath::Barrier(spec.name.clone()))
                    .cloned(),
                scene: Some(self.st.active_scene.clone()),
                expected: Some(format!(
                    "all of [{}] arrive by {}",
                    spec.participants.join(", "),
                    spec.timeout.clock_string()
                )),
                actual: Some(format!("missing {pending}")),
                frames: vec![frame],
                documentation: spec.documentation.clone(),
                ..Failure::new(FailureKind::Barrier, message, now, self.options.seed)
            };
            self.st.failures.push(failure);
        }
    }

    /// At the end of the run: barriers whose timeout was never reached and that are not satisfied.
    pub(super) fn unsatisfied_at_end(&mut self, end: VirtualTime) -> Vec<Failure> {
        let plan = self.plan;
        let mut failures = Vec::new();
        for spec in &plan.barriers {
            if self.st.barriers.is_checked(&spec.name)
                || self.st.barriers.is_satisfied(plan, &spec.name)
            {
                continue;
            }
            let pending = self.st.barriers.pending(plan, &spec.name).join(", ");
            let message = format!(
                "barrier '{}' not satisfied when the run ended at {}, still waiting for {pending}",
                spec.name,
                end.clock_string()
            );
            self.st.barrier_failures.push(message.clone());
            failures.push(Failure {
                location: plan
                    .source_map
                    .get(&SourcePath::Barrier(spec.name.clone()))
                    .cloned(),
                scene: Some(self.st.active_scene.clone()),
                actual: Some(format!("missing {pending}")),
                documentation: spec.documentation.clone(),
                ..Failure::new(FailureKind::Barrier, message, end, self.options.seed)
            });
        }
        failures
    }
}
