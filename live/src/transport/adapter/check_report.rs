// Copyright (c) 2026 the Sarita project authors

//! What `adapter check` is given and what it reports.

use std::path::PathBuf;
use std::time::Duration;

use crate::env::{AdapterNode, Secret};

/// What to check.
#[derive(Debug, Clone)]
pub struct CheckSettings {
    /// A command to start (as `start:` would), or a `tls://` or `tcp://` address.
    pub target: String,
    /// The token for a remote adapter (sent in `Describe` and `Hello`).
    pub token: Secret,
    /// A private certificate authority (PEM) to trust for a `tls://` address.
    pub ca: Option<PathBuf>,
    /// The nodes of `Configure` (may be empty).
    pub nodes: Vec<AdapterNode>,
    /// The limit for starting or connecting up to `Welcome`, and for `Ready` (and for each `AwaitNode`).
    pub timeout: Duration,
    /// How long the session stays open without traffic before `Finish` (zero: not at all).
    pub idle: Duration,
}

/// How a step went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckOutcome {
    /// As the protocol says.
    Passed,
    /// The adapter broke the protocol or did not answer in time.
    Failed,
    /// Not done (not declared, or nothing to do it for).
    Skipped,
}

/// One step of the check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckStep {
    /// The step (`Describe`, `Session start`, …).
    pub name: &'static str,
    /// How it went.
    pub outcome: CheckOutcome,
    /// What was seen, for the user.
    pub detail: String,
}

/// What the check found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckReport {
    /// The steps, in order.
    pub steps: Vec<CheckStep>,
    /// The adapter's log lines (its output, `Log` and `Error` messages), tokens redacted.
    pub log: Vec<String>,
    /// Whether the adapter was started or reached at all (otherwise the check could not begin: exit code 2).
    pub reached: bool,
}

impl CheckReport {
    /// Whether every step that ran passed.
    pub fn passed(&self) -> bool {
        self.reached && self.steps.iter().all(|s| s.outcome != CheckOutcome::Failed)
    }

    pub(super) fn step(
        &mut self,
        name: &'static str,
        outcome: CheckOutcome,
        detail: impl Into<String>,
    ) {
        self.steps.push(CheckStep {
            name,
            outcome,
            detail: detail.into(),
        });
    }
}
