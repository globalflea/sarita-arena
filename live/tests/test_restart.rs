// Copyright (c) 2026 the Sarita project authors

//! A scenario stops and restarts a process Arena started, against a real service
//! (`tests/scenarios/live/restart/service.mjs`): the acceptance case (killed while a mock holds one of its requests
//! open, restarted after 2 s, an `expect delivery` armed before the kill met after the restart, requests meanwhile
//! answered 599 without a failure, a new pid and the start-up line twice); a graceful stop runs the service's
//! shutdown handler; a crash leaves no child of the service behind; two services stopped and restarted at once.

#![cfg(feature = "http")]

mod common;

use common::node_available;
use common::restart::{Bench, frames, free_port, payloads, position};

const ACCEPTANCE: &str = r#"scenario "Restart" {
    topology { node Tester: "client"; node Service: "service"; mock Panel: "panel.grl"; }
    rule Hello { at 500ms then expect delivery Service -> Panel: POST "/hello" within 6s else fail "the restarted service says hello"; }
    rule Kill { at 1s then chaos crash Service restart after 2s;
        expect delivery Service -> *: "UUT_STOPPED" within 1s;
        expect delivery Service -> *: "UUT_READY" within 6s; }
    rule Down { at 1500ms then emit Tester -> Service: "GET" path "/state" as down;
        expect response down within 500ms { status == 599; body.error == "node stopped by the scenario"; }; }
    rule Up { at 5500ms then emit Tester -> Service: "GET" path "/state" as up;
        expect response up within 1s { status == 200; }; }
}"#;

