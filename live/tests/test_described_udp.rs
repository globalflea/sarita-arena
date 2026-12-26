// Copyright (c) 2026 the Sarita project authors

//! A described protocol over UDP: datagrams of a unit as messages of the run, bytes that are none, and sending. What a
//! test sends early is sent when the run says that the unit is ready: Arena's socket is bound by then, and no rule of
//! the scenario has run. Every wait is for a message; `within` only bounds it.

#![cfg(feature = "wire")]

mod common;
#[path = "common/described.rs"]
mod described;

use std::time::Duration;

use common::{failures, temp_dir, write};
use described::{delivered, free_port, payloads, peer, trace, try_run, try_run_saying};
use sarita_arena::run::RunOutcome;
use sarita_arena::value::{Value, decode_json};
use sarita_arena_live::LiveError;
use sarita_arena_test_adapters::reports::{Reports, block, datagrams, send};
use serde_json::json;

/// A run that hears `reports`, sent before its time 0.
fn hear(reports: &Reports, rules: &str) -> RunOutcome {
    let port = free_port();
    let mut early = |line: &str| {
        if line.contains("UUT ready") {
            assert!(
                line.ends_with(&format!("heard at udp://127.0.0.1:{port}")),
                "{line}"
            );
            send(
                &format!("127.0.0.1:{port}"),
                reports,
                Duration::from_millis(1),
            )
            .unwrap();
        }
    };
    let dir = temp_dir("described-udp");
    let listen = format!("listen: \"udp://127.0.0.1:{port}\";");
    let outcome = try_run_saying(&dir, "report-stream", &listen, rules, 4000, &mut early).unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    outcome
}

/// `value` as a frame's body.
fn body(value: &serde_json::Value) -> String {
    decode_json(value.to_string().as_bytes())
        .unwrap()
        .canonical_json()
}

/// The kinds and category or reason of what came, in order.
fn story(outcome: &RunOutcome) -> Vec<String> {
    let all = delivered(outcome, "Arena").into_iter();
    all.map(|(kind, _, payload)| {
        let value = decode_json(payload.as_bytes()).unwrap();
        match kind.as_str() {
            "Block" => {
                let number = |path: &[&str]| {
                    let found = path.iter().try_fold(&value, |v, key| match key.parse() {
                        Ok(index) => v.as_array().and_then(|a: &[Value]| a.get::<usize>(index)),
                        Err(_) => v.get(key),
                    });
                    found.and_then(Value::as_integer).unwrap_or(-1)
                };
                let unit = number(&["records", "0", "source", "unit"]);
                format!("{}.{unit}", number(&["category"]))
            }
            _ => format!(
                "{kind} {} {}",
                value.get("bytes").and_then(Value::as_str).unwrap(),
                value.get("reason").and_then(Value::as_str).unwrap()
            ),
        }
    })
    .collect()
}

#[test]
fn a_datagram_before_the_first_step_is_heard_with_the_members_that_are_there() {
    let rules = r#"rule Hear agenda "Init" { at 0ms then
        require delivery Device -> *: "Block" where body.records[0].position.lat == 45.0 && body.records[1].source.area == 2 times 1 within 3s; }"#;
    let outcome = hear(&Reports::new(1), rules);
    // No member that is absent, no length, no count.
    let expected = ("Block".to_owned(), None, body(&block(1, 1)));
    assert_eq!(delivered(&outcome, "Arena"), [expected]);
    let second = json!({ "source": { "area": 2, "unit": 1 } });
    assert_eq!(block(1, 1)["records"][1], second);
    let frames = payloads(&outcome, "Arena", "DELIVERED");
    let first = frames
        .iter()
        .find(|f| f.get("type") == Some(&"Block".into()));
    assert_eq!(first.unwrap().get("notes"), None);
}

#[test]
fn several_messages_in_a_datagram_come_in_order() {
    let reports = Reports {
        messages: 3,
        ..Reports::new(2)
    };
    let rules = r#"rule Hear agenda "Init" { at 0ms then require delivery Device -> *: "Block" times 6 within 3s; }"#;
    let outcome = hear(&reports, rules);
    assert_eq!(story(&outcome), ["1.1", "1.2", "1.3", "2.1", "2.2", "2.3"]);
}

