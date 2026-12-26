// Copyright (c) 2026 the Sarita project authors

//! A process Arena started that ends by itself during a run: always `UUT_EXITED`
//! (exit code or signal, how long it ran), not a failure by default (`exit: note`), a failure with `exit: fail`, and
//! checkable by an invariant; traffic to it afterwards fails as to any unreachable node (no "stopped by the
//! scenario" rule), until `chaos start` brings it back.

#![cfg(feature = "http")]

mod common;

use common::node_available;
use common::restart::{Bench, frames, payloads};

const SCENARIO: &str = r#"scenario "Exits" {
    topology { node Tester: "client"; node Service: "service"; mock Panel: "panel.grl"; }
    rule Ask { at 1500ms then emit Tester -> Service: "GET" path "/state" as gone;
        expect response gone within 1s { status == 599; }; }
}"#;

#[test]
fn a_process_that_ends_by_itself_is_recorded_and_by_default_is_not_a_failure() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let bench = Bench::new("exits", None);
    let env = bench.environment(&bench.uut("Service", bench.port, "", r#"EXIT_AFTER: "700";"#));
    let outcome = bench.run(SCENARIO, &env, 2000);
    assert!(
        outcome.report.is_success,
        "{:?}",
        common::failures(&outcome)
    );
    let exited = frames(&outcome, "UUT_EXITED");
    assert_eq!(exited.len(), 1);
    let pid = bench.pids("start ")[0];
    let payload = &exited[0].payload;
    assert!(
        payload.contains(&format!(r#""pid":{pid}"#)) && payload.contains(r#""exitCode":3"#),
        "{payload}"
    );
    assert!(
        payload.contains(r#""exitSignal":null"#) && payload.contains(r#""ranMs":"#),
        "{payload}"
    );
    // Its delivery to Arena, for checks with `expect delivery Service -> *`.
    assert!(
        frames(&outcome, "DELIVERED")
            .iter()
            .any(|f| f.source_node == "Arena" && f.payload.contains("UUT_EXITED")),
        "{:?}",
        outcome
            .frames
            .iter()
            .map(|f| format!(
                "{} {} {} {}",
                f.timestamp.clock_string(),
                f.source_node,
                f.event_type,
                f.payload
            ))
            .collect::<Vec<_>>()
    );
    // Down by itself: the request went out and failed as for any unreachable node.
    assert!(
        payloads(&outcome, "PACKET_BLOCKED").is_empty(),
        "{:?}",
        payloads(&outcome, "PACKET_BLOCKED")
    );
    let answer = payloads(&outcome, "DELIVERED")
        .into_iter()
        .find(|p| p.contains("RESPONSE") && p.contains("/state"))
        .expect("an answer");
    assert!(
        answer.contains(r#""status":599"#) && !answer.contains("stopped by the scenario"),
        "{answer}"
    );
    assert!(bench.nothing_left());
}

#[test]
fn with_exit_fail_a_process_that_ends_by_itself_fails_the_run_and_an_invariant_can_check_it() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let bench = Bench::new("exitfail", None);
    let env = bench.environment(&bench.uut(
        "Service",
        bench.port,
        "exit: fail;",
        r#"EXIT_AFTER: "700";"#,
    ));
    let outcome = bench.run(SCENARIO, &env, 2000);
    let failures = common::failures(&outcome);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].contains("Service exited by itself (exit status 3) after 00:00:00."),
        "{failures:?}"
    );
    let invariant = SCENARIO.replace(
        "\n}",
        "\n    invariants { always not (Event.Type == \"UUT_EXITED\"); }\n}",
    );
    let bench = Bench::new("exitcheck", None);
    let env = bench.environment(&bench.uut("Service", bench.port, "", r#"EXIT_AFTER: "700";"#));
    let outcome = bench.run(&invariant, &env, 2000);
    let failures = common::failures(&outcome);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].contains("UUT_EXITED"), "{failures:?}");
}

#[test]
fn chaos_start_brings_back_a_process_that_ended_by_itself() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let bench = Bench::new("startagain", None);
    let env = bench.environment(&bench.uut("Service", bench.port, "", r#"EXIT_AFTER: "500";"#));
    let scenario = r#"scenario "Start" {
    topology { node Tester: "client"; node Service: "service"; mock Panel: "panel.grl"; }
    rule Start { at 1s then chaos start Service; expect delivery Service -> *: "UUT_READY" within 3s; }
    rule Ask { at 3500ms then emit Tester -> Service: "GET" path "/state" as back;
        expect response back within 1s { status == 200; }; }
}"#;
    let outcome = bench.run(scenario, &env, 4000);
    assert!(
        outcome.report.is_success,
        "{:?}",
        common::failures(&outcome)
    );
    assert_eq!(frames(&outcome, "UUT_EXITED").len(), 1);
    assert_eq!(bench.pids("start ").len(), 2);
    assert!(bench.nothing_left());
}
