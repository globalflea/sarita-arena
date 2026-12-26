// Copyright (c) 2026 the Sarita project authors

//! A uut behind an adapter that Arena starts, stopped and restarted by the scenario: after
//! the restart Arena asks the adapter again (`AwaitNode`) and records `UUT_READY` when it confirms; an adapter that
//! refuses the second time makes it a `LIVE_ERROR`, and the node stays down.

#![cfg(feature = "adapter")]

#[path = "common/adapters.rs"]
mod adapters;
mod common;

use adapters::{Ran, program, try_run};
use common::{environment, failures, millis, plan, temp_dir};

fn run(line: &str) -> Ran {
    let dir = temp_dir("adapter-restart");
    let plan = plan(
        &dir,
        r#"scenario "Restart" { topology { node Line: "uut"; }
    rule Kill { at 100ms then chaos crash Line restart after 100ms; } }"#,
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{ adapter Echo {{ start: "{}"; }}
    uut Line {{ protocol: "Echo"; start: "sleep 30"; {line} }} }}"#,
            program("echo-adapter").display()
        ),
    );
    try_run(&plan, &env, millis(800))
}

#[test]
fn a_restarted_node_behind_an_adapter_is_confirmed_by_the_adapter_again() {
    let ran = run("");
    let outcome = ran.outcome();
    assert!(outcome.report.is_success, "{:?}", failures(outcome));
    let kinds: Vec<&str> = outcome
        .frames
        .iter()
        .filter(|f| f.event_type.starts_with("UUT_") && f.event_type != "UUT_LOG")
        .map(|f| f.event_type.as_str())
        .collect();
    assert_eq!(kinds, ["UUT_STOPPED", "UUT_READY"]);
    ran.left_nothing();
}

#[test]
fn an_adapter_that_does_not_confirm_the_restarted_node_is_a_live_error_and_it_stays_down() {
    let ran = run("config { awaitFailsAgain: true; }");
    let outcome = ran.outcome();
    let errors = failures(outcome);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains(
            "Line did not become ready: AwaitNode through adapter Echo: the device does not answer again"
        ),
        "{errors:?}"
    );
    assert!(!outcome.frames.iter().any(|f| f.event_type == "UUT_READY"));
    ran.left_nothing();
}
