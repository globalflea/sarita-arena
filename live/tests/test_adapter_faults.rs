// Copyright (c) 2026 the Sarita project authors

//! Faults and resets with adapters: `chaos disconnect` sent as `Link` (or applied at the coordinator when the
//! adapter lacks `DISCONNECT`, said once), a message fault decided and applied at the coordinator to adapter traffic,
//! and `reset: true` (per run and in a suite).

#![cfg(feature = "adapter")]

#[path = "common/adapters.rs"]
mod adapters;
mod common;

use sarita_arena_live::LiveRuntime;
use sarita_arena_live::suite::{SuiteFile, SuiteOptions, run_suite};

use adapters::{has_frame, program, try_run};
use common::{environment, failures, millis, plan, temp_dir, write};

const DEV: &str =
    r#"rule Answer { when request.method == "POST" then Respond(201, {}); Complete(); }"#;

fn echo() -> String {
    program("echo-adapter").display().to_string()
}

fn disconnect_run(flags: &str) -> adapters::Ran {
    let dir = temp_dir("adapter-disconnect");
    let rules = write(&dir, "dev.grl", DEV);
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "Disconnect" {{
    topology {{ node Line: "uut"; mock Dev: "{}"; }}
    rule Cut agenda "Init" {{ at 150ms then chaos disconnect Dev for 400ms; }}
}}"#,
            rules.display()
        ),
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{ adapter Echo {{ start: "{}{flags}"; }} uut Line {{ protocol: "Echo"; }}
    mock Dev {{ protocol: "Echo"; config {{ requests: 9; every: 100; }} }} }}"#,
            echo()
        ),
    );
    // The ninth request leaves about 900 ms after `Ready` (each tick waits 100 ms after the last, so delays add
    // up on a busy machine); 2.5 s leave room for it to be answered inside the run.
    try_run(&plan, &env, millis(2500))
}

#[test]
fn chaos_disconnect_reaches_an_adapter_that_declared_disconnect_as_link_messages() {
    let ran = disconnect_run("");
    let outcome = ran.outcome();
    assert!(outcome.report.is_success, "{:?}", failures(outcome));
    assert!(has_frame(&ran, "UUT_LOG", "link Dev down"));
    assert!(has_frame(&ran, "UUT_LOG", "link Dev up"));
    // While down, the adapter sent nothing to Dev: every request it sent was answered.
    assert!(!has_frame(&ran, "UUT_LOG", "unanswered"));
    assert!(has_frame(&ran, "UUT_LOG", " 201"));
    ran.left_nothing();
}

#[test]
fn without_disconnect_the_coordinator_turns_requests_away_and_says_so_once() {
    let ran = disconnect_run(" --without DISCONNECT");
    assert!(
        ran.outcome().report.is_success,
        "{:?}",
        failures(ran.outcome())
    );
    let notes = ran
        .frames("UUT_LOG")
        .iter()
        .filter(|f| f.payload.contains("did not declare DISCONNECT"))
        .count();
    assert_eq!(notes, 1);
    assert!(!has_frame(&ran, "UUT_LOG", "link Dev"));
    assert!(
        has_frame(&ran, "UUT_LOG", " 503 unanswered"),
        "{:?}",
        ran.frames("UUT_LOG")
    );
    assert!(has_frame(&ran, "UUT_LOG", " 201"));
    ran.left_nothing();
}

#[test]
fn a_message_fault_is_decided_and_applied_at_the_coordinator_to_adapter_traffic() {
    let dir = temp_dir("adapter-duplicate");
    let rules = write(&dir, "dev.grl", DEV);
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "Duplicate" {{
    topology {{ node Line: "uut"; mock Dev: "{}"; }}
    rule Go agenda "Init" {{ at 0ms then
        chaos duplicate to Dev rate 1.0 for 2s;
        expect delivery Line -> Dev: "Tick" times 4 within 1s;
    }}
}}"#,
            rules.display()
        ),
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{ adapter Echo {{ start: "{}"; }} uut Line {{ protocol: "Echo"; }}
    mock Dev {{ protocol: "Echo"; config {{ events: 2; every: 100; }} }} }}"#,
            echo()
        ),
    );
    let ran = try_run(&plan, &env, millis(1000));
    assert!(
        ran.outcome().report.is_success,
        "{:?}",
        failures(ran.outcome())
    );
    ran.left_nothing();
}

const RESET_SCENARIO: &str = r#"scenario "Reset" { topology { node Line: "uut"; } rule Go { at 100ms then expect that 1 == 1; } }"#;

