// Copyright (c) 2026 the Sarita project authors

//! One failure of a run.

use std::fmt;

use crate::VirtualTime;
use crate::lang::SourceLocation;

/// What kind of check or event failed (the Swift `ScenarioFailure.Kind` names).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FailureKind {
    /// A failed `assert`.
    Assertion,
    /// A failed `expect`.
    Expectation,
    /// A failed `require` (it stops the run).
    Require,
    /// A barrier not satisfied in time.
    Barrier,
    /// A violated invariant.
    Invariant,
    /// A contract violation (stage 12).
    Contract,
    /// A request no mock rule answered (stage 8).
    Unhandled,
    /// A failing suite hook (stage 15).
    Hook,
    /// A runtime error: a failed arrival, an event storm, a node's error.
    Runtime,
    /// The run was stopped from outside.
    Interrupted,
}

impl FailureKind {
    /// The name used in reports: `assertion`, `expectation`, `require`, …
    pub const fn as_str(self) -> &'static str {
        match self {
            FailureKind::Assertion => "assertion",
            FailureKind::Expectation => "expectation",
            FailureKind::Require => "require",
            FailureKind::Barrier => "barrier",
            FailureKind::Invariant => "invariant",
            FailureKind::Contract => "contract",
            FailureKind::Unhandled => "unhandled",
            FailureKind::Hook => "hook",
            FailureKind::Runtime => "runtime",
            FailureKind::Interrupted => "interrupted",
        }
    }
}

impl fmt::Display for FailureKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One failure, with where the failing element is written and the evidence for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// What failed.
    pub kind: FailureKind,
    /// The message.
    pub message: String,
    /// Where the failing element is written, if known.
    pub location: Option<SourceLocation>,
    /// The rule running when it failed (`Role.Rule` for role rules).
    pub rule: Option<String>,
    /// The active scene (for scoped invariants, the scope's scene).
    pub scene: Option<String>,
    /// When.
    pub time: VirtualTime,
    /// The run's seed.
    pub seed: u64,
    /// What was expected.
    pub expected: Option<String>,
    /// What happened instead.
    pub actual: Option<String>,
    /// Sequence numbers of the frames that show the failure.
    pub frames: Vec<u64>,
    /// The documentation comment of the check, barrier or invariant that failed (Markdown source).
    pub documentation: Option<String>,
    /// The documentation comment of `rule`.
    pub rule_documentation: Option<String>,
}

impl Failure {
    /// A failure with only the required fields; the rest are filled in with struct update syntax.
    pub fn new(
        kind: FailureKind,
        message: impl Into<String>,
        time: VirtualTime,
        seed: u64,
    ) -> Failure {
        Failure {
            kind,
            message: message.into(),
            location: None,
            rule: None,
            scene: None,
            time,
            seed,
            expected: None,
            actual: None,
            frames: Vec::new(),
            documentation: None,
            rule_documentation: None,
        }
    }

    /// `file:line:col: kind failed: message (expected …; actual …)`, clickable in editors and terminals.
    pub fn compiler_style(&self) -> String {
        let place = self
            .location
            .as_ref()
            .map_or_else(|| "<scenario>".to_owned(), ToString::to_string);
        let mut text = format!("{place}: {} failed: {}", self.kind, self.message);
        match (&self.expected, &self.actual) {
            (Some(expected), Some(actual)) => {
                text.push_str(&format!(" (expected {expected}; actual {actual})"));
            }
            (None, Some(actual)) => text.push_str(&format!(" (actual {actual})")),
            _ => {}
        }
        text
    }
}
