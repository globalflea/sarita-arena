// Copyright (c) 2026 the Sarita project authors

//! Ported from Swift `ScenarioCorrectnessTests`: mistakes once found in the run loop, and the
//! pending-check rules for deadlines after the end of the run.

mod common;

use common::needs::{WORKED_EXAMPLE, needs};
use common::runs::{failures_of, ms, of_type, run, run_plan, summaries};
use sarita_arena::lang::{ImportResolver, analyze};
use sarita_arena::plan::compile;
use sarita_arena::report::FailureKind;
use sarita_arena::value::decode_json;

#[test]
fn an_unreached_barrier_is_reported_as_unsatisfied() {
    let (report, _) = run(
        r#"scenario "S" { topology { node A: "a"; } barrier "b1" requires [A] timeout 1s; }"#,
        ms(2000),
    );
    assert!(!report.all_barriers_satisfied);
    assert!(!report.is_success);
}

#[test]
fn a_failing_assert_fails_the_run() {
    let (report, _) = run(
        r#"scenario "S" { rule R agenda "Init" { when Arena.Time == 0ms then assert(false, "must fail"); } }"#,
        ms(2000),
    );
    assert!(!report.is_success);
}

#[test]
fn an_unmet_eventually_invariant_fails_the_run() {
    let (report, _) = run(
        r#"scenario "S" {
            topology { node A: "a"; node B: "b"; }
            rule R agenda "Init" { when Arena.Time == 0ms then emit A -> B: "PING"; }
            invariants { eventually within 1s: (Event.Type == "NEVER_HAPPENS"); }
        }"#,
        ms(2000),
    );
    assert!(!report.is_success);
}

const PINGS: &str = r#"scenario "S" {
    topology { node A: "a"; node B: "b"; }
    rule P0 agenda "Init" { when Arena.Time == 0ms then emit A -> B: "PING"; }
    rule Q0 agenda "Init" { when Arena.Time == 100ms then emit B -> A: "PONG"; }
    rule P1 agenda "Init" { when Arena.Time == 1500ms then emit A -> B: "PING"; }
    invariants { response trigger: (Event.Type == "PING"), response: (Event.Type == "PONG"), within: 1s; }
}"#;

#[test]
fn a_response_deadline_after_the_end_of_the_run_is_pending_and_fails_once_observed() {
    let (report, _) = run(PINGS, ms(2000));
    assert!(report.is_success, "{:?}", summaries(&report));
    assert!(report.ltl_violations.is_empty());
    assert_eq!(report.pending_checks.len(), 1);
    assert!(report.pending_checks[0].starts_with("⏳ [PENDING]"));

    let (longer, _) = run(PINGS, ms(3000));
    assert!(!longer.is_success);
    assert_eq!(longer.ltl_violations.len(), 1);
    assert!(longer.pending_checks.is_empty());
}

#[test]
fn eventually_on_an_empty_trace_fails_once_its_deadline_was_observed_and_is_pending_before() {
    let silent = r#"scenario "S" { topology { node A: "a"; } invariants { eventually within 1s: (Event.Type == "X"); } }"#;
    let (failed, frames) = run(silent, ms(2000));
    assert!(frames.is_empty());
    assert!(!failed.is_success);
    assert!(
        failed
            .failures
            .iter()
            .any(|f| f.message.contains("no telemetry was recorded within"))
    );

    let (pending, _) = run(silent, ms(500));
    assert!(pending.is_success);
    assert_eq!(pending.pending_checks.len(), 1);
    assert!(pending.pending_checks[0].contains("before the"));
}

#[test]
fn an_after_block_runs_at_the_delayed_virtual_time() {
    let (_, frames) = run(
        r#"scenario "S" {
            topology { node A: "a"; node B: "b"; }
            rule R agenda "Init" { when Arena.Time == 0ms then after 1s { emit A -> B: "LATE"; } }
        }"#,
        ms(2000),
    );
    let late = of_type(&frames, "LATE");
    assert_eq!(late.len(), 1);
    assert_eq!(late[0].timestamp, ms(1000));
}

#[test]
fn the_shipped_worked_example_reaches_its_reroute_storyline() {
    if !needs(WORKED_EXAMPLE) {
        return;
    }
    let file = common::corpus_root().join("Examples/WorkedExample/Scenarios/test_jam.arena");
    let folder = file.parent().expect("folder").to_path_buf();
    let scenario = ImportResolver::new(vec![folder])
        .resolve_file(&file)
        .expect("load");
    analyze(&scenario).expect("analyze");
    assert!(
        scenario
            .topology
            .links
            .iter()
            .any(|l| l.latency.as_micros() > 0)
    );
    let plan = compile(&scenario).expect("compile");
    let outcome = run_plan(&plan, ms(20_000));
    assert!(!of_type(&outcome.frames, "ALARM_EVENT").is_empty());
    assert!(!of_type(&outcome.frames, "Service").is_empty());
    assert_eq!(outcome.report.active_scene, "RerouteRecovery");
}

#[test]
fn emitted_payloads_are_json() {
    let (_, frames) = run(
        r#"scenario "S" {
            topology { node A: "a"; node B: "b"; }
            rule R agenda "Init" { when Arena.Time == 0ms then emit A -> B: "P" payload { "a": 1, "b": 2, "c": 3 }; }
        }"#,
        ms(2000),
    );
    let payload = &of_type(&frames, "P")[0].payload;
    assert_eq!(payload, r#"{"a":1,"b":2,"c":3}"#);
    assert!(decode_json(payload.as_bytes()).is_ok());
}

#[test]
fn an_empty_barrier_is_satisfied_at_once_and_does_not_crash() {
    // The analyzer rejects it; a plan compiled without the analyzer still runs.
    let (report, _) = run(
        r#"scenario "S" { barrier "e" requires [] timeout 1s; }"#,
        ms(2000),
    );
    assert!(report.all_barriers_satisfied, "{:?}", summaries(&report));
    assert!(failures_of(&report, FailureKind::Barrier).is_empty());
}
