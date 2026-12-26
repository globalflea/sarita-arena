// Copyright (c) 2026 the Sarita project authors

//! Suites (Swift `SuiteRunner`, guide chapter 19): `beforeAll` → launch the UUTs and wait for them → for each
//! scenario (`beforeEach` → reset → compile → run → `afterEach`, retried while it fails) → stop the UUTs →
//! `afterAll`. Without an environment the scenarios run in virtual time.

pub mod files;
mod hooks;
mod paths;
mod run;

use std::path::{Path, PathBuf};

use sarita_arena::VirtualTime;
use sarita_arena::lang::ast::Suite;
use sarita_arena::lang::parse_suite;
use sarita_arena::report::{JUnitEntry, Report, junit_xml};
use thiserror::Error;

pub use run::run_suite;

use crate::LiveError;

/// A suite that cannot start.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SuiteError {
    /// The suite file cannot be read or parsed.
    #[error("{0}")]
    Load(String),
    /// Shell hooks in a suite file outside the project folder.
    #[error(
        "{suite} has shell hooks but is not inside the project folder {root}; shell hooks run only from suite files in the project"
    )]
    ShellOutsideProject {
        /// The suite file.
        suite: String,
        /// The project folder.
        root: String,
    },
    /// No `scenarios`.
    #[error("{0} lists no scenarios")]
    NoScenarios(String),
    /// A plain scenario path that does not exist.
    #[error("scenario file not found: {0}")]
    Missing(String),
    /// A pattern that matches no scenario.
    #[error("no scenario file matches '{0}'")]
    NoMatch(String),
    /// The environment cannot be used.
    #[error("{0}")]
    Live(#[from] LiveError),
}

/// A suite file as read.
#[derive(Debug, Clone, PartialEq)]
pub struct SuiteFile {
    /// The suite.
    pub suite: Suite,
    /// The file.
    pub path: PathBuf,
    /// Its folder: scenarios, the environment and shell hooks are relative to it.
    pub base: PathBuf,
}

impl SuiteFile {
    /// Reads and parses a suite file.
    pub fn load(path: &Path) -> Result<SuiteFile, SuiteError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| SuiteError::Load(format!("cannot read {}: {e}", path.display())))?;
        let suite = parse_suite(&text, &path.display().to_string())
            .map_err(|e| SuiteError::Load(e.to_string()))?;
        let base = path
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        Ok(SuiteFile {
            suite,
            path: path.to_path_buf(),
            base,
        })
    }
}

/// Command-line settings; each one given wins over the suite file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuiteOptions {
    /// `--retries`.
    pub retries: Option<u32>,
    /// `--fail-on-flaky`.
    pub fail_on_flaky: bool,
    /// `--max-duration`.
    pub max_duration: Option<VirtualTime>,
    /// `--seed`.
    pub seed: Option<u64>,
    /// Shell hooks run only from suite files inside this folder (the current directory by default).
    pub project_root: PathBuf,
    /// `--protocols`: folders of protocol packs to look in first.
    pub protocols: Vec<PathBuf>,
}

impl Default for SuiteOptions {
    fn default() -> Self {
        SuiteOptions {
            retries: None,
            fail_on_flaky: false,
            max_duration: None,
            seed: None,
            project_root: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            protocols: Vec::new(),
        }
    }
}

/// One scenario of a suite: its last attempt and the failed ones before it.
#[derive(Debug, Clone, PartialEq)]
pub struct SuiteEntry {
    /// The scenario file, relative to the suite's folder.
    pub file: String,
    /// The last attempt.
    pub report: Report,
    /// Failed attempts before it.
    pub earlier_attempts: Vec<Report>,
}

impl SuiteEntry {
    /// Failed, then passed on a retry.
    pub fn is_flaky(&self) -> bool {
        self.report.is_success && !self.earlier_attempts.is_empty()
    }
}

/// What a suite did.
#[derive(Debug, Clone, PartialEq)]
pub struct SuiteResult {
    /// The suite's name.
    pub name: String,
    /// One entry per scenario, in run order.
    pub entries: Vec<SuiteEntry>,
    /// `beforeAll`, UUT launch and `afterAll` failures.
    pub setup_failures: Vec<String>,
    /// `--fail-on-flaky`.
    pub fail_on_flaky: bool,
}

impl SuiteResult {
    /// 0 passed (flaky included unless `fail_on_flaky`), 1 scenario failures, 2 setup failures.
    pub fn exit_code(&self) -> u8 {
        if !self.setup_failures.is_empty() {
            return 2;
        }
        let failed = self
            .entries
            .iter()
            .any(|e| !e.report.is_success || (self.fail_on_flaky && e.is_flaky()));
        u8::from(failed)
    }

    /// The JUnit document: flaky scenarios with `<flakyFailure>`, failed ones with `<rerunFailure>`.
    pub fn junit(&self) -> String {
        let entries: Vec<JUnitEntry<'_>> = self
            .entries
            .iter()
            .map(|e| JUnitEntry {
                file: e.file.clone(),
                report: &e.report,
                earlier_attempts: e.earlier_attempts.iter().collect(),
            })
            .collect();
        junit_xml(&entries, &self.name, self.fail_on_flaky)
    }
}
