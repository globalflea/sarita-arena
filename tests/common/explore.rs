// Copyright (c) 2026 the Sarita project authors

//! Loading the exploration fixtures (copied from the Swift package's tests) and exploring them.

use std::path::{Path, PathBuf};

use sarita_arena::VirtualTime;
use sarita_arena::explore::{Exploration, ExploreOptions, SearchSettings, explore};
use sarita_arena::lang::{ImportResolver, Scenario, analyze};
use sarita_sim::ExplorationStrategy;

use super::corpus_root;

/// A file of the test fixtures (`tests/fixtures/`).
pub fn fixture(name: &str) -> PathBuf {
    corpus_root().join("tests/fixtures").join(name)
}

/// A scenario of `Examples/` (e.g. `CheckoutExample/Scenarios/x.arena`).
pub fn example(path: &str) -> PathBuf {
    corpus_root().join("Examples").join(path)
}

/// Resolves and checks a scenario file.
pub fn load(path: &Path) -> Scenario {
    let folder = path.parent().expect("folder").to_path_buf();
    let scenario = ImportResolver::new(vec![folder])
        .resolve_file(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    analyze(&scenario).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    scenario
}

/// Parses scenario text against the fixtures folder and checks it.
pub fn parse(source: &str) -> Scenario {
    let folder = fixture("");
    let scenario = ImportResolver::new(vec![])
        .resolve_source(source, "test.arena", &folder)
        .expect("parse");
    analyze(&scenario).expect("analyze");
    scenario
}

/// `n` seconds.
pub fn secs(n: u64) -> VirtualTime {
    VirtualTime::from_ticks(n * 1_000_000_000)
}

/// Options with seed 42 and runs of `seconds`.
pub fn options(seconds: u64) -> ExploreOptions {
    ExploreOptions {
        max_duration: secs(seconds),
        ..ExploreOptions::default()
    }
}

/// Deviation-bounded search with `k` changed decisions among the first 500.
pub fn bounded(k: usize, all: bool, max_runs: Option<usize>) -> SearchSettings {
    SearchSettings {
        strategy: ExplorationStrategy::DeviationBounded {
            max_deviations: k,
            max_choice_index: 500,
        },
        max_runs,
        all,
    }
}

/// Explores the file at `path`.
pub fn explore_file(
    path: &Path,
    options: &ExploreOptions,
    settings: &SearchSettings,
) -> Exploration {
    let scenario = load(path);
    explore(
        &scenario,
        &path.display().to_string(),
        options,
        settings,
        &mut |_| false,
    )
    .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// 64-bit FNV-1a, to compare a trace with one recorded by the Swift tool.
pub fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}
