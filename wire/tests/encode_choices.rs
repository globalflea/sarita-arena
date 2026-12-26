// Copyright (c) 2026 the Sarita project authors

//! Encoding a choice: by the fields that decide, by the message's name, and what is refused; and values of the wrong
//! kind.

mod common;

use common::valid;
use sarita_arena_wire::Protocol;
use sarita_arena_wire::codec::{EncodeReason, decode, encode, encode_as};
use serde_json::{Value, json};

/// Encoding `value` as the message `name` fails at this field, with an error that says `text`.
fn refused(p: &Protocol, name: &str, value: &Value, path: &str, text: &str) {
    let error = encode_as(p, "M", name, value).expect_err("an error");
    assert_eq!(error.path, path, "{error}");
    assert!(
        error.to_string().contains(text),
        "'{text}' not in '{error}'"
    );
}

#[test]
fn a_name_tells_the_deciding_value_only_when_its_arm_has_one() {
    let p = valid(
        "message M { k: u8, body: match k { 1 => One, 2..=4 => Range, 5 => Twice, 6 => Twice, _ => Other } }
         message One { x: u8 } message Range { x: u8 } message Twice { x: u8 } message Other { x: u8 }",
    );
    let bare = json!({"body": {"x": 9}});
    assert_eq!(encode_as(&p, "M", "One", &bare).unwrap(), [1, 9]);
    let several = "the arm of this message has more than one value";
    refused(&p, "Range", &bare, "k", several);
    refused(&p, "Other", &bare, "k", several);
    refused(&p, "Twice", &bare, "k", "several arms have this message");
    // Given, it is written: also when it is the value of another arm.
    for (name, k) in [
        ("Range", 3),
        ("Other", 200),
        ("Twice", 6),
        ("Twice", 1),
        ("One", 2),
        ("Other", 1),
    ] {
        let value = json!({"k": k, "body": {"x": 9}});
        assert_eq!(encode_as(&p, "M", name, &value).unwrap(), [k, 9], "{name}");
    }
}

#[test]
fn an_unknown_name_and_a_missing_body_are_refused() {
    let p = valid(
        "message M { k: u8, body: match k { 1 => One } } message One { x: u8 } message Else { x: u8 }",
    );
    let value = json!({"k": 1, "body": {"x": 9}});
    // `Else` is a message, but not one that `M` can hold.
    for name in ["Two", "Else"] {
        let error = encode_as(&p, "M", name, &value).unwrap_err();
        let expected =
            format!("`{name}` is not a message that type `M` can hold (it holds `M`, `One`)");
        assert_eq!(error.to_string(), expected);
    }
    // The type's own name is no choice, and none is needed.
    assert_eq!(encode_as(&p, "M", "M", &value).unwrap(), [1, 9]);
    refused(&p, "One", &json!({"k": 1}), "body", "missing");
    let error = encode(&p, "Two", &value).unwrap_err();
    assert_eq!(error.reason, EncodeReason::NoSuchType("Two".into()));
}

#[test]
fn a_deciding_value_found_by_name_decides_the_other_choices_too() {
    let p = valid(
        "message M { k: u8, body: match k { 1 => One, 2 => Two }, tail: match k { 1 => u8, 2 => u16 } }
         message One { x: u8 } message Two { x: u8 }",
    );
    let value = json!({"body": {"x": 9}, "tail": 7});
    assert_eq!(encode_as(&p, "M", "One", &value).unwrap(), [1, 9, 7]);
    assert_eq!(encode_as(&p, "M", "Two", &value).unwrap(), [2, 9, 0, 7]);
}

#[test]
fn constants_and_signed_fields_decide() {
    let p = valid(
        "message M { k: u7 = 3, on: bool = true, s: i8, body: match (k, on, s) {
             (3, true, -2) => One, _ => bytes } }
         message One { x: u8 }",
    );
    let value = json!({"s": -2, "body": {"x": 9}});
    assert_eq!(encode(&p, "M", &value).unwrap(), [7, 0xfe, 9]);
    let value = json!({"s": 5, "body": "0a"});
    assert_eq!(encode(&p, "M", &value).unwrap(), [7, 5, 10]);
    let value = json!({"body": {"x": 9}});
    assert_eq!(encode_as(&p, "M", "One", &value).unwrap(), [7, 0xfe, 9]);
}

