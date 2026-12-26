// Copyright (c) 2026 the Sarita project authors

//! Mocks over real HTTP, `chaos disconnect`, conformance mode and proxies (Swift `LiveTests.mockOverHTTP`,
//! `LiveFaultTests.disconnectHTTP`, `ConformanceTests`, `ProxyTests`). Every listener binds port 0.

#![cfg(feature = "http")]

mod common;

use std::thread;
use std::time::{Duration, Instant};

use sarita_arena::report::FailureKind;
use sarita_arena_live::ReservedPorts;

use common::{environment, failures, http, millis, plan, port, run, temp_dir, write};

const STORE: &str = r#"rule Store { when request.method == "POST" && MatchPath(request.path, "/devices/{id}/store") then
    Respond(202, { "device": self.id, "bay": request.body.bay, "q": request.query.x }); Complete(); }"#;

#[test]
fn a_mock_answers_real_http_routed_by_instance_prefix_and_matched_by_expectations() {
    let dir = temp_dir("http-mock");
    let rules = write(&dir, "d.grl", STORE);
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "S" {{
    topology {{ node Service: "uut"; mock Dev[1..2]: "{}"; }}
    rule R agenda "Init" {{ at 0ms then
        expect delivery Service -> Dev2: POST "/devices/{{id}}/store" where body.bay == 7 times 1 within 900ms;
    }}
}}"#,
            rules.display()
        ),
    );
    let env = environment(
        &dir,
        r#"environment "t" { uut Service { protocol: "http"; url: "http://127.0.0.1:1"; } mock Dev[*] { protocol: "http"; listen: "127.0.0.1:0"; } }"#,
    );
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let port = port(&reserved, "mock Dev[*]");
    let live = thread::spawn(move || run(&plan, &env, millis(1000), &reserved));
    thread::sleep(Duration::from_millis(300));
    let (status, body) = http(
        "POST",
        port,
        "/Dev2/devices/2/store?x=1",
        Some(r#"{"bay": 7}"#),
        &[],
    )
    .unwrap();
    assert_eq!(status, 202);
    assert_eq!(body, r#"{"bay":7,"device":"Dev2","q":"1"}"#);
    let (missing, _) = http("GET", port, "/Nope/x", None, &[]).unwrap();
    assert_eq!(missing, 404);
    let outcome = live.join().unwrap();
    assert!(outcome.report.is_success, "{:?}", failures(&outcome));
}

#[test]
fn a_disconnected_http_mock_answers_503_at_once_and_normally_after_the_fault() {
    let dir = temp_dir("http-disconnect");
    let rules = write(
        &dir,
        "d.grl",
        r#"rule Store { when request.method == "POST" then Respond(202, { "device": self.id }); Complete(); }"#,
    );
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "S" {{ topology {{ node Service: "uut"; mock Dev[1..2]: "{}"; }}
    rule R agenda "Init" {{ at 0ms then chaos disconnect Dev2 for 400ms; }} }}"#,
            rules.display()
        ),
    );
    let env = environment(
        &dir,
        r#"environment "t" { uut Service { protocol: "http"; url: "http://127.0.0.1:1"; } mock Dev[*] { protocol: "http"; listen: "127.0.0.1:0"; } }"#,
    );
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let port = port(&reserved, "mock Dev[*]");
    let start = Instant::now();
    let live = thread::spawn(move || run(&plan, &env, millis(1500), &reserved));
    let post =
        |device: u8| http("POST", port, &format!("/Dev{device}/store"), None, &[]).map(|(s, _)| s);
    let mut first = None;
    while first != Some(202) && start.elapsed() < Duration::from_secs(1) {
        first = post(1);
        if first != Some(202) {
            thread::sleep(Duration::from_millis(20));
        }
    }
    let during = post(2);
    thread::sleep(Duration::from_millis(1000).saturating_sub(start.elapsed()));
    let after = post(2);
    let outcome = live.join().unwrap();
    assert_eq!((first, during, after), (Some(202), Some(503), Some(202)));
    assert!(outcome.report.is_success, "{:?}", failures(&outcome));
}

#[test]
fn conformance_mode_checks_a_real_nodes_answers_against_its_contract() {
    let dir = temp_dir("http-conformance");
    let rules = write(
        &dir,
        "gw.grl",
        r#"rule Store { when request.method == "POST" then Respond(202, { "job": 7 }); Complete(); }"#,
    );
    let contract = write(
        &dir,
        "gw.yaml",
        r#"openapi: 3.1.0
info: { title: Gateway, version: "1" }
paths:
  /devices/{id}/store:
    post:
      responses:
        "202":
          description: accepted
          content: { application/json: { schema: { type: object, properties: { job: { type: string } } } } }
"#,
    );
    // The "real" gateway: a mock served by a second live run.
    let gateway_dir = temp_dir("http-conformance-gw");
    let gateway_plan = plan(
        &gateway_dir,
        &format!(
            r#"scenario "G" {{ topology {{ node Up: "x"; mock Gw: "{}"; }} }}"#,
            rules.display()
        ),
    );
    let gateway_env = environment(
        &gateway_dir,
        r#"environment "g" { uut Up { protocol: "http"; url: "http://127.0.0.1:1"; } mock Gw { protocol: "http"; listen: "127.0.0.1:0"; } }"#,
    );
    let reserved = ReservedPorts::reserve(&gateway_env).unwrap();
    let gateway_port = port(&reserved, "mock Gw");
    let gateway = thread::spawn(move || run(&gateway_plan, &gateway_env, millis(2000), &reserved));
    thread::sleep(Duration::from_millis(300));
    let plan = plan(
        &dir,
        r#"scenario "C" {
    topology { node Tester: "client"; node Gw: "uut"; }
    rule Go agenda "Init" { at 0ms then
        emit Tester -> Gw: "POST" path "/devices/1/store" payload { "id": "J1" } as r;
        expect response r within 1s { status == 202; };
    }
}"#,
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "c" {{ uut Gw {{ protocol: "http"; url: "http://127.0.0.1:{gateway_port}"; contract: "{}"; }} }}"#,
            contract.display()
        ),
    );
    let outcome = run(&plan, &env, millis(1000), &ReservedPorts::default());
    gateway.join().unwrap();
    let contract_failures: Vec<&str> = outcome
        .report
        .failures
        .iter()
        .filter(|f| f.kind == FailureKind::Contract)
        .map(|f| f.message.as_str())
        .collect();
    assert_eq!(
        contract_failures,
        ["Gw: POST /devices/1/store response 202: /job must be string"]
    );
    assert!(
        !outcome
            .report
            .failures
            .iter()
            .any(|f| f.kind == FailureKind::Expectation)
    );
}

