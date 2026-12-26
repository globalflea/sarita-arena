// Copyright (c) 2026 the Sarita project authors

//! What nobody asked for and what a mock sends, over TCP: a one-way stream is heard from the start of the run; what was
//! lost in reading a message is on its frame; a mock's `Send` reaches the unit, and the answer the mock.

#![cfg(feature = "wire")]

mod common;
#[path = "common/described.rs"]
mod described;

use std::io::{Read, Write};
use std::time::Duration;

use common::{environment, failures, millis, plan, temp_dir, workspace, write};
use described::{
    delivered, free_port, listener, payloads, peer, trace, try_run, try_run_saying, unit,
};
use sarita_arena::value::Value;
use sarita_arena_live::{LiveRuntime, LiveSettings, ReservedPorts, run_live};

/// A folder with the pack `flow`: one message, whose spare should be zero.
fn flow(label: &str, transport: &str) -> std::path::PathBuf {
    let dir = temp_dir(label);
    let text = format!(
        "protocol \"flow\" {{ endian: big; bits: msb_first; transport: {transport}; message: M; }}\n\
         message M {{ _: u4, kind: u4, x: u8 }}\n"
    );
    write(&dir, "Protocols/flow/protocol.awire", &text);
    dir
}

/// The deliveries of `M` to `node`, whole but for `origin`, which is there.
fn messages(outcome: &sarita_arena::run::RunOutcome, node: &str) -> Vec<String> {
    let all = payloads(outcome, node, "DELIVERED").into_iter();
    all.filter(|d| d.get("type") == Some(&Value::from("M")))
        .map(|d| {
            let mut fields = d.as_object().unwrap().clone();
            assert!(fields.remove("origin").is_some());
            Value::Object(fields).canonical_json()
        })
        .collect()
}

const PLAIN: &str = r#"{"from":"Device","payload":{"kind":1,"x":7},"type":"M"}"#;
const NOTED: &str = r#"{"from":"Device","notes":[{"bit":0,"byte":0,"field":"_","text":"a spare is not zero: 3"}],"payload":{"kind":1,"x":8},"type":"M"}"#;

#[test]
fn a_stream_over_tcp_is_heard_without_a_first_send_and_then_used_for_sending() {
    let (listener, port) = listener();
    let peer = std::thread::spawn(move || {
        drop(listener.accept()); // the readiness probe
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        stream.write_all(&[0x01, 7, 0x31, 8]).unwrap();
        let mut sent = [0; 2];
        stream.read_exact(&mut sent).unwrap();
        sent
    });
    let rules = r#"
        rule Hear agenda "Init" { at 0ms then require delivery Device -> *: "M" where body.x == 8 times 1 within 20s; }
        rule Reply agenda "Init" { when Event.Type == "M" && Event.Source == "Device" && Event.Data.x == 8 then
            emit Tester -> Device: "M" payload { "kind": 2, "x": 9 }; }"#;
    let dir = flow("described-stream", "tcp");
    let url = format!("url: \"tcp://127.0.0.1:{port}\";");
    let outcome = try_run(&dir, "flow", &url, rules, 3000).unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    assert_eq!(peer.join().unwrap(), [2, 9]);
    // What was lost in reading is beside the payload; a message without a loss has no such member.
    assert_eq!(messages(&outcome, "Arena"), [PLAIN, NOTED]);
}

#[test]
fn a_stream_that_cannot_be_reached_when_the_run_begins_is_a_live_error() {
    let (listener, port) = listener();
    let mut listener = Some(listener);
    let mut gone = |line: &str| {
        if line.contains("UUT ready") {
            drop(listener.take());
        }
    };
    let rules = r#"rule None agenda "Init" { at 0ms then expect delivery Device -> *: "M" times 0 within 1s; }"#;
    let dir = flow("described-gone", "tcp");
    let url = format!("url: \"tcp://127.0.0.1:{port}\";");
    let outcome = try_run_saying(&dir, "flow", &url, rules, 1500, &mut gone).unwrap();
    let errors = payloads(&outcome, "Device", "LIVE_ERROR");
    assert_eq!(errors.len(), 1, "{}", trace(&outcome));
    let error = errors[0].as_str().unwrap();
    let expected = format!("cannot hear Device: connecting to tcp://127.0.0.1:{port}: ");
    assert!(error.starts_with(&expected), "{error}");
}

#[test]
fn what_was_lost_in_a_datagram_is_on_the_frame_too() {
    let port = free_port();
    let mut early = |line: &str| {
        if line.contains("UUT ready") {
            let (unit, _) = peer();
            for bytes in [[0x01, 7], [0x31, 8]] {
                unit.send_to(&bytes, ("127.0.0.1", port)).unwrap();
            }
        }
    };
    let rules = r#"rule Hear agenda "Init" { at 0ms then require delivery Device -> *: "M" times 2 within 3s; }"#;
    let dir = flow("described-notes", "udp");
    let listen = format!("listen: \"udp://127.0.0.1:{port}\";");
    let outcome = try_run_saying(&dir, "flow", &listen, rules, 4000, &mut early).unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    assert_eq!(messages(&outcome, "Arena"), [PLAIN, NOTED]);
}

#[test]
fn what_a_mock_sends_reaches_the_unit_and_the_answer_reaches_the_mock() {
    let dir = temp_dir("described-mock");
    write(
        &dir,
        "caller.grl",
        r#"rule Ask { when start == true then
    Send("Device", "ReadHoldingRequest", { "header": { "unit": 1 }, "body": { "address": 7, "quantity": 1 } });
    Complete(); }
rule Answer { when event.type == "ReadHoldingResponse" then
    Record("ANSWERED", { "from": event.source, "values": event.data.body.values }); Complete(); }"#,
    );
    let plan = plan(
        &dir,
        r#"scenario "S" { topology { node Device: "uut"; mock Caller: "caller.grl"; }
           rule Wait agenda "Init" { at 0ms then
               require delivery Caller -> Device: "ReadHoldingRequest" times 1 within 20s;
               require delivery Device -> Caller: "ReadHoldingResponse" where message.body.values[0] == 70 times 1 within 20s; } }"#,
    );
    // The mock is bound to nothing: it plays inside the run, and only its message leaves it.
    let text = format!(
        "environment \"e\" {{ uut Device {{ protocol: \"modbus-tcp\"; url: \"tcp://127.0.0.1:{}\"; }} }}",
        unit()
    );
    let mut env = environment(&dir, &text);
    env.protocols = vec![workspace().join("Protocols")];
    let settings = LiveSettings {
        seed: 42,
        max_duration: millis(4000),
    };
    let runtime = LiveRuntime::new().unwrap();
    let reserved = ReservedPorts::default();
    let outcome = run_live(
        &runtime,
        &plan,
        &env,
        settings,
        None,
        &reserved,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    // A mock's message opens no exchange, so the answer carries no number.
    assert_eq!(delivered(&outcome, "Caller")[0].1, None);
    let recorded = payloads(&outcome, "Caller", "ANSWERED");
    let recorded: Vec<String> = recorded.iter().map(Value::canonical_json).collect();
    assert_eq!(recorded, [r#"{"from":"Device","values":[70]}"#]);
}
