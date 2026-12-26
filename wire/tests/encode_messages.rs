// Copyright (c) 2026 the Sarita project authors

//! What the errors say about a scaled number that does not fit its field, and about a message that a type cannot hold.

mod common;

use common::valid;
use sarita_arena_wire::codec::{encode, encode_as};
use serde_json::{Value, json};

/// The error of `{ x: value }` for a field written as `field`.
fn misfit(field: &str, value: Value) -> String {
    let p = valid(&format!("message M {{ x: {field} }}"));
    let error = encode(&p, "M", &json!({ "x": value })).expect_err("an error");
    error.to_string()
}

#[test]
fn a_scaled_number_that_does_not_fit_says_its_raw_value_and_what_the_field_holds() {
    for (field, value, expected) in [
        (
            "i16 @scale(1 / 10)",
            json!(9000),
            "`x`: 9000 needs the raw value 90000 (scale 1/10), which does not fit i16; the field holds -3276.8 to 3276.7",
        ),
        (
            "u16 @scale(1 / 10)",
            json!(-0.5),
            "`x`: -0.5 needs the raw value -5 (scale 1/10), which does not fit u16; the field holds 0 to 6553.5",
        ),
        (
            "u8 @scale(1 / 2) @offset(-40)",
            json!(87.75),
            "`x`: 87.75 needs the raw value 256 (scale 1/2, offset -40), which does not fit u8; the field holds -40 to 87.5",
        ),
        (
            "u8 @offset(-5 / 4)",
            json!(300.75),
            "`x`: 300.75 needs the raw value 302 (offset -5/4), which does not fit u8; the field holds -1.25 to 253.75",
        ),
        // The ends change places.
        (
            "i8 @scale(-2)",
            json!(300),
            "`x`: 300 needs the raw value -150 (scale -2), which does not fit i8; the field holds -254 to 256",
        ),
        // Decimals that never end are given as a fraction.
        (
            "u8 @scale(1 / 3)",
            json!(100),
            "`x`: 100 needs the raw value 300 (scale 1/3), which does not fit u8; the field holds 0 to 85",
        ),
        (
            "i8 @scale(1 / 3)",
            json!(100),
            "`x`: 100 needs the raw value 300 (scale 1/3), which does not fit i8; the field holds -128/3 to 127/3",
        ),
        (
            "u53 @scale(1 / 100), _: u3",
            json!(-1),
            "`x`: -1 needs the raw value -100 (scale 1/100), which does not fit u53; the field holds 0 to 90071992547409.91",
        ),
        (
            "i16 @scale(1 / 10)",
            json!(1e300),
            "`x`: 1e+300 is far too large for i16 (scale 1/10); the field holds -3276.8 to 3276.7",
        ),
    ] {
        assert_eq!(misfit(field, value), expected, "{field}");
    }
}

#[test]
fn a_scaled_number_of_bits_within_a_byte_does_not_fit_either() {
    let p = valid("message M { x: u3 @scale(5), _: u5 }");
    assert_eq!(encode(&p, "M", &json!({ "x": 35 })).unwrap(), [0b1110_0000]);
    let error = encode(&p, "M", &json!({ "x": 40 })).unwrap_err();
    let expected =
        "`x`: 40 needs the raw value 8 (scale 5), which does not fit u3; the field holds 0 to 35";
    assert_eq!(error.to_string(), expected);
}

#[test]
fn the_ends_that_the_error_names_do_fit() {
    let p = valid("message M { x: i16 @scale(1 / 10) }");
    for (end, bytes) in [(-3276.8, [0x80, 0x00]), (3276.7, [0x7f, 0xff])] {
        assert_eq!(encode(&p, "M", &json!({ "x": end })).unwrap(), bytes);
    }
}

#[test]
fn an_unknown_message_is_answered_with_those_there_are_and_a_similar_name() {
    // The inner choice counts too; what is in an array and `Alone` do not.
    let p = valid(
        "message M { k: u8, body: match k { 1 => ReadRequest, 2 => Group }, more: [Item; 1] }
         struct Group { g: u8, inside: match g { 1 => WriteRequest } }
         struct Item { i: u8, of: match i { 1 => Hidden } }
         message WriteRequest { x: u8 } message ReadRequest { x: u8 } message Hidden { x: u8 }
         message Alone { x: u8 }",
    );
    let error = |name: &str| encode_as(&p, "M", name, &json!({})).unwrap_err();
    let error = |name: &str| match error(name).to_string() {
        text if text.contains("missing") => panic!("{name}: {text}"),
        text => text,
    };
    let held = "is not a message that type `M` can hold (it holds `M`, `Group`, `WriteRequest`, `ReadRequest`)";
    assert_eq!(error("Refresh"), format!("`Refresh` {held}"));
    assert_eq!(
        error("ReedRequest"),
        format!("`ReedRequest` {held}; did you mean `ReadRequest`?")
    );
}

#[test]
fn at_most_twelve_messages_are_listed_and_a_type_may_hold_none() {
    let arms: Vec<String> = (1..=14).map(|n| format!("{n} => T{n}")).collect();
    let types: Vec<String> = (1..=14)
        .map(|n| format!("message T{n} {{ x: u8 }}"))
        .collect();
    let p = valid(&format!(
        "struct M {{ k: u8, body: match k {{ {} }} }} struct Plain {{ x: u8 }} {}",
        arms.join(", "),
        types.join(" ")
    ));
    let error = |ty: &str| {
        let error = encode_as(&p, ty, "Nothing", &json!({ "x": 1 })).unwrap_err();
        error.to_string()
    };
    let first: Vec<String> = (1..=12).map(|n| format!("`T{n}`")).collect();
    let expected = format!(
        "`Nothing` is not a message that type `M` can hold (it holds {} and 2 more)",
        first.join(", ")
    );
    assert_eq!(error("M"), expected);
    let expected = "`Nothing` is not a message that type `Plain` can hold: it holds none";
    assert_eq!(error("Plain"), expected);
}
