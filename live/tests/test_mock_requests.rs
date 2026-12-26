// Copyright (c) 2026 the Sarita project authors

//! A mock's own requests in live runs: a request-style message from a mock to a real node is
//! sent as written (method, path, headers and body unwrapped) and its answer comes back to the mock as a
//! `response` input; `chaos duplicate from <mock>` sends it twice; no answer at all is a 599 for the mock and a
//! `LIVE_ERROR`. The real service is the probe service (`tests/scenarios/live/probe.mjs`) with its access log.

#![cfg(feature = "http")]

mod common;

use sarita_arena::run::RunOutcome;
use sarita_arena::trace::Frame;
use sarita_arena_live::ReservedPorts;

use common::{
    environment, failures, millis, node_available, plan, run, temp_dir, workspace, write,
};

/// Answers `POST /task` with 200 and, 200 ms later, asks `Svc` `POST /api/report` with two headers and a JSON body
/// (tag `report`); records every answer it gets.
const CALLER: &str = r#"
rule Task { when request.method == "POST" && request.path == "/task"
    then Respond(200, { "accepted": true });
         Request("Svc", "POST", "/api/report", { "done": request.body.id, "items": [1, 2] }, { "x-one": "1", "x-two": "two" }, 200, "report");
         Complete(); }
rule Answered { when response.tag == "report"
    then Record("ANSWERED", { "status": response.status, "body": response.body }); Complete(); }"#;

fn scenario(fault: &str) -> String {
    format!(
        r#"scenario "Mock request" {{
    topology {{ node Tester: "client"; node Svc: "uut"; mock Caller: "caller.grl"; }}
    rule Go agenda "Init" {{ at 0ms then
        {fault}
        emit Tester -> Caller: "POST" path "/task" payload {{ "id": 7 }} as task;
        expect response task within 1s {{ status == 200; }};
    }}
}}"#
    )
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// A run against the probe service with its access log, `fault` at 0 ms.
fn probe_run(label: &str, fault: &str) -> RunOutcome {
    probe_run_with(
        label,
        fault,
        r#"mock Caller { protocol: "http"; listen: "127.0.0.1:0"; }"#,
    )
}

/// The same, with the mock bound by `caller`.
fn probe_run_with(label: &str, fault: &str, caller: &str) -> RunOutcome {
    let dir = temp_dir(label);
    write(&dir, "caller.grl", CALLER);
    let plan = plan(&dir, &scenario(fault));
    let port = free_port();
    let probes = workspace().join("tests/scenarios/live");
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{
    uut Svc {{ protocol: "http"; url: "http://127.0.0.1:{port}"; start: "node probe.mjs"; cwd: "{}";
        env {{ PORT: "{port}"; ACCESS_LOG: "1"; }} ready: "GET /health"; logs: capture; }}
    {caller}
}}"#,
            probes.display()
        ),
    );
    run(&plan, &env, millis(1500), &ReservedPorts::default())
}

fn of_type<'f>(frames: &'f [Frame], kind: &str) -> Vec<&'f Frame> {
    frames.iter().filter(|f| f.event_type == kind).collect()
}

fn access_lines(outcome: &RunOutcome) -> Vec<String> {
    of_type(&outcome.frames, "UUT_LOG")
        .iter()
        .filter(|f| f.payload.starts_with("access POST /api/report"))
        .map(|f| f.payload.clone())
        .collect()
}

