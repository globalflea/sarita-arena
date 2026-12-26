// Copyright (c) 2026 the Sarita project authors

//! The codec: notes, scaled values, digits, texts, checksums, trailers, presence maps and chains.

mod common;

use common::{TCP, valid};
use sarita_arena_wire::codec::{decode, encode};
use sarita_arena_wire::{Protocol, parse};
use serde_json::{Value, json};

/// The value is these bytes both ways, without a note.
fn both(p: &Protocol, value: &Value, bytes: &[u8]) {
    let encoded = encode(p, "M", value).unwrap_or_else(|e| panic!("{value}: {e}"));
    assert_eq!(encoded, bytes, "encoding {value}");
    let decoded = decode(p, "M", bytes).unwrap_or_else(|e| panic!("{bytes:02x?}: {e}"));
    assert_eq!((&decoded.value, decoded.notes), (value, vec![]));
}

/// Decoding fails with this text.
fn refuses(p: &Protocol, bytes: &[u8], text: &str) {
    assert_eq!(
        decode(p, "M", bytes).expect_err("an error").to_string(),
        text
    );
}

/// Encoding fails with this text.
fn rejects(p: &Protocol, value: &Value, text: &str) {
    assert_eq!(
        encode(p, "M", value).expect_err("an error").to_string(),
        text
    );
}

fn notes(p: &Protocol, bytes: &[u8]) -> Vec<String> {
    let decoded = decode(p, "M", bytes).unwrap_or_else(|e| panic!("{bytes:02x?}: {e}"));
    decoded.notes.iter().map(ToString::to_string).collect()
}

#[test]
fn spares_that_are_not_zero_are_noted() {
    let p = valid("struct S { a: u4, _: u3, _: bool } message M { s: [S; 2], _: bytes(2) }");
    assert_eq!(notes(&p, &[0x10, 0x20, 0, 0]), [""; 0]);
    assert_eq!(
        notes(&p, &[0x10, 0x25, 0, 7]),
        [
            "`s[1]._`: byte 1, bit 4: a spare is not zero: 2",
            "`s[1]._`: byte 1, bit 7: a spare is not zero: true",
            "`_`: byte 2, bit 0: a spare is not zero: \"0007\"",
        ]
    );
}

#[test]
fn scaled_values() {
    let p = valid(
        "message M { a: i16 @scale(1 / 128), b: u8 @offset(-40), c: u8 @scale(1 / 10) @offset(1 / 2), d: i8 @scale(5), e: i8 @scale(5) }",
    );
    let value = json!({"a": -1.5, "b": -30, "c": 0.8, "d": -5, "e": 635});
    both(&p, &value, &[0xff, 0x40, 10, 3, 0xff, 127]);
    let mut other = value.clone();
    other["c"] = json!(0.76); // 2.6 steps
    other["d"] = json!(-7);
    other["e"] = json!(8);
    assert_eq!(
        encode(&p, "M", &other).unwrap(),
        [0xff, 0x40, 10, 3, 0xff, 2],
        "the nearest raw values"
    );
    other["b"] = json!(300);
    let misfit = "`b`: 300 needs the raw value 340 (offset -40), which does not fit u8; the field holds -40 to 215";
    rejects(&p, &other, misfit);
    other["b"] = json!("1");
    rejects(
        &p,
        &other,
        "`b`: wrong kind: expected a number, found a string",
    );
}

#[test]
fn every_scaled_value_encodes_back() {
    for (ty, bytes) in [
        ("i24 @scale(180 / 2^23)", 3),
        ("u16 @scale(1 / 10) @offset(-273 - 3 / 20)", 2),
        ("i48 @scale(-7 / 3)", 6),
    ] {
        let p = valid(&format!("message M {{ x: {ty} }}"));
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..5000 {
            state = state.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(11);
            let raw = &state.to_be_bytes()[..bytes];
            let decoded = decode(&p, "M", raw).unwrap();
            assert_eq!(decoded.notes, [], "{ty}");
            assert_eq!(encode(&p, "M", &decoded.value).unwrap(), raw, "{ty}");
        }
    }
}

