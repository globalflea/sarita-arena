// Copyright (c) 2026 the Sarita project authors

//! Frames and reports in the forms the Swift tool writes: deterministic ids, Adler-32 checksums, JSON Lines with
//! Foundation's escaping (values recorded from the Swift runner), and the keys of `--report json`.

mod common;

use common::runs::{ms, run};
use sarita_arena::trace::Frame;

#[test]
fn frame_ids_derive_from_the_sequence_number_in_upper_case_hex() {
    assert_eq!(
        Frame::new(10, ms(0), "A", "X", "").id(),
        "00000000-0000-4000-8000-00000000000A"
    );
    assert_eq!(
        Frame::new(1 << 48, ms(0), "A", "X", "").id(),
        "00000000-0000-4000-8000-000000000000"
    );
}

#[test]
fn frames_carry_swifts_checksum_and_json_lines_form() {
    // Recorded from `sarita-arena-runner run ex02_ping_pong_broken.arena --trace`.
    let frame = Frame::new(1, ms(100), "Client", "PING", r#"{"seq":1}"#);
    assert_eq!(frame.checksum, 2_429_815_232);
    assert!(frame.is_valid_checksum());
    assert_eq!(
        frame.to_json_line(),
        r#"{"checksum":2429815232,"eventType":"PING","id":"00000000-0000-4000-8000-000000000001","payload":"{\"seq\":1}","sequenceID":1,"sourceNode":"Client","timestamp":{"microseconds":100000}}"#
    );
}

#[test]
fn json_lines_escape_text_as_foundation_does() {
    // Recorded from the Swift runner on tests/scenarios/p06_text.arena.
    let frame = Frame::new(
        1,
        ms(0),
        "Log",
        "LOG",
        "a/b \"q\" back\\slash tab\t nl\n é ✓ ctl\u{1} end",
    );
    assert_eq!(frame.checksum, 193_073_953);
    assert_eq!(
        frame.to_json_line(),
        "{\"checksum\":193073953,\"eventType\":\"LOG\",\"id\":\"00000000-0000-4000-8000-000000000001\",\"payload\":\"a\\/b \\\"q\\\" back\\\\slash tab\\t nl\\n é ✓ ctl\\u0001 end\",\"sequenceID\":1,\"sourceNode\":\"Log\",\"timestamp\":{\"microseconds\":0}}"
    );
}

#[test]
fn the_report_json_has_the_keys_of_swifts_report_json() {
    let (report, _) = run(
        "scenario \"S\" {\n  rule R { at 0ms then\n    assert(false, \"no\");\n  }\n}",
        ms(10),
    );
    let json = report.to_json();
    let keys: Vec<&str> = json
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "activeScene",
            "allBarriersSatisfied",
            "assertionFailures",
            "barrierFailures",
            "failures",
            "interrupted",
            "pendingChecks",
            "runtimeErrors",
            "scenario",
            "status",
            "totalEvents",
            "violations"
        ]
    );
    let failure = &json["failures"][0];
    let keys: Vec<&str> = failure
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "actual",
            "expected",
            "frames",
            "kind",
            "location",
            "message",
            "rule",
            "scene",
            "seed",
            "summary",
            "timeMicros"
        ]
    );
    assert_eq!(failure["location"]["line"], 3);
    assert_eq!(
        failure["summary"],
        "test.arena:3:5: assertion failed: no (expected false; actual evaluated to false)"
    );
    assert_eq!(json["status"], "FAILED");
    assert_eq!(json["assertionFailures"][0], "00:00:00.000: no");
}

#[test]
fn a_source_time_is_written_in_its_sorted_place_and_read_back_and_older_lines_still_load() {
    let plain = Frame::new(1, ms(100), "Client", "PING", r#"{"seq":1}"#);
    // No source time: the frame is the Swift one above, byte for byte.
    assert_eq!(plain.clone().with_source_time(None), plain);
    let stamped = plain.clone().with_source_time(Some(ms(98)));
    assert_ne!(stamped.checksum, plain.checksum);
    assert!(stamped.is_valid_checksum());
    assert_eq!(
        stamped.to_json_line(),
        format!(
            r#"{{"checksum":{},"eventType":"PING","id":"00000000-0000-4000-8000-000000000001","payload":"{{\"seq\":1}}","sequenceID":1,"sourceNode":"Client","sourceTime":{{"microseconds":98000}},"timestamp":{{"microseconds":100000}}}}"#,
            stamped.checksum
        )
    );
    let text = format!("{}\n{}", plain.to_json_line(), stamped.to_json_line());
    let read = sarita_arena::contract::read_frames(&text).unwrap();
    assert_eq!(read, vec![plain, stamped]);
    assert!(read.iter().all(Frame::is_valid_checksum));
}