#[test]
fn a_proxy_forwards_requests_to_the_real_gateway_and_records_both_directions() {
    let dir = temp_dir("http-proxy");
    let rules = write(
        &dir,
        "gw.grl",
        r#"rule Store { when request.method == "POST" && MatchPath(request.path, "/devices/{id}/store") then
    Respond(202, { "job": request.body.id, "bay": request.body.bay }); Complete(); }
rule Status { when request.method == "GET" then Respond(200, { "state": "Idle" }); Complete(); }"#,
    );
    let gateway_dir = temp_dir("http-proxy-gw");
    let gateway_plan = plan(
        &gateway_dir,
        &format!(
            r#"scenario "G" {{ topology {{ node Up: "x"; mock Gw: "{}"; }} }}"#,
            rules.display()
        ),
    );
    let gateway_env = environment(
        &gateway_dir,
        r#"environment "g" { uut Up { protocol: "http"; url: "http://127.0.0.1:1"; } mock Gw { protocol: "http"; listen: "127.0.0.1:0"; } }"#,
    );
    let gateway_reserved = ReservedPorts::reserve(&gateway_env).unwrap();
    let gateway_port = port(&gateway_reserved, "mock Gw");
    let gateway =
        thread::spawn(move || run(&gateway_plan, &gateway_env, millis(3000), &gateway_reserved));
    let plan = plan(
        &dir,
        r#"scenario "P" {
    topology { node Service: "uut"; node Gateway: "gateway"; }
    rule R agenda "Init" { at 0ms then
        expect delivery Service -> Gateway: POST "/devices/{id}/store" where body.bay == 4 within 2s;
        expect delivery Gateway -> Service: "RESPONSE" atLeast 2 within 2s;
    }
}"#,
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "p" {{ uut Service {{ protocol: "http"; url: "http://127.0.0.1:1"; }}
    proxy Gateway {{ protocol: "http"; listen: "127.0.0.1:0"; upstream: "http://127.0.0.1:{gateway_port}"; }} }}"#
        ),
    );
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let proxy_port = port(&reserved, "proxy Gateway");
    let start = Instant::now();
    let live = thread::spawn(move || run(&plan, &env, millis(2000), &reserved));
    // After the run has started: a request drained at time 0 is delivered before `at 0ms` rules arm their
    // expectations (as in Swift).
    thread::sleep(Duration::from_millis(300));
    let mut stored = None;
    while stored.as_ref().map(|(s, _)| *s) != Some(202) && start.elapsed() < Duration::from_secs(1)
    {
        stored = http(
            "POST",
            proxy_port,
            "/devices/4/store",
            Some(r#"{"id": "J1", "bay": 4}"#),
            &[],
        );
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(stored, Some((202, r#"{"bay":4,"job":"J1"}"#.to_owned())));
    assert_eq!(
        http("GET", proxy_port, "/devices/4", None, &[]).map(|(s, _)| s),
        Some(200)
    );
    let outcome = live.join().unwrap();
    assert!(outcome.report.is_success, "{:?}", failures(&outcome));
    gateway.join().unwrap();
    let responses = outcome
        .frames
        .iter()
        .filter(|f| f.event_type == "DELIVERED" && f.payload.contains("\"type\":\"RESPONSE\""))
        .count();
    assert!(responses >= 2, "{responses}");
}

#[test]
fn a_request_body_over_the_limit_is_refused_and_a_request_left_waiting_is_answered_at_the_end() {
    let dir = temp_dir("http-limits");
    // A mock that answers long after the run has ended.
    let rules = write(
        &dir,
        "d.grl",
        r#"rule Late { when request.method == "GET" then Respond(200, {}, 5000); Complete(); }"#,
    );
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "S" {{ topology {{ node Service: "uut"; mock Dev: "{}"; }} }}"#,
            rules.display()
        ),
    );
    let env = environment(
        &dir,
        r#"environment "t" { uut Service { protocol: "http"; url: "http://127.0.0.1:1"; } mock Dev { protocol: "http"; listen: "127.0.0.1:0"; } }"#,
    );
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let port = port(&reserved, "mock Dev");
    let live = thread::spawn(move || run(&plan, &env, millis(800), &reserved));
    thread::sleep(Duration::from_millis(200));
    let big = "x".repeat(11 * 1024 * 1024);
    let refused = http("POST", port, "/x", Some(&big), &[]).map(|(s, _)| s);
    assert!(matches!(refused, Some(413) | None), "{refused:?}");
    let start = Instant::now();
    let waited = http("GET", port, "/x", None, &[]);
    live.join().unwrap();
    let (status, body) = waited.unwrap();
    assert_eq!(status, 503);
    assert!(body.contains("the Arena run has ended"), "{body}");
    assert!(start.elapsed() < Duration::from_secs(3));
}
