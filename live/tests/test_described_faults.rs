// Copyright (c) 2026 the Sarita project authors

//! A described protocol over TCP when things go wrong: bytes that are no message, a connection that ends early, a message
//! that is too large, a unit that is not there or comes late, and messages the description cannot write.

#![cfg(feature = "wire")]

mod common;
#[path = "common/described.rs"]
mod described;

use std::io::{Read, Write};

use common::{failures, temp_dir, write};
use described::{
    delivered, listener, payloads, program, read, run, trace, try_run, try_run_saying, unit,
};
use sarita_arena::run::RunOutcome;
use sarita_arena::trace::{FrameClass, class_of};
use sarita_arena::value::Value;
use sarita_arena_test_adapters::registers::misbehave::{CLOSE, CUT, GARBAGE};

/// The one `MALFORMED` frame of a run.
fn malformed(outcome: &RunOutcome) -> Value {
    let mut found = payloads(outcome, "Device", "MALFORMED");
    assert_eq!(found.len(), 1, "{}", trace(outcome));
    found.remove(0)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn number(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(Value::as_integer)
}

/// Reads `address`, waits for `MALFORMED`, then reads register 3 as well.
fn broken_then_read(address: u64) -> RunOutcome {
    let rules = format!(
        r#"rule Broken agenda "Init" {{ at 0ms then {broken}
             require delivery Device -> *: "MALFORMED" times 1 within 20s; }}
           rule Again agenda "Init" {{ when Event.Type == "MALFORMED" then {again}
             require response again within 20s {{ message.body.values[0] == 30; }}; }}"#,
        broken = read(address, 1, "broken"),
        again = read(3, 1, "again"),
    );
    let outcome = run(unit(), &rules, 4000);
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    assert_eq!(class_of("MALFORMED"), FrameClass::Faults);
    // The node that sent last is not who gets it.
    assert_eq!(delivered(&outcome, "Arena")[0].0, "MALFORMED");
    outcome
}

/// The one `UUT_DISCONNECTED` frame of a run: who closed the first connection, and how many requests were unanswered.
fn closed(outcome: &RunOutcome) -> (String, Option<i64>) {
    let found = payloads(outcome, "Device", "UUT_DISCONNECTED");
    assert_eq!(found.len(), 1, "{}", trace(outcome));
    let origin = found[0].get("origin").unwrap();
    assert_eq!(number(origin, "connection"), Some(1));
    assert!(payloads(outcome, "Device", "LOG").is_empty());
    let by = text(&found[0], "closedBy").to_owned();
    (by, number(&found[0], "unanswered"))
}

#[test]
fn garbage_is_malformed_with_its_place_and_its_bytes_and_the_next_message_reconnects() {
    let outcome = broken_then_read(GARBAGE);
    let frame = malformed(&outcome);
    assert_eq!(text(&frame, "field"), "header.protocol");
    assert_eq!(
        (number(&frame, "byte"), number(&frame, "bit")),
        (Some(2), Some(0))
    );
    assert_eq!(
        text(&frame, "reason"),
        "constant mismatch: expected 0, found 48879"
    );
    assert_eq!(text(&frame, "bytes"), "deadbeef");
    assert_eq!(number(&frame, "length"), Some(4));
    assert_eq!(closed(&outcome), ("arena".to_owned(), Some(1)));
}

#[test]
fn a_connection_that_ends_inside_a_message_is_malformed() {
    let outcome = broken_then_read(CUT);
    let frame = malformed(&outcome);
    // Seven bytes of header, the function code and the size of the values: two bytes of values are missing.
    assert_eq!(text(&frame, "field"), "header.length");
    assert_eq!(number(&frame, "byte"), Some(4));
    assert_eq!(
        text(&frame, "reason"),
        "the connection ended in the middle of a message: length mismatch: it says 5 bytes, but only 3 bytes are there"
    );
    assert_eq!(text(&frame, "bytes"), "000100000005010302");
    assert_eq!(closed(&outcome), ("unit".to_owned(), Some(1)));
}

#[test]
fn a_close_without_an_answer_says_so_and_the_next_message_reconnects() {
    let rules = format!(
        r#"rule Closed agenda "Init" {{ at 0ms then {closed} expect response closed within 1s {{ type == "Refusal"; }}; }}
           rule Again agenda "Init" {{ at 1500ms then {again}
             require response again within 20s {{ message.body.values[0] == 30; }}; }}"#,
        closed = read(CLOSE, 1, "closed"),
        again = read(3, 1, "again"),
    );
    let outcome = run(unit(), &rules, 5000);
    let failed = failures(&outcome);
    assert_eq!(failed.len(), 1, "{failed:?}\n{}", trace(&outcome));
    assert!(failed[0].contains("no response to 'closed'"), "{failed:?}");
    assert_eq!(closed(&outcome), ("unit".to_owned(), Some(1)));
}

