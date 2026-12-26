// Copyright (c) 2026 the Sarita project authors

//! The codec: exact bytes for each construct, both ways.

mod common;

use common::valid;
use sarita_arena_wire::codec::{decode, encode};
use sarita_arena_wire::{Protocol, parse};
use serde_json::{Value, json};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The value encodes to exactly these bytes, and they decode to exactly this value.
fn both(protocol: &Protocol, value: &Value, bytes: &[u8]) {
    let encoded = encode(protocol, "M", value).unwrap_or_else(|e| panic!("{value}: {e}"));
    assert_eq!(hex(&encoded), hex(bytes), "encoding {value}");
    let decoded = decode(protocol, "M", bytes).unwrap_or_else(|e| panic!("{}: {e}", hex(bytes)));
    assert_eq!(&decoded.value, value, "decoding {}", hex(bytes));
}

/// The declarations with this byte and bit order.
fn ordered(endian: &str, bits: &str, declarations: &str) -> Protocol {
    let head = format!(
        "protocol \"p\" {{ endian: {endian}; bits: {bits}; transport: udp; message: M; }}\n"
    );
    parse("t.awire", &format!("{head}{declarations}")).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn integers_across_bytes_most_significant_bit_first() {
    let p = valid("message M { a: u3, b: u10, c: i5, d: u6 }");
    // 101 1000000001 10011 000010
    let value = json!({"a": 5, "b": 513, "c": -13, "d": 2});
    both(&p, &value, &[0b1011_0000, 0b0000_1100, 0b1100_0010]);
}

#[test]
fn integers_across_bytes_least_significant_bit_first() {
    let p = ordered(
        "little",
        "lsb_first",
        "message M { a: u3, b: u10, c: i5, d: u6 }",
    );
    // From the top bit of the last byte down: d 000010, c 10011, b 1000000001, a 101.
    let raw = (2u32 << 18) | (0b10011 << 13) | (513 << 3) | 5;
    let value = json!({"a": 5, "b": 513, "c": -13, "d": 2});
    both(&p, &value, &raw.to_le_bytes()[..3]);
}

#[test]
fn byte_orders() {
    let text = "message M { a: u16, b: u24 @endian(little), c: i32 @endian(little), d: [u16; 2] @endian(little) }";
    let value = json!({"a": 0x0102, "b": 0x0003_0405, "c": -2, "d": [1, 2]});
    let bytes = [1, 2, 5, 4, 3, 0xfe, 0xff, 0xff, 0xff, 1, 0, 2, 0];
    both(&valid(text), &value, &bytes);
    let p = ordered(
        "little",
        "msb_first",
        "message M { a: u4, b: u16, c: u4, d: u16 @endian(big) }",
    );
    // b is two whole bytes, the low one first, each across a byte boundary.
    let value = json!({"a": 0xf, "b": 0x1234, "c": 0, "d": 0x5678});
    both(&p, &value, &[0xf3, 0x41, 0x20, 0x56, 0x78]);
    let p = ordered("big", "lsb_first", "message M { a: u4, b: u16, c: u4 }");
    // The first byte of b is 0x12: its low half goes to the high half of the first byte.
    both(
        &p,
        &json!({"a": 0xf, "b": 0x1234, "c": 0}),
        &[0x2f, 0x41, 0x03],
    );
}

#[test]
fn extreme_integers() {
    let p = valid("message M { a: u64, b: i64, c: i1, d: i7 }");
    let value = json!({"a": u64::MAX, "b": i64::MIN, "c": -1, "d": 63});
    let bytes = [[0xff; 8], [0x80, 0, 0, 0, 0, 0, 0, 0]].concat();
    both(&p, &value, &[bytes, vec![0b1011_1111]].concat());
}

#[test]
fn flags_floats_and_spares() {
    let p = valid(
        "message M { on: bool, _: u6, off: bool, x: f32, y: f64 @endian(little), _: bytes(2) }",
    );
    let mut bytes = vec![0x80];
    bytes.extend(1.5f32.to_be_bytes());
    bytes.extend((-0.1f64).to_le_bytes());
    bytes.extend([0, 0]);
    let value = json!({"on": true, "off": false, "x": 1.5, "y": -0.1});
    both(&p, &value, &bytes);
    bytes[0] |= 0b0101_0100;
    bytes[14] = 9;
    assert_eq!(
        decode(&p, "M", &bytes).unwrap().value,
        value,
        "spares are ignored"
    );
}

#[test]
fn floats_that_json_does_not_have() {
    let p = valid("message M { x: f32 }");
    both(&p, &json!({"x": "NaN"}), &[0x7f, 0xc0, 0, 0]);
    both(&p, &json!({"x": "NaN:ffc00001"}), &[0xff, 0xc0, 0, 1]);
    both(&p, &json!({"x": "NaN:7f800001"}), &[0x7f, 0x80, 0, 1]);
    both(&p, &json!({"x": "-Infinity"}), &[0xff, 0x80, 0, 0]);
    let zero = encode(&p, "M", &decode(&p, "M", &[0x80, 0, 0, 0]).unwrap().value);
    assert_eq!(zero.unwrap(), [0x80, 0, 0, 0], "minus zero");
    let p = valid("message M { x: f64 }");
    both(
        &p,
        &json!({"x": "NaN"}),
        &0x7ff8_0000_0000_0000u64.to_be_bytes(),
    );
}

#[test]
fn constants() {
    let p = valid(
        "message M { a: u4 = 9, b: bool = true, c: i3 = -2, t: text(2) = \"ok\", h: bytes(2) = 0a0B, f: f32 = 1 / 10, z: u8 }"
            .replace("0a0B", "\"0a0B\"")
            .as_str(),
    );
    let mut bytes = vec![0b1001_1110, b'o', b'k', 0x0a, 0x0b];
    bytes.extend(0.1f32.to_be_bytes());
    bytes.push(7);
    both(&p, &json!({"z": 7}), &bytes);
    let given = encode(&p, "M", &json!({"z": 7, "a": 9, "t": "ok"}));
    assert_eq!(given.unwrap(), bytes, "a constant may be given as it is");
}

#[test]
fn enumerations() {
    let p =
        valid("message M { kind: u4 enum { idle = 0, busy = 3 }, side: i4 enum { left = -1 } }");
    both(&p, &json!({"kind": "busy", "side": "left"}), &[0x3f]);
    both(&p, &json!({"kind": 7, "side": 1}), &[0x71]);
    let by_number = encode(&p, "M", &json!({"kind": 3, "side": -1}));
    assert_eq!(by_number.unwrap(), [0x3f]);
}

#[test]
fn structs_and_arrays() {
    let p = valid(
        "struct Point { x: i4, y: i4 }
         message M { first: Point, fixed: [Point; 2], n: u8 @count_of(items), items: [[u4; 2]], rest: [Point] }",
    );
    let point = |x: i32, y: i32| json!({"x": x, "y": y});
    let value = json!({
        "first": point(1, -1), "fixed": [point(2, 3), point(4, 5)],
        "items": [[1, 2], [3, 4], [5, 6]], "rest": [point(-8, 7)],
    });
    both(&p, &value, &[0x1f, 0x23, 0x45, 3, 0x12, 0x34, 0x56, 0x87]);
    let empty =
        json!({"first": point(0, 0), "fixed": [point(0, 0), point(0, 0)], "items": [], "rest": []});
    both(&p, &empty, &[0, 0, 0, 0]);
}

#[test]
fn bytes_and_texts() {
    let p = valid("message M { pad: u4, id: bytes(2), name: text(3), tail: u4, data: bytes }");
    let value = json!({"pad": 1, "id": "abcd", "name": "Ab ", "tail": 2, "data": "00ff"});
    both(
        &p,
        &value,
        &[0x1a, 0xbc, 0xd4, 0x16, 0x22, 0x02, 0x00, 0xff],
    );
    let upper = json!({"pad": 1, "id": "ABCD", "name": "Ab ", "tail": 2, "data": ""});
    assert_eq!(encode(&p, "M", &upper).unwrap().len(), 6);
}

#[test]
fn lengths() {
    let p = valid(
        "struct Item { size: u8 @length_of(self), data: bytes }
         message M { all: u16 @length_of(self) @endian(little), left: u8 @length_of(rest), two: u8 @length_of(a..b),
                     one: u8 @length_of(c), a: u8, b: bytes, c: [Item], last: u8 }",
    );
    let value = json!({"a": 1, "b": "0203", "c": [{"data": ""}, {"data": "aabb"}], "last": 9});
    let bytes = [13, 0, 10, 3, 4, 1, 2, 3, 1, 3, 0xaa, 0xbb, 9];
    both(&p, &value, &bytes);
}

#[test]
fn a_length_or_count_that_is_given_is_written_as_it_is() {
    let p = valid("message M { len: u8 @length_of(rest), n: u8 @count_of(items), items: [u8] }");
    let right = encode(&p, "M", &json!({"items": [1, 2]})).unwrap();
    assert_eq!(right, [3, 2, 1, 2]);
    let wrong = encode(&p, "M", &json!({"len": 200, "n": 7, "items": [1, 2]})).unwrap();
    assert_eq!(wrong, [200, 7, 1, 2]);
}

#[test]
fn names_that_are_not_plain_words() {
    let p = valid("message M { `match`: u8, `2nd value`: u8 }");
    both(&p, &json!({"match": 1, "2nd value": 2}), &[1, 2]);
}
