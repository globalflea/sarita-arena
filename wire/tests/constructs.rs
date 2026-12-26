// Copyright (c) 2026 the Sarita project authors

//! Every construct of the language, read into the model.

mod common;

use common::{fails, field, valid};
use sarita_arena_wire::Ratio;
use sarita_arena_wire::model::{
    BitOrder, Body, Constant, Derived, Endian, Exchange, Member, Pattern, Region, TextEncoding,
    Transport, Type,
};
use sarita_arena_wire::parse;

#[test]
fn the_protocol_block_is_read_with_every_setting() {
    let text = r#"protocol "pair" { endian: little; bits: lsb_first; transport: tcp;
        request: Ask; response: Answer; pair by id; }
        message Ask { id: u16 @pairs }
        message Answer { id: u16 @pairs, value: u16 }"#;
    let protocol = parse("t.awire", text).expect("valid");
    assert_eq!(protocol.name, "pair");
    assert_eq!(protocol.endian, Endian::Little);
    assert_eq!(protocol.bits, BitOrder::LsbFirst);
    assert_eq!(protocol.transport, Transport::Tcp);
    let exchange = Exchange::RequestResponse {
        request: "Ask".to_owned(),
        response: "Answer".to_owned(),
        pair_by: Some("id".to_owned()),
    };
    assert_eq!(protocol.exchange, exchange);
}

#[test]
fn every_primitive_type_is_read() {
    let protocol = valid(
        "message M { a: u1, b: i7, c: u64, d: bool, _: u7, e: f32, f: f64, g: bytes(4), h: text(3),
            i: text(2, utf8), j: [u8; 4], k: [[u16; 2]; 3], n: u8 @count_of(l), l: [u32], m: bytes }",
    );
    let ty = |name| field(&protocol, "M", name).ty;
    assert_eq!(ty("a"), Type::Unsigned(1));
    assert_eq!(ty("b"), Type::Signed(7));
    assert_eq!(ty("c"), Type::Unsigned(64));
    assert_eq!(ty("d"), Type::Bool);
    assert_eq!(ty("e"), Type::Float(32));
    assert_eq!(ty("f"), Type::Float(64));
    assert_eq!(ty("g"), Type::Bytes(Some(4)));
    assert_eq!(ty("m"), Type::Bytes(None));
    let text = |length, encoding| Type::Text { length, encoding };
    assert_eq!(ty("h"), text(3, TextEncoding::Ascii));
    assert_eq!(ty("i"), text(2, TextEncoding::Utf8));
    let array = |element, count| Type::Array {
        element: Box::new(element),
        count,
    };
    assert_eq!(ty("j"), array(Type::Unsigned(8), Some(4)));
    assert_eq!(ty("k"), array(array(Type::Unsigned(16), Some(2)), Some(3)));
    assert_eq!(ty("l"), array(Type::Unsigned(32), None));
}

#[test]
fn every_integer_width_from_1_to_64_is_a_type() {
    for bits in 1..=64u32 {
        let rest = 128 - 2 * bits;
        let spare = if rest == 0 {
            String::new()
        } else {
            format!(", _: u{}, _: u{}", rest / 2, rest / 2)
        };
        let protocol = valid(&format!("message M {{ a: u{bits}, b: i{bits}{spare} }}"));
        assert_eq!(field(&protocol, "M", "a").ty, Type::Unsigned(bits));
        assert_eq!(field(&protocol, "M", "b").ty, Type::Signed(bits));
        assert_eq!(
            protocol.type_named("M").and_then(|t| t.size_bits),
            Some(128)
        );
    }
}

#[test]
fn constants_annotations_and_named_values_are_read() {
    let protocol = valid(
        r#"message M {
            version: u8 = 0x2A, on: bool = true, _: u7, ratio: f32 = 1 / 2, magic: text(2) = "OK",
            mark: bytes(2) = "0aff",
            low: u16 @endian(little) = -1 + 2,
            angle: i24 @scale(180 / 2^23) @offset(-90) @unit("deg"),
            code: u12 @digits(octal, 4), state: u4 enum { idle = 0, `in use` = 0b11 },
        }"#,
    );
    let field = |name| field(&protocol, "M", name);
    assert_eq!(field("version").constant, Some(Constant::Integer(42)));
    assert_eq!(field("on").constant, Some(Constant::Flag(true)));
    let half = Ratio::new(1, 2).expect("a number");
    assert_eq!(field("ratio").constant, Some(Constant::Number(half)));
    assert_eq!(
        field("magic").constant,
        Some(Constant::Text("OK".to_owned()))
    );
    assert_eq!(
        field("mark").constant,
        Some(Constant::Bytes(vec![0x0a, 0xff]))
    );
    assert_eq!(field("low").endian, Some(Endian::Little));
    assert_eq!(field("low").constant, Some(Constant::Integer(1)));
    let angle = field("angle");
    // 180 / 2^23 in lowest terms.
    assert_eq!(angle.scale, Ratio::new(45, 2_097_152));
    assert_eq!(angle.offset, Some(Ratio::whole(-90)));
    assert_eq!(angle.unit.as_deref(), Some("deg"));
    let digits = field("code").digits.expect("digits");
    assert_eq!((digits.base, digits.count), (8, 4));
    let values: Vec<(String, i128)> = field("state")
        .enumeration
        .into_iter()
        .map(|v| (v.name, v.value))
        .collect();
    assert_eq!(values, [("idle".to_owned(), 0), ("in use".to_owned(), 3)]);
}

