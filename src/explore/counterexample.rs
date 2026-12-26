// Copyright (c) 2026 the Sarita project authors

//! The file `explore --out` writes and `replay` reads: the explorer's counterexample plus what is needed to set
//! the run up again (scenario file and options) and, for people, the messages it changed.

use sarita_sim::Counterexample;

use super::ExploreOptions;
use crate::VirtualTime;
use crate::report::MessageChoice;

/// A counterexample file, in the Swift tool's JSON form (`ArenaCounterexample`), so files written by either tool
/// replay in the other.
#[derive(Debug, Clone, PartialEq)]
pub struct ArenaCounterexample {
    /// The scenario file (absolute path).
    pub scenario_file: String,
    /// The scenario's name.
    pub scenario_name: String,
    /// The options of the explored runs.
    pub options: ExploreOptions,
    /// The changed decisions, as messages: each deviation's choice point in the counterexample's run.
    pub changed_messages: Vec<MessageChoice>,
    /// The explorer's counterexample: deviations, choice log, failure.
    pub counterexample: Counterexample,
    /// The failing check's position among the run's failures (what a replay checks, with its time).
    pub witness_index: usize,
}

impl ArenaCounterexample {
    /// The file format this version writes and reads.
    pub const CURRENT_VERSION: u64 = 1;

    /// The product of the deviated outcomes' probabilities (how often a natural run takes exactly these decisions),
    /// or `None` when a deviation is a reordering.
    pub fn likelihood(&self) -> Option<f64> {
        self.counterexample.likelihood()
    }

    /// The failure's time.
    pub fn time(&self) -> VirtualTime {
        self.counterexample
            .failure
            .time
            .unwrap_or(VirtualTime::ZERO)
    }

    /// The failing check's name.
    pub fn property(&self) -> &str {
        &self.counterexample.failure.property
    }

    /// The failure in compiler style.
    pub fn explanation(&self) -> &str {
        &self.counterexample.failure.description
    }
}
