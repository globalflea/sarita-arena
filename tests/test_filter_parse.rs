// Copyright (c) 2026 the Sarita project authors

//! Parsing filter expressions: the normal form, the JSON form of the tree, positioned errors for a representative
//! set of mistakes (regular expressions pointed at inside the pattern), and the limits.

use sarita_arena::filter::{Filter, FilterError, MAX_DEPTH, MAX_IN_VALUES, MAX_LENGTH};
use serde_json::json;

fn error(expression: &str) -> FilterError {
    match Filter::parse(expression) {
        Ok(filter) => panic!("{expression:?} parsed as {filter}"),
        Err(error) => error,
    }
}

fn normal(expression: &str) -> String {
    Filter::parse(expression)
        .unwrap_or_else(|e| panic!("{expression}: {e}"))
        .to_string()
}

#[test]
fn the_normal_form_is_minimal_and_keeps_groups() {
    let cases = [
        ("n=1", "n = 1"),
        ("n = 1 AND n = 2 Or n = 3", "n = 1 and n = 2 or n = 3"),
        ("(n = 1 or n = 2) and n = 3", "(n = 1 or n = 2) and n = 3"),
        ("((n = 1))", "n = 1"),
        ("(n = 1 and n = 2) and n = 3", "(n = 1 and n = 2) and n = 3"),
        (
            "(n = 1 and n = 2) or (n = 3 or n = 4)",
            "n = 1 and n = 2 or (n = 3 or n = 4)",
        ),
        ("not (n = 1 or n = 2)", "not (n = 1 or n = 2)"),
        ("NOT not n = 1", "not not n = 1"),
        ("source = Device1", "source = \"Device1\""),
        (
            "source in ( a ,\"b c\",3 )",
            "source in (\"a\", \"b c\", 3)",
        ),
        (
            "payload.items[*][\"odd key\"][0].id exists",
            "payload.items[*][\"odd key\"][0].id exists",
        ),
        ("payload[\"plain\"] = TRUE", "payload.plain = true"),
        ("time > 500ms and time <= 2", "time > 500ms and time <= 2"),
        (
            "type =~ /^UUT_(STOPPED|READY)$/i",
            "type =~ /^UUT_(STOPPED|READY)$/i",
        ),
        ("payload !~ /a\\/b/", "payload !~ /a\\/b/"),
        ("text like \"a*\\\"b?\"", "text like \"a*\\\"b?\""),
        ("payload.x = null", "payload.x = null"),
    ];
    for (written, want) in cases {
        assert_eq!(normal(written), want, "{written}");
        assert_eq!(normal(want), want, "{want} is its own normal form");
    }
}