#[test]
fn a_deciding_value_of_the_wrong_kind_is_refused() {
    let p = valid(
        "message M { k: u7, on: bool, body: match (k, on) { (1, true) => One, _ => u8 } }
         message One { x: u8 }",
    );
    for (k, on, path, text) in [
        (
            json!(1),
            json!(1),
            "on",
            "expected true or false, found a number",
        ),
        (
            json!("one"),
            json!(true),
            "k",
            "expected a whole number, found a string",
        ),
        (json!(200), json!(true), "k", "200 does not fit u7"),
    ] {
        let value = json!({"k": k, "on": on, "body": {"x": 9}});
        refused(&p, "One", &value, path, text);
    }
}

#[test]
fn every_kind_of_field_refuses_the_other_kinds() {
    let p = valid(
        "message M { on: bool, _: u7, b: bytes(1), t: text(1), a: [u8; 1], d: u8 @digits(hex, 2),
                     e: u8 enum { idle = 0 }, f: f32, s: Inner }
         struct Inner { x: u8 }",
    );
    let good = json!({"on": true, "b": "00", "t": "a", "a": [1], "d": "0f", "e": "idle", "f": 1, "s": {"x": 1}});
    assert!(encode(&p, "M", &good).is_ok());
    let kinds = [
        (json!(null), "null"),
        (json!(true), "true or false"),
        (json!(1), "a number"),
        (json!("zz"), "a string"),
        (json!([1]), "an array"),
        (json!({"x": 1}), "an object"),
    ];
    for (name, expected, own) in [
        ("on", "true or false", vec!["true or false"]),
        ("b", "a string of hexadecimal digits", vec!["a string"]),
        ("t", "a string", vec!["a string"]),
        ("a", "an array", vec!["an array"]),
        ("d", "a string of digits", vec!["a string"]),
        (
            "e",
            "a name or a whole number",
            vec!["a string", "a number"],
        ),
        (
            "f",
            "a number, \"NaN\", \"Infinity\" or \"-Infinity\"",
            vec!["a number"],
        ),
        ("s", "an object", vec!["an object"]),
    ] {
        for (value, found) in &kinds {
            if own.contains(found) {
                continue;
            }
            let mut changed = good.clone();
            changed[name] = value.clone();
            let error = encode(&p, "M", &changed).expect_err(name);
            assert_eq!(
                (error.path.as_str(), error.reason),
                (name, EncodeReason::WrongKind { expected, found })
            );
        }
    }
}

#[test]
fn scaled_values_and_codes_at_the_edges() {
    // Codes of whole bytes; numbers too large or too small to be held exactly.
    let p = valid(
        "message M { t: text(2, E), x: i16 @scale(1 / 4) } encoding E { 0xe0..=0xe1 => 'a'..='b' }",
    );
    let value = json!({"t": "ba", "x": 1.5});
    assert_eq!(encode(&p, "M", &value).unwrap(), [0xe1, 0xe0, 0, 6]);
    assert_eq!(decode(&p, "M", &[0xe1, 0xe0, 0, 6]).unwrap().value, value);
    let error = encode(&p, "M", &json!({"t": "ab", "x": 1e300})).unwrap_err();
    assert_eq!(error.path, "x");
    assert!(
        matches!(error.reason, EncodeReason::ScaledDoesNotFit(_)),
        "{error}"
    );
    let smallest = json!({"t": "ab", "x": 5e-324});
    assert_eq!(encode(&p, "M", &smallest).unwrap(), [0xe0, 0xe1, 0, 0]);
    // Two denominators without a common factor and a wide raw value: beyond exact arithmetic.
    let p = valid(
        "message M { x: u53 @scale(9223372036854775807 / 9223372036854775783) @offset(1 / 9223372036854775643), _: u3 }",
    );
    let bytes = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xf8];
    let found = decode(&p, "M", &bytes).unwrap().value["x"].as_f64();
    assert_eq!(found, Some(9_007_199_254_740_991.0));
}
