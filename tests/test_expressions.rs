// Copyright (c) 2026 the Sarita project authors

//! Expression semantics (user guide chapter 8), including every `assert` of `ex14_expressions.arena`.

mod common;

use std::path::Path;

use common::needs::{GUIDE, needs};
use sarita_arena::expr::{evaluate, holds};
use sarita_arena::lang::ast::{Action, BinaryOp, Expr, Literal, TypeName, VarPath};
use sarita_arena::lang::{parse_expression, parse_scenario};
use sarita_arena::value::{Object, Value, decode_json};

fn object(json: &str) -> Object {
    match decode_json(json.as_bytes()) {
        Ok(Value::Object(fields)) => fields,
        other => panic!("not an object: {other:?}"),
    }
}

fn eval(text: &str, context: &Object) -> Value {
    evaluate(
        &parse_expression(text, "t").unwrap_or_else(|e| panic!("{text}: {e}")),
        context,
    )
}

#[test]
fn every_assert_of_ex14_holds_with_the_values_its_first_rule_shares() {
    if !needs(GUIDE) {
        return;
    }
    let path = Path::new("Docs/UserGuide/examples/ex14_expressions.arena");
    let scenario = parse_scenario(&common::read(path), "ex14").expect("ex14 parses");
    let share = scenario.rules[0]
        .actions
        .iter()
        .find_map(|action| match action {
            Action::Share { payload, .. } => Some(payload),
            _ => None,
        });
    // A share of an object stores its fields under the node running the rule (Coordinator for scenario rules).
    let shared = evaluate(share.expect("rule Facts shares"), &Object::new());
    assert!(matches!(shared, Value::Object(_)));
    let context = Object::from([
        (
            "Shared".to_owned(),
            Value::Object(Object::from([("Coordinator".to_owned(), shared)])),
        ),
        (
            "Arena".to_owned(),
            Value::Object(Object::from([("Time".to_owned(), Value::Integer(1_000))])),
        ),
    ]);
    let mut checked = 0;
    for action in &scenario.rules[1].actions {
        let Action::Assert {
            condition, message, ..
        } = action
        else {
            continue;
        };
        assert_eq!(
            evaluate(condition, &context),
            Value::Boolean(true),
            "{message:?}"
        );
        checked += 1;
    }
    assert_eq!(checked, 29);
}

#[test]
fn precedence_and_type_checks_follow_the_swift_parser_tests() {
    let two_plus = Expr::binary(
        BinaryOp::Equal,
        Expr::binary(
            BinaryOp::Add,
            Expr::Literal(Literal::Integer(2)),
            Expr::binary(
                BinaryOp::Multiply,
                Expr::Literal(Literal::Integer(3)),
                Expr::Literal(Literal::Integer(4)),
            ),
        ),
        Expr::Literal(Literal::Integer(14)),
    );
    assert!(holds(&two_plus, &Object::new()));
    assert_eq!(parse_expression("2 + 3 * 4 == 14", "t"), Ok(two_plus));

    let context = object(r#"{"name": "Flight101", "alt": 35000, "coords": {"lat": 48.8}}"#);
    let check = |path: &str, type_name: TypeName| Expr::TypeCheck {
        path: VarPath::from_text(path).expect("path"),
        type_name,
    };
    assert!(holds(&check("name", TypeName::String), &context));
    assert!(holds(&check("alt", TypeName::Number), &context));
    assert!(holds(&check("coords", TypeName::Object), &context));
    assert!(!holds(&check("name", TypeName::Number), &context));
    assert!(holds(&check("coords.lat", TypeName::Real), &context));
}

#[test]
fn contains_and_matches_follow_the_swift_expectation_tests() {
    let context = object(r#"{"o": {"a": 1, "b": [2, 3], "s": "hello"}}"#);
    for (text, expected) in [
        (r#"o contains { "a": 1.0, "b": [3] }"#, true),
        (r#"o contains { "a": 2 }"#, false),
        ("o.b contains 3", true),
        (r#"o.s contains "ell""#, true),
        (r#"o.s matches "^h.*o$""#, true),
        (r#"o.s matches "^x""#, false),
        (r#"o.s contains """#, false),
        (r#"o.s matches "(""#, false),
        (r#"o.b contains [3, 2.0]"#, true),
        (r#"3 contains 3"#, false),
    ] {
        assert_eq!(eval(text, &context), Value::Boolean(expected), "{text}");
    }
}

#[test]
fn arithmetic_is_total_and_strict_about_types() {
    let none = Object::new();
    for (text, expected) in [
        ("7 / 2", Value::Real(3.5)),
        ("1 / 0", Value::Null),
        ("1.5 / 0.0", Value::Null),
        ("7 % 0", Value::Null),
        ("7.0 % 2", Value::Null),
        ("9223372036854775807 + 1", Value::Null),
        ("-9223372036854775807 - 2", Value::Null),
        ("4611686018427387904 * 2", Value::Null),
        ("2 * 3", Value::Integer(6)),
        ("2 - 3.5", Value::Real(-1.5)),
        ("\"a\" + 1", Value::Null),
        ("\"a\" - \"b\"", Value::Null),
        ("-\"a\"", Value::Null),
        ("-(-9223372036854775807 - 1)", Value::Null),
        ("1500us", Value::Integer(1_500)),
        ("math.abs(-3)", Value::Integer(3)),
        ("MATH.ABS(-2.5)", Value::Real(2.5)),
        (
            "math.abs(-9223372036854775807 - 1)",
            Value::Real(9.223_372_036_854_776e18),
        ),
        ("math.abs(\"x\")", Value::Null),
        ("nosuch(1)", Value::Null),
        ("undefined.name", Value::Null),
        ("null == undefined", Value::Boolean(true)),
    ] {
        assert_eq!(eval(text, &none), expected, "{text}");
    }
}

#[test]
fn logic_treats_only_true_as_true_and_comparisons_need_numbers() {
    let none = Object::new();
    for (text, expected) in [
        ("1 && true", false),
        ("\"x\" || false", false),
        ("!1", true),
        ("not null", true),
        ("3 == 3.0", false),
        ("3 <= 3.0", true),
        ("\"a\" < \"b\"", false),
        ("null < 1", false),
        ("[1, 2] == [1, 2]", true),
        ("{ b: 1, a: 2 } == { \"a\": 2, \"b\": 1 }", true),
        ("2s > 1999ms", true),
    ] {
        assert_eq!(eval(text, &none), Value::Boolean(expected), "{text}");
    }
}

#[test]
fn bracketed_keys_read_like_the_swift_path_text() {
    let context = object(r#"{"body": {"at": 1, "a": {"b": 2}, "list": [10, 20]}}"#);
    assert_eq!(eval(r#"body["at"]"#, &context), Value::Integer(1));
    assert_eq!(eval(r#"body["a.b"]"#, &context), Value::Integer(2));
    assert_eq!(eval(r#"body["list"][1]"#, &context), Value::Integer(20));
    assert_eq!(eval(r#"body["[1]"]"#, &context), Value::Null);
    assert_eq!(eval("body.list[5]", &context), Value::Null);
    assert_eq!(eval("body.list is array", &context), Value::Boolean(true));
    assert_eq!(
        eval("body.missing is string", &context),
        Value::Boolean(false)
    );
}