#[test]
fn digits() {
    let p = valid(
        "message M { a: u12 @digits(octal, 4), b: u8 @digits(hex, 2), c: u4 @digits(binary, 4) }",
    );
    both(
        &p,
        &json!({"a": "0713", "b": "0f", "c": "0101"}),
        &[0x1c, 0xb0, 0xf5],
    );
    let wrong = json!({"a": "0718", "b": "0f", "c": "0101"});
    rejects(&p, &wrong, "`a`: expected 4 digits in base 8");
    let short = json!({"a": "713", "b": "0f", "c": "0101"});
    rejects(&p, &short, "`a`: expected 4 digits in base 8");
}

#[test]
fn encoded_texts() {
    let p = valid(
        "encoding Three { 1..=4 => 'a'..='d', 7 => 'é' }
         message M { t: text(3, Three), n: u7, u: text(3, utf8) }",
    );
    let value = json!({"t": "adé", "n": 1, "u": "né"});
    both(&p, &value, &[0b0011_0011, 0b1000_0001, b'n', 0xc3, 0xa9]);
    refuses(
        &p,
        &[0b0010_0000, 0, 0, 0, 0],
        "`t`: byte 0, bit 3: value out of range: character 1 has the code 0, which the encoding lacks",
    );
    refuses(
        &p,
        &[0b0010_0100, 0x80, b'n', b'n', 0xc3],
        "`u`: byte 4, bit 0: value out of range: character 2 is not UTF-8",
    );
    rejects(
        &p,
        &json!({"t": "abz", "n": 1, "u": "abc"}),
        "`t`: a character is not in the encoding",
    );
    rejects(
        &p,
        &json!({"t": "abc", "n": 1, "u": "éé"}),
        "`u`: wrong size: expected 3, found 4",
    );
}

#[test]
fn checksum_algorithms() {
    // The published check values of the digits 1 to 9.
    for (algorithm, bits, sum) in [
        ("crc16_modbus", 16, 0x4b37u32),
        ("crc16_ccitt_false", 16, 0x29b1),
        ("crc16_xmodem", 16, 0x31c3),
        ("crc32", 32, 0xcbf4_3926),
        ("crc32c", 32, 0xe306_9283),
        ("sum8", 8, 0xdd),
        ("xor8", 8, 0x31),
    ] {
        let p = valid(&format!(
            "message M {{ d: text(9), c: u{bits} @checksum({algorithm}, of: d) }}"
        ));
        let mut bytes = b"123456789".to_vec();
        bytes.extend(&sum.to_be_bytes()[4 - bits / 8..]);
        both(&p, &json!({"d": "123456789"}), &bytes);
    }
}

#[test]
fn checksums_cover_lengths_and_each_other() {
    let p = valid(
        "struct Head { len: u8 @length_of(rest), k: u8 }
         message M { all: u8 @checksum(sum8, of: head..part), head: Head, data: bytes, part: u8 @checksum(xor8, of: data) }",
    );
    let value = json!({"head": {"k": 1}, "data": "0204"});
    both(&p, &value, &[4 + 1 + 2 + 4 + 6, 4, 1, 2, 4, 6]);
    refuses(
        &p,
        &[17, 4, 1, 2, 4, 7],
        "`all`: byte 0, bit 0: checksum mismatch: it says 11, but the sum8 of the bytes is 12",
    );
    let given = json!({"head": {"k": 1}, "data": "0204", "part": 0});
    let bytes = encode(&p, "M", &given).unwrap();
    assert_eq!(bytes, [11, 4, 1, 2, 4, 0]);
    refuses(
        &p,
        &bytes,
        "`part`: byte 5, bit 0: checksum mismatch: it says 00, but the xor8 of the bytes is 06",
    );
}

