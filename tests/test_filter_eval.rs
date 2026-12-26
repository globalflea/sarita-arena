// Copyright (c) 2026 the Sarita project authors

//! Filter expressions evaluated on frames: every field, every operator, paths, durations, regular expressions and
//! what a missing path does under each operator and under `not` (the guide's chapter 17, "Filter expressions").

use sarita_arena::VirtualTime;
use sarita_arena::filter::{Filter, like};
use sarita_arena::trace::Frame;

/// Frame 7 at 1.5 s from `Device1`, a `DELIVERED` with a structured payload.
fn frame() -> Frame {
    let payload = r#"{"count":3,"flag":true,"items":[{"id":"a1","n":1},{"id":"b2","n":2}],"name":"Line A","nothing":null,"odd key":"x/y","text":"12"}"#;
    Frame::new(
        7,
        VirtualTime::from_ticks(1_500_000_000),
        "Device1",
        "DELIVERED",
        payload,
    )
}

fn holds(expression: &str) -> bool {
    let filter = Filter::parse(expression).unwrap_or_else(|e| panic!("{expression}: {e}"));
    filter.matches(&frame())
}

fn check(cases: &[(&str, bool)]) {
    for (expression, want) in cases {
        assert_eq!(holds(expression), *want, "{expression}");
    }
}

#[test]
fn every_field_reads_its_part_of_the_frame() {
    check(&[
        ("n = 7", true),
        ("n > 6 and n < 8", true),
        ("time = 1.5", true),
        ("time = 1500ms", true),
        ("time >= 1s and time < 2s", true),
        ("time > 1m", false),
        ("source = Device1", true),
        ("source = device1", false),
        ("type = DELIVERED", true),
        ("class = messages", true),
        ("class = faults", false),
        ("text contains \"Device1 DELIVERED {\"", true),
        ("payload contains \"Line A\"", true),
        ("payload.count = 3", true),
        ("payload.name = \"Line A\"", true),
    ]);
}

#[test]
fn and_binds_tighter_than_or_and_not_tighter_than_both() {
    check(&[
        ("n = 1 and n = 2 or n = 7", true),
        ("n = 7 or n = 1 and n = 2", true),
        ("(n = 7 or n = 1) and n = 2", false),
        ("not n = 1 and n = 7", true),
        ("not (n = 7 and n = 1)", true),
        ("not n = 7 or n = 7", true),
        ("not not n = 7", true),
        ("NOT n = 7 OR n = 1", false),
    ]);
}

#[test]
fn every_operator_compares_as_specified() {
    check(&[
        ("payload.count != 4", true),
        ("payload.count <= 3", true),
        ("payload.count >= 3.0", true),
        ("payload.count < 3", false),
        // Text against a number literal compares as text ("12" is a string in the payload).
        ("payload.text = 12", true),
        ("payload.text > 100", true),
        ("payload.name contains Line", true),
        ("payload.name like \"Line *\"", true),
        ("payload.name like \"Line ?\"", true),
        ("payload.name like Line", false),
        ("source in (Device2, Device1)", true),
        ("source in (Device2)", false),
        ("payload.flag = true", true),
        ("payload.nothing = null", true),
        ("payload.nothing exists", true),
        ("payload.items exists", true),
        (
            "payload.items[0] = \"{\\\"id\\\":\\\"a1\\\",\\\"n\\\":1}\"",
            true,
        ),
        ("source =~ /^dev/i", true),
        ("source =~ /^dev/", false),
        ("source !~ /^Dev/", false),
        ("payload =~ /x\\/y/", true),
        ("type =~ /^(DELIVERED|RESPONSE)$/", true),
    ]);
}

#[test]
fn paths_take_names_quoted_names_indexes_and_any_element() {
    check(&[
        ("payload.items[1].id = b2", true),
        ("payload.items[2].id exists", false),
        ("payload.items[*].id = b2", true),
        ("payload.items[*].n > 1", true),
        ("payload.items[*].n > 2", false),
        ("payload[\"odd key\"] = \"x/y\"", true),
        ("payload[\"items\"][0][\"id\"] = a1", true),
        ("payload.items.id exists", false),
        ("payload.count[0] exists", false),
    ]);
}

#[test]
fn a_missing_path_is_false_under_every_operator_and_true_under_not() {
    for op in [
        "= 1",
        "!= 1",
        "< 1",
        "<= 1",
        "> 1",
        ">= 1",
        "contains x",
        "like *",
        "=~ /./",
        "!~ /./",
        "in (1, 2)",
        "exists",
    ] {
        let expression = format!("payload.absent {op}");
        assert!(!holds(&expression), "{expression}");
        assert!(holds(&format!("not {expression}")), "not {expression}");
    }
    // A payload that is not JSON has no paths, but its text is there.
    let plain = Frame::new(1, VirtualTime::from_ticks(0), "Panel", "LOG", "plain words");
    let filter = Filter::parse("payload.a exists or payload.a != 1").unwrap();
    assert!(!filter.matches(&plain));
    assert!(
        Filter::parse("payload = \"plain words\"")
            .unwrap()
            .matches(&plain)
    );
    assert!(Filter::parse("class = actions").unwrap().matches(&plain));
}

#[test]
fn regular_expression_flags_change_the_match() {
    let multi = Frame::new(
        1,
        VirtualTime::from_ticks(0),
        "Panel",
        "LOG",
        "first\nsecond",
    );
    let cases = [
        ("payload =~ /^second$/", false),
        ("payload =~ /^second$/m", true),
        ("payload =~ /first.second/", false),
        ("payload =~ /first.second/s", true),
        ("payload =~ /f i r s t/x", true),
        ("payload =~ /FIRST/im", true),
        ("payload =~ /\\d/", false),
    ];
    for (expression, want) in cases {
        assert_eq!(
            Filter::parse(expression).unwrap().matches(&multi),
            want,
            "{expression}"
        );
    }
}

#[test]
fn wildcards_match_the_whole_value() {
    for (text, pattern, want) in [
        ("abc", "abc", true),
        ("abc", "a*", true),
        ("abc", "*c", true),
        ("abc", "a?c", true),
        ("abc", "a?", false),
        ("", "*", true),
        ("", "?", false),
        ("aaab", "*a*b", true),
        ("aaaa", "*a*b", false),
        ("x/y/z", "*/*", true),
    ] {
        assert_eq!(like(text, pattern), want, "{text} like {pattern}");
    }
}
