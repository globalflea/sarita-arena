// Copyright (c) 2026 the Sarita project authors

//! A mock with a described protocol over UDP: an answer goes back to the sender, and what nobody asked for to `url`, or
//! else to the last sender.

#![cfg(feature = "wire")]

mod common;
#[path = "common/described.rs"]
mod described;
#[path = "common/mocks.rs"]
mod mocks;

use std::net::UdpSocket;

use common::{temp_dir, write};
use described::{payloads, peer, trace};
use mocks::{flow, serve};
use sarita_arena::run::RunOutcome;
use sarita_arena::value::Value;

/// A folder with the pack `asked`: a question `Q` answered by `A`, paired by `id`.
fn asked(label: &str) -> std::path::PathBuf {
    let dir = temp_dir(label);
    write(
        &dir,
        "Protocols/asked/protocol.awire",
        "protocol \"asked\" { endian: big; bits: msb_first; transport: udp; request: Q; response: A; pair by id; }\n\
         message Q { id: u8 @pairs, x: u8 }\nmessage A { id: u8 @pairs, x: u8, end: u8 = 0xee }\n",
    );
    dir
}

/// The next datagram that comes to `socket`.
fn next(socket: &UdpSocket) -> Vec<u8> {
    let mut bytes = [0; 64];
    let (count, _) = socket.recv_from(&mut bytes).unwrap();
    bytes[..count].to_vec()
}

/// The remarks of the mock.
fn remarks(outcome: &RunOutcome) -> Vec<Value> {
    payloads(outcome, "Panel", "LOG")
}

#[test]
fn a_datagram_is_answered_to_its_sender_with_its_pairing_value() {
    let grl = r#"
rule Answer { when event.type == "Q" && event.data.x > 0 then
    Send(event.source, "A", { "x": event.data.x + 1 }); Complete(); }
rule Done { when event.data.x == 0 then Complete(); }"#;
    let dir = asked("mock-udp-answer");
    // What goes to `url` is only what answers nobody.
    let ((elsewhere, to), (first, own), (second, _)) = (peer(), peer(), peer());
    let settings = format!("url: \"udp://127.0.0.1:{to}\"; bytes: capture;");
    // The last one says that the client is done.
    let rules = r#"rule Hear agenda "Init" { at 0ms then
        require delivery Client -> Panel: "Q" where body.x == 0 times 1 within 20s; }"#;
    let outcome = serve(&dir, "asked", &settings, (grl, rules), 4000, move |port| {
        let at = ("127.0.0.1", port);
        first.send_to(&[7, 1], at).unwrap();
        second.send_to(&[8, 10], at).unwrap();
        assert_eq!(next(&first), [7, 2, 0xee]);
        assert_eq!(next(&second), [8, 11, 0xee]);
        // Garbage says nothing about the next datagram.
        first.send_to(&[9], at).unwrap();
        first.send_to(&[9, 3], at).unwrap();
        assert_eq!(next(&first), [9, 4, 0xee]);
        first.send_to(&[1, 0], at).unwrap();
    });
    elsewhere.set_nonblocking(true).unwrap();
    assert!(elsewhere.recv(&mut [0; 8]).is_err());
    let malformed = payloads(&outcome, "Panel", "MALFORMED");
    let origin = format!(r#"{{"address":"127.0.0.1","port":{own},"transport":"udp"}}"#);
    let from = malformed[0].get("origin").map(Value::canonical_json);
    assert_eq!((malformed.len(), from), (1, Some(origin.clone())));
    let came = payloads(&outcome, "Panel", "DELIVERED");
    let from = came[0].get("origin").map(Value::canonical_json);
    assert_eq!(from, Some(origin), "{}", trace(&outcome));
    let answered = payloads(&outcome, "Client", "DELIVERED");
    let left = answered[0].get("bytes").map(Value::canonical_json);
    assert_eq!(left.as_deref(), Some(r#"{"hex":"0702ee","length":3}"#));
    let bound = payloads(&outcome, "Panel", "MOCK_LISTEN");
    assert_eq!(bound.len(), 1);
}

/// Sends what `Tester` tells it to.
const TELL: &str = r#"
rule Tell { when event.type == "ALARM" then Send("Client", "M", { "x": event.data.x }); Complete(); }
rule Heard { when event.type == "M" then Complete(); }"#;

#[test]
fn what_nobody_asked_for_goes_to_the_url() {
    let rules = r#"rule Tell agenda "Init" { at 0ms then
            emit Tester -> Panel: "ALARM" payload { "x": 5 };
            require delivery Client -> Panel: "M" where body.x == 0 times 1 within 20s; }"#;
    let (there, to) = peer();
    let url = format!("url: \"udp://127.0.0.1:{to}\";");
    let dir = flow("mock-udp-url", "udp");
    let outcome = serve(&dir, "flow", &url, (TELL, rules), 4000, move |_| {
        let mut bytes = [0; 8];
        // It leaves from the address that the mock listens on.
        let (count, from) = there.recv_from(&mut bytes).unwrap();
        assert_eq!(&bytes[..count], [1, 5]);
        there.send_to(&[1, 0], from).unwrap();
    });
    assert!(remarks(&outcome).is_empty(), "{}", trace(&outcome));
}

#[test]
fn without_a_url_it_goes_to_the_last_sender() {
    let rules = r#"
        rule Hear agenda "Init" { at 0ms then
            require delivery Client -> Panel: "M" where body.x == 0 times 1 within 20s; }
        rule Late agenda "Init" { when Event.Type == "M" && Event.Data.x == 7 then
            emit Tester -> Panel: "ALARM" payload { "x": 6 }; }"#;
    let dir = flow("mock-udp-last", "udp");
    let outcome = serve(&dir, "flow", "", (TELL, rules), 4000, |port| {
        let ((first, _), (second, _)) = (peer(), peer());
        let at = ("127.0.0.1", port);
        first.send_to(&[1, 1], at).unwrap();
        second.send_to(&[1, 7], at).unwrap();
        assert_eq!(next(&second), [1, 6]);
        second.send_to(&[1, 0], at).unwrap();
    });
    assert!(remarks(&outcome).is_empty(), "{}", trace(&outcome));
}

#[test]
fn without_a_url_and_before_any_datagram_it_goes_nowhere_with_a_remark() {
    let rules = r#"rule Early agenda "Init" { at 0ms then emit Tester -> Panel: "ALARM" payload { "x": 5 }; }"#;
    let dir = flow("mock-udp-nowhere", "udp");
    let outcome = serve(&dir, "flow", "", (TELL, rules), 500, |_| {});
    let why = "M is not sent: no datagram has come yet, and the mock has no `url`";
    assert_eq!(remarks(&outcome), [Value::from(why)], "{}", trace(&outcome));
}
