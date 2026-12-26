// Copyright (c) 2026 the Sarita project authors

//! The codec: each error names the field, the place and the reason; no input panics.

mod common;

use common::valid;
use sarita_arena_wire::Protocol;
use sarita_arena_wire::codec::{DecodeReason, EncodeReason, decode, encode};
use serde_json::{Value, json};

/// Decoding fails at this field, byte and bit, with a reason that says `text`.
fn refuses(p: &Protocol, bytes: &[u8], path: &str, at: (usize, usize), text: &str) {
    let error = decode(p, "M", bytes).expect_err("an error");
    assert_eq!(
        (error.path.as_str(), error.byte, error.bit),
        (path, at.0, at.1),
        "{error}"
    );
    assert!(
        error.to_string().contains(text),
        "'{text}' not in '{error}'"
    );
}

/// Encoding fails at this field for this reason.
fn rejects(p: &Protocol, value: &Value, path: &str, reason: &EncodeReason) {
    let error = encode(p, "M", value).expect_err("an error");
    assert_eq!((error.path.as_str(), &error.reason), (path, reason));
}

#[test]
fn decoding_runs_out_of_bytes() {
    let p = valid("struct Point { x: u4, y: u12 } message M { a: u8, items: [Point; 2] }");
    refuses(
        &p,
        &[1, 2, 3, 4],
        "items[1].y",
        (3, 4),
        "12 bits needed, 4 left",
    );
    refuses(&p, &[], "a", (0, 0), "ran out of bytes");
}

#[test]
fn decoding_finds_wrong_constants_values_and_ends() {
    let p = valid("message M { a: u4, k: u4 = 5, t: text(2) }");
    refuses(&p, b"\x16ab", "k", (0, 4), "expected 5, found 6");
    refuses(&p, b"\x15a\xff", "t", (2, 0), "value out of range");
    refuses(&p, b"\x15abcd", "", (3, 0), "2 trailing bytes");
}

#[test]
fn decoding_finds_wrong_counts() {
    let p = valid("message M { _: u8, n: u8 @count_of(items), items: [u16] }");
    refuses(
        &p,
        &[0, 3, 0, 1, 0, 2],
        "n",
        (1, 0),
        "it says 3 elements, but the bytes end in element 2",
    );
    refuses(
        &p,
        &[0, 1, 0, 1, 0, 2],
        "n",
        (1, 0),
        "it says 1 elements, but 2 bytes follow",
    );
}

#[test]
fn decoding_finds_wrong_lengths() {
    let p = valid("message M { len: u8 @length_of(self), x: u16 }");
    refuses(
        &p,
        &[4, 0, 0],
        "len",
        (0, 0),
        "it says 4 bytes, but only 3 bytes are there",
    );
    refuses(
        &p,
        &[2, 0, 0],
        "len",
        (0, 0),
        "it says 2 bytes, but 3 bytes are there",
    );
    refuses(&p, &[0, 0, 0], "len", (0, 0), "length mismatch");
    let p = valid("message M { a: u8, len: u8 @length_of(rest), data: bytes }");
    refuses(
        &p,
        &[0, 1, 0, 0],
        "len",
        (1, 0),
        "it says 1 bytes, but 2 bytes are there",
    );
    refuses(&p, &[0, 3, 0, 0], "len", (1, 0), "only 2 bytes");
    let p = valid(
        "struct Item { len: u8 @length_of(x), x: u16 } message M { items: [Item; 2], tail: bytes }",
    );
    refuses(
        &p,
        &[2, 0, 0, 3, 0, 0, 9],
        "items[1].len",
        (3, 0),
        "ends 1 bytes earlier",
    );
    refuses(
        &p,
        &[2, 0, 0, 1, 0, 0, 9],
        "items[1].len",
        (3, 0),
        "`items[1].x` does not fit",
    );
}

#[test]
fn an_overridden_length_is_reported_when_decoded() {
    let p = valid("message M { len: u32 @length_of(rest), items: [u8] }");
    let bytes = encode(&p, "M", &json!({"len": 4_000_000_000u32, "items": [1]})).unwrap();
    refuses(&p, &bytes, "len", (0, 0), "it says 4000000000 bytes");
}

