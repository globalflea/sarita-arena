// Copyright (c) 2026 the Sarita project authors

//! Scenarios with mocks: rules and facts files in a scratch folder (Swift's `MockBench`).

use std::path::PathBuf;

use sarita_arena::VirtualTime;
use sarita_arena::lang::{ImportResolver, analyze};
use sarita_arena::plan::{Plan, compile};
use sarita_arena::run::{RunOptions, RunOutcome, Runner};
use sarita_sim::Xoshiro256StarStar;

/// A scratch folder for mock files, and runs of scenarios that use them.
pub struct Bench {
    /// The folder; relative paths in scenarios resolve against it.
    pub dir: PathBuf,
}

impl Bench {
    /// A new empty folder.
    pub fn new() -> Bench {
        Bench {
            dir: super::scratch_folder("mocks"),
        }
    }

    /// Writes `text` to `name` in the folder.
    pub fn write(&self, name: &str, text: &str) -> PathBuf {
        super::write(&self.dir, name, text)
    }

    /// Resolves, analyzes and compiles `script` as a file of the folder.
    pub fn plan(&self, script: &str) -> Plan {
        let scenario = ImportResolver::new(vec![])
            .resolve_source(script, "test.arena", &self.dir)
            .expect("resolve");
        analyze(&scenario).expect("analyze");
        compile(&scenario).expect("compile")
    }

    /// Runs `script` with `seed` until `duration`.
    pub fn run(&self, script: &str, seed: u64, duration: VirtualTime) -> RunOutcome {
        run_plan(&self.plan(script), seed, duration)
    }
}

/// Runs `plan` with the plain generator seeded `seed`.
pub fn run_plan(plan: &Plan, seed: u64, duration: VirtualTime) -> RunOutcome {
    let options = RunOptions {
        seed,
        max_duration: duration,
        ..RunOptions::default()
    };
    Runner::new(plan, options)
        .run(&mut Xoshiro256StarStar::new(seed))
        .expect("run")
}