#[test]
fn the_tree_serialises_to_the_documented_json() {
    let filter = Filter::parse(
        "(source = Device1 and not payload.items[*].id in (a, 2)) or type =~ /x/i or payload[\"k\"] exists",
    )
    .unwrap();
    let want = json!({ "node": "or", "children": [
        { "node": "and", "children": [
            { "node": "cond", "field": "source", "path": [], "op": "=", "value": { "text": "Device1" } },
            { "node": "not", "children": [
                { "node": "cond", "field": "payload", "path": [{ "name": "items" }, { "any": true }, { "name": "id" }],
                  "op": "in", "value": [{ "text": "a" }, { "number": "2" }] }
            ] }
        ] },
        { "node": "cond", "field": "type", "path": [], "op": "=~", "value": { "pattern": "x", "flags": "i" } },
        { "node": "cond", "field": "payload", "path": [{ "name": "k" }], "op": "exists" }
    ] });
    assert_eq!(filter.to_json(), want);
    let literals = Filter::parse("time < 2s or payload[0] = false or payload = null").unwrap();
    let values: Vec<_> = literals.to_json()["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["value"].clone())
        .collect();
    assert_eq!(
        values,
        [
            json!({ "duration": "2s" }),
            json!({ "bool": false }),
            json!({ "null": true })
        ]
    );
}

#[test]
fn mistakes_are_reported_where_they_are() {
    // (expression, offset, line, column, words of the message, words of what was expected)
    let cases: [(&str, usize, usize, usize, &str, &str); 20] = [
        ("", 0, 1, 1, "ends too early", "payload"),
        ("type = ", 7, 1, 8, "ends too early", "a value"),
        ("typo = x", 0, 1, 1, "unknown field 'typo'", "source"),
        ("n = 1 and", 9, 1, 10, "ends too early", "payload"),
        ("(n = 1", 6, 1, 7, "ends too early", "')'"),
        ("n = 1)", 5, 1, 6, "')' without '('", "the end"),
        ("source = \"abc", 9, 1, 10, "unterminated string", "'\"'"),
        ("n == 1", 2, 1, 3, "'==' is written '='", "'='"),
        ("n = and", 4, 1, 5, "keyword", "a value"),
        ("source in (a b)", 13, 1, 14, "'b'", "',' or ')'"),
        ("n = 1\nand typo = 2", 10, 2, 5, "unknown field", "type"),
        ("n @ 1", 2, 1, 3, "unexpected character '@'", ""),
        ("payload.a..b = 1", 10, 1, 11, "bad member name", "[*]"),
        ("n[0] = 1", 0, 1, 1, "'n' has no path", "payload"),
        ("source nearly x", 7, 1, 8, "'nearly'", "contains"),
        ("source = \"\\q\"", 10, 1, 11, "unknown escape", "\\n"),
        ("payload =~ /a(b/", 13, 1, 14, "bad regular expression", ""),
        (
            "payload =~ /a/q",
            14,
            1,
            15,
            "bad flag 'q'",
            "i, m, s and x",
        ),
        ("payload =~ \"a\"", 11, 1, 12, "/pattern/", "'/'"),
        (
            "payload =~ /abc",
            11,
            1,
            12,
            "unterminated regular expression",
            "'/'",
        ),
    ];
    for (expression, offset, line, column, message, expected) in cases {
        let error = error(expression);
        assert_eq!(
            (error.offset, error.line, error.column),
            (offset, line, column),
            "{expression:?}: {error}"
        );
        assert!(error.message.contains(message), "{expression:?}: {error}");
        if !expected.is_empty() {
            assert!(
                error
                    .expected
                    .as_deref()
                    .is_some_and(|e| e.contains(expected)),
                "{expression:?}: {error}"
            );
        }
    }
}

#[test]
fn unsupported_patterns_are_reported_inside_the_pattern() {
    // Look-around and backreferences are not in the engine's syntax, by design; the mistake is pointed at.
    for (expression, offset) in [
        ("payload =~ /x(?=a)/", 13),
        ("payload =~ /(a)\\1/", 15),
        ("payload =~ /a\\/b(/", 16),
        ("source =~ /[z-a]/", 12),
        ("payload =~ /é(/", 14),
    ] {
        let error = error(expression);
        assert!(
            error.message.starts_with("bad regular expression"),
            "{expression}: {error}"
        );
        assert_eq!(error.offset, offset, "{expression}: {error}");
    }
    // A pattern that is too large compiled is refused too (at the pattern).
    let huge = format!("payload =~ /{}/", "(?:a{1000}){1000}");
    assert!(error(&huge).message.starts_with("bad regular expression"));
}

#[test]
fn the_limits_are_positioned_errors() {
    let long = format!("source = \"{}\"", "x".repeat(MAX_LENGTH));
    let error = error(&long);
    assert_eq!(error.offset, MAX_LENGTH);
    assert!(error.message.contains("longer than 8192 bytes"), "{error}");
    let deep_ok = format!("{}n = 1", "not ".repeat(MAX_DEPTH));
    assert!(Filter::parse(&deep_ok).is_ok());
    let deep = format!("{}n = 1", "not ".repeat(MAX_DEPTH + 1));
    let error = self::error(&deep);
    assert_eq!(error.offset, 4 * MAX_DEPTH);
    assert!(error.message.contains("nesting deeper than 64"), "{error}");
    let parens = format!(
        "{}n = 1{}",
        "(".repeat(MAX_DEPTH + 1),
        ")".repeat(MAX_DEPTH + 1)
    );
    assert_eq!(self::error(&parens).offset, MAX_DEPTH);
    let values = |count: usize| {
        (0..count)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",")
    };
    assert!(Filter::parse(&format!("n in ({})", values(MAX_IN_VALUES))).is_ok());
    let error = self::error(&format!("n in ({})", values(MAX_IN_VALUES + 1)));
    assert!(error.message.contains("more than 256 values"), "{error}");
    assert_eq!(
        error.offset,
        format!("n in ({},", values(MAX_IN_VALUES)).len()
    );
}

#[test]
fn the_caret_points_at_the_mistake() {
    let expression = "source = Device1 and\n\ttypo = 2";
    let error = error(expression);
    assert_eq!((error.line, error.column), (2, 2));
    assert_eq!(error.caret(expression), "\ttypo = 2\n\t^");
    assert_eq!(
        error.to_string(),
        "line 2, column 2: unknown field 'typo' (expected n, time, source, type, class, text, payload or payload.<path>)"
    );
    let wide = "source = \"é\" and @";
    let error = self::error(wide);
    assert_eq!(error.column, 18);
    assert_eq!(error.caret(wide), format!("{wide}\n{}^", " ".repeat(17)));
}

#[test]
fn an_unknown_class_is_a_positioned_error_not_an_empty_match() {
    for (expression, offset) in [
        ("class = fault", 8),
        ("class = other", 8),
        ("type = A or class != Faults", 21),
        ("class in (messages, 3)", 20),
    ] {
        let error = error(expression);
        assert_eq!(error.offset, offset, "{expression}: {error}");
        assert!(error.message.ends_with("is not a frame class"), "{error}");
        assert_eq!(
            error.expected.as_deref(),
            Some("one of messages, faults, lifecycle, rules, checks, actions, internal")
        );
    }
    for fine in [
        "class = faults",
        "class in (messages, \"checks\")",
        "class contains fa",
        "class =~ /^f/",
        "payload.class = other",
    ] {
        assert!(Filter::parse(fine).is_ok(), "{fine}");
    }
}