#[test]
fn encoding_names_the_field_and_the_reason() {
    let p = valid(
        "struct Point { x: i5, _: u3 }
         message M { items: [Point; 1], kind: u8 enum { idle = 0 }, k: u8 = 1, b: bytes(1), t: text(1), f: f32,
                     n: u2 @count_of(rest), _: u6, rest: [u8] }",
    );
    let good =
        json!({"items": [{"x": 1}], "kind": "idle", "b": "00", "t": "a", "f": 1, "rest": []});
    assert!(encode(&p, "M", &good).is_ok());
    let with = |name: &str, value: Value| {
        let mut changed = good.clone();
        changed[name] = value;
        changed
    };
    let misfit = |value: &str, ty: &str| EncodeReason::DoesNotFit {
        value: value.into(),
        ty: ty.into(),
    };
    let kind = |expected, found| EncodeReason::WrongKind { expected, found };
    rejects(
        &p,
        &with("items", json!([{}])),
        "items[0].x",
        &EncodeReason::Missing,
    );
    rejects(
        &p,
        &with("items", json!([{"x": 16}])),
        "items[0].x",
        &misfit("16", "i5"),
    );
    rejects(
        &p,
        &with("items", json!([{"x": 1.5}])),
        "items[0].x",
        &misfit("1.5", "i5"),
    );
    rejects(
        &p,
        &with("items", json!([{"x": true}])),
        "items[0].x",
        &kind("a whole number", "true or false"),
    );
    rejects(
        &p,
        &with("items", json!([3])),
        "items[0]",
        &kind("an object", "a number"),
    );
    let none = EncodeReason::WrongSize {
        expected: 1,
        found: 0,
    };
    rejects(&p, &with("items", json!([])), "items", &none);
    rejects(&p, &with("b", json!("")), "b", &none);
    rejects(&p, &with("t", json!("")), "t", &none);
    rejects(
        &p,
        &with("kind", json!("busy")),
        "kind",
        &EncodeReason::UnknownName("busy".into()),
    );
    rejects(
        &p,
        &with("k", json!(2)),
        "k",
        &EncodeReason::Constant("1".into()),
    );
    rejects(
        &p,
        &with("odd name", json!(2)),
        "[\"odd name\"]",
        &EncodeReason::NoSuchField,
    );
    rejects(
        &p,
        &with("rest", json!([1, 2, 3, 4])),
        "n",
        &misfit("4", "u2"),
    );
    rejects(&p, &with("f", json!(1e300)), "f", &misfit("1e+300", "f32"));
    for (name, value) in [("b", "0"), ("b", "zz"), ("t", "é")] {
        let error = encode(&p, "M", &with(name, json!(value))).unwrap_err();
        assert!(
            matches!(error.reason, EncodeReason::Malformed(_)),
            "{error}"
        );
        assert_eq!(error.path, name);
    }
    let p = valid("message M { len: u4 @length_of(data), _: u4, data: bytes }");
    rejects(
        &p,
        &json!({"data": "00".repeat(16)}),
        "len",
        &misfit("16", "u4"),
    );
}

#[test]
fn types_that_cannot_be_used() {
    let p = valid("struct Half { a: u4 } message M { a: Half, b: Half }");
    let reason = decode(&p, "Other", &[0]).unwrap_err().reason;
    assert_eq!(reason, DecodeReason::NoSuchType("Other".into()));
    assert_eq!(
        decode(&p, "Half", &[0]).unwrap_err().reason,
        DecodeReason::NotWhole
    );
    let error = encode(&p, "Half", &json!({"a": 1})).unwrap_err();
    assert_eq!(error.reason, EncodeReason::NotWhole);
}

#[test]
fn hostile_messages_end_in_errors() {
    // A few bytes that ask for very many values of no size.
    let p = valid("struct Empty {} message M { n: u64 @count_of(items), items: [Empty] }");
    refuses(
        &p,
        &[0xff; 8],
        &format!("items[{}]", 65536 + 64),
        (8, 0),
        "too large",
    );
    // Nesting as deep as the message is long.
    let p =
        valid("struct Node { len: u16 @length_of(next), next: [Node] } message M { root: Node }");
    let mut bytes = Vec::new();
    for left in (0..500u16).rev() {
        bytes.extend((left * 2).to_be_bytes());
    }
    let error = decode(&p, "M", &bytes).unwrap_err();
    assert!(matches!(error.reason, DecodeReason::TooLarge(_)), "{error}");
    let mut value = json!({"next": []});
    for _ in 0..100 {
        value = json!({"next": [value]});
    }
    let error = encode(&p, "M", &json!({"root": value})).unwrap_err();
    assert!(matches!(error.reason, EncodeReason::TooLarge(_)), "{error}");
}

#[test]
fn random_bytes_never_panic_and_round_trip_when_valid() {
    let types = [
        "message M { a: u3, b: i13, on: bool, c: u7, x: f32, d: bytes }",
        "struct Item { len: u4 @length_of(self), k: u4 enum { one = 1 }, d: bytes } message M { items: [Item] }",
        "struct Item { n: u2 @count_of(v), a: u6, v: [i8] } message M { n: u3 @count_of(items), b: u5, items: [Item], t: [u16] }",
        "struct Node { len: u8 @length_of(next), next: [Node] } message M { all: [Node] }",
        "message M { k: u2, _: bool, a: bool, _: u4, b: match k { 0 => bytes(1), 1..=2 => C, _ => N } }
         chain C { part { x: u7 } part { y: u7 } } struct N { x: u8, d: bytes }",
        "message M { all: [R] } struct R { presence(bits: 7, extended) { 1 => a: u8, 2 => s: i16 @scale(3 / 7), 9 => t: text(1, utf8) } }",
        "message M { a: u8, d: bytes, c: u8 @checksum(xor8, of: a..d) }",
        "message M { len: u8 @length_of(a..b), a: u4, k: bool = true, c: u3, b: [f64], t: text(1), e: bytes }",
    ];
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for declarations in types {
        let p = valid(declarations);
        let mut decoded = 0;
        for _ in 0..4000 {
            let length = next() % 14;
            // Small numbers half of the time, so that counts and lengths are often right.
            let mask = if next() % 2 == 0 { 0xff } else { 0x3b };
            let bytes: Vec<u8> = (0..length).map(|_| (next() >> 24) as u8 & mask).collect();
            if let Ok(found) = decode(&p, "M", &bytes) {
                let value = found.value;
                if !found.notes.is_empty() {
                    continue; // what a note is about does not encode back
                }
                decoded += 1;
                assert_eq!(encode(&p, "M", &value).unwrap(), bytes, "{value}");
            }
        }
        assert!(
            decoded > 20,
            "only {decoded} valid messages for {declarations}"
        );
    }
}
