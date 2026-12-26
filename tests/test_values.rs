// Copyright (c) 2026 the Sarita project authors

//! Dynamic values: canonical JSON and payload text (pinned to Swift output), paths, JSON decoding, duration text.

use sarita_arena::lang::Duration;
use sarita_arena::value::{
    Object, PathSegment, Value, decode_json, decode_payload, encode_json, lookup_path, parse_path,
    real_text,
};

fn json(text: &str) -> Value {
    decode_json(text.as_bytes()).unwrap_or_else(|e| panic!("{text}: {e}"))
}

#[test]
fn reals_print_as_swift_prints_a_double() {
    // Recorded from Swift 6.4 (`"\(value)"`) on 2026-11-14.
    for (value, swift) in [
        (1.0, "1.0"),
        (0.1, "0.1"),
        (100.0, "100.0"),
        (1e15, "1000000000000000.0"),
        (9_007_199_254_740_992.0, "9007199254740992.0"),
        (1e16, "1e+16"),
        (2e16, "2e+16"),
        (1.801_439_850_948_198_4e16, "1.8014398509481984e+16"),
        (1e20, "1e+20"),
        (1e22, "1e+22"),
        (1e100, "1e+100"),
        (0.001, "0.001"),
        (0.0001, "0.0001"),
        (0.00012, "0.00012"),
        (1e-5, "1e-05"),
        (1.5e-5, "1.5e-05"),
        (-2.5e-7, "-2.5e-07"),
        (-0.0, "-0.0"),
        (5e-324, "5e-324"),
        (f64::MAX, "1.7976931348623157e+308"),
        (123_456_789.125, "123456789.125"),
        (1.0 / 3.0, "0.3333333333333333"),
    ] {
        assert_eq!(real_text(value), swift, "{value:e}");
    }
}

#[test]
fn canonical_json_sorts_keys_and_escapes_like_swift() {
    let value = json(
        r#"{"b": [1, 2.5, "x\n\"q\"\\"], "a": {"z": null, "y": true}, "c": 1e20, "d": "\u0001\u007f"}"#,
    );
    assert_eq!(
        value.canonical_json(),
        "{\"a\":{\"y\":true,\"z\":null},\"b\":[1,2.5,\"x\\n\\\"q\\\"\\\\\"],\"c\":1e+20,\"d\":\"\\u0001\u{7f}\"}"
    );
    assert_eq!(Value::Real(f64::NAN).canonical_json(), "null");
    assert_eq!(Value::Real(f64::INFINITY).canonical_json(), "null");
    assert_eq!(Value::Real(3.0).canonical_json(), "3.0");
    assert_eq!(Value::Integer(-7).canonical_json(), "-7");
    assert_eq!(
        Value::String("tab\there\r".into()).canonical_json(),
        "\"tab\\there\\r\""
    );
}

