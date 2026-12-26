// Copyright (c) 2026 the Sarita project authors

//! A request left without an answer through an adapter (protocol: `Reply.close`,
//! `GaveUp`, capability `CLOSE`): the echo adapter's client gives up on a request a mock leaves unanswered (a
//! `CLIENT_GAVE_UP` from the client with the time it waited); a mock's `CloseConnection()` reaches the adapter as a
//! `Reply` with `close`; a request left open on purpose is closed (not answered 503) when the run ends.

#![cfg(feature = "adapter")]

#[path = "common/adapters.rs"]
mod adapters;
mod common;

use adapters::{has_frame, program, try_run, try_run_with};
use common::{environment, millis, plan, temp_dir, write};
use sarita_arena_live::LiveRuntime;

const RULES: &str = r#"
rule Hold { when request.method == "POST" && request.body.n == 1 then NoAnswer(); Complete(); }
rule Close { when request.method == "POST" && request.body.n == 2 then CloseConnection(); Complete(); }
rule Later { when request.method == "POST" && request.body.n == 3 then NoAnswer(); Complete(); }"#;

#[test]
fn an_adapters_client_gives_up_and_a_close_reaches_the_adapter() {
    let dir = temp_dir("adapter-close");
    let rules = write(&dir, "d.grl", RULES);
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "S" {{
    topology {{ node Line: "uut"; mock Dev: "{}"; }}
    rule Watch agenda "Init" {{ at 0ms then
        expect delivery Line -> Dev: "CLIENT_GAVE_UP" where body.waitedMs >= 250 times 2 within 2s; }}
}}"#,
            rules.display()
        ),
    );
    // Requests 1 to 3 leave at about 100, 200 and 300 ms; the adapter's client gives up after 400 ms on those still
    // waiting: 1 and 3 (held by NoAnswer); 2 is closed at once. Both give-ups are due by about 700 ms, timed from
    // `Ready`; the run lasts 3 s so that they come inside it, and inside the 2 s window, on a busy machine too.
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{
    adapter Echo {{ start: "{}"; }}
    uut Line {{ protocol: "Echo"; }}
    mock Dev {{ protocol: "Echo"; config {{ requests: 3; every: 100; from: "Line"; giveUpAfter: 400; }} }}
}}"#,
            program("echo-adapter").display()
        ),
    );
    let ran = try_run(&plan, &env, millis(3000));
    let outcome = ran.outcome();
    assert!(outcome.report.is_success, "{:?}", ran.said);
    let gave: Vec<_> = outcome
        .frames
        .iter()
        .filter(|f| f.event_type == "CLIENT_GAVE_UP")
        .collect();
    assert_eq!(gave.len(), 2, "{:?}", ran.said);
    assert!(gave.iter().all(|f| f.source_node == "Line"));
    assert!(
        gave[0].payload.contains(r#""waitedMs":400"#),
        "{}",
        gave[0].payload
    );
    assert!(
        has_frame(&ran, "UUT_LOG", "reply 2 0 closed"),
        "{:?}",
        ran.said
    );
    assert!(has_frame(&ran, "UUT_LOG", "gave up on 1"));
    ran.left_nothing();
}

#[test]
fn a_request_left_open_through_an_adapter_is_closed_at_the_end_of_the_run() {
    let dir = temp_dir("adapter-close-end");
    let rules = write(&dir, "d.grl", RULES);
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "S" {{ topology {{ node Line: "uut"; mock Dev: "{}"; }} }}"#,
            rules.display()
        ),
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{
    adapter Echo {{ start: "{}"; }}
    uut Line {{ protocol: "Echo"; }}
    mock Dev {{ protocol: "Echo"; config {{ requests: 1; every: 100; from: "Line"; }} }}
}}"#,
            program("echo-adapter").display()
        ),
    );
    let log = dir.join("adapters.log");
    let runtime = LiveRuntime::new().unwrap().with_adapter_log(&log).unwrap();
    let ran = try_run_with(&plan, &env, millis(600), runtime);
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    // The wire log shows Arena's Reply for request 1 with `close` (and no 503).
    let replies: Vec<&str> = text.lines().filter(|l| l.contains("Reply(")).collect();
    assert_eq!(replies.len(), 1, "{text}");
    assert!(replies[0].contains("close: true"), "{}", replies[0]);
    // The status field, not the whole line: the line starts with the time, whose digits can read "503".
    assert!(!replies[0].contains("status: 503"), "{}", replies[0]);
    assert!(replies[0].contains("unanswered: false"), "{}", replies[0]);
    ran.left_nothing();
}
