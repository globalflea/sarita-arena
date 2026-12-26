// Copyright (c) 2026 the Sarita project authors

//! The adapter's clock: Arena estimates each adapter's clock offset from `Ping`/`Pong`,
//! says the round trip once at the start, and records on every frame an adapter message causes the adapter's time,
//! corrected to the run's clock (`sourceTime`); frames from anything else have none. An adapter that never answers
//! `Ping` holds nothing up: its frames simply have no adapter time, and the run says so once.

#![cfg(feature = "adapter")]

#[path = "common/adapters.rs"]
mod adapters;
mod common;

use adapters::{Ran, program, try_run};
use common::{environment, failures, millis, plan, temp_dir, write};

const DEV: &str =
    r#"rule Answer { when request.method == "POST" then Respond(201, {}); Complete(); }"#;

fn run(adapter: &str) -> Ran {
    let dir = temp_dir("adapter-clock");
    let rules = write(&dir, "dev.grl", DEV);
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "Clock" {{
    topology {{ node Tester: "client"; node Line: "uut"; mock Dev: "{}"; }}
    rule Go agenda "Init" {{ at 300ms then emit Tester -> Line: "POST" path "/x" payload {{ "n": 1 }} as x;
        expect response x within 1s {{ status == 200; }}; }}
}}"#,
            rules.display()
        ),
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{ tolerance: 50ms; adapter A {{ start: "{adapter}"; }} uut Line {{ protocol: "A"; }}
    mock Dev {{ protocol: "A"; config {{ events: 3; requests: 2; every: 200; }} }} }}"#
        ),
    );
    try_run(&plan, &env, millis(1000))
}

#[test]
fn frames_from_an_adapter_carry_its_corrected_time_and_no_other_frame_does() {
    let ran = run(&program("echo-adapter").display().to_string());
    let outcome = ran.outcome();
    assert!(outcome.report.is_success, "{:?}", failures(outcome));
    let clock_lines: Vec<&String> = ran
        .said
        .iter()
        .filter(|l| l.contains("Adapter clock:"))
        .collect();
    assert_eq!(clock_lines.len(), 1, "{:?}", ran.said);
    assert!(
        clock_lines[0].contains("A round trip ") && clock_lines[0].contains("(best of 5 pings)")
    );
    let notes = ran
        .frames("UUT_LOG")
        .iter()
        .filter(|f| f.payload.starts_with("round trip "))
        .count();
    assert_eq!(notes, 1);
    let mut stamped = 0;
    for frame in &outcome.frames {
        let from_adapter = frame.event_type == "DELIVERED"
            && (frame.payload.contains(r#""type":"Tick""#)
                || frame.payload.contains(r#""from":"Line""#))
            || frame.event_type == "UUT_LOG" && frame.payload.starts_with("reply ");
        match frame.source_time {
            Some(at) => {
                assert!(
                    from_adapter,
                    "a frame not from the adapter has a source time: {frame:?}"
                );
                assert!(frame.is_valid_checksum());
                // Arrival after the adapter sent it, by no more than a generous bound (a busy machine).
                let (at, arrived) = (at.as_micros(), frame.timestamp.as_micros());
                if arrived > 0 {
                    assert!(at <= arrived + 2_000, "{frame:?}");
                    assert!(arrived - at.min(arrived) < 100_000, "{frame:?}");
                }
                stamped += 1;
            }
            None => assert!(
                !from_adapter,
                "a frame from the adapter has no source time: {frame:?}"
            ),
        }
        let line = frame.to_json_line();
        assert_eq!(line.contains("sourceTime"), frame.source_time.is_some());
    }
    // 3 events and 2 requests to Dev, the answer to Tester's request, and the adapter's lines about Dev's replies.
    assert!(stamped >= 8, "{stamped} stamped frames");
    ran.left_nothing();
}

#[test]
fn an_adapter_that_never_answers_ping_holds_nothing_up_and_the_run_says_so_once() {
    let ran = run(&format!(
        "{} --mode no-pong",
        program("misbehaving-adapter").display()
    ));
    let outcome = ran.outcome();
    assert!(outcome.report.is_success, "{:?}", failures(outcome));
    assert!(outcome.frames.iter().all(|f| f.source_time.is_none()));
    let said = ran
        .said
        .iter()
        .filter(|l| l.contains("did not answer Ping"))
        .count();
    assert_eq!(said, 1, "{:?}", ran.said);
    let noted = ran
        .frames("UUT_LOG")
        .iter()
        .filter(|f| f.payload.contains("did not answer Ping"))
        .count();
    assert_eq!(noted, 1);
    assert!(
        ran.took < std::time::Duration::from_secs(4),
        "{:?}",
        ran.took
    );
    ran.left_nothing();
}
