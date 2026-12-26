// Copyright (c) 2026 the Sarita project authors

//! A mock with a described protocol over TCP: Arena is the server, its rules answer requests and send without being
//! asked, and each connection stands for itself.

#![cfg(feature = "wire")]

mod common;
#[path = "common/described.rs"]
mod described;
#[path = "common/mocks.rs"]
mod mocks;

use std::sync::mpsc::channel;

use common::temp_dir;
use described::{payloads, trace};
use mocks::{Client, PANEL, flow, request, serve};
use sarita_arena::run::RunOutcome;
use sarita_arena::value::Value;
use serde_json::json;

/// Waits until `count` connections have ended.
fn until_closed(count: u32) -> String {
    format!(
        r#"rule Hear agenda "Init" {{ at 0ms then
             require delivery Panel -> *: "MOCK_DISCONNECTED" times {count} within 20s; }}"#
    )
}

/// The frames of `kind` from the mock, as text.
fn of_panel(outcome: &RunOutcome, kind: &str) -> Vec<String> {
    let frames = payloads(outcome, "Panel", kind);
    frames.iter().map(Value::canonical_json).collect()
}

#[test]
fn a_rule_answers_a_request_and_another_refuses_one_by_its_fields() {
    let dir = temp_dir("mock-answers");
    let rules = until_closed(2);
    let outcome = serve(&dir, "modbus-tcp", "", (PANEL, &rules), 4000, |port| {
        let mut client = Client::new(port);
        // Two requests at once, and then one that comes in two parts.
        client.send(&[request(700, 4), request(701, 100)].concat());
        let answer = (700, "ReadHoldingResponse".into(), json!({ "values": [40] }));
        assert_eq!(client.answer(), answer);
        let refusal = (701, "Refusal".into(), json!({ "code": "illegal_address" }));
        assert_eq!(client.answer(), refusal);
        let bytes = request(9, 5);
        client.send(&bytes[..7]);
        // Meanwhile another connection is answered.
        let mut other = Client::new(port);
        other.send(&request(1, 1));
        assert_eq!(other.answer().0, 1);
        client.send(&bytes[7..]);
        assert_eq!(client.answer().2, json!({ "values": [50] }));
    });
    let came = payloads(&outcome, "Panel", "DELIVERED");
    let first = &came[0];
    let expected =
        r#"{"body":{"address":4,"quantity":1},"function":3,"header":{"transaction":700,"unit":5}}"#;
    assert_eq!(first.get("payload").unwrap().canonical_json(), expected);
    assert_eq!(first.get("type"), Some(&"ReadHoldingRequest".into()));
    assert_eq!(first.get("from"), Some(&"Client".into()));
    // A request and its answer have the same number of their own.
    let numbers = |node: &str| -> Vec<i64> {
        let all = payloads(&outcome, node, "DELIVERED").into_iter();
        all.filter_map(|d| d.get("exchange")?.as_integer())
            .collect()
    };
    let asked = numbers("Panel");
    assert_eq!(asked.len(), 4, "{}", trace(&outcome));
    assert!(asked.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(numbers("Client"), asked);
}

/// Sends its clients what `Tester` tells it to.
const TELL: &str = r#"
rule Tell { when event.type == "ALARM" then Send("Client", "M", { "x": event.data.x }); Complete(); }"#;

#[test]
fn what_a_mock_sends_without_being_asked_goes_to_every_open_connection() {
    let rules = r#"
        rule Hear agenda "Init" { at 0ms then
            require delivery Panel -> *: "MOCK_DISCONNECTED" times 2 within 20s; }
        rule Both agenda "Init" { when Event.Type == "MOCK_CONNECTED" && Event.Data.origin.connection == 2 then
            emit Tester -> Panel: "ALARM" payload { "x": 2 }; }"#;
    let dir = flow("mock-to-all", "tcp");
    let protocol = sarita_arena_wire::load(&dir.join("Protocols/flow/protocol.awire")).unwrap();
    let clients = move |port| {
        let mut open = [Client::new(port), Client::new(port)];
        for client in &mut open {
            assert_eq!(client.next(&protocol, "M").1, json!({ "x": 2 }));
        }
    };
    let outcome = serve(
        &dir,
        "flow",
        "bytes: capture;",
        (TELL, rules),
        4000,
        clients,
    );
    // One delivery, with the bytes once, though they were written twice.
    let sent = payloads(&outcome, "Client", "DELIVERED");
    let shown: Vec<String> = sent.iter().map(Value::canonical_json).collect();
    let expected =
        r#"{"bytes":{"hex":"0102","length":2},"from":"Panel","payload":{"x":2},"type":"M"}"#;
    assert_eq!(shown, [expected]);
    let frames = outcome.frames.iter().filter(|f| f.source_node == "Client");
    let written: Vec<usize> = frames
        .map(|f| f.payload.matches("\"bytes\"").count())
        .collect();
    assert_eq!(written, [1], "{}", trace(&outcome));
}

#[test]
fn a_message_to_nobody_is_a_remark_and_no_failure() {
    let rules = r#"rule Early agenda "Init" { at 0ms then emit Tester -> Panel: "ALARM" payload { "x": 1 }; }"#;
    let dir = flow("mock-to-nobody", "tcp");
    let outcome = serve(&dir, "flow", "", (TELL, rules), 500, |_| {});
    let remark = Value::from("M is not sent: no unit is connected");
    let remarks = payloads(&outcome, "Panel", "LOG");
    assert_eq!(remarks, [remark], "{}", trace(&outcome));
}

#[test]
fn bytes_that_are_no_message_close_their_connection_and_no_other() {
    let dir = temp_dir("mock-malformed");
    let rules = until_closed(3);
    let outcome = serve(&dir, "modbus-tcp", "", (PANEL, &rules), 4000, |port| {
        let (mut good, mut bad) = (Client::new(port), Client::new(port));
        good.send(&request(1, 1));
        assert_eq!(good.answer().0, 1);
        bad.send(&[0xde, 0xad, 0xbe, 0xef]);
        bad.closed();
        // One that ends in the middle of a message.
        let mut cut = Client::new(port);
        cut.send(&request(3, 3)[..8]);
        drop(cut);
        good.send(&request(4, 4));
        assert_eq!(good.answer().0, 4);
    });
    let told = payloads(&outcome, "Arena", "DELIVERED").into_iter();
    let told = told.filter(|d| d.get("type") == Some(&"MALFORMED".into()));
    assert_eq!(told.count(), 2, "it is told to `Arena`");
    let malformed = payloads(&outcome, "Panel", "MALFORMED");
    let member = |at: usize, name: &str| malformed[at].get(name).cloned().unwrap();
    assert_eq!(member(0, "bytes"), "deadbeef".into());
    assert_eq!(member(0, "field"), "header.protocol".into());
    assert_eq!(member(1, "length"), Value::Integer(8));
    let reason = member(1, "reason").canonical_json();
    assert!(reason.contains("the connection ended"), "{reason}");
    let mut closed = of_panel(&outcome, "MOCK_DISCONNECTED");
    closed.retain(|frame| frame.contains(r#""closedBy":"arena""#));
    assert_eq!(closed.len(), 1);
    assert!(closed[0].contains(r#""connection":2"#), "{closed:?}");
}

#[test]
fn the_answer_to_a_request_whose_connection_is_closed_is_a_remark() {
    let dir = temp_dir("mock-late-answer");
    // The rule answers later than Arena closes the connection.
    let grl = r#"
rule Late { when event.type == "ReadHoldingRequest" then
    Send(event.source, "ReadHoldingResponse", { "header": { "unit": 5 }, "body": { "values": [1] } }, 200);
    Complete(); }"#;
    let rules = r#"rule Hear agenda "Init" { at 0ms then
        require delivery Panel -> Client: "ReadHoldingResponse" times 1 within 20s; }"#;
    let outcome = serve(&dir, "modbus-tcp", "", (grl, rules), 1500, |port| {
        let mut client = Client::new(port);
        client.send(&[request(2, 2), vec![0xde, 0xad, 0xbe, 0xef]].concat());
        client.closed();
    });
    let closed = of_panel(&outcome, "MOCK_DISCONNECTED");
    assert!(closed[0].ends_with(r#""unanswered":1}"#), "{closed:?}");
    let remark = "ReadHoldingResponse is not sent: the connection of its request is closed";
    assert_eq!(
        payloads(&outcome, "Panel", "LOG"),
        [Value::from(remark)],
        "{}",
        trace(&outcome)
    );
}

#[test]
fn frames_say_where_the_mock_listens_who_connected_and_which_bytes_came_and_left() {
    let dir = temp_dir("mock-evidence");
    let (told, ports) = channel();
    let rules = until_closed(1);
    let capture = "bytes: capture;";
    let outcome = serve(&dir, "modbus-tcp", capture, (PANEL, &rules), 4000, {
        move |port| {
            let mut client = Client::new(port);
            let own = client.stream.local_addr().unwrap().port();
            told.send((port, own)).unwrap();
            client.send(&request(258, 7));
            assert_eq!(client.answer().0, 258);
        }
    });
    let (port, own) = ports.recv().unwrap();
    let origin =
        format!(r#"{{"address":"127.0.0.1","connection":1,"port":{own},"transport":"tcp"}}"#);
    assert_eq!(
        of_panel(&outcome, "MOCK_LISTEN"),
        [format!(
            r#"{{"listen":{{"address":"127.0.0.1","port":{port},"transport":"tcp"}}}}"#
        )]
    );
    assert_eq!(
        of_panel(&outcome, "MOCK_CONNECTED"),
        [format!(r#"{{"origin":{origin}}}"#)]
    );
    assert_eq!(
        of_panel(&outcome, "MOCK_DISCONNECTED"),
        [format!(
            r#"{{"closedBy":"unit","origin":{origin},"unanswered":0}}"#
        )]
    );
    let shown = |node: &str, kind: &str, member: &str| -> Option<String> {
        let mut all = payloads(&outcome, node, "DELIVERED").into_iter();
        let one = all.find(|d| d.get("type") == Some(&kind.into()))?;
        one.get(member).map(Value::canonical_json)
    };
    let came = r#"{"hex":"010200000006050300070001","length":12}"#;
    let left = r#"{"hex":"0102000000050503020046","length":11}"#;
    let (asked, answered) = ("ReadHoldingRequest", "ReadHoldingResponse");
    assert_eq!(shown("Panel", asked, "origin"), Some(origin));
    assert_eq!(shown("Panel", asked, "bytes").as_deref(), Some(came));
    assert_eq!(shown("Client", answered, "origin"), None);
    assert_eq!(shown("Client", answered, "bytes").as_deref(), Some(left));
    assert!(outcome.frames.iter().all(|f| f.is_valid_checksum()));
}

#[test]
fn a_mock_that_the_scenario_disconnects_loses_its_connections_until_it_is_back() {
    let dir = temp_dir("mock-disconnected");
    let rules = r#"rule Down agenda "Init" { when Event.Type == "MOCK_CONNECTED" && Event.Data.origin.connection == 1 then
            chaos disconnect Panel for 200ms; }
        rule Hear agenda "Init" { at 0ms then
            require delivery Panel -> *: "MOCK_DISCONNECTED" times 2 within 20s; }"#;
    let outcome = serve(&dir, "modbus-tcp", "", (PANEL, rules), 4000, |port| {
        Client::new(port).closed();
        // Until it is up again, a connection is closed at once.
        for attempt in 0.. {
            assert!(attempt < 1000, "the mock is not back");
            std::thread::sleep(std::time::Duration::from_millis(10));
            let mut client = Client::new(port);
            let sent = std::io::Write::write_all(&mut client.stream, &request(1, 3));
            let mut first = [0; 1];
            if sent.is_ok() && matches!(client.stream.peek(&mut first), Ok(1)) {
                assert_eq!(client.answer().2, json!({ "values": [30] }));
                break;
            }
        }
    });
    let closed = of_panel(&outcome, "MOCK_DISCONNECTED");
    assert!(closed[0].contains(r#""closedBy":"arena""#), "{closed:?}");
}
