// Copyright (c) 2026 the Sarita project authors

//! A uut that Arena starts but reaches through an adapter: the adapter's `Ready` came
//! before the process ran, so after starting it Arena asks the adapter (`AwaitNode`) to confirm it reachable, within
//! the node's `readyTimeout`, and fails as a `ready` check that never succeeds does. An adapter without `AWAIT` keeps
//! the old behaviour (said once); a node Arena does not start is not asked.

#![cfg(feature = "adapter")]

#[path = "common/adapters.rs"]
mod adapters;
mod common;

use std::time::Duration;

use adapters::{Ran, has_frame, program, try_run};
use common::{environment, failures, millis, plan, temp_dir};

fn run(flags: &str, line: &str) -> Ran {
    let dir = temp_dir("adapter-await");
    let plan = plan(
        &dir,
        r#"scenario "Await" { topology { node Tester: "client"; node Line: "uut"; node Other: "uut"; }
    rule Go agenda "Init" { at 0ms then emit Tester -> Line: "GET" path "/x" as x; expect response x within 1s { status == 200; }; } }"#,
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{ adapter Echo {{ start: "{}{flags}"; }}
    uut Line {{ protocol: "Echo"; start: "sleep 30"; {line} }}
    uut Other {{ protocol: "Echo"; config {{ awaitFails: true; }} }} }}"#,
            program("echo-adapter").display()
        ),
    );
    try_run(&plan, &env, millis(300))
}

#[test]
fn a_started_node_behind_an_adapter_is_confirmed_reachable_before_the_run() {
    let ran = run("", "");
    let outcome = ran.outcome();
    assert!(outcome.report.is_success, "{:?}", failures(outcome));
    assert!(
        ran.said
            .iter()
            .any(|l| l.contains("UUT ready:       Line via adapter Echo (reachable)")),
        "{:?}",
        ran.said
    );
    // Other is not started by Arena: never asked (its config would make the answer `Failed`).
    assert!(
        ran.said
            .iter()
            .any(|l| l.ends_with("UUT ready:       Other via adapter Echo")),
        "{:?}",
        ran.said
    );
    ran.left_nothing();
}

#[test]
fn a_node_its_adapter_reports_failed_did_not_become_ready_naming_the_reason_and_the_process() {
    let ran = run("", "config { awaitFails: true; }");
    let error = ran.error();
    assert!(
        error.starts_with(
            "Line did not become ready: AwaitNode through adapter Echo: the device does not answer; `sleep 30` in .: running as pid "
        ),
        "{error}"
    );
    assert!(ran.took < Duration::from_secs(4), "{:?}", ran.took);
    ran.left_nothing();
}

#[test]
fn a_node_its_adapter_never_confirms_did_not_become_ready_after_its_ready_limit() {
    let ran = run("", "readyTimeout: 1s; config { awaitNever: true; }");
    let error = ran.error();
    assert!(
        error.starts_with(
            "Line did not become ready: AwaitNode through adapter Echo: no answer after 1"
        ),
        "{error}"
    );
    assert!(
        error.contains("`sleep 30` in .: running as pid "),
        "{error}"
    );
    assert!(ran.took >= Duration::from_secs(1), "{:?}", ran.took);
    assert!(ran.took < Duration::from_secs(5), "{:?}", ran.took);
    ran.left_nothing();
}

#[test]
fn without_await_a_started_node_counts_as_ready_once_started_and_the_run_says_so_once() {
    let ran = run(" --without AWAIT", "config { awaitFails: true; }");
    let outcome = ran.outcome();
    assert!(outcome.report.is_success, "{:?}", failures(outcome));
    assert!(
        ran.said
            .iter()
            .any(|l| l.ends_with("UUT ready:       Line via adapter Echo")),
        "{:?}",
        ran.said
    );
    let notes = ran
        .frames("UUT_LOG")
        .iter()
        .filter(|f| f.payload.contains("did not declare AWAIT"))
        .count();
    assert_eq!(notes, 1);
    assert!(has_frame(
        &ran,
        "UUT_LOG",
        "Line counts as ready once its process has started"
    ));
    ran.left_nothing();
}
