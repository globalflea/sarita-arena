// Copyright (c) 2026 the Sarita project authors

//! The lexer: the Swift lexer tests, and the line and column of every token and error.

use sarita_arena::lang::token::{Keyword, TokenKind};
use sarita_arena::lang::{Duration, Position, SyntaxErrorKind, contains_comments, tokenize};

fn kinds(source: &str) -> Vec<TokenKind> {
    tokenize(source, "t.arena")
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .map(|t| t.kind)
        .collect()
}

fn micros(n: u64) -> TokenKind {
    TokenKind::Duration(Duration::from_micros(n).expect("in range"))
}

fn error_at(source: &str) -> (usize, usize, SyntaxErrorKind) {
    let error = tokenize(source, "t.arena").expect_err("must fail");
    assert_eq!(error.location.file, "t.arena");
    (error.location.line, error.location.column, error.kind)
}

#[test]
fn duration_literals_in_every_unit() {
    assert_eq!(
        kinds("500us 15ms 2s 3.5s 1m 2MS 1.0000004s"),
        [
            micros(500),
            micros(15_000),
            micros(2_000_000),
            micros(3_500_000),
            micros(60_000_000),
            micros(2_000),
            micros(1_000_000),
            TokenKind::Eof
        ]
    );
}

#[test]
fn link_and_comparison_operators() {
    let found = kinds("Client -> Leader <-> Replica == != <= >= && || ! < > - --");
    assert_eq!(found[1], TokenKind::Arrow);
    assert_eq!(found[3], TokenKind::BidirectionalLink);
    assert_eq!(
        found[5..],
        [
            TokenKind::EqualEqual,
            TokenKind::NotEqual,
            TokenKind::LessEqual,
            TokenKind::GreaterEqual,
            TokenKind::AndAnd,
            TokenKind::OrOr,
            TokenKind::Bang,
            TokenKind::Less,
            TokenKind::Greater,
            TokenKind::Minus,
            TokenKind::Minus,
            TokenKind::Minus,
            TokenKind::Eof
        ]
    );
}

#[test]
fn comments_are_skipped_and_strings_resolve_escapes() {
    let source = "// line comment\n# another\n/* multi\n   line */\nscenario \"RaftCluster\" {\n    description: \"Line 1\\nLine 2 \\q \\\\ \\\"\";\n}";
    let found = kinds(source);
    assert!(found.contains(&TokenKind::Keyword(Keyword::Scenario)));
    assert!(found.contains(&TokenKind::Str("RaftCluster".into())));
    assert!(found.contains(&TokenKind::Str("Line 1\nLine 2 q \\ \"".into())));
    let tokens = tokenize(source, "").expect("lexes");
    assert_eq!(tokens[0].position, Position { line: 5, column: 1 });
    assert!(contains_comments(source));
    assert!(!contains_comments("log \"# not // a comment\";"));
}

#[test]
fn names_may_hold_dashes_so_a_minus_needs_spaces() {
    assert_eq!(
        kinds("Arena.Time-start")[2],
        TokenKind::Identifier("Time-start".into())
    );
    assert_eq!(
        kinds("Device-1 _x")[..2],
        [
            TokenKind::Identifier("Device-1".into()),
            TokenKind::Identifier("_x".into())
        ]
    );
    assert_eq!(
        kinds("true false at")[..3],
        [
            TokenKind::Boolean(true),
            TokenKind::Boolean(false),
            TokenKind::Keyword(Keyword::At)
        ]
    );
}

#[test]
fn the_keywords_are_those_the_guide_lists() {
    let guide = "after agenda all always array arrive assert at barrier boolean cast chaos crash delay description drop \
                 emit entails eventually every for from heal headers import include integer invariants is latency link \
                 mesh mock node not number object on partition path payload phase plays rate real requires response \
                 restart role rule salience scene scenario scoped share signal storyline string tempo then timeline \
                 timeout to topology trigger validate when within";
    let mut ours: Vec<&str> = Keyword::ALL.iter().map(|k| k.as_str()).collect();
    ours.sort_unstable();
    let mut listed: Vec<&str> = guide.split_whitespace().collect();
    listed.sort_unstable();
    assert_eq!(ours, listed);
    assert!(
        ours.iter()
            .all(|word| Keyword::from_text(word).is_some_and(|k| k.as_str() == *word))
    );
}

#[test]
fn windows_line_endings_count_lines_and_end_comments() {
    let source = "# comment\r\nscenario \"S\" {\r\n  // more\r\n  description: \"d\";\r\n}\r\n";
    let tokens = tokenize(source, "").expect("lexes");
    assert_eq!(tokens[0].kind, TokenKind::Keyword(Keyword::Scenario));
    assert_eq!(tokens[0].position, Position { line: 2, column: 1 });
    assert_eq!(tokens[3].position, Position { line: 4, column: 3 });
}

#[test]
fn an_escaped_line_break_inside_a_string_still_counts_as_a_line() {
    let tokens = tokenize("\"a\\\nb\" x", "").expect("lexes");
    assert_eq!(tokens[0].kind, TokenKind::Str("a\nb".into()));
    assert_eq!(tokens[1].position, Position { line: 2, column: 4 });
}

#[test]
fn errors_point_at_the_start_of_the_bad_token() {
    assert_eq!(
        error_at("log \"abc"),
        (1, 5, SyntaxErrorKind::UnterminatedString)
    );
    assert_eq!(
        error_at("a\n  /* never closed *"),
        (2, 3, SyntaxErrorKind::UnterminatedComment)
    );
    assert_eq!(
        error_at("x 5xs"),
        (1, 3, SyntaxErrorKind::InvalidDuration("5xs".into()))
    );
    assert_eq!(
        error_at("50%"),
        (1, 1, SyntaxErrorKind::InvalidDuration("50%".into()))
    );
    assert_eq!(
        error_at("-1s 1e5"),
        (1, 5, SyntaxErrorKind::InvalidDuration("1e".into()))
    );
    assert_eq!(
        error_at("10000001s"),
        (1, 1, SyntaxErrorKind::InvalidDuration("10000001s".into()))
    );
    assert_eq!(
        error_at("99999999999999999999"),
        (
            1,
            1,
            SyntaxErrorKind::InvalidNumber("99999999999999999999".into())
        )
    );
    assert_eq!(
        error_at("1.2.3"),
        (1, 1, SyntaxErrorKind::InvalidNumber("1.2.3".into()))
    );
    assert_eq!(
        error_at("ok\n\t@"),
        (2, 2, SyntaxErrorKind::UnexpectedCharacter('@'))
    );
    assert_eq!(
        error_at("٣"),
        (1, 1, SyntaxErrorKind::InvalidNumber("٣".into()))
    );
}

#[test]
fn the_end_of_file_token_sits_after_the_last_character() {
    let tokens = tokenize("a\nbc", "").expect("lexes");
    assert_eq!(
        tokens.last().map(|t| t.position),
        Some(Position { line: 2, column: 3 })
    );
    assert_eq!(tokenize("", "").expect("lexes").len(), 1);
}
