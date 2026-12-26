// Copyright (c) 2026 the Sarita project authors

//! Taking messages off a byte stream: where one ends, from the bytes that are there; and the field that pairs an answer
//! with its request. (Many descriptions at every length: `generated.rs`.)

mod common;

use std::path::Path;

use common::{TCP, streams};
use sarita_arena_wire::codec::{DecodeReason, First, decode_first};
use sarita_arena_wire::model::Type;
use sarita_arena_wire::{Protocol, load, parse};

fn modbus() -> Protocol {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../Protocols");
    load(&root.join("modbus-tcp/protocol.awire")).unwrap_or_else(|e| panic!("{e}"))
}

/// A description over TCP whose message `M` has these members.
fn message(members: &str) -> Protocol {
    let text = format!("{TCP}message M {{ {members} }}\nstruct P {{ a: u8, b: u8 }}\n");
    parse("t.awire", &text).unwrap_or_else(|e| panic!("{text}\n{e}"))
}

fn needed(protocol: &Protocol, ty: &str, bytes: &[u8]) -> usize {
    match decode_first(protocol, ty, bytes) {
        Ok(First::Partial { needed }) => needed,
        other => panic!("{bytes:02x?}: {other:?}"),
    }
}

#[test]
fn every_way_to_tell_the_end_is_followed() {
    for (members, bytes) in [
        ("x: u32", &[1, 2, 3, 4][..]),
        ("n: u8 @length_of(self), x: bytes", &[3, 0xaa, 0xbb]),
        ("n: u8 @length_of(rest), x: bytes", &[2, 0xaa, 0xbb]),
        ("n: u8 @length_of(x), x: bytes, y: u16", &[1, 0xaa, 1, 2]),
        ("n: u8 @length_of(x..y), x: bytes, y: u16", &[3, 0xaa, 1, 2]),
        ("n: u8 @count_of(x), x: [P], y: u8", &[2, 1, 2, 3, 4, 5]),
        ("n: u8 @count_of(x), x: [P], y: u8", &[0, 5]),
    ] {
        streams(&message(members), "M", bytes).unwrap_or_else(|e| panic!("{members}: {e}"));
    }
}

#[test]
fn a_request_says_how_much_it_needs_as_soon_as_its_length_is_there() {
    let protocol = modbus();
    let bytes = [1, 2, 0, 0, 0, 6, 17, 3, 0, 100, 0, 2];
    streams(&protocol, "Request", &bytes).unwrap();
    assert_eq!(needed(&protocol, "Request", &[]), 2);
    assert_eq!(needed(&protocol, "Request", &bytes[..5]), 6);
    assert_eq!(needed(&protocol, "Request", &bytes[..6]), 12);
    // Also when it is far more than anyone would wait for.
    assert_eq!(
        needed(&protocol, "Request", &[0, 0, 0, 0, 0xff, 0xff]),
        65_541
    );
    let wide = message("n: u64 @length_of(rest), x: bytes");
    assert!(needed(&wide, "M", &[0xff; 8]) > usize::MAX / 16);
}

#[test]
fn bytes_that_are_wrong_are_refused_before_the_message_is_whole() {
    let error = decode_first(&modbus(), "Response", &[0, 1, 0xde, 0xad]).unwrap_err();
    assert_eq!(error.path, "header.protocol");
    assert_eq!((error.byte, error.bit), (2, 0));
    assert!(matches!(error.reason, DecodeReason::Constant { .. }));
    // A length that ends the message before its fixed fields do.
    let error = decode_first(&modbus(), "Response", &[0, 1, 0, 0, 0, 0, 9, 9]).unwrap_err();
    assert_eq!(error.path, "header.unit");
    assert_eq!(error.reason, DecodeReason::RanOut { needed: 8, left: 0 });
    let error = decode_first(&modbus(), "Nothing", &[]).unwrap_err();
    assert_eq!(error.reason, DecodeReason::NoSuchType("Nothing".into()));
}

#[test]
fn the_pairing_field_is_found_in_the_struct_that_holds_it() {
    let protocol = modbus();
    for ty in ["Request", "Response"] {
        let pairing = protocol.pairing(ty).unwrap();
        assert_eq!(pairing.path, ["header", "transaction"]);
        assert_eq!(pairing.field.ty, Type::Unsigned(16));
    }
    assert_eq!(protocol.pairing("Refusal"), None);
    assert_eq!(message("x: u8").pairing("M"), None);
}
