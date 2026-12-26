// Copyright (c) 2026 the Sarita project authors

//! One test per way the misbehaving adapter
//! (`adapters/test-adapters`) breaks the protocol: the exact outcome (a load error, or a `LIVE_ERROR` and a failed
//! run that still runs to its end), a bound on the time it takes, and nothing left behind.

#![cfg(feature = "adapter")]

#[path = "common/adapters.rs"]
mod adapters;
mod common;

use std::time::Duration;

use adapters::{Ran, program, try_run};
use common::{environment, millis, plan, temp_dir, write};

const DEV: &str =
    r#"rule Answer { when request.method == "POST" then Respond(201, {}); Complete(); }"#;

/// A request to `Line` at 0 ms and one at 700 ms; `Dev` is a mock on the same adapter.
fn scenario(dir: &std::path::Path) -> sarita_arena::plan::Plan {
    let rules = write(dir, "dev.grl", DEV);
    plan(
        dir,
        &format!(
            r#"scenario "Misbehaving" {{
    topology {{ node Tester: "client"; node Line: "uut"; mock Dev: "{}"; }}
    rule First agenda "Init" {{ at 0ms then emit Tester -> Line: "POST" path "/a" payload {{ "n": 1 }} as first; }}
    rule Late {{ at 700ms then emit Tester -> Line: "POST" path "/b" as late;
        expect response late within 500ms {{ status == 599; }}; }}
}}"#,
            rules.display()
        ),
    )
}

/// [`scenario`] for `max_ms` with the misbehaving adapter in `mode`; start limit 1 s for `no-socket`, else 5 s (busy).
fn misbehaving(mode: &str, max_ms: u64, extra: &str) -> Ran {
    let dir = temp_dir(&format!("adapter-{mode}"));
    let limit = if mode == "no-socket" { "1s" } else { "5s" };
    let plan = scenario(&dir);
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{
    adapter Bad {{ start: "{} --mode {mode}"; startTimeout: {limit}; readyTimeout: {limit}; {extra} }}
    mock Dev {{ protocol: "Bad"; }} uut Line {{ protocol: "Bad"; }} }}"#,
            program("misbehaving-adapter").display()
        ),
    );
    try_run(&plan, &env, millis(max_ms))
}

fn within(ran: &Ran, limit: Duration) {
    show(ran);
    let limit = limit + Duration::from_secs(10); // what an idle machine needs, plus 10 s for a busy one
    assert!(ran.took < limit, "took {:?}, more than {limit:?}", ran.took);
}

/// The outcome in one line, for the record (`--nocapture`).
fn show(ran: &Ran) {
    let outcome = match &ran.result {
        Ok(outcome) => format!(
            "run ended, success={}, LIVE_ERROR={:?}, said={:?}",
            outcome.report.is_success,
            live_error(ran),
            ran.said
                .iter()
                .filter(|l| l.contains('⚠'))
                .collect::<Vec<_>>()
        ),
        Err(error) => format!("load error: {error}"),
    };
    eprintln!("OUTCOME took={:?} {outcome}", ran.took);
}

fn live_error(ran: &Ran) -> Vec<&str> {
    ran.frames("LIVE_ERROR")
        .iter()
        .map(|f| f.payload.as_str())
        .collect()
}

#[test]
fn an_adapter_that_never_creates_its_socket_is_a_load_error_after_its_start_limit() {
    let ran = misbehaving("no-socket", 1000, "");
    assert_eq!(
        ran.error(),
        "adapter Bad: its socket did not appear in time (startTimeout)"
    );
    within(&ran, Duration::from_secs(4));
    ran.left_nothing();
}

#[test]
fn an_adapter_program_that_cannot_run_is_a_load_error_with_its_last_output() {
    let dir = temp_dir("adapter-missing");
    let plan = scenario(&dir);
    let env = environment(
        &dir,
        r#"environment "t" { adapter Bad { start: "/nonexistent/adapter"; } mock Dev { protocol: "Bad"; } uut Line { protocol: "Bad"; } }"#,
    );
    let ran = try_run(&plan, &env, millis(500));
    let error = ran.error();
    // The shell's status for a command it cannot run: 127 (dash), 126 (macOS sh).
    assert!(
        error.starts_with("adapter Bad: exited (status 12"),
        "{error}"
    );
    assert!(
        error.contains(") before creating its socket; last output: "),
        "{error}"
    );
    assert!(error.contains("/nonexistent/adapter"), "{error}");
    within(&ran, Duration::from_secs(3));
}

#[test]
fn an_adapter_that_never_answers_hello_is_a_load_error_after_its_start_limit() {
    let ran = misbehaving("silent", 1000, "");
    assert_eq!(
        ran.error(),
        "adapter Bad: no answer to Hello in time (startTimeout)"
    );
    assert!(ran.took >= Duration::from_millis(4900), "{:?}", ran.took);
    within(&ran, Duration::from_secs(8));
    ran.left_nothing();
}

#[test]
fn a_refused_session_is_a_load_error_with_the_adapters_reason() {
    let ran = misbehaving("refuse", 1000, "");
    assert_eq!(ran.error(), "adapter Bad: refused the session: not today");
    within(&ran, Duration::from_secs(3));
    ran.left_nothing();
}

#[test]
fn a_failed_configure_is_a_load_error_naming_the_node_and_the_reason() {
    let ran = misbehaving("fail-configure", 1000, "");
    assert_eq!(
        ran.error(),
        "adapter Bad: failed: Dev: the device does not answer"
    );
    within(&ran, Duration::from_secs(3));
    ran.left_nothing();
}

