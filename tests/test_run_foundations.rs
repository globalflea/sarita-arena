// Copyright (c) 2026 the Sarita project authors

//! Ported from Swift `RunnerFoundationsTests`: triggers, deterministic traces, delivery frames, per-frame `Shared`,
//! located failures, and stopping a run (Swift's `RunController`, here the stop check).

mod common;

use std::ops::ControlFlow;

use common::runs::{failures_of, ms, of_type, options, plan, run, run_plan, summaries};
use sarita_arena::report::FailureKind;
use sarita_arena::run::{CheckpointKind, Runner};
use sarita_arena::trace::json_lines;
use sarita_sim::Xoshiro256StarStar;

#[test]
fn when_rules_are_edge_triggered_so_a_condition_that_stays_true_fires_once() {
    let (_, frames) = run(
        r#"scenario "S" { rule R { when Arena.Time >= 100ms then log "x"; } }"#,
        ms(1000),
    );
    assert_eq!(of_type(&frames, "LOG").len(), 1);
}

#[test]
fn at_fires_exactly_at_its_time_off_the_tick_grid() {
    let (_, frames) = run(
        r#"scenario "S" { rule R { at 120ms then log "at"; } }"#,
        ms(1000),
    );
    let logs = of_type(&frames, "LOG");
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].timestamp, ms(120));
}

#[test]
fn every_fires_at_each_multiple_of_its_period() {
    let (_, frames) = run(
        r#"scenario "S" { rule R { every 300ms then log "beat"; } }"#,
        ms(1000),
    );
    let times: Vec<_> = of_type(&frames, "LOG")
        .iter()
        .map(|f| f.timestamp)
        .collect();
    assert_eq!(times, [ms(300), ms(600), ms(900)]);
}

#[test]
fn a_when_rule_fires_again_when_its_agenda_becomes_active_again() {
    let (_, frames) = run(
        r#"scenario "S" {
            rule Watch agenda "A" { when true then log "in A"; }
            rule ToA1 agenda "Init" { at 0ms then scene "A"; }
            rule ToB { at 100ms then scene "B"; }
            rule ToA2 { at 200ms then scene "A"; }
        }"#,
        ms(1000),
    );
    assert_eq!(of_type(&frames, "LOG").len(), 2);
}

#[test]
fn two_runs_of_one_plan_produce_byte_identical_traces_and_reports() {
    let compiled = plan(
        r#"scenario "S" {
            topology { node A: "a"; node B: "b"; link A <-> B [latency: 3ms, jitter: 1ms, loss: 0.2]; }
            rule Go agenda "Init" { when Arena.Time == 0ms then emit A -> B: "PING" payload { "z": 1, "a": [1, 2], "m": { "k": true } }; }
            rule Beat { every 100ms then share { "t": Arena.Time } to [Coordinator]; emit A -> B: "BEAT"; }
            invariants { always (Event.Type != "BEAT" || Shared.Coordinator.t > 0); }
        }"#,
    );
    let first = run_plan(&compiled, ms(1000));
    let second = run_plan(&compiled, ms(1000));
    let a = json_lines(&first.frames);
    assert!(!a.is_empty());
    assert_eq!(a, json_lines(&second.frames));
    assert_eq!(first.report.to_json_text(), second.report.to_json_text());
    assert_eq!(first, second);
}

#[test]
fn deliveries_are_recorded_as_delivered_frames_at_their_arrival_time() {
    let (_, frames) = run(
        r#"scenario "S" {
            topology { node A: "a"; node B: "b"; link A <-> B [latency: 7ms]; }
            rule Go agenda "Init" { when Arena.Time == 0ms then emit A -> B: "PING"; }
        }"#,
        ms(1000),
    );
    let delivered = of_type(&frames, "DELIVERED");
    assert_eq!(delivered[0].source_node, "B");
    assert_eq!(delivered[0].timestamp, ms(7));
}

