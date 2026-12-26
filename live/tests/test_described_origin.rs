// Copyright (c) 2026 the Sarita project authors

//! What the trace says about where a described message came from: whom it is delivered to (`receiver`), `origin` on its
//! frames, and the frames of connections and of the socket that hears datagrams.

#![cfg(feature = "wire")]

mod common;
#[path = "common/described.rs"]
mod described;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::thread::JoinHandle;
use std::time::Duration;

use common::{failures, temp_dir, write};
use described::{
    delivered, free_port, listener, payloads, peer, read, trace, try_run, try_run_saying, unit,
};
use sarita_arena::filter::Filter;
use sarita_arena::run::RunOutcome;
use sarita_arena::value::Value;
use sarita_arena_test_adapters::registers::misbehave::MISPAIRED;

/// A folder with the pack `flow`: one message `M`, sent by either side, of which `x` 0 is none.
fn flow(label: &str, transport: &str) -> std::path::PathBuf {
    let dir = temp_dir(label);
    let text = format!(
        "protocol \"flow\" {{ endian: big; bits: msb_first; transport: {transport}; message: M; }}\n\
         message M {{ kind: u8 = 1, x: u8 }}\n"
    );
    write(&dir, "Protocols/flow/protocol.awire", &text);
    dir
}

/// A unit that is probed and then serves its connections, one after the other, with `serve`; its port.
fn serving(connections: usize, serve: fn(usize, TcpStream)) -> (JoinHandle<()>, u16) {
    let (listener, port) = listener();
    let thread = std::thread::spawn(move || {
        drop(listener.accept()); // the readiness probe
        for number in 1..=connections {
            let (stream, _) = listener.accept().unwrap();
            let limit = Some(Duration::from_secs(20));
            stream.set_read_timeout(limit).unwrap();
            serve(number, stream);
        }
    });
    (thread, port)
}

fn json(value: &Value) -> String {
    value.canonical_json()
}

fn tcp(port: u16, connection: u32) -> String {
    format!(
        r#"{{"address":"127.0.0.1","connection":{connection},"port":{port},"transport":"tcp"}}"#
    )
}

/// The `origin` of each frame of `kind` from `node` that has one; for a delivery, with its type.
fn origins(outcome: &RunOutcome, node: &str, kind: &str) -> Vec<(String, String)> {
    let frames = payloads(outcome, node, kind).into_iter();
    let found = frames.filter_map(|frame| {
        let ty = frame.get("type").and_then(Value::as_str);
        Some((ty.unwrap_or(kind).to_owned(), json(frame.get("origin")?)))
    });
    found.collect()
}

