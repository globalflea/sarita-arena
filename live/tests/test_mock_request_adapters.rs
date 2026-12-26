// Copyright (c) 2026 the Sarita project authors

//! A mock's own request to a real node behind an adapter link: an ordinary `Deliver` with an
//! id, answered by a `Response` that comes back to the mock as its `response` input (the echo adapter answers with
//! what it got: method, path, node, headers and body); and no answer from the adapter's node (`unreachable`) is a 599
//! for the mock and a `LIVE_ERROR`.

#![cfg(all(feature = "adapter", feature = "http"))]

#[path = "common/adapters.rs"]
mod adapters;
mod common;

use adapters::{program, try_run};
use common::{environment, failures, millis, plan, temp_dir, write};

const CALLER: &str = r#"
rule Task { when request.method == "POST" && request.path == "/task"
    then Respond(200); Request("Line", "PUT", "/jobs/3?x=1", { "n": 7 }, { "x-one": "1" }, 100, "job"); Complete(); }
rule Answered { when response.tag == "job"
    then Record("ANSWERED", { "status": response.status, "body": response.body }); Complete(); }"#;

const SCENARIO: &str = r#"scenario "Through an adapter" {
    topology { node Tester: "client"; node Line: "uut"; mock Caller: "caller.grl"; }
    rule Go agenda "Init" { at 0ms then emit Tester -> Caller: "POST" path "/task" payload { "id": 7 } as task; }
}"#;

#[test]
fn a_mock_request_through_an_adapter_is_a_deliver_and_its_response_reaches_the_mock() {
    let dir = temp_dir("mock-request-adapter");
    write(&dir, "caller.grl", CALLER);
    let plan = plan(&dir, SCENARIO);
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{
    adapter Echo {{ start: "{}"; }}
    uut Line {{ protocol: "Echo"; config {{ status: 202; }} }}
    mock Caller {{ protocol: "http"; listen: "127.0.0.1:0"; }}
}}"#,
            program("echo-adapter").display()
        ),
    );
    let ran = try_run(&plan, &env, millis(1200));
    let outcome = ran.outcome();
    assert!(
        outcome.report.is_success,
        "{:?}\n{}",
        failures(outcome),
        ran.said.join("\n")
    );
    let answered = ran.frames("ANSWERED");
    assert_eq!(answered.len(), 1);
    assert_eq!(
        answered[0].payload,
        r#"{"body":{"body":{"n":7},"from":"Caller","headers":{"x-one":"1"},"method":"PUT","node":"Line","path":"/jobs/3?x=1","type":"PUT"},"status":202}"#
    );
    ran.left_nothing();
}

#[test]
fn a_mock_request_to_a_node_whose_adapter_is_gone_is_a_599_and_a_live_error() {
    let dir = temp_dir("mock-request-adapter-gone");
    // The request leaves at about 700 ms; the misbehaving adapter (`--mode die`) exits 300 ms into the run.
    write(
        &dir,
        "caller.grl",
        &CALLER.replace("100, \"job\"", "700, \"job\""),
    );
    let plan = plan(&dir, SCENARIO);
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{
    adapter Bad {{ start: "{} --mode die"; }}
    uut Line {{ protocol: "Bad"; }}
    mock Caller {{ protocol: "http"; listen: "127.0.0.1:0"; }}
}}"#,
            program("misbehaving-adapter").display()
        ),
    );
    let ran = try_run(&plan, &env, millis(1500));
    let errors = ran.frames("LIVE_ERROR");
    assert!(
        errors.iter().any(|f| f
            .payload
            .starts_with("Caller's request PUT /jobs/3?x=1 to Line got no answer: ")),
        "{:?}",
        errors.iter().map(|f| f.payload.clone()).collect::<Vec<_>>()
    );
    let answered = ran.frames("ANSWERED");
    assert_eq!(answered.len(), 1);
    assert!(answered[0].payload.contains(r#""status":599"#));
    ran.left_nothing();
}
