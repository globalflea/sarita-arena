// Copyright (c) 2026 the Sarita project authors

//! The end of a run: deciding what is still open, checking the invariants, building the report.

use std::sync::Arc;

use super::engine::Engine;
use super::state::Halt;
use super::{RunError, RunOutcome};
use crate::check::{TraceView, verify_invariants};
use crate::report::{Failure, FailureKind, Report};

impl Engine<'_, '_> {
    /// Runs the loop, then decides open expectations and barriers and checks the invariants.
    pub(super) fn run(mut self) -> Result<RunOutcome, RunError> {
        let seed = self.options.seed;
        match self.run_loop().and_then(|_| self.final_drain()) {
            Ok(()) => self.close_open_watchers(),
            // The failed `require` is already recorded; invariants are still checked on the partial trace.
            Err(Halt::Require) => {}
            Err(Halt::Stopped) => {
                let now = self.st.now;
                let message = "run stopped by controller";
                self.st.interrupted = true;
                self.st
                    .runtime_errors
                    .push(format!("{}: {message}", now.clock_string()));
                let failure = Failure {
                    scene: Some(self.st.active_scene.clone()),
                    ..Failure::new(FailureKind::Interrupted, message, now, seed)
                };
                self.st.failures.push(failure);
            }
            Err(Halt::Storm) => self.record_storm(),
            Err(Halt::Choice(error)) => return Err(RunError::Choice(error)),
        }
        self.end_outside();
        Ok(self.finish())
    }

    /// More work at one instant than the limit allows: usually rules that trigger each other over zero-latency
    /// links. Located at the rule that fired last.
    fn record_storm(&mut self) {
        let now = self.st.now;
        let limit = self.options.max_events_per_instant;
        let message = format!(
            "event storm: more than {limit} events at {}; rules probably trigger each other at one instant",
            now.clock_string()
        );
        self.st
            .runtime_errors
            .push(format!("{}: {message}", now.clock_string()));
        let frame = self.st.record("Arena", "EVENT_STORM", limit.to_string());
        let rule = self.st.last_rule;
        let location = rule
            .and_then(|r| self.plan.rule_path(r))
            .and_then(|p| self.location(&p));
        let failure = Failure {
            location,
            rule: rule.map(|r| self.plan.rule_label(r)),
            scene: Some(self.st.active_scene.clone()),
            frames: vec![frame],
            ..Failure::new(FailureKind::Runtime, message, now, self.options.seed)
        };
        self.st.failures.push(failure);
    }

    fn finish(mut self) -> RunOutcome {
        let end = self.st.now;
        let mut failures = std::mem::take(&mut self.st.failures);
        failures.extend(self.unsatisfied_at_end(end));
        let frames = std::mem::take(&mut self.st.recorder).into_frames();
        let view = if self.plan.invariants.is_empty() {
            TraceView::new(frames)
        } else {
            TraceView::with_contexts(frames, &self.st.shared_snapshots)
        };
        let view = Arc::new(view);
        let results = verify_invariants(
            &self.plan.invariants,
            &view,
            &self.plan.source_map,
            self.options.seed,
            end,
        );
        let frames = Arc::try_unwrap(view)
            .map_or_else(|shared| shared.frames().to_vec(), TraceView::into_frames);
        let ltl_violations = results.failures.iter().map(|f| f.message.clone()).collect();
        failures.extend(results.failures);
        for failure in &mut failures {
            let rule = failure.rule.as_deref();
            failure.rule_documentation = rule.and_then(|r| self.plan.rule_documentation(r));
        }
        let report = Report {
            scenario_name: self.plan.name.clone(),
            documentation: self.plan.documentation.clone(),
            is_success: failures.is_empty(),
            all_barriers_satisfied: self.st.barrier_failures.is_empty(),
            total_events_processed: self.st.event_count,
            active_scene: self.st.active_scene.clone(),
            ltl_violations,
            failure_reason: failures.first().map(Failure::compiler_style),
            assertion_failures: std::mem::take(&mut self.st.assertion_failures),
            barrier_failures: std::mem::take(&mut self.st.barrier_failures),
            runtime_errors: std::mem::take(&mut self.st.runtime_errors),
            failures,
            interrupted: self.st.interrupted,
            pending_checks: results.pending,
            message_choices: std::mem::take(&mut self.st.message_choices),
            end_time: end,
        };
        let coverage = std::mem::take(&mut self.st.coverage);
        RunOutcome {
            report,
            frames,
            coverage,
        }
    }
}
