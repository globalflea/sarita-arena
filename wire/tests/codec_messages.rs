// Copyright (c) 2026 the Sarita project authors

//! The codec: choices, the message that was chosen, and the two packs from end to end.

mod common;

use std::path::Path;

use common::valid;
use sarita_arena_wire::codec::{EncodeReason, decode, encode, encode_as};
use sarita_arena_wire::{Protocol, load};
use serde_json::{Value, json};

fn pack(name: &str) -> Protocol {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../Protocols");
    load(&root.join(name).join("protocol.awire")).unwrap_or_else(|e| panic!("{e}"))
}

/// The value is these bytes both ways, and the bytes are this message.
fn both(p: &Protocol, ty: &str, message: Option<&str>, value: &Value, bytes: &[u8]) {
    let encoded = encode(p, ty, value).unwrap_or_else(|e| panic!("{value}: {e}"));
    assert_eq!(encoded, bytes, "encoding {value}");
    let decoded = decode(p, ty, bytes).unwrap_or_else(|e| panic!("{bytes:02x?}: {e}"));
    assert_eq!(&decoded.value, value);
    assert_eq!(decoded.message.as_deref(), message);
    assert_eq!(decoded.notes, []);
}

#[test]
fn every_message_of_the_request_and_answer_pack() {
    let p = pack("modbus-tcp");
    let whole = |function: u8, body: Value| json!({"header": {"transaction": 258, "unit": 17}, "function": function, "body": body});
    for (ty, message, function, body, tail) in [
        (
            "Request",
            Some("ReadHoldingRequest"),
            3,
            json!({"address": 100, "quantity": 2}),
            vec![0, 100, 0, 2],
        ),
        (
            "Request",
            Some("WriteSingle"),
            6,
            json!({"address": 1, "value": 0xabcd}),
            vec![0, 1, 0xab, 0xcd],
        ),
        ("Request", None, 0x2b, json!("0e01"), vec![0x0e, 1]),
        (
            "Response",
            Some("ReadHoldingResponse"),
            3,
            json!({"values": [7, 513]}),
            vec![4, 0, 7, 2, 1],
        ),
        (
            "Response",
            Some("WriteSingle"),
            6,
            json!({"address": 1, "value": 3}),
            vec![0, 1, 0, 3],
        ),
        (
            "Response",
            Some("Refusal"),
            0x83,
            json!({"code": "illegal_address"}),
            vec![2],
        ),
        ("Response", None, 0x2b, json!(""), vec![]),
    ] {
        let length = tail.len() as u8 + 2;
        let mut bytes = vec![1, 2, 0, 0, 0, length, 17, function];
        bytes.extend(tail);
        let value = whole(function, body);
        both(&p, ty, message, &value, &bytes);
        // By the message's name alone, where its arm has one value.
        if let Some(message) = message.filter(|m| *m != "Refusal") {
            let mut unsaid = value.clone();
            unsaid
                .as_object_mut()
                .expect("an object")
                .remove("function");
            assert_eq!(encode_as(&p, ty, message, &unsaid).unwrap(), bytes);
        }
    }
}

#[test]
fn a_message_may_contradict_the_field_that_decides() {
    let p = pack("modbus-tcp");
    let header = json!({"transaction": 1, "unit": 1});
    let body = json!({"code": 1});
    let value = json!({"header": header, "function": 0x90, "body": body});
    let bytes = encode_as(&p, "Response", "Refusal", &value).unwrap();
    assert_eq!(bytes, [0, 1, 0, 0, 0, 3, 1, 0x90, 1]);
    let value = json!({"header": header, "function": 6, "body": body});
    let bytes = encode_as(&p, "Response", "Refusal", &value).unwrap();
    assert_eq!(bytes, [0, 1, 0, 0, 0, 3, 1, 6, 1]);
    let error = decode(&p, "Response", &bytes).unwrap_err();
    assert_eq!((error.path.as_str(), error.byte), ("body.address", 8));
    let mut long = value.clone();
    long["header"]["length"] = json!(9);
    let bytes = encode_as(&p, "Response", "Refusal", &long).unwrap();
    let error = decode(&p, "Response", &bytes).unwrap_err();
    assert_eq!((error.path.as_str(), error.byte), ("header.length", 4));
}

