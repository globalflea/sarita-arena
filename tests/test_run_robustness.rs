// Copyright (c) 2026 the Sarita project authors

//! A scenario cannot hang or crash the runner: event storms end in a failure, extreme durations work, the stop
//! check stops; features of later stages are refused when compiling, never run and silently passed.

mod common;

use std::ops::ControlFlow;

use common::runs::{failures_of, ms, of_type, options, plan, run, run_plan, summaries};
use sarita_arena::VirtualTime;
use sarita_arena::lang::ast::Trigger;
use sarita_arena::lang::{Duration, parse_scenario};
use sarita_arena::plan::compile;
use sarita_arena::report::FailureKind;
use sarita_arena::run::{RunOptions, Runner};
use sarita_sim::Xoshiro256StarStar;

#[test]
fn rules_that_trigger_each_other_at_one_instant_end_in_an_event_storm_failure() {
    let source = "scenario \"S\" {\n  topology { node A: \"a\"; node B: \"b\"; link A <-> B [latency: 0ms]; }\n  rule Start { at 5ms then emit A -> B: \"PING\"; }\n  rule Ping { when Event.Type == \"PING\" then emit B -> A: \"PONG\"; }\n  rule Pong { when Event.Type == \"PONG\" then emit A -> B: \"PING\"; }\n  invariants { always (Event.Type != \"X\"); }\n}";
    let (report, frames) = run(source, ms(1000));
    let storm = failures_of(&report, FailureKind::Runtime);
    assert_eq!(storm.len(), 1, "{:?}", summaries(&report));
    assert!(
        storm[0]
            .message
            .starts_with("event storm: more than 10000 events at 00:00:00.005")
    );
    assert!(
        storm[0].location.is_some(),
        "located at the rule that fired last"
    );
    assert_eq!(storm[0].time, ms(5));
    assert_eq!(of_type(&frames, "EVENT_STORM").len(), 1);
    assert!(!report.is_success);
}

#[test]
fn a_period_of_zero_built_without_the_parser_is_an_event_storm_not_a_hang() {
    let mut scenario = parse_scenario(
        r#"scenario "S" { rule R { every 1ms then log "x"; } }"#,
        "t.arena",
    )
    .expect("parse");
    scenario.rules[0].trigger = Trigger::Every {
        period: Duration::ZERO,
        guard: None,
    };
    let outcome = run_plan(&compile(&scenario).expect("compile"), ms(1000));
    assert!(
        outcome
            .report
            .failures
            .iter()
            .any(|f| f.message.starts_with("event storm"))
    );
}

#[test]
fn a_maximum_duration_of_zero_runs_only_the_first_instant() {
    let (report, frames) = run(
        r#"scenario "S" { rule A { at 0ms then log "now"; } rule B { at 1ms then log "later"; } }"#,
        VirtualTime::ZERO,
    );
    assert!(report.is_success);
    assert_eq!(frames.len(), 1);
    assert_eq!(report.end_time, VirtualTime::ZERO);
}

#[test]
fn a_huge_maximum_duration_ends_without_waiting_tick_by_tick() {
    let compiled = plan(
        r#"scenario "S" {
            topology { node A: "a"; node B: "b"; }
            barrier "b" requires [A] timeout 1000000s;
            rule R { at 1s then emit A -> B: "X"; expect delivery A -> B: "X" within 2000000s; }
            rule E { when Event.Type == "X" then arrive A at "b"; }
        }"#,
    );
    for end in [
        VirtualTime::from_ticks(10_000_000_000_000_000),
        VirtualTime::MAX,
    ] {
        let outcome = run_plan(&compiled, end);
        assert!(
            outcome.report.is_success,
            "{:?}",
            summaries(&outcome.report)
        );
        assert_eq!(outcome.report.end_time, end);
    }
}

#[test]
fn time_conditions_are_evaluated_every_tick_also_over_a_long_run() {
    let (report, frames) = run(
        r#"scenario "S" { rule R { when Arena.Time >= 999s then log "late"; } }"#,
        ms(1_000_000),
    );
    assert!(report.is_success);
    assert_eq!(of_type(&frames, "LOG")[0].timestamp, ms(999_000));
}

#[test]
fn the_stop_check_stops_a_run_and_the_report_says_interrupted() {
    let compiled = plan(r#"scenario "S" { rule R { every 10ms then log "beat"; } }"#);
    let outcome = Runner::new(&compiled, options(ms(1000)))
        .with_stop_check(|checkpoint| {
            if checkpoint.time >= ms(50) {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .run(&mut Xoshiro256StarStar::new(42))
        .expect("run");
    assert!(outcome.report.interrupted);
    assert_eq!(outcome.report.end_time, ms(50));
    assert_eq!(of_type(&outcome.frames, "LOG").len(), 4);
    assert_eq!(
        outcome.report.failures[0].message,
        "run stopped by controller"
    );
}

#[test]
fn javascript_and_contract_mocks_whose_files_are_missing_fail_at_their_declaration() {
    let cases = [
        (
            "mock D: \"nowhere.mjs\";",
            "mock D: nowhere.mjs: cannot load",
        ),
        (
            "mock D: \"nowhere.grl\" [script: \"s.mjs\"];",
            "cannot read the rules file",
        ),
        (
            "mock D: \"nowhere.grl\" [contract: \"c.yaml\"];",
            "cannot read the rules file",
        ),
    ];
    for (declaration, wanted) in cases {
        let source = format!("scenario \"S\" {{\n  topology {{\n    {declaration}\n  }}\n}}");
        let scenario = parse_scenario(&source, "test.arena").expect("parse");
        let plan = compile(&scenario).expect("compile");
        let outcome = Runner::new(&plan, RunOptions::default())
            .run(&mut Xoshiro256StarStar::new(42))
            .expect("run");
        let failure = outcome.report.failures.first().expect("a failure");
        assert!(failure.message.contains(wanted), "{}", failure.message);
        assert_eq!(failure.location.as_ref().map(|l| l.line), Some(3));
    }
}

#[test]
fn the_seed_labels_failures_and_is_written_as_a_signed_number_as_swift_does() {
    let compiled = plan(r#"scenario "S" { rule R { at 0ms then assert(false); } }"#);
    let options = RunOptions {
        seed: u64::MAX,
        max_duration: ms(10),
        ..RunOptions::default()
    };
    let outcome = Runner::new(&compiled, options)
        .run(&mut Xoshiro256StarStar::new(u64::MAX))
        .expect("run");
    assert_eq!(outcome.report.failures[0].seed, u64::MAX);
    assert_eq!(
        outcome.report.failures[0].to_json()["seed"],
        -1,
        "Swift writes the seed as a signed number"
    );
}
