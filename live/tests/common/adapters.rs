// Copyright (c) 2026 the Sarita project authors

//! Helpers for the adapter tests: the test adapter programs (built by `cargo test --workspace`, or `cargo build -p
//! sarita-arena-test-adapters`), live runs that may fail, and checks that nothing is left behind.

#![allow(dead_code)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use sarita_arena::VirtualTime;
use sarita_arena::plan::Plan;
use sarita_arena::run::RunOutcome;
use sarita_arena::trace::Frame;
use sarita_arena_live::{
    EnvironmentFile, LiveError, LiveRuntime, LiveSettings, ReservedPorts, run_live,
};

/// A test adapter program next to this test's build (`echo-adapter`, `misbehaving-adapter`).
pub fn program(name: &str) -> PathBuf {
    // The nearest folder above this test's executable that holds the program: the profile folder, both in Cargo's
    // older layout (`target/debug/deps/<test>`) and in its newer build-dir layout
    // (`target/debug/build/<package>/<hash>/out/<test>`, Cargo 1.100).
    let exe = std::env::current_exe().unwrap();
    let path = exe
        .ancestors()
        .skip(1)
        .map(|folder| folder.join(name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| exe.parent().unwrap().parent().unwrap().join(name));
    assert!(
        path.is_file(),
        "{} is missing: build it with `cargo build -p sarita-arena-test-adapters` (`cargo test --workspace` does)",
        path.display()
    );
    path
}

/// What a live run gave: its outcome or error, what it said, and how long it took.
pub struct Ran {
    pub result: Result<RunOutcome, LiveError>,
    pub said: Vec<String>,
    pub took: Duration,
}

impl Ran {
    /// The outcome; panics with the error.
    pub fn outcome(&self) -> &RunOutcome {
        match &self.result {
            Ok(outcome) => outcome,
            Err(error) => panic!("the run failed to start: {error}\n{}", self.said.join("\n")),
        }
    }

    /// The error; panics when the run started.
    pub fn error(&self) -> String {
        match &self.result {
            Ok(outcome) => panic!("the run started: {:?}", outcome.report.failures),
            Err(error) => error.to_string(),
        }
    }

    /// The frames of `event_type`.
    pub fn frames(&self, event_type: &str) -> Vec<&Frame> {
        self.outcome()
            .frames
            .iter()
            .filter(|f| f.event_type == event_type)
            .collect()
    }

    /// The pids the test adapters announced (`pid N listening on …`) in the trace and in what the run said.
    pub fn adapter_pids(&self) -> Vec<i32> {
        let mut texts: Vec<String> = self.said.clone();
        if let Ok(outcome) = &self.result {
            texts.extend(
                outcome
                    .frames
                    .iter()
                    .filter(|f| f.event_type == "UUT_LOG")
                    .map(|f| f.payload.clone()),
            );
        }
        texts
            .iter()
            .filter_map(|t| t.split("pid ").nth(1)?.split(' ').next()?.parse().ok())
            .collect()
    }

    /// The socket folders the run named (`socket in /tmp/arena-…`).
    pub fn socket_dirs(&self) -> Vec<PathBuf> {
        self.said
            .iter()
            .filter_map(|line| {
                let rest = line.split("socket in ").nth(1)?;
                Some(PathBuf::from(rest.split(';').next()?))
            })
            .collect()
    }

    /// Nothing the run started is still running, and its socket folders are gone.
    pub fn left_nothing(&self) {
        for dir in self.socket_dirs() {
            assert!(!dir.exists(), "{} was left behind", dir.display());
        }
        for pid in self.adapter_pids() {
            assert!(
                !crate::common::running(pid),
                "adapter process {pid} was left running"
            );
        }
    }
}

/// A live run of `plan` for `max` that may fail to start, with an optional runtime set-up (an adapter log).
pub fn try_run_with(
    plan: &Plan,
    env: &EnvironmentFile,
    max: VirtualTime,
    runtime: LiveRuntime,
) -> Ran {
    let settings = LiveSettings {
        seed: 42,
        max_duration: max,
    };
    let mut said = Vec::new();
    let started = Instant::now();
    let result = run_live(
        &runtime,
        plan,
        env,
        settings,
        None,
        &ReservedPorts::default(),
        &mut |line| said.push(line.to_owned()),
    );
    let took = started.elapsed();
    drop(runtime);
    Ran { result, said, took }
}

/// [`try_run_with`] on a plain runtime.
pub fn try_run(plan: &Plan, env: &EnvironmentFile, max: VirtualTime) -> Ran {
    try_run_with(plan, env, max, LiveRuntime::new().unwrap())
}

/// Whether some frame of `ran` has `event_type` and a payload containing `text`.
pub fn has_frame(ran: &Ran, event_type: &str, text: &str) -> bool {
    ran.frames(event_type)
        .iter()
        .any(|f| f.payload.contains(text))
}
