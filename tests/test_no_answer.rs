// Copyright (c) 2026 the Sarita project authors

//! A request left without an answer in a virtual run: `NoAnswer()` sends nothing (frame
//! `NO_ANSWER`; an `expect response … within` on the asker's side fails), `CloseConnection()` answers with what
//! Arena's own client sees for a closed connection (a `RESPONSE` 599 with `closed: true`); either counts as the
//! request's answer (no `unhandledStatus`), a second answer is refused; the GRL, JavaScript and state-machine forms;
//! an answer lost to a fault tells nobody anything in a virtual run; virtual runs stay reproducible.

mod common;

use common::bench::Bench;
use common::runs::{ms, of_type, summaries};
use sarita_arena::run::RunOutcome;

/// `Panel` asks `Device` `POST /task` twice (at 0 and 100 ms) and expects each answered within 50 ms.
fn run(bench: &Bench, rules: &str, declaration_extra: &str) -> RunOutcome {
    bench.write("device.grl", rules);
    bench.run(
        &format!(
            r#"scenario "S" {{
    topology {{ node Panel: "client"; mock Device: "device.grl"{declaration_extra}; }}
    rule First {{ at 0ms then emit Panel -> Device: "POST" path "/task" payload {{ "n": 1 }} as first;
        expect response first within 50ms {{ status == 200; }}; }}
    rule Second {{ at 100ms then emit Panel -> Device: "POST" path "/task" payload {{ "n": 2 }} as second;
        expect response second within 50ms {{ status == 200; }}; }}
}}"#
        ),
        42,
        ms(1000),
    )
}

/// The rule of the guide's example: the first `POST /task` is left unanswered, the second answered.
const FIRST_UNANSWERED: &str = r#"
rule First "Leave the first task unanswered" {
    when request.method == "POST" && request.path == "/task" && request.body.n == 1
    then NoAnswer(); Complete(); }
rule Later "Answer the others" {
    when request.method == "POST" && request.path == "/task" && request.body.n != 1
    then Respond(200, { "ok": true }); Complete(); }"#;

fn errors(outcome: &RunOutcome) -> Vec<String> {
    of_type(&outcome.frames, "MOCK_ERROR")
        .iter()
        .map(|f| f.payload.clone())
        .collect()
}

#[test]
fn no_answer_sends_nothing_records_the_frame_and_the_askers_expectation_fails() {
    let bench = Bench::new();
    let outcome = run(&bench, FIRST_UNANSWERED, "");
    let failures = summaries(&outcome.report);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].contains("first"), "{failures:?}");
    let frames = of_type(&outcome.frames, "NO_ANSWER");
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].source_node, "Device");
    assert_eq!(
        frames[0].payload,
        r#"{"exchange":1,"method":"POST","path":"/task","to":"Panel"}"#
    );
    // One RESPONSE only (the second request's), and no unhandled input.
    assert_eq!(of_type(&outcome.frames, "RESPONSE").len(), 1);
    assert!(of_type(&outcome.frames, "UNHANDLED_INPUT").is_empty());
    assert!(errors(&outcome).is_empty());
}

#[test]
fn close_connection_answers_599_closed_to_the_asker() {
    let bench = Bench::new();
    let rules =
        r#"rule Close { when request.method == "POST" then CloseConnection(); Complete(); }"#;
    let outcome = run(&bench, rules, "");
    let responses = of_type(&outcome.frames, "RESPONSE");
    assert_eq!(responses.len(), 2);
    assert_eq!(
        responses[0].payload,
        r#"{"body":{"error":"the connection was closed without an answer"},"closed":true,"exchange":1,"headers":{},"method":"POST","path":"/task","status":599}"#
    );
    // The expectations wanted 200: both fail on the 599, not on a missing answer.
    let failures = summaries(&outcome.report);
    assert_eq!(failures.len(), 2, "{failures:?}");
    assert!(of_type(&outcome.frames, "UNHANDLED_INPUT").is_empty());
}

