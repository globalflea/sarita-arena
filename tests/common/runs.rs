// Copyright (c) 2026 the Sarita project authors

//! Compiling and running scenario text in the tests.

use sarita_arena::VirtualTime;
use sarita_arena::lang::parse_scenario;
use sarita_arena::plan::{Plan, compile};
use sarita_arena::report::{Failure, FailureKind, Report};
use sarita_arena::run::{RunOptions, RunOutcome, Runner};
use sarita_arena::trace::Frame;
use sarita_sim::Xoshiro256StarStar;

/// `n` milliseconds.
pub fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_ticks(n * 1_000_000)
}

/// Parses `source` as `test.arena` and compiles it.
pub fn plan(source: &str) -> Plan {
    let scenario = parse_scenario(source, "test.arena").expect("parse");
    compile(&scenario).expect("compile")
}

/// Options with seed 42 and the given duration.
pub fn options(duration: VirtualTime) -> RunOptions {
    RunOptions {
        max_duration: duration,
        ..RunOptions::default()
    }
}

/// Runs `plan` with the plain generator seeded 42.
pub fn run_plan(plan: &Plan, duration: VirtualTime) -> RunOutcome {
    Runner::new(plan, options(duration))
        .run(&mut Xoshiro256StarStar::new(42))
        .expect("run")
}

/// Compiles and runs `source` for `duration`.
pub fn run(source: &str, duration: VirtualTime) -> (Report, Vec<Frame>) {
    let outcome = run_plan(&plan(source), duration);
    (outcome.report, outcome.frames)
}

/// The frames of one event type.
pub fn of_type<'f>(frames: &'f [Frame], event_type: &str) -> Vec<&'f Frame> {
    frames
        .iter()
        .filter(|f| f.event_type == event_type)
        .collect()
}

/// The failures of one kind.
pub fn failures_of(report: &Report, kind: FailureKind) -> Vec<&Failure> {
    report.failures.iter().filter(|f| f.kind == kind).collect()
}

/// The compiler-style lines of every failure, for assertion messages.
pub fn summaries(report: &Report) -> Vec<String> {
    report
        .failures
        .iter()
        .map(Failure::compiler_style)
        .collect()
}