#[test]
fn a_crashed_service_restarts_and_an_expectation_armed_before_the_kill_is_met_after_it() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let bench = Bench::new("restart", None);
    let env = bench.environment(&bench.uut("Service", bench.port, "", ""));
    let outcome = bench.run(ACCEPTANCE, &env, 7000);
    assert!(
        outcome.report.is_success,
        "{:?}",
        common::failures(&outcome)
    );
    let starts = bench.pids("start ");
    assert_eq!(starts.len(), 2, "{:?}", bench.lines());
    assert_ne!(starts[0], starts[1], "a new process");
    let started: Vec<String> = payloads(&outcome, "UUT_LOG")
        .into_iter()
        .filter(|l| l.starts_with("service started pid="))
        .collect();
    assert_eq!(started.len(), 2, "its own start-up line twice: {started:?}");
    let stopped = payloads(&outcome, "UUT_STOPPED");
    assert_eq!(stopped.len(), 1);
    for part in [
        r#""action":"crash""#,
        r#""sent":"SIGKILL""#,
        r#""exitSignal":"SIGKILL""#,
        &format!(r#""pid":{}"#, starts[0]),
    ] {
        assert!(stopped[0].contains(part), "{part} in {}", stopped[0]);
    }
    let ready = frames(&outcome, "UUT_READY");
    assert_eq!(ready.len(), 1);
    assert!(
        ready[0]
            .payload
            .contains(&format!(r#""pid":{}"#, starts[1])),
        "{}",
        ready[0].payload
    );
    eprintln!(
        "evidence: pids {starts:?}; UUT_STOPPED at {} {}; UUT_READY at {} {}",
        frames(&outcome, "UUT_STOPPED")[0].timestamp.clock_string(),
        stopped[0],
        ready[0].timestamp.clock_string(),
        ready[0].payload
    );
    let blocked = payloads(&outcome, "PACKET_BLOCKED");
    assert!(
        blocked.contains(&"to:Service|GET|node stopped by the scenario".to_owned()),
        "{blocked:?}"
    );
    // The restarted process asks before it is ready: the answers to its own requests reach it.
    assert!(
        !blocked.iter().any(|p| p.starts_with("to:Service|RESPONSE")),
        "{blocked:?}"
    );
    assert!(
        frames(&outcome, "LIVE_ERROR").is_empty(),
        "{:?}",
        payloads(&outcome, "LIVE_ERROR")
    );
    // The request the first process left waiting at Panel: its connection closed when the process died.
    let gave_up = payloads(&outcome, "CLIENT_GAVE_UP");
    assert!(
        gave_up
            .iter()
            .any(|p| p.contains(r#""path":"/hold""#) && p.contains(r#""stopped":true"#)),
        "{gave_up:?}"
    );
    assert!(bench.nothing_left(), "every process is gone after the run");
}

#[test]
fn a_graceful_stop_lets_the_service_run_its_shutdown_handler() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let bench = Bench::new("stop", None);
    let env = bench.environment(&bench.uut("Service", bench.port, "", ""));
    let scenario = r#"scenario "Stop" {
    topology { node Tester: "client"; node Service: "service"; mock Panel: "panel.grl"; }
    rule Stop { at 500ms then chaos stop Service; }
    rule Down { at 1500ms then emit Tester -> Service: "GET" path "/state" as down;
        expect response down within 500ms { status == 599; }; }
}"#;
    let outcome = bench.run(scenario, &env, 2000);
    assert!(
        outcome.report.is_success,
        "{:?}",
        common::failures(&outcome)
    );
    let pid = bench.pids("start ")[0];
    assert_eq!(bench.pids("stop "), [pid], "the handler wrote its line");
    let last = position(&outcome, "UUT_LOG", &format!("service stopping pid={pid}"))
        .expect("its last line");
    let stopped = position(&outcome, "UUT_STOPPED", "").expect("UUT_STOPPED");
    assert!(last < stopped, "its last line comes before UUT_STOPPED");
    let payload = &outcome.frames[stopped].payload;
    assert!(
        payload.contains(r#""action":"stop""#) && payload.contains(r#""sent":"SIGTERM""#),
        "{payload}"
    );
    assert!(
        payload.contains(r#""exitCode":0"#) && payload.contains(r#""exitSignal":null"#),
        "{payload}"
    );
    assert!(frames(&outcome, "UUT_READY").is_empty());
    assert!(bench.nothing_left());
}

#[test]
fn a_crash_kills_the_whole_process_group_and_no_child_is_left() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let bench = Bench::new("child", None);
    let env = bench.environment(&bench.uut("Service", bench.port, "", r#"CHILD: "1";"#));
    let scenario = r#"scenario "Child" {
    topology { node Service: "service"; mock Panel: "panel.grl"; }
    rule Kill { at 500ms then chaos crash Service; }
}"#;
    let outcome = bench.run(scenario, &env, 1000);
    assert!(
        outcome.report.is_success,
        "{:?}",
        common::failures(&outcome)
    );
    let children = bench.pids("child ");
    assert_eq!(children.len(), 1, "{:?}", bench.lines());
    assert_eq!(frames(&outcome, "UUT_STOPPED").len(), 1);
    assert!(
        bench.nothing_left(),
        "the child {children:?} died with its group"
    );
}

#[test]
fn two_services_stopped_and_restarted_at_once_both_come_back() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let bench = Bench::new("two", None);
    let second = free_port();
    let env = bench.environment(&format!(
        "{}\n    {}",
        bench.uut("ServiceA", bench.port, "", ""),
        bench.uut("ServiceB", second, "", "")
    ));
    let scenario = r#"scenario "Two" {
    topology { node ServiceA: "service"; node ServiceB: "service"; mock Panel: "panel.grl"; }
    rule Kill { at 500ms then chaos crash ServiceA restart after 500ms; chaos stop ServiceB restart after 500ms;
        expect delivery ServiceA -> *: "UUT_READY" within 5s; expect delivery ServiceB -> *: "UUT_READY" within 5s; }
}"#;
    let outcome = bench.run(scenario, &env, 6000);
    assert!(
        outcome.report.is_success,
        "{:?}",
        common::failures(&outcome)
    );
    let stopped: Vec<&str> = frames(&outcome, "UUT_STOPPED")
        .iter()
        .map(|f| f.source_node.as_str())
        .collect();
    assert_eq!(stopped.len(), 2, "{stopped:?}");
    assert_eq!(frames(&outcome, "UUT_READY").len(), 2);
    assert_eq!(bench.pids("start ").len(), 4, "{:?}", bench.lines());
    assert!(bench.nothing_left());
}
