// Copyright (c) 2026 the Sarita project authors

//! A described protocol over TCP, Arena as the client, against a unit that speaks it with the same description: requests
//! and answers as frames, pairing, a refusal, and what the scenario may leave out. Every wait is for a message; `within`
//! only bounds it.

#![cfg(feature = "wire")]

mod common;
#[path = "common/described.rs"]
mod described;

use common::failures;
use described::{delivered, payloads, read, run, trace, unit};
use sarita_arena::value::Value;
use sarita_arena_test_adapters::registers::misbehave::{HELD, LATE, MISPAIRED, SPLIT};

/// Long enough for any answer; a run ends at once when a `require` has failed.
const LONG: &str = "within 20s";

#[test]
fn a_request_and_its_answer_are_frames_of_their_own_types() {
    let rules = format!(
        r#"rule Read agenda "Init" {{ at 0ms then {read}
             require response first {LONG} {{ type == "ReadHoldingResponse"; message.body.values[0] == 70;
                 message.body.values[1] == 80; message.function == 3; message.header.unit == 1; status == null; }};
             expect delivery Device -> Tester: "ReadHoldingResponse" where message.body.values[1] == 80 times 1 within 1s; }}"#,
        read = read(7, 2, "first"),
    );
    let outcome = run(unit(), &rules, 4000);
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    // Arena filled in the transaction; the constant, the length and the count are not part of the value.
    let body = r#"{"body":{"values":[70,80]},"function":3,"header":{"transaction":1,"unit":1}}"#;
    let expected = ("ReadHoldingResponse".to_owned(), Some(1), body.to_owned());
    assert_eq!(delivered(&outcome, "Tester"), [expected]);
    // The request is a frame as the scenario wrote it, delivered with the number of its exchange.
    let asked = &payloads(&outcome, "Device", "DELIVERED")[0];
    assert_eq!(asked.get("exchange"), Some(&Value::Integer(1)));
    assert_eq!(asked.get("path"), None);
    let kinds: Vec<&str> = outcome
        .frames
        .iter()
        .map(|f| f.event_type.as_str())
        .collect();
    assert!(!kinds.contains(&"RESPONSE"), "{kinds:?}");
}

#[test]
fn a_write_is_read_back_and_a_refusal_is_an_answer_too() {
    let rules = format!(
        r#"rule Write agenda "Init" {{ at 0ms then
             emit Tester -> Device: "WriteSingle" payload {{ "header": {{ "unit": 1 }}, "body": {{ "address": 4, "value": 4711 }} }} as wrote;
             require response wrote {LONG} {{ type == "WriteSingle"; message.body.value == 4711; }}; {read}
             require response back {LONG} {{ message.body.values[0] == 4711; }}; {outside}
             require response refused {LONG} {{ type == "Refusal"; message.function == 131; message.body.code == "illegal_address"; }}; }}"#,
        read = read(4, 1, "back"),
        outside = read(500, 1, "refused"),
    );
    let outcome = run(unit(), &rules, 4000);
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
}

#[test]
fn the_old_spelling_body_body_still_works_and_gives_the_same_value() {
    let rules = format!(
        r#"rule Read agenda "Init" {{ at 0ms then {read}
             require response first {LONG} {{ body.body.values[0] == 70; body.header.unit == 1; body == message;
                 body.body == message.body; first.body.body.values[0] == first.message.body.values[0]; }}; }}"#,
        read = read(7, 1, "first"),
    );
    let outcome = run(unit(), &rules, 4000);
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
}

#[test]
fn answers_in_the_other_order_go_to_their_own_requests() {
    // The unit answers the first request only after the second.
    let rules = format!(
        r#"rule Two agenda "Init" {{ at 0ms then {held} {next}
             require response held {LONG} {{ message.body.values[0] == 0; message.header.transaction == 1; }};
             require response next {LONG} {{ message.body.values[0] == 50; message.header.transaction == 2; }}; }}"#,
        held = read(HELD, 1, "held"),
        next = read(5, 1, "next"),
    );
    let outcome = run(unit(), &rules, 4000);
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    let exchanges: Vec<_> = delivered(&outcome, "Tester").iter().map(|d| d.1).collect();
    assert_eq!(exchanges, [Some(2), Some(1)]);
}

#[test]
fn each_answer_goes_to_the_node_that_asked_with_the_transaction_it_gave() {
    let rules = r#"rule Two agenda "Init" { at 0ms then
        emit Tester -> Device: "ReadHoldingRequest" payload { "header": { "unit": 1, "transaction": 9005 }, "body": { "address": 9005, "quantity": 1 } } as first;
        emit Other -> Device: "ReadHoldingRequest" payload { "header": { "unit": 2, "transaction": 5 }, "body": { "address": 5, "quantity": 1 } } as second;
        require response first within 20s { message.header.transaction == 9005; };
        require response second within 20s { message.header.transaction == 5; message.header.unit == 2; }; }"#;
    let outcome = run(unit(), rules, 4000);
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    assert_eq!(delivered(&outcome, "Tester").len(), 1);
    assert_eq!(delivered(&outcome, "Other").len(), 1);
}

#[test]
fn an_answer_that_pairs_with_no_request_is_a_message_and_a_remark() {
    let rules = format!(
        r#"rule One agenda "Init" {{ at 0ms then {read}
             expect delivery Device -> *: "ReadHoldingResponse" where message.header.transaction == 1001 {LONG};
             expect response lost within 1s {{ message.body.values[0] == 0; }}; }}"#,
        read = read(MISPAIRED, 1, "lost"),
    );
    let outcome = run(unit(), &rules, 3000);
    let failed = failures(&outcome);
    assert_eq!(failed.len(), 1, "{failed:?}\n{}", trace(&outcome));
    assert!(failed[0].contains("no response to 'lost'"), "{failed:?}");
    assert!(delivered(&outcome, "Tester").is_empty());
    assert_eq!(delivered(&outcome, "Arena")[0].1, None);
    let remark =
        "ReadHoldingResponse with header.transaction 1001 answers no request that is waiting";
    assert_eq!(payloads(&outcome, "Device", "LOG"), [Value::from(remark)]);
}

#[test]
fn an_answer_in_two_parts_is_one_message_and_a_late_one_is_late() {
    let rules = format!(
        r#"rule Parts agenda "Init" {{ at 0ms then {split}
             require response split {LONG} {{ message.body.values[0] == 0; message.body.values[1] == 10; }}; {late}
             expect response late within 100ms {{ type == "ReadHoldingResponse"; }};
             require delivery Device -> Tester: "ReadHoldingResponse" atLeast 2 within 20s; }}"#,
        split = read(SPLIT, 2, "split"),
        late = read(LATE, 1500, "late"),
    );
    let outcome = run(unit(), &rules, 5000);
    let failed = failures(&outcome);
    assert_eq!(failed.len(), 1, "{failed:?}\n{}", trace(&outcome));
    assert!(failed[0].contains("no response to 'late'"), "{failed:?}");
}
