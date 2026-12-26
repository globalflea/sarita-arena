// Copyright (c) 2026 the Sarita project authors

//! `bytes: capture` on a unit with a described protocol: the deliveries of its messages show the bytes that came or
//! left, exactly those of the one message, and reading them again gives the frame's body.

#![cfg(feature = "wire")]

mod common;
#[path = "common/described.rs"]
mod described;

use std::fmt::Write as _;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use common::{failures, temp_dir, workspace, write};
use described::{free_port, listener, payloads, peer, read, trace, try_run, try_run_saying, unit};
use sarita_arena::run::RunOutcome;
use sarita_arena::value::{Value, decode_json};
use sarita_arena_wire::codec::decode;
use sarita_arena_wire::load;

/// A folder with the pack `blob`: one message `M` with a length and that many bytes.
fn blob(label: &str, transport: &str) -> std::path::PathBuf {
    let dir = temp_dir(label);
    let several = if transport == "udp" {
        "datagram: [M];"
    } else {
        ""
    };
    let text = format!(
        "protocol \"blob\" {{ endian: big; bits: msb_first; transport: {transport}; message: M; {several} }}\n\
         message M {{ size: u16 @length_of(rest), data: bytes }}\n"
    );
    write(&dir, "Protocols/blob/protocol.awire", &text);
    dir
}

/// A message `M` as it travels, of `count` bytes `fill` after its length.
fn message(count: u16, fill: u8) -> Vec<u8> {
    let mut bytes = count.to_be_bytes().to_vec();
    bytes.resize(usize::from(count) + 2, fill);
    bytes
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        write!(text, "{byte:02x}").unwrap();
        text
    })
}

/// The member `bytes` of a message of `bytes`, all of them shown.
fn shown(bytes: &[u8]) -> String {
    format!(r#"{{"hex":"{}","length":{}}}"#, hex(bytes), bytes.len())
}

/// The deliveries of messages of type `kind` to `node`.
fn deliveries(outcome: &RunOutcome, node: &str, kind: &str) -> Vec<Value> {
    let mut all = payloads(outcome, node, "DELIVERED");
    all.retain(|d| d.get("type") == Some(&Value::from(kind)));
    all
}

/// The member `bytes` of each of `deliveries`.
fn members(deliveries: &[Value]) -> Vec<String> {
    let member = |d: &Value| d.get("bytes").map_or(String::new(), Value::canonical_json);
    deliveries.iter().map(member).collect()
}

/// The hex of `delivery` read again as a `ty` of the description in `file`, as a frame shows it.
fn read_again(delivery: &Value, file: &Path, ty: &str) -> String {
    let text = delivery.get("bytes").unwrap().get("hex").unwrap();
    let text = text.as_str().unwrap();
    let bytes: Vec<u8> = (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect();
    let value = decode(&load(file).unwrap(), ty, &bytes).unwrap().value;
    decode_json(value.to_string().as_bytes())
        .unwrap()
        .canonical_json()
}

fn body(delivery: &Value) -> String {
    delivery.get("payload").unwrap().canonical_json()
}

/// The unit sends two messages in one write, is sent one, and answers with a third.
fn stream(label: &str, setting: &str) -> RunOutcome {
    let (listener, port) = listener();
    let peer = std::thread::spawn(move || {
        drop(listener.accept()); // the readiness probe
        let (mut stream, _) = listener.accept().unwrap();
        let limit = Some(Duration::from_secs(20));
        stream.set_read_timeout(limit).unwrap();
        stream
            .write_all(&[message(1, 0xaa), message(2, 0xbb)].concat())
            .unwrap();
        let mut sent = [0; 5];
        stream.read_exact(&mut sent).unwrap();
        stream.write_all(&message(0, 0)).unwrap();
        // Until the run ends.
        let _ = stream.read(&mut [0]);
        sent
    });
    let rules = r#"
        rule Hear agenda "Init" { at 0ms then require delivery Device -> *: "M" times 3 within 20s; }
        rule Reply agenda "Init" { when Event.Type == "M" && Event.Source == "Device" && Event.Data.data == "bbbb" then
            emit Tester -> Device: "M" payload { "data": "0102ff" }; }"#;
    let url = format!("url: \"tcp://127.0.0.1:{port}\"; {setting}");
    let outcome = try_run(&blob(label, "tcp"), "blob", &url, rules, 3000).unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    assert_eq!(peer.join().unwrap(), [0, 3, 1, 2, 0xff]);
    outcome
}

#[test]
fn over_tcp_each_message_has_its_own_bytes_received_and_sent() {
    let outcome = stream("bytes-tcp", "bytes: capture;");
    let came = deliveries(&outcome, "Arena", "M");
    let expected = [message(1, 0xaa), message(2, 0xbb), message(0, 0)];
    assert_eq!(members(&came), expected.map(|bytes| shown(&bytes)));
    let sent = deliveries(&outcome, "Device", "M");
    assert_eq!(members(&sent), [shown(&[0, 3, 1, 2, 0xff])]);
    let file = blob("bytes-tcp-pack", "tcp").join("Protocols/blob/protocol.awire");
    for delivery in came.iter().chain(&sent) {
        assert_eq!(read_again(delivery, &file, "M"), body(delivery));
    }
    // A frame that got its bytes later is as sound as the others.
    assert!(outcome.frames.iter().all(|f| f.is_valid_checksum()));
}

#[test]
fn without_the_setting_no_frame_has_bytes() {
    let outcome = stream("bytes-none", "");
    assert_eq!(deliveries(&outcome, "Arena", "M").len(), 3);
    assert!(
        !trace(&outcome).contains("\"bytes\""),
        "{}",
        trace(&outcome)
    );
}

#[test]
fn a_request_shows_what_arena_filled_in_and_its_answer_reads_the_same_again() {
    let rules = format!(
        r#"rule Ask agenda "Init" {{ at 0ms then {}
             require response first within 20s {{ message.body.values[0] == 70; }}; }}"#,
        read(7, 1, "first")
    );
    let url = format!("url: \"tcp://127.0.0.1:{}\"; bytes: capture;", unit());
    let dir = temp_dir("bytes-asked");
    let outcome = try_run(&dir, "modbus-tcp", &url, &rules, 3000).unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    // Transaction 1, protocol 0, length 6, unit 1, function 3, address 7, quantity 1.
    let asked = deliveries(&outcome, "Device", "ReadHoldingRequest");
    let expected = r#"{"hex":"000100000006010300070001","length":12}"#;
    assert_eq!(members(&asked), [expected]);
    let file = workspace().join("Protocols/modbus-tcp/protocol.awire");
    let answer = deliveries(&outcome, "Tester", "ReadHoldingResponse");
    // Length 5, and two bytes of values: 70.
    let expected = r#"{"hex":"0001000000050103020046","length":11}"#;
    assert_eq!(members(&answer), [expected]);
    assert_eq!(read_again(&answer[0], &file, "Response"), body(&answer[0]));
}

