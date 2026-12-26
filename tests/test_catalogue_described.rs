// Copyright (c) 2026 the Sarita project authors

//! The catalogue of described protocols: the two packs of the workspace and the descriptions the codec is tested with.
//! What the catalogue says is what the codec takes: every message is built from it, encoded and decoded.

#[path = "common/catalogue.rs"]
mod form;

use std::path::{Path, PathBuf};

use form::{Build, at, body_of, entry, names, value};
use sarita_arena::contract::Catalogue;
use sarita_arena_wire::codec::{decode, encode_as};
use sarita_arena_wire::{Protocol, load, parse};
use serde_json::{Value as Json, json};

fn folder(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(name)
}

fn pack(name: &str) -> (Protocol, Json) {
    let file = folder("Protocols").join(name).join("protocol.awire");
    let protocol = load(&file).expect("a valid description");
    let catalogue = Catalogue::described(&protocol, None).to_json();
    (protocol, catalogue)
}

fn of(text: &str) -> Json {
    let protocol = parse("p", text).expect("a valid description");
    Catalogue::described(&protocol, None).to_json()
}

/// Encodes every entry with and without its optional fields, in every form of its choices. Returns how many bodies were
/// built, and why the others could not be.
fn round_trip(protocol: &Protocol) -> (usize, Vec<String>) {
    let catalogue = Catalogue::described(protocol, None).to_json();
    let (mut built, mut by_hand) = (0, Vec::new());
    for entry in catalogue["entries"].as_array().expect("entries") {
        let (ty, name) = (&entry["messageType"], &entry["name"]);
        let (ty, name) = (ty.as_str().expect("a type"), name.as_str().expect("a name"));
        for form in 0..5 {
            for optional in [true, false] {
                let body = match value(body_of(entry).expect("a body"), Build { optional, form }) {
                    Ok(body) => body,
                    Err(why) => {
                        by_hand.push(format!("{}/{name}: {why}", protocol.name));
                        continue;
                    }
                };
                let shown = format!("{}/{name}: {body}", protocol.name);
                let bytes = encode_as(protocol, ty, name, &body);
                let bytes = bytes.unwrap_or_else(|e| panic!("{shown}: {e}"));
                let read = decode(protocol, ty, &bytes);
                let read = read.unwrap_or_else(|e| panic!("{shown}: {e}"));
                if ty != name {
                    assert_eq!(read.message.as_deref(), Some(name), "{shown}");
                }
                built += 1;
            }
        }
    }
    by_hand.dedup();
    (built, by_hand)
}

#[test]
fn a_body_built_from_the_catalogue_encodes_for_every_message_of_the_packs() {
    for (name, entries) in [("modbus-tcp", 7), ("report-stream", 1)] {
        let (protocol, _) = pack(name);
        // Five forms, with and without the optional fields, and nothing left to write by hand.
        assert_eq!(round_trip(&protocol), (entries * 10, Vec::new()), "{name}");
    }
}

#[test]
fn it_encodes_for_every_construct_of_the_language_too() {
    let (mut built, mut by_hand, mut seen) = (0, Vec::new(), 0);
    let folder = folder("wire/tests/conformance");
    for file in std::fs::read_dir(folder).expect("the descriptions") {
        let file = file.expect("an entry").path().join("format.awire");
        if file.is_file() {
            let (some, others) = round_trip(&load(&file).expect("a valid description"));
            (built, seen) = (built + some, seen + 1);
            by_hand.extend(others);
        }
    }
    assert!(seen >= 30 && built >= 400, "{seen} files, {built} bodies");
    // A choice by the number of elements of an array is the one thing a form cannot offer.
    assert_eq!(by_hand.len(), 1, "{by_hand:?}");
    assert!(
        by_hand[0].starts_with("counts/Chosen: \"more\""),
        "{by_hand:?}"
    );
}