#[test]
fn garbage_and_trailing_bytes_are_malformed_and_the_next_datagrams_are_not() {
    let reports = Reports {
        messages: 2,
        garbage: Some(1),
        trailing: Some(2),
        ..Reports::new(3)
    };
    let rules = r#"rule Hear agenda "Init" { at 0ms then
        require delivery Device -> *: "Block" times 4 within 3s;
        require delivery Device -> *: "MALFORMED" where body.field == "length" && body.byte == 1 && body.bytes == "deadbeef" times 1 within 3s;
        require delivery Device -> *: "MALFORMED" times 2 within 3s; }"#;
    let outcome = hear(&reports, rules);
    assert_eq!(
        story(&outcome),
        [
            "MALFORMED deadbeef length mismatch: it says 44478 bytes, but only 4 bytes are there",
            "2.1",
            "2.2",
            "MALFORMED 0700 after 2 messages: ran out of bytes: 16 bits needed, 8 left",
            "3.1",
            "3.2",
        ]
    );
}

/// Two kinds of packs for the tests: `single` (exactly one message in a datagram) and `asking` (requests and answers).
fn packs(label: &str) -> std::path::PathBuf {
    let dir = temp_dir(label);
    let block = "endian: big; bits: msb_first; transport: udp;";
    let single = format!(
        "protocol \"single\" {{ {block} message: M; }}\nmessage M {{ size: u8 @length_of(rest), data: bytes }}\n"
    );
    let asking = format!(
        "protocol \"asking\" {{ {block} request: Ask; response: Answer; pair by id; }}\n\
         message Ask {{ id: u8 @pairs, x: u8 }}\nmessage Answer {{ id: u8 @pairs, y: u8 }}\n"
    );
    write(&dir, "Protocols/single/protocol.awire", &single);
    write(&dir, "Protocols/asking/protocol.awire", &asking);
    dir
}

#[test]
fn a_datagram_of_exactly_one_message_may_be_empty_or_too_long() {
    let port = free_port();
    let mut early = |line: &str| {
        if line.contains("UUT ready") {
            for bytes in [&[1, 0xaa][..], &[], &[1, 0xbb, 7, 7], &[1, 0xcc]] {
                peer().0.send_to(bytes, ("127.0.0.1", port)).unwrap();
            }
        }
    };
    let rules = r#"rule Hear agenda "Init" { at 0ms then
        require delivery Device -> *: "M" times 3 within 3s;
        require delivery Device -> *: "MALFORMED" times 2 within 3s; }"#;
    let dir = packs("described-single");
    let listen = format!("listen: \"127.0.0.1:{port}\";");
    let outcome = try_run_saying(&dir, "single", &listen, rules, 4000, &mut early).unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    let came = delivered(&outcome, "Arena");
    let kinds: Vec<&str> = came.iter().map(|(kind, _, _)| kind.as_str()).collect();
    assert_eq!(kinds, ["M", "MALFORMED", "M", "MALFORMED", "M"]);
    assert!(came[1].2.contains("ran out of bytes"), "{}", came[1].2);
    assert_eq!(came[2].2, r#"{"data":"bb"}"#);
    assert_eq!(
        came[3].2,
        r#"{"bit":0,"byte":0,"bytes":"0707","field":"","length":2,"reason":"2 trailing bytes after the message"}"#
    );
}

#[test]
fn a_message_is_sent_as_one_datagram_from_the_address_that_arena_listens_on() {
    let ((unit, to), listen) = (peer(), free_port());
    let heard = std::thread::spawn(move || {
        let mut bytes = [0; 2048];
        let (size, from) = unit.recv_from(&mut bytes).unwrap();
        // The unit sends as well: what it says goes to `Arena`, not to the node that sent.
        unit.send_to(&datagrams(&Reports::new(1)).unwrap()[0], from)
            .unwrap();
        (bytes[..size].to_vec(), from.port())
    });
    let rules = format!(
        r#"rule Send agenda "Init" {{ at 0ms then emit Tester -> Device: "Block" payload {};
             require delivery Device -> *: "Block" times 1 within 20s; }}"#,
        block(1, 1)
    );
    let both = format!("url: \"udp://127.0.0.1:{to}\"; listen: \"udp://127.0.0.1:{listen}\";");
    let dir = temp_dir("described-send");
    let outcome = try_run(&dir, "report-stream", &both, &rules, 4000).unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    assert_eq!(delivered(&outcome, "Arena").len(), 1);
    let (bytes, from) = heard.join().unwrap();
    assert_eq!(bytes, datagrams(&Reports::new(1)).unwrap()[0]);
    assert_eq!(from, listen);
}