/// The unit sends a message, is sent one, and sends another and bytes that are none: all of it goes to `receiver`.
fn unasked(label: &str, setting: &str, receiver: &str, other: &str) {
    let (peer, port) = serving(1, |_, mut stream| {
        stream.write_all(&[1, 7]).unwrap();
        let mut sent = [0; 2];
        stream.read_exact(&mut sent).unwrap();
        assert_eq!(sent, [1, 9]);
        stream.write_all(&[1, 8, 0xff, 0]).unwrap();
        // Until Arena closes the connection.
        let _ = stream.read(&mut sent);
    });
    let rules = r#"
        rule Hear agenda "Init" { at 0ms then require delivery Device -> *: "MALFORMED" times 1 within 20s; }
        rule Reply agenda "Init" { when Event.Type == "M" && Event.Source == "Device" && Event.Data.x == 7 then
            emit Tester -> Device: "M" payload { "x": 9 }; }"#;
    let url = format!("url: \"tcp://127.0.0.1:{port}\"; {setting}");
    let outcome = try_run(&flow(label, "tcp"), "flow", &url, rules, 3000).unwrap();
    peer.join().unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    let came = delivered(&outcome, receiver);
    let kinds: Vec<&str> = came.iter().map(|(kind, _, _)| kind.as_str()).collect();
    assert_eq!(kinds, ["M", "M", "MALFORMED"], "{}", trace(&outcome));
    assert_eq!(
        (came[0].2.as_str(), came[1].2.as_str()),
        (r#"{"x":7}"#, r#"{"x":8}"#)
    );
    for node in ["Tester", other] {
        assert!(delivered(&outcome, node).is_empty(), "{node}");
    }
    // Each of them says where it came from, and what was sent to the unit does not.
    let from = |kind: &str| (kind.to_owned(), tcp(port, 1));
    let frames = origins(&outcome, receiver, "DELIVERED");
    assert_eq!(frames, [from("M"), from("M"), from("MALFORMED")]);
    assert_eq!(
        origins(&outcome, "Device", "MALFORMED"),
        [from("MALFORMED")]
    );
    assert!(origins(&outcome, "Device", "DELIVERED").is_empty());
}

#[test]
fn what_nobody_asked_for_goes_to_arena_before_and_after_a_node_has_sent() {
    unasked("origin-arena", "", "Arena", "Other");
}

#[test]
fn what_nobody_asked_for_goes_to_the_receiver_that_the_uut_names() {
    unasked("origin-other", "receiver: Other;", "Other", "Arena");
}

#[test]
fn answers_go_to_whoever_asked_and_only_the_others_to_the_receiver() {
    let rules = format!(
        r#"rule Ask agenda "Init" {{ at 0ms then {first}
             emit Panel -> Device: "ReadHoldingRequest" payload {{ "header": {{ "unit": 1 }}, "body": {{ "address": 5, "quantity": 1 }} }} as second;
             {lost}
             require response first within 20s {{ message.body.values[0] == 40; }};
             require response second within 20s {{ message.body.values[0] == 50; }};
             require delivery Device -> Other: "ReadHoldingResponse" times 1 within 20s; }}"#,
        first = read(4, 1, "first"),
        lost = read(MISPAIRED, 1, "lost"),
    );
    // A third node beside those of the helper.
    let rules = format!("topology {{ node Panel: \"client\"; }}\n{rules}");
    let port = unit();
    let url = format!("url: \"tcp://127.0.0.1:{port}\"; receiver: Other;");
    let dir = temp_dir("origin-askers");
    let outcome = try_run(&dir, "modbus-tcp", &url, &rules, 4000).unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    let exchanges = |node: &str| -> Vec<Option<i64>> {
        delivered(&outcome, node).iter().map(|d| d.1).collect()
    };
    assert_eq!(exchanges("Tester"), [Some(1)]);
    assert_eq!(exchanges("Panel"), [Some(2)]);
    assert_eq!(exchanges("Other"), [None]);
    // Answers say where they came from too.
    let answer = ("ReadHoldingResponse".to_owned(), tcp(port, 1));
    assert_eq!(origins(&outcome, "Tester", "DELIVERED"), [answer]);
}