/// The run went on to its end, failed with exactly one `LIVE_ERROR` about the adapter that names `problem`, and
/// the request at 700 ms got the `599` of an unreachable node.
fn dropped_mid_run(ran: &Ran, problem: &str) {
    let outcome = ran.outcome();
    assert!(!outcome.report.is_success);
    let errors = live_error(ran);
    let about: Vec<&&str> = errors
        .iter()
        .filter(|e| e.contains("adapter Bad: "))
        .collect();
    assert_eq!(about.len(), 1, "{errors:?}");
    assert!(about[0].contains(problem), "{errors:?}");
    assert!(
        about[0].contains("its nodes count as disconnected"),
        "{errors:?}"
    );
    let failed_checks: Vec<String> = outcome
        .report
        .failures
        .iter()
        .map(|f| f.compiler_style())
        .collect();
    assert!(
        !failed_checks.iter().any(|f| f.contains("late")),
        "the late request got its 599: {failed_checks:?}"
    );
}

#[test]
fn an_adapter_that_dies_mid_run_is_a_live_error_and_the_run_goes_on_to_its_end() {
    let ran = misbehaving("die", 1300, "");
    dropped_mid_run(&ran, "");
    assert!(ran.took >= Duration::from_millis(1300), "{:?}", ran.took);
    within(&ran, Duration::from_secs(5));
    ran.left_nothing();
}

#[test]
fn a_repeated_seq_is_a_protocol_error() {
    let ran = misbehaving("bad-seq", 1300, "");
    dropped_mid_run(&ran, "message out of order: seq 1 where "); // due: 4 plus the `Pong`s before
    within(&ran, Duration::from_secs(5));
    ran.left_nothing();
}

#[test]
fn bytes_that_are_not_protobuf_end_the_session() {
    let ran = misbehaving("garbage", 1300, "");
    dropped_mid_run(&ran, "the link failed: ");
    within(&ran, Duration::from_secs(5));
    ran.left_nothing();
}

#[test]
fn a_flooding_adapter_is_cut_off() {
    let ran = misbehaving("flood", 1300, "maxRate: 200;"); // a slow machine may not reach 10 000
    dropped_mid_run(&ran, "flooding: more than 200 messages in one second");
    within(&ran, Duration::from_secs(8));
    ran.left_nothing();
}

#[test]
fn a_response_for_an_unknown_id_is_a_live_error_and_ignored() {
    let ran = misbehaving("unknown-id", 1300, "");
    let outcome = ran.outcome();
    assert!(!outcome.report.is_success);
    let errors = live_error(&ran);
    assert!(
        errors
            .iter()
            .any(|e| e.contains("adapter Bad: a Response for an unknown id 987654 (ignored)")),
        "{errors:?}"
    );
    assert!(
        !errors.iter().any(|e| e.contains("disconnected")),
        "the link stays up: {errors:?}"
    );
    // The late request was answered by the adapter (200), not by a dropped link (599).
    let failed: Vec<String> = outcome
        .report
        .failures
        .iter()
        .map(|f| f.compiler_style())
        .collect();
    assert!(failed.iter().any(|f| f.contains("late")), "{failed:?}");
    within(&ran, Duration::from_secs(5));
    ran.left_nothing();
}

#[test]
fn an_adapter_that_ends_without_bye_is_reported_and_the_run_keeps_its_outcome() {
    let ran = misbehaving("no-bye", 1000, "");
    let outcome = ran.outcome();
    assert!(live_error(&ran).is_empty(), "{:?}", live_error(&ran));
    assert!(
        !outcome.report.failures.is_empty(),
        "the late request is answered 200, not 599"
    );
    assert!(
        ran.said
            .iter()
            .any(|l| l.contains("adapter Bad ended the session without Bye")),
        "{:?}",
        ran.said
    );
    within(&ran, Duration::from_secs(4));
    ran.left_nothing();
}

#[test]
fn an_adapter_that_ignores_sigterm_is_killed() {
    let ran = misbehaving("ignore-term", 1000, "");
    ran.outcome();
    assert!(
        ran.took >= Duration::from_secs(5),
        "TERM, then KILL after 5 s: {:?}",
        ran.took
    );
    within(&ran, Duration::from_secs(9));
    ran.left_nothing();
}

#[test]
fn an_adapter_that_stops_reading_is_cut_off_when_its_queue_stays_full() {
    let dir = temp_dir("adapter-stop-reading");
    let big = "x".repeat(2000);
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "Stops reading" {{
    topology {{ node Tester: "client"; node Line: "uut"; }}
    rule Spam {{ every 1ms when 1 == 1 then emit Tester -> Line: "PUT" path "/spam" payload {{ "text": "{big}" }}; }}
}}"#
        ),
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{ adapter Bad {{ start: "{} --mode stop-reading"; }} uut Line {{ protocol: "Bad"; }} }}"#,
            program("misbehaving-adapter").display()
        ),
    );
    let ran = try_run(&plan, &env, millis(8000));
    let errors = live_error(&ran);
    assert!(
        errors.iter().any(|e| e.contains("adapter Bad: the adapter stopped reading (no room for a message for 5 s); its nodes count as disconnected")),
        "{errors:?}"
    );
    within(&ran, Duration::from_secs(16));
    ran.left_nothing();
}