#[test]
fn a_mock_request_reaches_the_service_unwrapped_and_the_answer_fires_the_mocks_rule() {
    if !node_available() {
        eprintln!("skipped: needs node");
        return;
    }
    let outcome = probe_run("mock-request", "");
    assert!(outcome.report.is_success, "{:?}", failures(&outcome));
    let lines = access_lines(&outcome);
    assert_eq!(lines.len(), 1, "{lines:?}");
    let line = &lines[0];
    assert!(line.ends_with(r#" {"done":7,"items":[1,2]}"#), "{line}");
    for header in [
        r#""x-one":"1""#,
        r#""x-two":"two""#,
        r#""content-type":"application/json""#,
        r#""traceparent":"00-"#,
    ] {
        assert!(line.contains(header), "{header} in {line}");
    }
    // Not the event envelope of a `Send`, and the tag never leaves the run.
    assert!(
        !line.contains("\"type\"") && !line.contains("report\""),
        "{line}"
    );
    let answered = of_type(&outcome.frames, "ANSWERED");
    assert_eq!(answered.len(), 1);
    assert_eq!(
        answered[0].payload,
        r#"{"body":{"received":true},"status":202}"#
    );
    // Sent about 200 ms after the task (the request's own frame), answered later.
    let sent = of_type(&outcome.frames, "POST")
        .into_iter()
        .find(|f| f.source_node == "Caller")
        .unwrap();
    assert!(sent.timestamp >= millis(200), "{:?}", sent.timestamp);
}

#[test]
fn duplicate_from_the_mock_sends_its_request_twice_and_both_answers_reach_it() {
    if !node_available() {
        eprintln!("skipped: needs node");
        return;
    }
    let outcome = probe_run(
        "mock-request-dup",
        "chaos duplicate from Caller rate 1.0 for 1s;",
    );
    assert!(outcome.report.is_success, "{:?}", failures(&outcome));
    assert_eq!(access_lines(&outcome).len(), 2);
    assert_eq!(of_type(&outcome.frames, "ANSWERED").len(), 2);
    let answers: Vec<&Frame> = of_type(&outcome.frames, "DELIVERED")
        .into_iter()
        .filter(|f| f.source_node == "Caller" && f.payload.contains("/api/report"))
        .collect();
    assert_eq!(answers.len(), 2, "both exchanges are in the trace");
    assert!(
        of_type(&outcome.frames, "FAULT_APPLIED")
            .iter()
            .any(|f| f.payload == "duplicate|Caller->Svc|POST|delivered twice")
    );
}

#[test]
fn a_request_without_an_answer_is_a_599_for_the_mock_and_a_live_error() {
    let dir = temp_dir("mock-request-599");
    write(
        &dir,
        "caller.grl",
        &CALLER.replace("response.tag == \"report\"", "response.status == 599"),
    );
    let plan = plan(&dir, &scenario(""));
    let env = environment(
        &dir,
        r#"environment "t" { uut Svc { protocol: "http"; url: "http://127.0.0.1:9"; } mock Caller { protocol: "http"; listen: "127.0.0.1:0"; } }"#,
    );
    let outcome = run(&plan, &env, millis(1500), &ReservedPorts::default());
    assert!(!outcome.report.is_success);
    let errors = of_type(&outcome.frames, "LIVE_ERROR");
    assert_eq!(errors.len(), 1, "{:?}", failures(&outcome));
    assert!(
        errors[0]
            .payload
            .starts_with("Caller's request POST /api/report to Svc got no answer: "),
        "{}",
        errors[0].payload
    );
    assert_eq!(errors[0].source_node, "Svc");
    let answered = of_type(&outcome.frames, "ANSWERED");
    assert_eq!(answered.len(), 1);
    assert!(answered[0].payload.contains(r#""status":599"#));
    assert!(answered[0].payload.contains(r#"{"error":"#));
}

#[cfg(feature = "mqtt")]
#[test]
fn a_mock_served_over_mqtt_makes_its_request_over_http_to_the_services_url() {
    if !node_available() || !common::broker_available() {
        eprintln!("skipped: needs node and an MQTT broker on 127.0.0.1:1883");
        return;
    }
    // MQTT has no request form for what a mock sends (its `Send` is an event on its events topic): a mock's
    // `Request` goes to the real node's URL, whatever the mock itself is served by.
    let prefix = format!("arena-mock-request-{}", std::process::id());
    let caller = format!(
        r#"mock Caller {{ protocol: "mqtt"; url: "mqtt://127.0.0.1:1883"; commands: "{prefix}/{{name}}/cmd/#"; events: "{prefix}/{{name}}/evt"; }}"#
    );
    let outcome = probe_run_with("mock-request-mqtt", "", &caller);
    assert!(outcome.report.is_success, "{:?}", failures(&outcome));
    assert_eq!(access_lines(&outcome).len(), 1);
    assert_eq!(
        of_type(&outcome.frames, "ANSWERED")[0].payload,
        r#"{"body":{"received":true},"status":202}"#
    );
}
