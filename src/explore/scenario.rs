// Copyright (c) 2026 the Sarita project authors

//! A compiled scenario as something the explorer can run.

use sarita_sim::{ChoiceOracle, Scenario, ScenarioRun};

use super::ExploreOptions;
use crate::plan::Plan;
use crate::report::{Failure, Report};
use crate::run::{RunError, RunOptions, RunOutcome, Runner};

/// Runs a plan under the explorer's oracle. The plan is immutable and every run builds its own state, so one
/// compiled plan serves every schedule (Swift recompiles per run because its plan holds run state).
///
/// A run fails at its first failure (earliest virtual time, then report order): assertion, expectation,
/// `require`, invariant, unsatisfied barrier, runtime error. Pending checks never fail a run.
#[derive(Debug, Clone, Copy)]
pub struct ArenaScenario<'p> {
    plan: &'p Plan,
    options: RunOptions,
}

impl<'p> ArenaScenario<'p> {
    /// Runs of `plan` with `options` (`plan` compiled with the options' assumed loss).
    pub fn new(plan: &'p Plan, options: &ExploreOptions) -> Self {
        ArenaScenario {
            plan,
            options: RunOptions {
                seed: options.seed,
                max_duration: options.max_duration,
                explore_ties: options.explore_ties,
                ..RunOptions::default()
            },
        }
    }

    /// One run with `oracle`.
    pub fn run_once(&self, oracle: &mut dyn ChoiceOracle) -> Result<RunOutcome, RunError> {
        Runner::new(self.plan, self.options).run(oracle)
    }
}

impl Scenario for ArenaScenario<'_> {
    type Output = RunOutcome;
    type Error = RunError;

    fn run(&mut self, oracle: &mut dyn ChoiceOracle) -> Result<ScenarioRun<RunOutcome>, RunError> {
        let outcome = self.run_once(oracle)?;
        let failure = witness_failure(&outcome.report).map(|(_, failure)| {
            sarita_sim::Failure::new(property_name(failure), failure.compiler_style())
                .at(failure.time)
        });
        Ok(ScenarioRun {
            output: outcome,
            failure,
        })
    }
}

/// The run's first failure and its position in the report's failures: earliest virtual time, then report order.
pub fn witness_failure(report: &Report) -> Option<(usize, &Failure)> {
    report
        .failures
        .iter()
        .enumerate()
        .min_by_key(|(index, failure)| (failure.time, *index))
}

/// A failed check's name: its kind, where it is written, and its message
/// (`expectation /…/s.arena:13:13: B acknowledges A's request`).
pub fn property_name(failure: &Failure) -> String {
    let place = failure
        .location
        .as_ref()
        .map_or_else(|| "<scenario>".to_owned(), ToString::to_string);
    format!("{} {place}: {}", failure.kind, failure.message)
}