#[test]
fn trailers_after_an_open_field() {
    let p = valid(
        "struct In { d: bytes, x: u8 }
         message M { n: u8 @length_of(a..b), a: bytes, b: u8, in: In, c: u16 @checksum(crc16_modbus, of: n..in) @endian(little) }",
    );
    let value = json!({"a": "0102", "b": 3, "in": {"d": "", "x": 9}});
    let bytes = encode(&p, "M", &value).unwrap();
    assert_eq!(bytes[..5], [3, 1, 2, 3, 9]);
    both(&p, &value, &bytes);
    refuses(
        &p,
        &[1, 3, 9, 0],
        "`in.x`: byte 2, bit 0: ran out of bytes: 8 bits needed, 0 left",
    );
}

#[test]
fn a_trailer_after_the_struct_that_gives_the_length() {
    let text = format!(
        "{TCP}struct In {{ n: u8 @length_of(rest), d: bytes }} message M {{ in: In, c: u8 @checksum(xor8, of: in) }}"
    );
    let p = parse("t.awire", &text).unwrap_or_else(|e| panic!("{e}"));
    both(&p, &json!({"in": {"d": "0a0b"}}), &[3, 10, 11, 2]);
    refuses(
        &p,
        &[4, 10, 11, 2],
        "`in.n`: byte 0, bit 0: length mismatch: it says 4 bytes, but only 3 bytes are there",
    );
}

#[test]
fn presence_maps() {
    let p = valid(
        "message M { k: u8, presence(bits: 7, extended) { 2 => a: u8, 9 => b: u16 }, z: u8 }",
    );
    both(&p, &json!({"k": 0, "z": 5}), &[0, 0, 5]);
    both(&p, &json!({"k": 0, "a": 1, "z": 5}), &[0, 0x40, 1, 5]);
    both(&p, &json!({"k": 1, "b": 2, "z": 5}), &[1, 1, 0x40, 0, 2, 5]);
    assert_eq!(
        notes(&p, &[0, 0x41, 0, 1, 5]),
        ["byte 2, bit 0: the presence map is longer than needed"]
    );
    refuses(
        &p,
        &[0, 0x20, 1],
        "byte 1, bit 2: value out of range: slot 3 is set, but the description has none",
    );
    let p = valid("message M { presence(bytes: 2) { 1 => a: u8, 16 => b: bytes }, c: u8 }");
    both(
        &p,
        &json!({"a": 1, "b": "0203", "c": 4}),
        &[0x80, 1, 1, 2, 3, 4],
    );
    both(&p, &json!({"c": 4}), &[0, 0, 4]);
    rejects(
        &p,
        &json!({"c": 4, "d": 1}),
        "`d`: the description has no such field",
    );
}

#[test]
fn chains() {
    let p = valid(
        "chain C { part { a: u4, _: u3 } part { b: i7 @scale(1 / 2) } part { _: u7 } part { c: u7 } }
         message M { c: C, z: u8 }",
    );
    both(&p, &json!({"c": {"a": 1}, "z": 9}), &[0x10, 9]);
    both(&p, &json!({"c": {"a": 1, "b": 0.0}, "z": 9}), &[0x11, 0, 9]);
    both(
        &p,
        &json!({"c": {"a": 1, "b": -0.5, "c": 0}, "z": 9}),
        &[0x11, 0xff, 1, 0, 9],
    );
    rejects(
        &p,
        &json!({"c": {"a": 1, "c": 0}, "z": 9}),
        "`c.b`: missing",
    );
    rejects(
        &p,
        &json!({"c": {"a": 1, "x": 0}, "z": 9}),
        "`c.x`: the description has no such field",
    );
    assert_eq!(
        notes(&p, &[0x11, 1, 0, 9]),
        ["`c`: byte 2, bit 0: a part without a value of its own ends the chain"]
    );
    refuses(
        &p,
        &[1, 1, 1, 1, 9],
        "`c`: byte 3, bit 7: value out of range: another part should follow, but the description has none",
    );
}