#[test]
fn a_unit_with_listen_alone_cannot_be_sent_to() {
    let dir = temp_dir("described-mute");
    let listen = format!("listen: \"udp://127.0.0.1:{}\";", free_port());
    let rules = r#"rule Send agenda "Init" { at 0ms then emit Tester -> Device: "Block" payload { "category": 1, "records": [] };
        expect delivery Device -> *: "Block" times 0 within 500ms; }"#;
    let outcome = try_run(&dir, "report-stream", &listen, rules, 1500).unwrap();
    assert_eq!(
        payloads(&outcome, "Device", "LIVE_ERROR"),
        [Value::from(
            "could not send Block to Device: it has no `url` to send to, only `listen`"
        )]
    );
}

#[test]
fn a_datagram_that_nothing_receives_is_a_remark_and_not_an_error() {
    let port = free_port();
    let url = format!("url: \"udp://127.0.0.1:{port}\";");
    let rules = r#"rule Send agenda "Init" { at 0ms then emit Tester -> Device: "Block" payload { "category": 1, "records": [] };
        expect delivery Device -> *: "Block" times 0 within 1s; }"#;
    let dir = temp_dir("described-nobody");
    let outcome = try_run(&dir, "report-stream", &url, rules, 1500).unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    let remark = format!("nothing receives at udp://127.0.0.1:{port}");
    assert_eq!(
        payloads(&outcome, "Device", "LOG"),
        [Value::from(remark.as_str())]
    );
}

#[test]
fn answers_pair_with_their_requests_in_any_order() {
    let (unit, port) = peer();
    let answers = std::thread::spawn(move || {
        let mut asked = Vec::new();
        for _ in 0..2 {
            let mut bytes = [0; 16];
            let (size, from) = unit.recv_from(&mut bytes).unwrap();
            assert_eq!(size, 2);
            asked.push((bytes[0], bytes[1], from));
        }
        unit.send_to(&[0xff], asked[0].2).unwrap();
        for (id, x, from) in asked.into_iter().rev() {
            unit.send_to(&[id, x + 1], from).unwrap();
        }
    });
    let rules = r#"rule Ask agenda "Init" { at 0ms then
        emit Tester -> Device: "Ask" payload { "x": 10 } as first;
        emit Other -> Device: "Ask" payload { "x": 20 } as second;
        require response first within 20s { type == "Answer"; body.y == 11; body.id == 1; };
        require response second within 20s { body.y == 21; body.id == 2; };
        require delivery Device -> *: "MALFORMED" times 1 within 20s; }"#;
    let dir = packs("described-asking");
    let url = format!("url: \"udp://127.0.0.1:{port}\";");
    let outcome = try_run(&dir, "asking", &url, rules, 4000).unwrap();
    answers.join().unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    assert_eq!(delivered(&outcome, "Tester")[0].1, Some(1));
}

#[test]
fn an_address_that_is_taken_is_an_error_before_anything_starts() {
    let (_held, port) = peer();
    let listen = format!("listen: \"udp://127.0.0.1:{port}\"; start: \"no-such-program\";");
    let dir = temp_dir("described-taken");
    let rules = r#"rule None agenda "Init" { at 0ms then expect that 1 == 1; }"#;
    let error = try_run(&dir, "report-stream", &listen, rules, 1000).unwrap_err();
    let LiveError::Listen(address, _) = &error else {
        panic!("{error}");
    };
    assert_eq!(*address, format!("udp://127.0.0.1:{port}"));
}

#[test]
#[cfg(unix)]
fn a_unit_that_arena_starts_is_told_the_address_and_heard_from_its_first_datagram() {
    let port = free_port();
    let program = described::program("reports-unit");
    // `${Device.url}` is the unit's own address; the one Arena listens on is written in both places.
    let properties = format!(
        "listen: \"udp://127.0.0.1:{port}\"; start: \"{} --to $TARGET --count 2\"; env {{ TARGET: \"127.0.0.1:{port}\"; }}",
        program.display()
    );
    let rules = r#"rule Hear agenda "Init" { at 0ms then require delivery Device -> *: "Block" times 2 within 20s; }"#;
    let dir = temp_dir("described-started");
    let outcome = try_run(&dir, "report-stream", &properties, rules, 4000).unwrap();
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    assert_eq!(story(&outcome), ["1.1", "2.1"]);
}