#[test]
fn invariants_see_shared_as_it_was_at_each_frame_not_at_the_end() {
    let (report, _) = run(
        r#"scenario "S" {
            rule Probe { at 0ms then log "probe"; }
            rule Later { at 100ms then share { "flag": true } to [Coordinator]; }
            invariants { always not (Event.Type == "LOG" && Shared.Coordinator.flag == true); }
        }"#,
        ms(1000),
    );
    assert!(report.is_success, "{:?}", summaries(&report));
}

#[test]
fn a_failed_assert_reports_file_line_expected_and_actual() {
    let (report, _) = run(
        "scenario \"S\" {\n    rule R { at 0ms then\n        assert(1 + 1 == 3, \"math\");\n    }\n}",
        ms(1000),
    );
    let failure = &report.failures[0];
    assert_eq!(failure.kind, FailureKind::Assertion);
    let location = failure.location.as_ref().expect("location");
    assert_eq!((location.file.as_str(), location.line), ("test.arena", 3));
    assert_eq!(failure.rule.as_deref(), Some("R"));
    assert!(failure.actual.as_deref().is_some_and(|a| a.contains("= 2")));
    assert!(failure.compiler_style().starts_with("test.arena:3:"));
    assert!(!failure.frames.is_empty());
}

#[test]
fn an_unmet_barrier_points_at_its_declaration() {
    let (report, _) = run(
        "scenario \"S\" {\n    topology { node A: \"a\"; }\n    barrier \"b1\" requires [A] timeout 500ms;\n}",
        ms(1000),
    );
    let failure = failures_of(&report, FailureKind::Barrier)[0];
    assert_eq!(failure.location.as_ref().map(|l| l.line), Some(3));
    assert_eq!(failure.time, ms(500));
}

#[test]
fn a_violated_invariant_points_at_its_declaration_and_the_violating_frame() {
    let (report, _) = run(
        "scenario \"S\" {\n    rule R { at 50ms then log \"bad\"; }\n    invariants {\n        always not (Event.Type == \"LOG\");\n    }\n}",
        ms(1000),
    );
    let failure = failures_of(&report, FailureKind::Invariant)[0];
    assert_eq!(failure.location.as_ref().map(|l| l.line), Some(4));
    assert_eq!(failure.time, ms(50));
    assert_eq!(failure.frames.len(), 1);
}

#[test]
fn the_stop_check_sees_each_checkpoint_with_its_source_path() {
    let compiled = plan(r#"scenario "S" { rule R { at 0ms then log "a"; log "b"; log "c"; } }"#);
    let mut seen = Vec::new();
    let outcome = Runner::new(&compiled, options(ms(100)))
        .with_stop_check(|checkpoint| {
            seen.push((
                checkpoint.kind,
                checkpoint.path.clone(),
                checkpoint.location.as_ref().map(|l| l.line),
            ));
            ControlFlow::Continue(())
        })
        .run(&mut Xoshiro256StarStar::new(42))
        .expect("run");
    assert!(outcome.report.is_success);
    assert_eq!(of_type(&outcome.frames, "LOG").len(), 3);
    assert_eq!(
        seen[0],
        (CheckpointKind::Rule, "rule:R".to_owned(), Some(1))
    );
    assert_eq!(seen[1].1, "rule:R/then/0");
    assert_eq!(seen[2].1, "rule:R/then/1");
    assert_eq!(seen.len(), 4);
}

#[test]
fn stopping_ends_the_run_with_an_interrupted_failed_report() {
    let compiled = plan(r#"scenario "S" { rule R { at 0ms then log "a"; log "b"; } }"#);
    let outcome = Runner::new(&compiled, options(ms(1000)))
        .with_stop_check(|checkpoint| {
            if checkpoint.path == "rule:R/then/1" {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .run(&mut Xoshiro256StarStar::new(42))
        .expect("run");
    let report = &outcome.report;
    assert!(report.interrupted);
    assert!(!report.is_success);
    assert_eq!(failures_of(report, FailureKind::Interrupted).len(), 1);
    assert_eq!(of_type(&outcome.frames, "LOG").len(), 1);
    assert_eq!(report.to_json()["interrupted"], true);
}