#[test]
fn reset_true_resets_the_node_through_its_adapter_before_the_run() {
    let dir = temp_dir("adapter-reset");
    let plan = plan(&dir, RESET_SCENARIO);
    let env = |flags: &str, config: &str| {
        environment(
            &dir,
            &format!(
                r#"environment "t" {{ adapter Echo {{ start: "{}{flags}"; }} uut Line {{ protocol: "Echo"; reset: true; {config} }} }}"#,
                echo()
            ),
        )
    };
    let ran = try_run(&plan, &env("", ""), millis(300));
    assert!(ran.outcome().report.is_success);
    assert!(has_frame(&ran, "UUT_LOG", "reset Line"));
    ran.left_nothing();
    let ran = try_run(&plan, &env("", "config { resetFails: true; }"), millis(300));
    assert_eq!(
        ran.error(),
        "adapter Echo: reset of Line failed: the reset failed"
    );
    ran.left_nothing();
    let ran = try_run(&plan, &env(" --without RESET", ""), millis(300));
    assert_eq!(
        ran.error(),
        "adapter Echo: Line has `reset: true`, but the adapter did not declare the capability RESET"
    );
    ran.left_nothing();
}

#[test]
fn a_suite_resets_through_the_adapter_before_every_scenario() {
    for (config, passes) in [("", true), ("config { resetFails: true; }", false)] {
        let dir = temp_dir("adapter-suite");
        write(&dir, "a.arena", RESET_SCENARIO);
        write(
            &dir,
            "b.arena",
            &RESET_SCENARIO.replace("\"Reset\"", "\"Reset again\""),
        );
        write(
            &dir,
            "env.arena",
            &format!(
                r#"environment "t" {{ adapter Echo {{ start: "{}"; }} uut Line {{ protocol: "Echo"; reset: true; {config} }} }}"#,
                echo()
            ),
        );
        let path = write(
            &dir,
            "suite.arena",
            r#"suite "S" { environment: "env.arena"; scenarios: ["a.arena", "b.arena"]; timeout: 1s; }"#,
        );
        let suite = SuiteFile::load(&path).unwrap();
        let options = SuiteOptions {
            project_root: dir.clone(),
            ..SuiteOptions::default()
        };
        let runtime = LiveRuntime::new().unwrap();
        let mut said = Vec::new();
        let result =
            run_suite(&suite, &options, &runtime, &mut |l| said.push(l.to_owned())).unwrap();
        assert_eq!(result.entries.len(), 2);
        for entry in &result.entries {
            assert_eq!(
                entry.report.is_success, passes,
                "{:?}",
                entry.report.failure_reason
            );
            if !passes {
                assert_eq!(
                    entry.report.failure_reason.as_deref(),
                    Some("adapter Echo: reset of Line failed: the reset failed")
                );
            }
        }
        assert_eq!(
            said.iter().filter(|l| l.contains("Adapter:")).count(),
            if passes { 2 } else { 0 },
            "{said:?}"
        );
    }
}

#[test]
fn a_request_the_faults_duplicate_is_answered_twice_through_its_adapter() {
    let dir = temp_dir("adapter-duplicate-request");
    let plan = plan(
        &dir,
        // Both answers are awaited by a check whose window ends well inside the run: a window
        // longer than the run left the check pending, so a run whose answers came late "passed" with none.
        r#"scenario "Twice" { topology { node Tester: "client"; node Line: "uut"; }
    rule Go agenda "Init" { at 0ms then chaos duplicate to Line rate 1.0 for 1s;
        emit Tester -> Line: "POST" path "/x" as x; expect response x within 2s { status == 200; };
        expect delivery Line -> Tester: "RESPONSE" times 2 within 2s; } }"#,
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{ adapter Echo {{ start: "{}"; }} uut Line {{ protocol: "Echo"; }} }}"#,
            echo()
        ),
    );
    let ran = try_run(&plan, &env, millis(2500));
    assert!(
        ran.outcome().report.is_success,
        "{:?}",
        failures(ran.outcome())
    );
    assert!(
        ran.frames("LIVE_ERROR").is_empty(),
        "{:?}",
        ran.frames("LIVE_ERROR")
    );
    let answers = ran
        .frames("DELIVERED")
        .iter()
        .filter(|f| f.source_node == "Tester" && f.payload.contains(r#""type":"RESPONSE""#))
        .count();
    let trace: Vec<String> = ran
        .outcome()
        .frames
        .iter()
        .map(|f| {
            format!(
                "{} {} {} {}",
                f.timestamp.clock_string(),
                f.source_node,
                f.event_type,
                f.payload
            )
        })
        .collect();
    assert_eq!(answers, 2, "{trace:#?}");
    ran.left_nothing();
}
