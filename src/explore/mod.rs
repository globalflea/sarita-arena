// Copyright (c) 2026 the Sarita project authors

//! Schedule exploration of `.arena` scenarios over Sarita Sim's `ScheduleExplorer`: which
//! combinations of lost messages (and, with ties explored, of reorderings at equal times) make a scenario fail.
//!
//! - [`ArenaScenario`] runs a compiled plan under the explorer's oracle; a run fails at its first failure.
//! - [`explore`] refuses what cannot be explored (an invalid loss probability, a natural run that already fails),
//!   runs the search, replays what it found and groups `--all` results into minimal sets ([`FailureSet`]).
//! - [`ArenaCounterexample`] is the counterexample file, in the JSON form the Swift tool writes and reads.
//! - [`replay`] re-runs a counterexample and checks it fails the same check at the same time.
//!
//! The library never reads the clock: a time limit is the caller's stop check ([`explore`]'s `should_stop`).

mod all;
mod checks;
mod counterexample;
mod file;
mod scenario;
mod search;
mod text;

use thiserror::Error;

pub use all::FailureSet;
pub use checks::weak_check_warning;
pub use counterexample::ArenaCounterexample;
/// The schedule explorer's types that exploration takes and gives.
pub use sarita_sim::{
    Counterexample, ExplorationReport, ExplorationStrategy, ExplorerError, Progress, Scenario,
    ScenarioRun,
};
pub use scenario::{ArenaScenario, property_name, witness_failure};
pub use search::{Exploration, SearchSettings, explore, replay};
pub use text::{c_exponent, c_general, relative_paths};

use crate::VirtualTime;
use crate::plan::CompileError;
use crate::report::Failure;
use crate::run::RunError;
use crate::value::real_text;

/// How every run of an exploration is set up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExploreOptions {
    /// The seed of the runs (the generator, mock streams and failure labels).
    pub seed: u64,
    /// The virtual length of each run.
    pub max_duration: VirtualTime,
    /// `--assume-loss p`: the loss of every link that does not write one (`None`: no assumption).
    pub assumed_loss: Option<f64>,
    /// `--ties`: the order of work due at the same virtual time is explored too.
    pub explore_ties: bool,
}

impl Default for ExploreOptions {
    /// Seed 42, runs of 10 s, no assumed loss, ties not explored.
    fn default() -> Self {
        ExploreOptions {
            seed: 42,
            max_duration: VirtualTime::from_ticks(10_000_000_000),
            assumed_loss: None,
            explore_ties: false,
        }
    }
}

/// Why an exploration or a replay would not run, or stopped.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ExploreError {
    /// `--assume-loss` outside `[0, 1]` (or not a number).
    #[error("a loss probability must be between 0 and 1, got {}", real_text(*.0))]
    InvalidProbability(f64),
    /// The natural run (no decision changed) already fails: nothing to explore.
    #[error(
        "the natural run already fails, so there is nothing to explore (fix the scenario first):\n{}",
        .0.iter().map(|f| format!("  {}", f.compiler_style())).collect::<Vec<_>>().join("\n")
    )]
    NaturalRunFails(Vec<Failure>),
    /// The scenario uses a feature this tool cannot run yet.
    #[error("{0}")]
    Compile(#[from] CompileError),
    /// The scenario has `shell` or `http` actions, which run only in a live run.
    #[error("{0}")]
    LiveOnly(String),
    /// A run could not produce a report (an oracle error outside the search).
    #[error("{0}")]
    Run(#[from] RunError),
    /// The search, its minimisation or a replay failed (a nondeterministic scenario, a counterexample that does
    /// not replay, a scenario that changed since the counterexample was written).
    #[error("{0}")]
    Explorer(#[from] ExplorerError<RunError>),
    /// A counterexample file in another format version.
    #[error("counterexample file version {0} is not supported (expected {expected})", expected = ArenaCounterexample::CURRENT_VERSION)]
    UnsupportedFileVersion(u64),
    /// A counterexample file that cannot be read: not JSON, a field missing or out of range.
    #[error("invalid counterexample file: {0}")]
    InvalidFile(String),
    /// A replay that failed the same check at the same time, but as another failure of the run.
    #[error("replay mismatch: expected failure {expected} of the run, got failure {actual}")]
    WitnessMismatch {
        /// The witness's position in the counterexample's run.
        expected: usize,
        /// Its position in the replay.
        actual: usize,
    },
}
