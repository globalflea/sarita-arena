// Copyright (c) 2026 the Sarita project authors

//! Ported from Swift `NodeStateMachineTests` (role rules on delivery) and `BarrierControllerTests`, the latter as
//! barrier semantics of the run loop: barriers are plain run state, checked at their timeout and at the end.

mod common;

use common::runs::{failures_of, ms, of_type, plan, run, summaries};
use sarita_arena::lang::{WarningKind, analyze, parse_scenario};
use sarita_arena::report::FailureKind;

#[test]
fn role_rules_govern_a_node_in_response_to_the_messages_it_receives() {
    let script = r#"scenario "DeviceStateMachineTest" {
        topology {
            role DeviceRole {
                speed: "2.5m/s";
                rule HandleRetrieve "Transition Device to RETRIEVING" agenda "EquipmentSM" {
                    when Event.Type == "RETRIEVE_COMMAND" then
                        share { "status": "RETRIEVING", "item": "ITM-100" } to [Coordinator];
                        arrive DeviceNode at "device_busy";
                }
                rule HandleStow "Transition Device to IDLE" agenda "EquipmentSM" {
                    when Event.Type == "STOW_COMMAND" then share { "status": "IDLE" } to [Coordinator];
                }
            }
            cast DeviceNode plays DeviceRole;
        }
        barrier "device_busy" requires [DeviceNode] timeout 5s;
        rule OrchestrateRetrieve "Dispatch command to Device" agenda "Init" {
            when Arena.Time == 0ms then emit Arena -> DeviceNode: "RETRIEVE_COMMAND" payload "Item-100";
        }
        rule Check { at 100ms then assert(Shared.DeviceNode.status == "RETRIEVING", "shared under the cast node"); }
    }"#;
    let compiled = plan(script);
    assert_eq!(compiled.roles.len(), 1);
    assert_eq!(compiled.roles[0].rules.len(), 2);
    assert!(compiled.casts.contains_key("DeviceNode"));
    let outcome = common::runs::run_plan(&compiled, ms(200));
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    assert!(outcome.report.total_events_processed >= 3);
    assert!(outcome.report.all_barriers_satisfied);
    let shares = of_type(&outcome.frames, "SHARE");
    assert_eq!(shares.len(), 1);
    assert_eq!(shares[0].source_node, "DeviceNode");
}

#[test]
fn a_barrier_is_satisfied_when_every_participant_arrives_in_time() {
    let (report, frames) = run(
        r#"scenario "S" {
            topology { node A: "a"; node B: "b"; }
            barrier "both" requires [A, B] timeout 500ms;
            rule R { at 100ms then arrive A at "both"; arrive A at "both"; }
            rule S { at 400ms then arrive B at "both"; }
        }"#,
        ms(1000),
    );
    assert!(report.is_success, "{:?}", summaries(&report));
    assert_eq!(of_type(&frames, "BARRIER_ARRIVAL").len(), 3);
}

#[test]
fn a_barrier_not_complete_at_its_timeout_fails_naming_the_participants_still_missing() {
    let (report, frames) = run(
        r#"scenario "S" {
            topology { node A: "a"; node Z: "z"; node M: "m"; }
            barrier "b" requires [Z, A, M] timeout 300ms;
            rule R { at 100ms then arrive A at "b"; }
            rule Late { at 400ms then arrive Z at "b"; arrive M at "b"; }
        }"#,
        ms(1000),
    );
    let failure = failures_of(&report, FailureKind::Barrier)[0];
    assert_eq!(
        failure.message,
        "barrier 'b' timed out after 00:00:00.300, still waiting for M, Z"
    );
    assert_eq!(
        failure.expected.as_deref(),
        Some("all of [Z, A, M] arrive by 00:00:00.300")
    );
    assert_eq!(failure.actual.as_deref(), Some("missing M, Z"));
    assert_eq!(failure.time, ms(300));
    assert_eq!(of_type(&frames, "BARRIER_TIMEOUT").len(), 1);
    assert_eq!(
        report.barrier_failures.len(),
        1,
        "a late arrival does not undo the timeout"
    );
}

#[test]
fn a_barrier_whose_timeout_lies_after_the_run_is_judged_at_the_end() {
    let (report, _) = run(
        r#"scenario "S" { topology { node A: "a"; } barrier "b" requires [A] timeout 10s; }"#,
        ms(1000),
    );
    let failure = failures_of(&report, FailureKind::Barrier)[0];
    assert_eq!(
        failure.message,
        "barrier 'b' not satisfied when the run ended at 00:00:01.000, still waiting for A"
    );
    assert_eq!(failure.time, ms(1000));
    assert!(failure.frames.is_empty());
}

#[test]
fn an_unauthorized_participant_and_an_unknown_barrier_are_located_runtime_failures() {
    // The analyzer rejects the unknown barrier; a plan compiled without it still reports it instead of crashing.
    let (report, frames) = run(
        "scenario \"S\" {\n  topology { node A: \"a\"; node B: \"b\"; }\n  barrier \"b\" requires [A] timeout 1s;\n  rule R { at 0ms then\n    arrive B at \"b\";\n    arrive A at \"nope\";\n    arrive A at \"b\";\n  }\n}",
        ms(2000),
    );
    let failures = failures_of(&report, FailureKind::Runtime);
    assert_eq!(failures.len(), 2);
    assert_eq!(
        failures[0].message,
        r#"B could not arrive at barrier 'b': unauthorizedParticipant(participant: "B", barrier: "b")"#
    );
    assert_eq!(
        failures[1].message,
        r#"A could not arrive at barrier 'nope': barrierNotFound("nope")"#
    );
    assert_eq!(failures[0].location.as_ref().map(|l| l.line), Some(5));
    assert_eq!(failures[1].location.as_ref().map(|l| l.line), Some(6));
    assert_eq!(report.runtime_errors.len(), 2);
    assert_eq!(of_type(&frames, "BARRIER_ERROR").len(), 2);
    assert!(report.all_barriers_satisfied);
}

#[test]
fn a_barrier_guard_is_not_evaluated_and_the_analyzer_says_so() {
    let source = r#"scenario "S" {
        topology { node A: "a"; }
        barrier "b" requires [A] timeout 1s { validate: false; };
        rule R { at 0ms then arrive A at "b"; }
    }"#;
    let warnings = analyze(&parse_scenario(source, "test.arena").expect("parse")).expect("analyze");
    assert_eq!(warnings.len(), 1);
    assert_eq!(
        warnings[0].kind,
        WarningKind::BarrierGuardIgnored {
            barrier: "b".into()
        }
    );
    assert!(
        warnings[0].to_string().starts_with("test.arena:3:"),
        "{}",
        warnings[0]
    );
    let (report, _) = run(source, ms(2000));
    assert!(report.is_success, "{:?}", summaries(&report));
}