#[test]
fn requests_come_first_and_lead_to_the_answers() {
    let (_, catalogue) = pack("modbus-tcp");
    let ids: Vec<&Json> = catalogue["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .collect();
    let ids: Vec<&str> = ids.iter().filter_map(|e| e["id"].as_str()).collect();
    let answers = [
        "Response/ReadHoldingResponse",
        "Response/WriteSingle",
        "Response/Refusal",
        "Response",
    ];
    assert_eq!(
        ids[..3],
        [
            "Request/ReadHoldingRequest",
            "Request/WriteSingle",
            "Request"
        ]
    );
    assert_eq!(ids[3..], answers);
    let write = entry(&catalogue, "Request/WriteSingle");
    assert_eq!(
        (&write["direction"], &write["name"]),
        (&json!("request"), &json!("WriteSingle"))
    );
    let linked = write["answers"].as_array().expect("answers").iter();
    let linked: Vec<&str> = linked.filter_map(|a| a["entry"].as_str()).collect();
    assert_eq!(linked, answers);
    assert_eq!(entry(&catalogue, "Response/Refusal")["answers"], json!([]));
}

#[test]
fn the_message_decides_its_choice_and_the_fields_it_depends_on() {
    let (_, catalogue) = pack("modbus-tcp");
    let write = body_of(entry(&catalogue, "Request/WriteSingle")).expect("a body");
    assert_eq!(names(write), ["header", "function", "body"]);
    // One value fits: the codec knows it.
    let function = at(write, &["function"]);
    assert_eq!(
        (&function["default"], &function["required"]),
        (&json!(6), &json!(false))
    );
    let choice = json!({ "on": ["function"], "chosen": "WriteSingle", "others": ["ReadHoldingRequest", "bytes"] });
    assert_eq!(at(write, &["body"])["choice"], choice);
    assert_eq!(names(at(write, &["body"])), ["address", "value"]);
    // A range: one has to be chosen.
    let refusal = body_of(entry(&catalogue, "Response/Refusal")).expect("a body");
    let function = at(refusal, &["function"]);
    let ends = (
        &function["minimum"],
        &function["maximum"],
        &function["required"],
    );
    assert_eq!(ends, (&json!(128), &json!(255), &json!(true)));
    // The type itself has every form, with the values that select each.
    let whole = body_of(entry(&catalogue, "Request")).expect("a body");
    let forms = at(whole, &["body"])["choice"]["alternatives"].as_array();
    let forms = forms.expect("alternatives").iter();
    let forms: Vec<(&Json, &Json)> = forms.map(|form| (&form["name"], &form["set"])).collect();
    assert_eq!(
        forms,
        [
            (&json!("ReadHoldingRequest"), &json!({ "function": 3 })),
            (&json!("WriteSingle"), &json!({ "function": 6 })),
            (&json!("bytes"), &json!({ "function": 0 })),
        ]
    );
}

#[test]
fn derived_fields_are_shown_and_not_asked_for() {
    let (_, catalogue) = pack("modbus-tcp");
    let body = body_of(entry(&catalogue, "Request/WriteSingle")).expect("a body");
    let length = at(body, &["header", "length"]);
    assert_eq!(length["derived"], json!({ "kind": "length", "of": "rest" }));
    assert_eq!(length["required"], false);
    let constant = at(body, &["header", "protocol"]);
    assert_eq!(
        constant["derived"],
        json!({ "kind": "constant", "value": 0 })
    );
    let transaction = at(body, &["header", "transaction"]);
    assert_eq!(
        (&transaction["pairs"], &transaction["required"]),
        (&json!(true), &json!(false))
    );

    let sums = of(
        "protocol \"p\" { endian: big; bits: msb_first; transport: udp; message: M; }\n\
        message M { n: u8 @count_of(items), items: [u8], c: u16 @checksum(crc16_modbus, of: n..items) }",
    );
    let body = body_of(&sums["entries"][0]).expect("a body");
    assert_eq!(
        at(body, &["n"])["derived"],
        json!({ "kind": "count", "of": "items" })
    );
    assert_eq!(at(body, &["items"])["maxItems"], 255);
    let sum = json!({ "kind": "checksum", "algorithm": "crc16_modbus", "of": "n..items" });
    assert_eq!(at(body, &["c"])["derived"], sum);
}

#[test]
fn numbers_texts_and_presence_have_their_ranges_and_rules() {
    let (_, catalogue) = pack("report-stream");
    let block = body_of(entry(&catalogue, "Block")).expect("a body");
    let record = at(block, &["records", "[]"]);
    assert_eq!(record["path"], "records[]");
    let slots = [
        "source", "position", "status", "points", "quality", "code", "name", "extra",
    ];
    assert_eq!(names(record), slots);
    assert!(
        slots
            .iter()
            .all(|slot| at(record, &[slot])["required"] == false)
    );
    let lat = at(record, &["position", "lat"]);
    assert_eq!(
        (&lat["type"], &lat["unit"]),
        (&json!("number"), &json!("deg"))
    );
    assert_eq!(lat["path"], "records[].position.lat");
    assert_eq!(
        (&lat["minimum"], lat["required"].as_bool()),
        (&json!(-180.0), Some(true))
    );
    assert_eq!(lat["maximum"], json!(180.0 - 180.0 / 8_388_608.0));
    assert_eq!(lat["step"], json!(180.0 / 8_388_608.0));
    let kind = at(record, &["status", "kind"]);
    let values = json!([{ "value": "idle", "code": 0 }, { "value": "active", "code": 1 }]);
    assert_eq!((&kind["enum"], &kind["enumOpen"]), (&values, &json!(true)));
    assert_eq!((&kind["minimum"], &kind["maximum"]), (&json!(0), &json!(7)));
    // The second part of the chain is there when its fields are given.
    let confidence = at(record, &["status", "confidence"]);
    assert_eq!(
        (&confidence["part"], &confidence["required"]),
        (&json!(2), &json!(false))
    );
    assert_eq!(
        names(at(record, &["status"])),
        ["kind", "simulated", "confidence"]
    );
    assert_eq!(at(record, &["code", "value"])["pattern"], "^[0-7]{4}$");
    let text = at(record, &["name", "text"]);
    assert_eq!(text["pattern"], "^[A-Z 0-9]{8}$");
    assert_eq!(
        (&text["format"], &text["maxLength"]),
        (&json!("Sixbit"), &json!(8))
    );
    assert_eq!(at(record, &["extra", "data"])["format"], "hex");
}

#[test]
fn a_type_that_holds_itself_is_cut_and_a_filter_narrows() {
    let nested = of(
        "protocol \"p\" { endian: big; bits: msb_first; transport: udp; message: M; }\n\
        /// A tree.\nmessage M { size: u8 @length_of(self), inner: [M] }\nmessage Other { x: u8 }",
    );
    let body = body_of(&nested["entries"][0]).expect("a body");
    let item = at(body, &["inner", "[]"]);
    assert_eq!(
        (&item["raw"], &item["recursive"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(nested["entries"][0]["summary"], "A tree.");
    assert_eq!(nested["entries"][1]["direction"], "part");
    let (protocol, _) = pack("modbus-tcp");
    let found = Catalogue::described(&protocol, Some("refus")).to_json();
    assert_eq!(
        (&found["total"], &found["entries"][0]["name"]),
        (&json!(1), &json!("Refusal"))
    );
}
