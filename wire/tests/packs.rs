// Copyright (c) 2026 the Sarita project authors

//! The two worked examples under `Protocols/`: they are valid, they are the text of the design note, and the JSON of
//! the model has the documented shape.

mod common;
#[path = "../../tests/common/needs.rs"]
mod needs;

use std::path::PathBuf;

use common::UDP;
use needs::{DESIGN, needs};
use sarita_arena_wire::{Protocol, load, parse};
use serde_json::json;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn pack(name: &str) -> Protocol {
    let file = root().join("Protocols").join(name).join("protocol.awire");
    load(&file).unwrap_or_else(|failure| panic!("{failure}"))
}

#[test]
fn both_worked_examples_are_valid() {
    let sizes = |protocol: &Protocol| {
        let types = protocol.types.iter();
        types
            .filter_map(|t| Some((t.name.clone(), t.size_bits?)))
            .collect::<Vec<_>>()
    };
    let owned = |sizes: &[(&str, u64)]| {
        sizes
            .iter()
            .map(|(n, s)| ((*n).to_owned(), *s))
            .collect::<Vec<_>>()
    };
    let request = pack("modbus-tcp");
    assert_eq!(request.name, "modbus-tcp");
    // Counted by hand.
    assert_eq!(
        sizes(&request),
        owned(&[
            ("Header", 56),
            ("ReadHoldingRequest", 32),
            ("WriteSingle", 32),
            ("Refusal", 8)
        ])
    );
    let stream = pack("report-stream");
    assert_eq!(
        sizes(&stream),
        owned(&[
            ("SourceId", 16),
            ("Position", 48),
            ("Point", 32),
            ("Code", 16),
            ("Name", 48)
        ])
    );
}

#[test]
fn the_packs_are_the_design_notes_examples() {
    if !needs(DESIGN) {
        return;
    }
    let note = root().join("Docs/Design/16_MESSAGE_FORMAT_DSL.md");
    let note = std::fs::read_to_string(note).expect("the design note");
    for (heading, pack) in [("## 8. ", "modbus-tcp"), ("## 9. ", "report-stream")] {
        let section = note.split_once(heading).expect("the section").1;
        let block = section.split("```\n").nth(1).expect("a code block");
        let file = root().join("Protocols").join(pack).join("protocol.awire");
        let file = std::fs::read_to_string(file).expect("the pack");
        assert!(
            file.ends_with(block),
            "{pack} differs from section {heading}"
        );
    }
}

#[test]
fn the_model_is_written_as_documented_json() {
    let text = format!(
        "{UDP}/// A message.\nmessage M {{ n: u8 @length_of(rest), _: u4, k: u4 enum {{ on = 1 }},\n\
         presence(bits: 7, extended) {{ 2 => p: i16 @scale(1 / 128) @unit(\"m\") }}\n\
         b: match k {{ 1 => [u8; 2], _ => bytes }} }}\n\
         encoding E {{ 1..=2 => 'a'..='b' }}"
    );
    let protocol = parse("t.awire", &text).unwrap_or_else(|e| panic!("{e}"));
    let at = |line: usize, column: usize| json!({ "file": 0, "line": line, "column": column });
    let expected = json!({
        "name": "p", "at": at(1, 10), "endian": "big", "bits": "msb_first", "transport": "udp",
        "message": "M", "repeated": false, "files": ["t.awire"],
        "types": [{
            "name": "M", "kind": "message", "documentation": "A message.", "at": at(3, 9),
            "members": [
                { "field": { "name": "n", "at": at(3, 13), "type": { "kind": "unsigned", "bits": 8 },
                    "derived": { "kind": "length", "of": "rest" } } },
                { "field": { "name": null, "at": at(3, 37), "type": { "kind": "unsigned", "bits": 4 } } },
                { "field": { "name": "k", "at": at(3, 44), "type": { "kind": "unsigned", "bits": 4 },
                    "enumeration": [{ "name": "on", "value": 1 }] } },
                { "presence": { "at": at(4, 1), "bits": 7, "extended": true, "slots": [
                    { "slot": 2, "field": { "name": "p", "at": at(4, 36), "type": { "kind": "signed", "bits": 16 },
                        "scale": { "numerator": 1, "denominator": 128 }, "unit": "m" } }] } },
                { "field": { "name": "b", "at": at(5, 1), "type": { "kind": "match", "on": ["k"], "arms": [
                    { "at": at(5, 14), "patterns": [{ "from": 1, "to": 1 }],
                      "type": { "kind": "array", "element": { "kind": "unsigned", "bits": 8 }, "count": 2 } },
                    { "at": at(5, 28), "patterns": [null], "type": { "kind": "bytes" } }] } } },
            ],
        }],
        "encodings": [{ "name": "E", "at": at(6, 10), "bits": 2,
            "codes": [{ "from": 1, "to": 2, "firstCharacter": "a" }] }],
    });
    assert_eq!(protocol.to_json(), expected);
}

#[test]
fn the_json_of_the_packs_names_every_kind_of_thing() {
    let request = pack("modbus-tcp").to_json();
    assert_eq!(request["request"], "Request");
    assert_eq!(request["pairBy"], "transaction");
    let header = &request["types"][0]["members"];
    assert_eq!(header[0]["field"]["pairs"], true);
    assert_eq!(header[1]["field"]["constant"], 0);
    let stream = pack("report-stream").to_json();
    assert_eq!(stream["repeated"], true);
    let kinds: Vec<&str> = stream["types"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t["kind"].as_str())
        .collect();
    assert_eq!(kinds.iter().filter(|k| **k == "chain").count(), 1);
    let code = &stream["types"][8]["members"][1]["field"];
    assert_eq!(code["digits"], json!({ "base": 8, "count": 4 }));
}