#[test]
fn derived_fields_name_what_they_measure() {
    let protocol = valid(
        "message M { a: u8 @length_of(self), b: u16 @length_of(rest), c: u8 @length_of(d..e), d: u8, e: bytes,
            f: u8 @count_of(g), g: [u8], h: u16 @checksum(crc16_modbus, of: a..g), i: u8 @length_of(j), j: bytes }",
    );
    let of = |name| field(&protocol, "M", name).derived;
    assert_eq!(of("a"), Some(Derived::Length { of: Region::Whole }));
    assert_eq!(of("b"), Some(Derived::Length { of: Region::Rest }));
    let Some(Derived::Length {
        of: Region::Fields { from, to },
    }) = of("c")
    else {
        panic!("a range");
    };
    assert_eq!((from.name.as_str(), from.member), ("d", 3));
    assert_eq!((to.name.as_str(), to.member), ("e", 4));
    assert!(matches!(of("f"), Some(Derived::Count { of }) if of.name == "g"));
    assert!(
        matches!(of("h"), Some(Derived::Checksum { algorithm, .. }) if algorithm.name == "crc16_modbus")
    );
}

#[test]
fn presence_maps_are_read_in_their_three_forms() {
    for (form, bits, extended) in [
        ("bits: 7, extended", 7, true),
        ("bits: 8", 8, false),
        ("bytes: 2", 16, false),
    ] {
        let protocol = valid(&format!(
            "message M {{ presence({form}) {{ 1 => a: u8, 3 => b: u16 @unit(\"m\"), }} c: u8 }}"
        ));
        let Some(Body::Struct { members, .. }) = protocol.type_named("M").map(|t| &t.body) else {
            panic!("a message");
        };
        let [Member::Presence(presence), Member::Field(after)] = members.as_slice() else {
            panic!("a map and a field");
        };
        assert_eq!((presence.bits, presence.extended), (bits, extended));
        let slots: Vec<u32> = presence.slots.iter().map(|s| s.slot).collect();
        assert_eq!(slots, [1, 3]);
        assert_eq!(after.name.as_deref(), Some("c"));
    }
}

#[test]
fn chains_and_encodings_are_read() {
    let protocol = valid(
        r"message M { flags: Flags, name: text(8, Six) }
        chain Flags { part { kind: u3 enum { a = 0 }, on: bool, _: u3 } part { x: u4, _: u3 } }
        encoding Six { 1..=26 => 'A'..='Z', 32 => ' ', 33 => '\'' }",
    );
    let Some(Body::Chain { parts }) = protocol.type_named("Flags").map(|t| &t.body) else {
        panic!("a chain");
    };
    let counts: Vec<usize> = parts.iter().map(|p| p.fields.len()).collect();
    assert_eq!(counts, [3, 2]);
    let encoding = protocol.encodings.first().expect("an encoding");
    assert_eq!(encoding.bits, 6);
    assert_eq!(encoding.codes.len(), 3);
}

#[test]
fn a_choice_is_read_with_values_ranges_tuples_and_a_default() {
    let protocol = valid(
        "message M { a: u8, b: bool, _: u7,
            one: match a { 1 => u8, 0x80..=0xFF => A, _ => bytes(1) },
            two: match (a, b) { (1, true) => u8, (2..=3, _) => A, _ => bytes } }
        message A { x: u16 }",
    );
    let Type::Match { on, arms } = field(&protocol, "M", "one").ty else {
        panic!("a choice");
    };
    assert_eq!(on.first().map(|f| f.name.as_str()), Some("a"));
    let patterns: Vec<_> = arms.iter().map(|a| a.patterns.clone()).collect();
    let values = |from, to| Pattern::Values { from, to };
    assert_eq!(
        patterns,
        [
            vec![values(1, 1)],
            vec![values(0x80, 0xFF)],
            vec![Pattern::Any]
        ]
    );
    let Type::Match { arms, .. } = field(&protocol, "M", "two").ty else {
        panic!("a choice");
    };
    let patterns: Vec<_> = arms.iter().map(|a| a.patterns.clone()).collect();
    assert_eq!(patterns[0], [values(1, 1), values(1, 1)]);
    assert_eq!(patterns[1], [values(2, 3), Pattern::Any]);
    assert_eq!(patterns[2], [Pattern::Any, Pattern::Any]);
}

#[test]
fn expressions_are_exact() {
    for (written, numerator, denominator) in [
        ("180 / 2^23", 45, 2_097_152),
        ("1 / 128", 1, 128),
        ("2^3^2", 512, 1),
        ("-2^2", -4, 1),
        ("(1 + 2) * 3 - 4 / 2", 7, 1),
        ("10^-2", 1, 100),
        ("0x10 + 0b11", 19, 1),
        ("1_000", 1000, 1),
        ("1 / 3 + 1 / 6", 1, 2),
    ] {
        let protocol = valid(&format!("message M {{ a: i16 @scale({written}) }}"));
        assert_eq!(
            field(&protocol, "M", "a").scale,
            Ratio::new(numerator, denominator),
            "{written}"
        );
    }
}

#[test]
fn expressions_that_cannot_be_held_are_errors() {
    fails("message M { a: i16 @scale(1 §/ 0) }", "division by zero");
    fails("message M { a: i16 @scale(2 §^ 128) }", "too large");
    fails("message M { a: i16 @scale(2^100 §* 2^100) }", "too large");
    fails("message M { a: i16 @scale(2 §^ (1 / 2)) }", "too large");
    fails("message M { a: i16 @scale(§0.5) }", "decimal fraction 0.5");
    fails("message M { a: i16 @scale(§0xZ) }", "invalid number `0xZ`");
    let deep = format!(
        "message M {{ a: u8 = {}1{} }}",
        "(".repeat(40),
        ")".repeat(40)
    );
    let failure = parse("t.awire", &format!("{}{deep}", common::UDP)).expect_err("too deep");
    assert!(failure.to_string().contains("nested deeper than 32 levels"));
}