#[test]
fn payload_text_keeps_strings_verbatim() {
    assert_eq!(Value::String("a \"b\"".into()).payload_text(), "a \"b\"");
    assert_eq!(json(r#"{"k": [true]}"#).payload_text(), r#"{"k":[true]}"#);
    assert_eq!(Value::Null.payload_text(), "null");
}

#[test]
fn json_numbers_are_integers_when_whole_as_in_the_swift_decoder() {
    // Recorded from Swift's JSONDecoder with the PlainJSON rules (bool, then Int64, then Double) on 2026-11-14.
    for (text, expected) in [
        ("1.0", Value::Integer(1)),
        ("1e2", Value::Integer(100)),
        ("-0", Value::Integer(0)),
        ("-0.0", Value::Integer(0)),
        ("1.5e3", Value::Integer(1_500)),
        ("2.0e0", Value::Integer(2)),
        ("0.1e-400", Value::Integer(0)),
        ("-1.0", Value::Integer(-1)),
        ("9223372036854775807", Value::Integer(i64::MAX)),
        ("-9223372036854775808", Value::Integer(i64::MIN)),
        (
            "12345678901234567890",
            Value::Real(1.234_567_890_123_456_7e19),
        ),
        ("100000000000000000000.0", Value::Real(1e20)),
        ("0.5", Value::Real(0.5)),
    ] {
        assert_eq!(json(text), expected, "{text}");
    }
    for bad in ["1E400", "01", "1.", "nul", "\"\\ud800\""] {
        assert!(decode_json(bad.as_bytes()).is_err(), "{bad}");
    }
}

#[test]
fn json_keeps_booleans_numbers_and_nulls_apart_as_the_swift_codec_test_does() {
    let fields = decode_payload(
        br#"{"t": true, "f": false, "one": 1, "zero": 0, "half": 0.5, "big": 1e20, "s": "x", "n": null, "a": [false, 2, "y"]}"#,
    )
    .expect("decodes");
    assert_eq!(fields["t"], Value::Boolean(true));
    assert_eq!(fields["f"], Value::Boolean(false));
    assert_eq!(fields["one"], Value::Integer(1));
    assert_eq!(fields["zero"], Value::Integer(0));
    assert_eq!(fields["half"], Value::Real(0.5));
    assert_eq!(fields["big"], Value::Real(1e20));
    assert_eq!(fields["s"], Value::String("x".into()));
    assert_eq!(fields["n"], Value::Null);
    assert_eq!(
        fields["a"],
        Value::Array(vec![
            Value::Boolean(false),
            Value::Integer(2),
            Value::String("y".into())
        ])
    );
    let top = decode_payload(b"[1, true]").expect("decodes");
    assert_eq!(
        top["items"],
        Value::Array(vec![Value::Integer(1), Value::Boolean(true)])
    );
    assert!(decode_payload(b"7").expect("decodes").is_empty());
    // Swift keeps the first of two equal keys.
    assert_eq!(json(r#"{"a": 1, "a": 2}"#), json(r#"{"a": 1}"#));
}

#[test]
fn encoded_fields_decode_back_and_read_by_path() {
    let fields = json(
        r#"{"orderId": "TO-9021", "priority": 1, "active": true, "destination": {"aisle": 4, "bay": 12}}"#,
    );
    let Value::Object(fields) = fields else {
        panic!("object")
    };
    let again = decode_payload(encode_json(&fields).as_bytes()).expect("round trip");
    assert_eq!(again, fields);
    assert_eq!(
        lookup_path(&again, "destination.aisle"),
        Some(&Value::Integer(4))
    );
    assert_eq!(
        lookup_path(&again, "orderId").and_then(Value::as_str),
        Some("TO-9021")
    );
    assert_eq!(lookup_path(&again, "destination..bay"), None);
}

#[test]
fn paths_split_like_the_swift_parser() {
    let key = |k: &str| PathSegment::Key(k.into());
    assert_eq!(
        parse_path("a.b[0].c"),
        Some(vec![key("a"), key("b"), PathSegment::Index(0), key("c")])
    );
    assert_eq!(
        parse_path("items[0][2]"),
        Some(vec![
            key("items"),
            PathSegment::Index(0),
            PathSegment::Index(2)
        ])
    );
    assert_eq!(
        parse_path("a.[1]"),
        Some(vec![key("a"), PathSegment::Index(1)])
    );
    assert_eq!(
        parse_path("a[+1]"),
        Some(vec![key("a"), PathSegment::Index(1)])
    );
    assert_eq!(parse_path("a]"), Some(vec![key("a]")]));
    for bad in [
        "",
        "a.",
        ".a",
        "a..b",
        "a[",
        "a[x]",
        "a[0]b",
        "a[-1]",
        "a[99999999999999999999]",
    ] {
        assert_eq!(parse_path(bad), None, "{bad}");
    }
    let fields = Object::from([("list".to_owned(), Value::Array(vec![Value::Integer(5)]))]);
    assert_eq!(lookup_path(&fields, "list[0]"), Some(&Value::Integer(5)));
    assert_eq!(lookup_path(&fields, "[0]"), None);
}

#[test]
fn integer_value_accepts_exact_whole_reals_only() {
    assert_eq!(Value::Real(4.0).as_integer(), Some(4));
    assert_eq!(Value::Real(4.5).as_integer(), None);
    assert_eq!(Value::Real(9.3e18).as_integer(), None);
    assert_eq!(Value::Real(f64::NAN).as_integer(), None);
    assert_eq!(Value::Integer(3).as_f64(), Some(3.0));
    assert_eq!(Value::Array(vec![]).at(u64::MAX), None);
}

#[test]
fn duration_text_accepts_units_and_refuses_what_swift_refuses() {
    let micros =
        |text: &str, minutes: bool| Duration::parse_text(text, minutes).map(Duration::as_micros);
    assert_eq!(micros("250us", true), Some(250));
    assert_eq!(micros("500ms", true), Some(500_000));
    assert_eq!(micros("2.5s", true), Some(2_500_000));
    assert_eq!(micros("1m", true), Some(60_000_000));
    assert_eq!(micros("1m", false), None);
    assert_eq!(
        micros("30s", true),
        Duration::from_secs(30).map(Duration::as_micros)
    );
    for bad in [
        "inf", "infs", "nans", "nanms", "1e20s", "-1s", "-0.5ms", "infm", "10", "s", "1 s", "abc",
    ] {
        assert_eq!(micros(bad, true), None, "{bad}");
    }
    assert_eq!(micros("10000000s", true), Some(10_000_000_000_000));
    assert_eq!(micros("10000001s", true), None);
    assert_eq!(Duration::from_micros(Duration::MAX_MICROS + 1), None);
    let max = Duration::from_micros(Duration::MAX_MICROS).expect("bound");
    assert_eq!(max.to_virtual_time().ticks(), 10_000_000_000_000_000);
}

#[test]
fn durations_print_in_their_largest_whole_unit() {
    let text = |micros| Duration::from_micros(micros).map(|d| d.to_string());
    assert_eq!(text(0).as_deref(), Some("0ms"));
    assert_eq!(text(2_000_000).as_deref(), Some("2s"));
    assert_eq!(text(90_000_000).as_deref(), Some("90s"));
    assert_eq!(text(15_000).as_deref(), Some("15ms"));
    assert_eq!(text(1_500).as_deref(), Some("1500us"));
}