#[test]
fn connections_are_frames_in_order_with_their_number_and_who_closed_them() {
    let (peer, port) = serving(3, |number, mut stream| {
        let x = u8::try_from(number).unwrap();
        if number > 1 {
            stream.read_exact(&mut [0; 2]).unwrap();
        }
        stream.write_all(&[1, x]).unwrap();
        match number {
            1 => {} // the unit closes it
            2 => {
                // It fails, once Arena has said that the message came.
                stream.read_exact(&mut [0; 2]).unwrap();
                reset(stream);
            }
            _ => {
                // Arena closes it, after bytes that are no message.
                stream.write_all(&[0xff]).unwrap();
                let _ = stream.read(&mut [0; 2]);
            }
        }
    });
    let rules = r#"
        rule Hear agenda "Init" { at 0ms then require delivery Device -> *: "UUT_DISCONNECTED" times 3 within 20s; }
        rule Next agenda "Init" { when Event.Type == "UUT_DISCONNECTED" && Event.Data.origin.connection < 3 then
            emit Tester -> Device: "M" payload { "x": 0 }; }
        rule End agenda "Init" { when Event.Type == "M" && Event.Source == "Device" && Event.Data.x == 2 then
            emit Tester -> Device: "M" payload { "x": 0 }; }"#;
    let url = format!("url: \"tcp://127.0.0.1:{port}\";");
    let dir = flow("origin-connections", "tcp");
    let outcome = try_run(&dir, "flow", &url, rules, 4000).unwrap();
    peer.join().unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    let frames = outcome.frames.iter();
    let frames = frames.filter(|f| f.source_node == "Device" && f.event_type.starts_with("UUT_"));
    let mut story: Vec<String> = frames
        .map(|f| format!("{} {}", f.event_type, f.payload))
        .collect();
    let connected = |n| format!(r#"UUT_CONNECTED {{"origin":{}}}"#, tcp(port, n));
    let disconnected = |n, by: &str| {
        let origin = tcp(port, n);
        format!(r#"UUT_DISCONNECTED {{"closedBy":"{by}","origin":{origin},"unanswered":0}}"#)
    };
    assert_eq!(story.len(), 6, "{}", trace(&outcome));
    // The system's own words for a connection that was reset.
    let failed = story.remove(3);
    assert!(
        failed.starts_with(r#"UUT_DISCONNECTED {"closedBy":"error","error":""#),
        "{failed}"
    );
    let end = format!(r#""origin":{},"unanswered":0}}"#, tcp(port, 2));
    assert!(failed.ends_with(&end), "{failed}");
    assert_eq!(
        story,
        [
            connected(1),
            disconnected(1, "unit"),
            connected(2),
            connected(3),
            disconnected(3, "arena"),
        ]
    );
    // They are told to `Arena`; and each message has the number of its own connection.
    let told = payloads(&outcome, "Arena", "DELIVERED").into_iter();
    let told = told.filter(|d| d.get("type") == Some(&"UUT_CONNECTED".into()));
    assert_eq!(told.count(), 3);
    let numbers: Vec<String> = origins(&outcome, "Arena", "DELIVERED")
        .into_iter()
        .filter_map(|(kind, origin)| (kind == "M").then_some(origin))
        .collect();
    assert_eq!(numbers, [tcp(port, 1), tcp(port, 2), tcp(port, 3)]);
}

/// Closes `stream` as a unit that fails does: with a reset.
fn reset(stream: TcpStream) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build()
        .unwrap();
    let _entered = runtime.enter();
    stream.set_nonblocking(true).unwrap();
    let stream = tokio::net::TcpStream::from_std(stream).unwrap();
    stream.set_zero_linger().unwrap();
}

#[test]
fn two_senders_of_datagrams_are_told_apart_in_frames_checks_and_filters() {
    let (port, first, second) = (free_port(), peer(), peer());
    let from = |port: u16| format!(r#"{{"address":"127.0.0.1","port":{port},"transport":"udp"}}"#);
    let mut early = |line: &str| {
        if line.contains("UUT ready") {
            for (socket, bytes) in [
                (&first.0, &[1, 7][..]),
                (&second.0, &[1, 8]),
                (&second.0, &[1]),
            ] {
                socket.send_to(bytes, ("127.0.0.1", port)).unwrap();
            }
        }
    };
    let rules = format!(
        r#"rule Hear agenda "Init" {{ at 0ms then
             require delivery Device -> Other: "M" times 2 within 3s;
             require delivery Device -> Other: "MALFORMED" times 1 within 3s; }}
           invariants {{
             always (Event.Type != "DELIVERED" || Event.Delivery.type != "M" || Event.Data.x != 8 || Event.Delivery.origin.port == {}); }}"#,
        second.1
    );
    let listen = format!("listen: \"udp://127.0.0.1:{port}\"; receiver: Other;");
    let dir = flow("origin-senders", "udp");
    let outcome = try_run_saying(&dir, "flow", &listen, &rules, 4000, &mut early).unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    // Datagrams of two senders may change places; those of one do not.
    let mut came = origins(&outcome, "Other", "DELIVERED");
    came.sort();
    let mut expected = vec![
        ("M".to_owned(), from(first.1)),
        ("M".to_owned(), from(second.1)),
        ("MALFORMED".to_owned(), from(second.1)),
    ];
    expected.sort();
    assert_eq!(came, expected);
    let frames = payloads(&outcome, "Device", "UUT_LISTEN");
    let bound = format!(r#"{{"listen":{}}}"#, from(port));
    assert_eq!(frames.iter().map(json).collect::<Vec<_>>(), [bound]);
    // The frame `MALFORMED`, and the deliveries of it and of the message.
    let filter = Filter::parse(&format!("payload.origin.port = {}", second.1)).unwrap();
    let picked = outcome.frames.iter().filter(|f| filter.matches(f));
    let mut picked: Vec<&str> = picked.map(|f| f.event_type.as_str()).collect();
    picked.sort_unstable();
    assert_eq!(picked, ["DELIVERED", "DELIVERED", "MALFORMED"]);
}
