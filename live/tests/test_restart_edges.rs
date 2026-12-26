// Copyright (c) 2026 the Sarita project authors

//! The edges of stopping and restarting a process, against the restart service: a crash
//! of a node already down is a note and the latest `restart after` decides; the run ends while a node is down or
//! still becoming ready (no wait, nothing left running); a restart whose process fails at once; `chaos stop` of a
//! mock in a live run keeps the virtual meaning. (Many restarts in a row: `test_restart_loop.rs`.)

#![cfg(feature = "http")]

mod common;

use std::time::Duration;

use common::node_available;
use common::restart::{Bench, frames, payloads};

#[test]
fn a_crash_of_a_node_already_down_is_a_note_and_the_latest_restart_decides() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let bench = Bench::new("again", None);
    let env = bench.environment(&bench.uut("Service", bench.port, "", ""));
    let scenario = r#"scenario "Again" {
    topology { node Service: "service"; mock Panel: "panel.grl"; }
    rule First { at 500ms then chaos crash Service restart after 3s; }
    rule Second { at 1s then chaos crash Service restart after 300ms; }
}"#;
    let outcome = bench.run(scenario, &env, 4500);
    assert!(
        outcome.report.is_success,
        "{:?}",
        common::failures(&outcome)
    );
    assert_eq!(frames(&outcome, "UUT_STOPPED").len(), 1);
    assert!(payloads(&outcome, "LOG").contains(&"Service is already down".to_owned()));
    let ready = frames(&outcome, "UUT_READY");
    assert_eq!(ready.len(), 1, "one restart");
    let at = ready[0].timestamp.clock_string();
    assert!(
        at.as_str() < "00:00:03.000",
        "after the second action's 300 ms, not 3 s: {at}"
    );
    assert_eq!(bench.pids("start ").len(), 2);
    assert!(bench.nothing_left());
}

#[test]
fn the_run_ends_on_time_while_a_node_is_down_or_still_becoming_ready_and_nothing_is_left() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let bench = Bench::new("ends", None);
    let env =
        bench.environment(&bench.uut("Service", bench.port, "", r#"READY_DELAY_AGAIN: "20000";"#));
    let scenario = r#"scenario "Ends" {
    topology { node Service: "service"; mock Panel: "panel.grl"; }
    rule Kill { at 300ms then chaos crash Service restart after 100ms; }
}"#;
    let (outcome, took) = bench.try_run(scenario, &env, 1500);
    let outcome = outcome.unwrap();
    assert!(
        frames(&outcome, "UUT_READY").is_empty(),
        "still not ready when the run ended"
    );
    assert_eq!(bench.pids("start ").len(), 2, "{:?}", bench.lines());
    assert!(
        took < Duration::from_secs(10),
        "the end did not wait for readiness: {took:?}"
    );
    assert!(
        bench.nothing_left(),
        "the restarted process was stopped at the end"
    );
    let down = Bench::new("down", None);
    let env = down.environment(&down.uut("Service", down.port, "", ""));
    let scenario = r#"scenario "Down" {
    topology { node Service: "service"; mock Panel: "panel.grl"; }
    rule Kill { at 300ms then chaos stop Service restart after 10s; }
}"#;
    let (outcome, took) = down.try_run(scenario, &env, 1000);
    assert!(outcome.unwrap().report.is_success);
    assert!(took < Duration::from_secs(10), "{took:?}");
    assert_eq!(
        down.pids("start ").len(),
        1,
        "the pending restart was cancelled"
    );
    assert!(down.nothing_left());
}

#[test]
fn a_restart_whose_process_fails_at_once_is_a_live_error_and_the_node_stays_down() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let bench = Bench::new("fails", None);
    let uut = bench.uut("Service", bench.port, "", "").replace(
        r#"start: "node service.mjs""#,
        r#"start: "sh -c 'test -f once && exit 7; touch once; exec node service.mjs'""#,
    );
    let env = bench.environment(&uut);
    let scenario = r#"scenario "Fails" {
    topology { node Service: "service"; mock Panel: "panel.grl"; }
    rule Kill { at 300ms then chaos crash Service restart after 100ms; }
}"#;
    let outcome = bench.run(scenario, &env, 2000);
    let errors = payloads(&outcome, "LIVE_ERROR");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].starts_with("Service did not become ready: the process exited with status 7"),
        "{errors:?}"
    );
    let exited = payloads(&outcome, "UUT_EXITED");
    assert!(
        exited.len() == 1 && exited[0].contains(r#""exitCode":7"#),
        "{exited:?}"
    );
    assert!(!outcome.report.is_success);
    assert!(frames(&outcome, "UUT_READY").is_empty());
    assert!(bench.nothing_left());
}

#[test]
fn chaos_stop_of_a_mock_in_a_live_run_keeps_the_virtual_meaning() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let bench = Bench::new("mock", None);
    let env = bench.environment(&bench.uut("Service", bench.port, "", ""));
    let scenario = r#"scenario "Mock" {
    topology { node Service: "service"; mock Panel: "panel.grl"; }
    rule Stop { at 300ms then chaos stop Panel restart after 500ms; }
}"#;
    let outcome = bench.run(scenario, &env, 1200);
    let stopped = frames(&outcome, "UUT_STOPPED");
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0].source_node, "Panel");
    assert_eq!(
        stopped[0].payload,
        r#"{"action":"stop","took":"00:00:00.000","tookMs":0}"#
    );
    assert_eq!(frames(&outcome, "UUT_READY").len(), 1);
    assert!(
        payloads(&outcome, "PACKET_BLOCKED")
            .iter()
            .any(|p| p.starts_with("to:Panel|POST|node stopped by the scenario"))
    );
    assert_eq!(bench.pids("start ").len(), 1, "the service was not touched");
    assert!(bench.nothing_left());
}