#[test]
fn a_second_answer_to_one_request_is_refused_with_a_clear_message() {
    let cases = [
        (
            "Respond(200, {}); NoAnswer();",
            "NoAnswer: request #1 already has its answer (Respond); a request gets one of Respond, NoAnswer or CloseConnection",
        ),
        (
            "NoAnswer(); Respond(200, {});",
            "Respond: request #1 already has its answer (NoAnswer); a request gets one of Respond, NoAnswer or CloseConnection",
        ),
        (
            "CloseConnection(); NoAnswer();",
            "NoAnswer: request #1 already has its answer (CloseConnection); a request gets one of Respond, NoAnswer or CloseConnection",
        ),
    ];
    for (effects, message) in cases {
        let bench = Bench::new();
        let rules = format!(
            r#"rule Twice {{ when request.method == "POST" && request.body.n == 1 then {effects} Complete(); }}
rule Other {{ when request.method == "POST" && request.body.n == 2 then Respond(200, {{}}); Complete(); }}"#
        );
        let outcome = run(&bench, &rules, "");
        assert_eq!(errors(&outcome), [message], "{effects}");
    }
}

#[test]
fn no_answer_outside_a_request_is_refused() {
    let bench = Bench::new();
    let rules = r#"rule Start { when start == true then NoAnswer(); Complete(); }
rule Task { when request.method == "POST" then Respond(200, {}); Complete(); }"#;
    let outcome = run(&bench, rules, "");
    assert_eq!(
        errors(&outcome),
        ["NoAnswer: the current input (start) expects no reply"]
    );
}

#[test]
fn the_javascript_and_machine_forms_mean_the_same() {
    let bench = Bench::new();
    bench.write(
        "device.mjs",
        r#"import { defineMock, respond, noAnswer, closeConnection } from "@sarita-arena/sdk";
export default defineMock({ handlers: {
  task(ctx) { return ctx.request.body.n === 1 ? [noAnswer()] : [closeConnection()]; },
} });
"#,
    );
    let outcome = run(
        &bench,
        r#"rule Task { when request.method == "POST" then Handle("task"); Complete(); }"#,
        r#" [script: "device.mjs"]"#,
    );
    assert!(errors(&outcome).is_empty(), "{:?}", errors(&outcome));
    assert_eq!(of_type(&outcome.frames, "NO_ANSWER").len(), 1);
    let responses = of_type(&outcome.frames, "RESPONSE");
    assert_eq!(responses.len(), 1);
    assert!(responses[0].payload.contains(r#""closed":true"#));

    let bench = Bench::new();
    bench.write(
        "device.machine.mjs",
        r#"import { defineMachine } from "@sarita-arena/sdk";
export default defineMachine({
  initial: "Idle",
  states: {
    Idle: { on: { "POST /task": { target: "Busy", noAnswer: true } } },
    Busy: { on: { "POST /task": { target: "Idle", closeConnection: true } } },
  },
});
"#,
    );
    let outcome = bench.run(
        r#"scenario "S" {
    topology { node Panel: "client"; mock Device: "device.machine.mjs"; }
    rule First { at 0ms then emit Panel -> Device: "POST" path "/task" payload { "n": 1 }; }
    rule Second { at 100ms then emit Panel -> Device: "POST" path "/task" payload { "n": 2 }; }
}"#,
        42,
        ms(1000),
    );
    assert!(errors(&outcome).is_empty(), "{:?}", errors(&outcome));
    assert_eq!(of_type(&outcome.frames, "NO_ANSWER").len(), 1);
    assert_eq!(of_type(&outcome.frames, "RESPONSE").len(), 1);
}

#[test]
fn a_virtual_run_with_the_new_effects_is_reproducible() {
    let a = run(&Bench::new(), FIRST_UNANSWERED, "");
    let b = run(&Bench::new(), FIRST_UNANSWERED, "");
    let text = |o: &RunOutcome| {
        o.frames
            .iter()
            .map(|f| {
                format!(
                    "{} {} {} {}",
                    f.timestamp.as_micros(),
                    f.source_node,
                    f.event_type,
                    f.payload
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(text(&a), text(&b));
}