#[test]
fn over_udp_a_message_has_only_its_part_of_the_datagram_and_at_most_4096_bytes() {
    let ((unit, to), listen) = (peer(), free_port());
    let mut early = |line: &str| {
        if line.contains("UUT ready") {
            let datagram = [message(1, 0xaa), message(2, 0xbb), vec![0xff]].concat();
            for bytes in [&datagram, &message(4094, 1), &message(4095, 2)] {
                unit.send_to(bytes, ("127.0.0.1", listen)).unwrap();
            }
        }
    };
    let long = "07".repeat(5000);
    let rules = format!(
        r#"rule Hear agenda "Init" {{ at 0ms then emit Tester -> Device: "M" payload {{ "data": "{long}" }};
             require delivery Device -> *: "M" times 5 within 20s; }}
           rule End agenda "Init" {{ when Event.Type == "MALFORMED" then
             emit Tester -> Device: "M" payload {{ "data": "" }}; }}"#
    );
    // The unit answers once it has both, so that the run does not end before they have left.
    let answering = unit.try_clone().unwrap();
    let heard = std::thread::spawn(move || {
        let mut bytes = [0; 8192];
        let mut sizes = Vec::new();
        for _ in 0..2 {
            let (size, from) = answering.recv_from(&mut bytes).unwrap();
            sizes.push(size);
            if sizes.len() == 2 {
                answering.send_to(&message(0, 0), from).unwrap();
            }
        }
        sizes
    });
    let both = format!(
        "url: \"udp://127.0.0.1:{to}\"; listen: \"udp://127.0.0.1:{listen}\"; bytes: capture;"
    );
    let dir = blob("bytes-udp", "udp");
    let outcome = try_run_saying(&dir, "blob", &both, &rules, 4000, &mut early).unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    let mut sizes = heard.join().unwrap();
    sizes.sort_unstable();
    assert_eq!(sizes, [2, 5002]);
    let cut = |bytes: &[u8]| {
        let first = hex(&bytes[..4096]);
        format!(r#"{{"hex":"{first}","length":{}}}"#, bytes.len())
    };
    assert_eq!(
        members(&deliveries(&outcome, "Arena", "M")),
        [
            shown(&message(1, 0xaa)),
            shown(&message(2, 0xbb)),
            shown(&message(4094, 1)),
            cut(&message(4095, 2)),
            shown(&message(0, 0)),
        ]
    );
    let mut sent = members(&deliveries(&outcome, "Device", "M"));
    sent.sort_by_key(String::len);
    assert_eq!(sent, [shown(&[0, 0]), cut(&message(5000, 7))]);
    // What is no message keeps the members it had.
    let malformed = payloads(&outcome, "Device", "MALFORMED");
    assert_eq!(malformed[0].get("bytes"), Some(&Value::from("ff")));
    assert_eq!(malformed[0].get("length"), Some(&Value::Integer(1)));
}