#[test]
fn a_message_that_is_too_large_is_refused_from_its_length_alone() {
    let dir = temp_dir("described-large");
    let text_of = "protocol \"wide\" { endian: big; bits: msb_first; transport: tcp; message: M; }\n\
                   message M { size: u32 @length_of(rest), data: bytes }\n";
    write(&dir, "Protocols/wide/protocol.awire", text_of);
    let (listener, port) = listener();
    let peer = std::thread::spawn(move || {
        drop(listener.accept()); // the readiness probe
        let (mut stream, _) = listener.accept().unwrap();
        let mut asked = [0; 6];
        stream.read_exact(&mut asked).unwrap();
        // A whole message, with nothing to pair it by; then the length of one of 2 GiB.
        stream
            .write_all(&[0, 0, 0, 1, 0x2a, 0x80, 0, 0, 0])
            .unwrap();
        let ended = stream.read(&mut [0; 1]);
        (asked, matches!(ended, Ok(0) | Err(_)))
    });
    let rules = r#"rule Large agenda "Init" { at 0ms then
        emit Tester -> Device: "M" payload { "data": "beef" };
        require delivery Device -> *: "M" where body.data == "2a" times 1 within 20s;
        require delivery Device -> *: "MALFORMED" times 1 within 20s; }"#;
    let url = format!("url: \"127.0.0.1:{port}\";");
    let outcome = try_run(&dir, "wide", &url, rules, 4000).unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    let frame = malformed(&outcome);
    assert_eq!(
        text(&frame, "reason"),
        "too large: a message of more than 1048576 bytes is not taken"
    );
    assert_eq!(text(&frame, "bytes"), "80000000");
    let (asked, closed) = peer.join().unwrap();
    assert_eq!(asked, [0, 0, 0, 2, 0xbe, 0xef]);
    assert!(closed, "Arena closes the connection");
}

#[test]
fn a_unit_that_is_not_there_is_a_live_error() {
    let dir = temp_dir("described-absent");
    let (listener, port) = listener();
    // It accepts the readiness probe and is gone before the run begins.
    let mut listener = Some(listener);
    let mut gone = |line: &str| {
        if line.contains("UUT ready") {
            drop(listener.take());
        }
    };
    let rules = format!(
        r#"rule One agenda "Init" {{ at 0ms then {read}
             expect delivery Device -> *: "ReadHoldingResponse" times 0 within 1s; }}"#,
        read = read(1, 1, "one")
    );
    let url = format!("url: \"tcp://127.0.0.1:{port}\";");
    let outcome = try_run_saying(&dir, "modbus-tcp", &url, &rules, 1500, &mut gone).unwrap();
    let errors = payloads(&outcome, "Device", "LIVE_ERROR");
    assert_eq!(errors.len(), 1, "{}", trace(&outcome));
    let error = errors[0].as_str().unwrap();
    let expected = format!(
        "could not send ReadHoldingRequest to Device: connecting to tcp://127.0.0.1:{port}: "
    );
    assert!(error.starts_with(&expected), "{error}");
    assert!(delivered(&outcome, "Tester").is_empty());
}

#[test]
fn what_the_description_cannot_write_is_a_live_error_that_names_the_field() {
    let rules = r#"rule Wrong agenda "Init" { at 0ms then
        emit Tester -> Device: "ReadHoldingRequest" payload { "header": { "unit": 1 }, "body": { "address": 70000, "quantity": 1 } };
        emit Tester -> Device: "Nothing";
        emit Tester -> Device: "GET" path "/x"; }"#;
    let outcome = run(unit(), rules, 2000);
    let errors = payloads(&outcome, "Device", "LIVE_ERROR");
    let errors: Vec<&str> = errors.iter().filter_map(Value::as_str).collect();
    assert_eq!(
        errors,
        [
            "could not send ReadHoldingRequest to Device: `body.address`: 70000 does not fit u16",
            "could not send Nothing to Device: `Nothing` is not a message that type `Request` can hold (it holds \
             `ReadHoldingRequest`, `WriteSingle`)",
            "could not send GET to Device: a message of protocol 'modbus-tcp' has no path (write the message's type and its payload only)",
        ]
    );
}

#[test]
#[cfg(unix)]
fn a_unit_that_starts_late_is_waited_for() {
    let port = listener().1;
    let program = program("registers-unit");
    let start = format!("{} --port {port} --after 700", program.display());
    let properties =
        format!("url: \"tcp://127.0.0.1:{port}\"; start: \"{start}\"; readyTimeout: 30s;");
    let rules = format!(
        r#"rule One agenda "Init" {{ at 0ms then {read} require response one within 20s {{ message.body.values[0] == 90; }}; }}"#,
        read = read(9, 1, "one")
    );
    let dir = temp_dir("described-late");
    let outcome = try_run(&dir, "modbus-tcp", &properties, &rules, 4000).unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    // And one that never listens is an error after `readyTimeout`, not a run.
    let (held, port) = listener();
    drop(held);
    let properties =
        format!("url: \"tcp://127.0.0.1:{port}\"; start: \"sleep 30\"; readyTimeout: 300ms;");
    let error = try_run(&dir, "modbus-tcp", &properties, &rules, 1500).unwrap_err();
    let error = error.to_string();
    assert!(
        error.starts_with("Device did not become ready: connecting to "),
        "{error}"
    );
}
