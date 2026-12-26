// Copyright (c) 2026 the Sarita project authors

//! Where syntax errors point, for the inputs the Swift tests and the guide reject on purpose. Every position here
//! is the one the Swift parser reports, except where a comment says otherwise.

use sarita_arena::lang::{SyntaxErrorKind, parse_scenario};

/// The line, column and kind of the error `source` gives.
fn error_at(source: &str) -> (usize, usize, SyntaxErrorKind) {
    let error = parse_scenario(source, "m.arena").expect_err("must fail");
    (error.location.line, error.location.column, error.kind)
}

fn expected(text: &str) -> impl Fn(&SyntaxErrorKind) -> bool + '_ {
    move |kind| matches!(kind, SyntaxErrorKind::UnexpectedToken { expected, .. } if expected == text)
}

#[test]
fn syntax_errors_point_at_the_offending_token_and_say_what_was_expected() {
    let (line, column, kind) = error_at(
        "scenario \"S\" {\n    rule R {\n        when body.at == 1\n        then log \"x\";\n    }\n}",
    );
    assert_eq!((line, column), (3, 19));
    assert!(expected("member name after '.'")(&kind), "{kind}");

    let (line, column, kind) = error_at(r#"scenario "S" { topology { mock D[3..1]: "d.grl"; } }"#);
    assert_eq!((line, column), (1, 27));
    assert!(matches!(kind, SyntaxErrorKind::InvalidProperty { name, .. } if name == "3..1"));

    let (_, column, kind) =
        error_at(r#"scenario "S" { topology { mock D: "d.grl" [colour: "red"]; } }"#);
    assert_eq!(column, 44);
    assert!(matches!(kind, SyntaxErrorKind::InvalidProperty { name, .. } if name == "colour"));

    let (_, column, _) =
        error_at(r#"topology { node A: "a"; node B: "b"; link A <-> B [loss: 1.5]; }"#);
    assert_eq!(column, 52);

    let rule = |action: &str| format!("scenario \"S\" {{ rule R {{ at 1ms then {action} }} }}");
    let at = 37; // the column where the action starts in `rule(…)`
    let (_, column, kind) = error_at(&rule("chaos duplicate D1 rate 0.1 for 1s;"));
    assert_eq!(column, at + 16);
    assert!(
        expected("'to' or 'from' after 'duplicate'")(&kind),
        "{kind}"
    );
    let (_, column, _) = error_at(&rule("chaos corrupt to D1 rate 2 for 1s;"));
    assert_eq!(column, at + 25);
    let (_, column, _) = error_at(&rule("chaos status from D1 code 42 for 1s;"));
    assert_eq!(column, at + 26);
    let (_, column, kind) = error_at(&rule("chaos fault D1 \"JAM\" for 1s;"));
    assert_eq!(column, at + 15);
    assert!(expected("'code'")(&kind));
    let (_, column, kind) = error_at(&rule("chaos heal D1;"));
    assert_eq!(column, at + 11);
    assert!(matches!(kind, SyntaxErrorKind::Unsupported(_)));
    let (_, column, kind) = error_at(&rule("assert(x is 5);"));
    assert_eq!(
        column,
        at + 12,
        "Swift points one token further, past the bad type name"
    );
    assert!(expected("type name after 'is'")(&kind));
    let (_, column, kind) = error_at(&rule("log body[\"\"];"));
    assert!(
        matches!(kind, SyntaxErrorKind::UnexpectedToken { .. }),
        "{kind}"
    );
    assert_eq!(column, at + 4);
    let (_, column, kind) = error_at(&rule("assert(body[\"\"] == 1);"));
    assert_eq!(column, at + 7);
    assert!(matches!(kind, SyntaxErrorKind::UnreadablePath(p) if p == "body."));

    let (_, column, kind) = error_at(r#"rule R { every 0ms then log "x"; }"#);
    assert_eq!(column, 16);
    assert!(matches!(kind, SyntaxErrorKind::InvalidProperty { name, .. } if name == "every"));

    let (line, column, kind) = error_at("scenario \"S\" {\n");
    assert_eq!((line, column), (2, 1));
    assert!(
        matches!(kind, SyntaxErrorKind::UnexpectedToken { found, .. } if found == "end of file")
    );
}

#[test]
fn a_mock_range_may_hold_ten_thousand_instances_and_no_more() {
    assert!(parse_scenario(r#"topology { mock D[0..9999]: "d.grl"; }"#, "").is_ok());
    assert!(parse_scenario(r#"topology { mock D[0..10000]: "d.grl"; }"#, "").is_err());
    assert!(parse_scenario(r#"topology { mock D[5..5]: "d.grl"; }"#, "").is_ok());
}