#[test]
fn what_decides_is_needed() {
    let p = pack("modbus-tcp");
    let value = json!({"header": {"transaction": 1, "unit": 1}, "body": {"code": 1}});
    for error in [
        encode(&p, "Response", &value).unwrap_err(),
        encode_as(&p, "Response", "Refusal", &value).unwrap_err(),
    ] {
        assert_eq!(error.path, "function");
        assert!(matches!(error.reason, EncodeReason::Selector(_)), "{error}");
    }
    let mut value = value.clone();
    value["function"] = json!(0x83);
    let error = encode_as(&p, "Response", "Nothing", &value).unwrap_err();
    let holds = ["ReadHoldingResponse", "WriteSingle", "Refusal"];
    let expected = EncodeReason::NoSuchMessage {
        name: "Nothing".into(),
        ty: "Response".into(),
        holds: holds.map(String::from).into(),
    };
    assert_eq!(error.reason, expected);
}

#[test]
fn choices_by_several_fields_names_and_flags() {
    let p = valid(
        "message M { kind: u7 enum { one = 1, two = 2 }, on: bool, body: match (kind, on) {
             (1, true) => A, (1, false) => u8, (2..=5, true) => bytes(2) } }
         message A { x: i8 }",
    );
    both(
        &p,
        "M",
        Some("A"),
        &json!({"kind": "one", "on": true, "body": {"x": -1}}),
        &[3, 0xff],
    );
    both(
        &p,
        "M",
        Some("M"),
        &json!({"kind": "one", "on": false, "body": 9}),
        &[2, 9],
    );
    both(
        &p,
        "M",
        Some("M"),
        &json!({"kind": 5, "on": true, "body": "0102"}),
        &[11, 1, 2],
    );
    let named = encode_as(&p, "M", "A", &json!({"body": {"x": 1}}));
    assert_eq!(named.unwrap(), [3, 1]);
    let error = decode(&p, "M", &[0, 0, 4, 9]).unwrap_err();
    assert_eq!(
        error.to_string(),
        "`body`: byte 1, bit 0: no matching arm: `kind` is 0, `on` is 0"
    );
    let error = encode(&p, "M", &json!({"kind": "two", "on": false, "body": 1})).unwrap_err();
    assert_eq!(
        error.to_string(),
        "`body`: no matching arm: `kind` is 2, `on` is 0"
    );
}

#[test]
fn a_block_of_the_one_way_pack() {
    let p = pack("report-stream");
    let bytes = [
        &[48, 0, 56][..],                      // category, length
        &[0b1111_1111, 0b1000_0000],           // slots 1 to 7, then 8
        &[1, 2],                               // source
        &[0x40, 0, 0, 0xc0, 0, 0],             // position
        &[0b0011_0001, 0b1010_0000],           // status: two parts
        &[2, 0, 128, 0xff, 0x80, 0, 0, 0, 1],  // points
        &[0b1100_0000, 5, 1, 0],               // quality
        &[0x0a, 0x7f],                         // code 5177
        &[0x04, 0x20, 0xf1, 0xcb, 0x38, 0x20], // "ABC123  "
        &[3, 0xaa, 0xbb],                      // extra
        &[0b1000_0000, 3, 4],                  // a second record
        &[0b0010_0000, 0],                     // a third: status with one part
        &[0b0010_0000, 1, 0],                  // a fourth: status with an empty second part
        &[0b0001_0000, 0],                     // no points
        &[0b0100_0000, 0, 0, 0, 0, 0, 1],
    ]
    .concat();
    let mut bytes = bytes;
    bytes[2] = bytes.len() as u8;
    let step = 180.0 / 8_388_608.0;
    let value = json!({"category": 48, "records": [
        {
            "source": {"area": 1, "unit": 2},
            "position": {"lat": 90.0, "lon": -90.0},
            "status": {"kind": "active", "simulated": true, "confidence": 10},
            "points": {"items": [{"x": 1.0, "y": -1.0}, {"x": 0.0, "y": 0.0078125}]},
            "quality": {"accuracy": 5, "age": 2.0},
            "code": {"value": "5177"},
            "name": {"text": "ABC123  "},
            "extra": {"data": "aabb"},
        },
        {"source": {"area": 3, "unit": 4}},
        {"status": {"kind": "idle", "simulated": false}},
        {"status": {"kind": "idle", "simulated": false, "confidence": 0}},
        {"points": {"items": []}},
        {"position": {"lat": 0.0, "lon": step}},
    ]});
    both(&p, "Block", Some("Block"), &value, &bytes);
}
