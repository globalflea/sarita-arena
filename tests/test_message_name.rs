// Copyright (c) 2026 the Sarita project authors

//! `message`, the second name for the content of an answer or a delivery: wherever a scenario may write `body` for it,
//! `message` reads the same value. A value that the scenario itself names `message` keeps the name. The answers of
//! described protocols are in `live/tests/test_described_tcp.rs`.

mod common;

use common::bench::Bench;
use common::runs::{ms, of_type, summaries};
use sarita_arena::lang::{ArenaFile, parse_file, print_scenario};
use sarita_arena::run::RunOutcome;

/// Hub asks the mock `D`, which answers a request with its body, beside a member that is itself called `body`.
fn run(rules: &str) -> RunOutcome {
    let bench = Bench::new();
    bench.write(
        "d.grl",
        r#"rule Answer { when request.method != nil then
    Respond(200, { "id": request.body.id, "body": { "values": [7, 8] } }, 0); Complete(); }"#,
    );
    let source = format!(
        r#"scenario "S" {{
    topology {{ node Hub: "client"; mock D: "d.grl"; link Hub <-> D [latency: 5ms]; }}
{rules}
}}"#
    );
    bench.run(&source, 42, ms(500))
}

fn passes(rules: &str) -> RunOutcome {
    let outcome = run(rules);
    assert!(
        outcome.report.failures.is_empty(),
        "{:?}",
        summaries(&outcome.report)
    );
    outcome
}

#[test]
fn message_and_body_are_the_same_value_in_a_response_block() {
    passes(
        r#"rule Go { at 10ms then
        emit Hub -> D: "POST" path "/x" payload { "id": 5 } as order;
        require response order { message == body; message.id == 5; message is object; message contains { "id": 5 };
            message.body.values[0] == 7; body.body.values[0] == 7;
            order.message == order.body; order.message.body.values[1] == 8; };
        require response order.message.id == 5; }"#,
    );
}

#[test]
fn an_answer_and_a_delivery_have_both_names_after_they_arrived() {
    let outcome = passes(
        r#"rule Go { at 10ms then
        emit Hub -> D: "POST" path "/x" payload { "id": 5 } as order;
        require delivery Hub -> D: "POST" "/x" where message.id == 5 && message == body as first within 1s;
        require delivery D -> Hub: "RESPONSE" where message.status == 200 && message.body.id == first.message.id within 1s; }
    rule Seen { when order.message.body.values[0] == 7 then log "seen"; }
    rule Check { at 100ms then
        require that first.message == first.body && first.message.id == 5;
        assert(order.message.id == 5); }"#,
    );
    let seen = of_type(&outcome.frames, "LOG");
    assert!(seen.iter().any(|f| f.payload.contains("seen")));
}

#[test]
fn a_value_that_the_scenario_calls_message_keeps_the_name() {
    passes(
        r#"rule Go { at 10ms then
        emit Hub -> D: "POST" path "/x" payload { "id": 1 } as message;
        require response message { status == 200; message.status == 200; message.body.id == 1; body.id == 1; };
        emit Hub -> D: "POST" path "/x" payload { "id": 2 } as other; }
    rule Later { at 100ms then
        require response other { body.id == 2; message.status == 200; message.body.id == 1; other.message.id == 2; }; }"#,
    );
}

#[test]
fn a_member_called_message_is_read_as_it_is_and_an_absent_one_is_null() {
    passes(
        r#"rule Go { at 10ms then
        emit Hub -> D: "POST" path "/x" payload { "id": { "message": "hello" } } as order;
        require response order { body.id.message == "hello"; message.id.message == "hello";
            body.message == null; message.message == null; order.body.message == null; }; }
    rule Share { at 100ms then share { "note": { "body": 1 } } to [Hub]; }
    rule Check { at 200ms then require that Shared["Coordinator"].note.message == null; }"#,
    );
}

#[test]
fn the_whole_answer_is_shown_without_the_second_name() {
    let outcome = run(r#"rule Go { at 10ms then
        emit Hub -> D: "POST" path "/x" payload { "id": 5 } as order;
        expect response order { message.id == 6; order == 1; }; }"#);
    let [failure] = outcome.report.failures.as_slice() else {
        panic!("{:?}", summaries(&outcome.report));
    };
    assert_eq!(
        failure.expected.as_deref(),
        Some("(message.id == 6); (order == 1)")
    );
    let actual = failure.actual.as_deref().unwrap_or_default();
    assert!(
        actual.starts_with(r#"message.id = 5, 6 = 6; order = {"body":{"#),
        "{actual}"
    );
    assert!(!actual.contains(r#""message""#), "{actual}");
}

#[test]
fn printing_keeps_the_name_that_the_author_wrote() {
    let source = r#"scenario "S" { topology { node A: "a"; node B: "b"; }
    rule Go { at 0ms then emit A -> B: "GET" path "/" as x;
        expect response x { message.body.n == 1; body.body.n == 1; };
        expect delivery A -> B where message.n == 1 || body.n == 1; } }"#;
    let ArenaFile::Scenario(scenario) = parse_file(source, "test.arena").unwrap() else {
        panic!("a scenario");
    };
    let printed = print_scenario(&scenario);
    assert!(
        printed.contains("{ (message.body.n == 1); (body.body.n == 1); }"),
        "{printed}"
    );
    assert!(
        printed.contains("((message.n == 1) || (body.n == 1))"),
        "{printed}"
    );
}
