// Copyright (c) 2026 the Sarita project authors

//! What a run found: its failures (with location and evidence) and the report, with the JSON form of the Swift
//! runner's `--report json`.

mod artifacts;
mod choice;
mod console;
mod coverage;
mod documentation;
mod failure;
mod json;
mod junit;
pub mod swift_json;

pub use artifacts::ArtifactFolder;
pub use choice::{MessageChoice, MessageChoiceCause};
pub use console::rerun_line;
pub use coverage::{Coverage, MockCoverage};
pub use failure::{Failure, FailureKind};
pub use junit::{JUnitEntry, escape_attribute, escape_text, junit_xml};

use crate::VirtualTime;

/// The outcome of one run, with every failure in the order: recorded during the run, then end-of-run checks.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// The scenario's name.
    pub scenario_name: String,
    /// The scenario's documentation comment (Markdown source).
    pub documentation: Option<String>,
    /// `true` only when there is no failure of any kind.
    pub is_success: bool,
    /// No barrier failed.
    pub all_barriers_satisfied: bool,
    /// Actions executed, messages delivered and node inputs handled.
    pub total_events_processed: u64,
    /// The scene active when the run ended.
    pub active_scene: String,
    /// The messages of the invariant failures.
    pub ltl_violations: Vec<String>,
    /// The first failure in compiler style, for one-line summaries.
    pub failure_reason: Option<String>,
    /// `time: text` of each failed `assert`.
    pub assertion_failures: Vec<String>,
    /// The messages of the barrier failures.
    pub barrier_failures: Vec<String>,
    /// `time: message` of each runtime error (failed arrivals, event storms, stops).
    pub runtime_errors: Vec<String>,
    /// Every failure.
    pub failures: Vec<Failure>,
    /// The run was stopped by the caller's stop check.
    pub interrupted: bool,
    /// Invariant checks whose verdict depends on frames not recorded (`⏳ PENDING` lines); not failures.
    pub pending_checks: Vec<String>,
    /// The run's message choice points, recorded only when the oracle counts its choices.
    pub message_choices: Vec<MessageChoice>,
    /// When the run ended.
    pub end_time: VirtualTime,
}

impl Report {
    /// The report of a scenario that could not be loaded or run: failed, no events, scene `-`, and `reason` as its
    /// failure reason (what a JUnit file or a folder run lists for it).
    pub fn aborted(scenario_name: impl Into<String>, reason: impl Into<String>) -> Report {
        Report {
            scenario_name: scenario_name.into(),
            documentation: None,
            is_success: false,
            all_barriers_satisfied: false,
            total_events_processed: 0,
            active_scene: "-".to_owned(),
            ltl_violations: Vec::new(),
            failure_reason: Some(reason.into()),
            assertion_failures: Vec::new(),
            barrier_failures: Vec::new(),
            runtime_errors: Vec::new(),
            failures: Vec::new(),
            interrupted: false,
            pending_checks: Vec::new(),
            message_choices: Vec::new(),
            end_time: VirtualTime::ZERO,
        }
    }
}
