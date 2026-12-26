// Copyright (c) 2026 the Sarita project authors

//! Untrusted input: truncated and mutated corpus files, and deep nesting, give a located error or a tree that
//! prints back unchanged; never a panic or a stack overflow.

mod common;

use common::needs::whole_corpus;
use sarita_arena::expr::evaluate;
use sarita_arena::lang::{
    ArenaFile, MAX_BLOCK_DEPTH, MAX_EXPRESSION_DEPTH, SyntaxErrorKind, check_semantics,
    parse_expression, parse_file, print_expression, print_file, shared_warnings,
};
use sarita_arena::value::{Object, decode_json};
use sarita_core::algorithms::Xoshiro256StarStar;

const PALETTE: &[char] = &[
    '{', '}', '(', ')', '[', ']', '"', ';', ':', '.', ',', '-', '*', '/', '#', '\n', '\r', '\\',
    '0', '9', 'a', 'Z', '_', '@', '<', '>', '=', '!', '&', '|', '%', ' ', 'é', '\u{0}', '٣',
];

fn pick(rng: &mut Xoshiro256StarStar, len: usize) -> usize {
    if len == 0 {
        0
    } else {
        (rng.next_u64() % len as u64) as usize
    }
}

/// One random edit of `chars`: truncate, replace, insert, delete a range, or duplicate a slice.
fn mutate(rng: &mut Xoshiro256StarStar, chars: &mut Vec<char>) {
    let at = pick(rng, chars.len());
    let palette = PALETTE[pick(rng, PALETTE.len())];
    match rng.next_u64() % 5 {
        0 => chars.truncate(at),
        1 if at < chars.len() => chars[at] = palette,
        2 => chars.insert(at, palette),
        3 => {
            let end = (at + 1 + pick(rng, 20)).min(chars.len());
            chars.drain(at..end);
        }
        _ => {
            let end = (at + 1 + pick(rng, 40)).min(chars.len());
            let slice: Vec<char> = chars[at..end].to_vec();
            chars.splice(at..at, slice);
        }
    }
}

/// Parses `source`; an error must be located, a tree must survive print → parse and the analyzer.
fn check(source: &str, label: &str) -> bool {
    match parse_file(source, "fuzz.arena") {
        Err(error) => {
            assert!(
                error.location.line >= 1 && error.location.column >= 1,
                "{label}: {error}"
            );
            assert_eq!(error.location.file, "fuzz.arena");
            false
        }
        Ok(parsed) => {
            let printed = print_file(&parsed);
            let again = parse_file(&printed, "fuzz.arena")
                .unwrap_or_else(|e| panic!("{label}: {e}\n{printed}"));
            assert_eq!(again, parsed, "{label}\n{printed}");
            if let ArenaFile::Scenario(scenario) = &parsed {
                let _ = check_semantics(scenario);
                let _ = shared_warnings(scenario);
                for rule in &scenario.rules {
                    if let Some(condition) = rule.trigger.condition() {
                        let _ = evaluate(condition, &Object::new());
                    }
                }
            }
            true
        }
    }
}

#[test]
fn truncated_and_mutated_corpus_files_never_panic() {
    let mut rng = Xoshiro256StarStar::new(20_261_114);
    let (mut cases, mut parsed) = (0, 0);
    for relative in common::corpus() {
        let original: Vec<char> = common::read(&relative).chars().collect();
        for round in 0..80 {
            let mut chars = original.clone();
            for _ in 0..=round % 4 {
                mutate(&mut rng, &mut chars);
            }
            let source: String = chars.into_iter().collect();
            parsed += usize::from(check(
                &source,
                &format!("{} round {round}", relative.display()),
            ));
            cases += 1;
        }
        for cut in (0..original.len()).step_by(original.len() / 10 + 1) {
            let source: String = original[..cut].iter().collect();
            parsed += usize::from(check(
                &source,
                &format!("{} cut at {cut}", relative.display()),
            ));
            cases += 1;
        }
    }
    eprintln!("robustness: {cases} cases, {parsed} parsed and round-tripped");
    let (some_cases, some_parsed) = if whole_corpus() {
        (3_000, 100)
    } else {
        (500, 20)
    };
    assert!(cases > some_cases, "{cases}");
    assert!(
        parsed > some_parsed,
        "only {parsed} of {cases} mutated files parsed; the round-trip check saw too few"
    );
}

fn too_deep(source: &str) {
    match parse_file(source, "deep.arena") {
        Err(error) => assert!(
            matches!(error.kind, SyntaxErrorKind::TooDeep { .. }),
            "{error}"
        ),
        Ok(_) => panic!("accepted"),
    }
}

#[test]
fn deep_nesting_is_refused_without_overflowing_the_stack() {
    let rule = |condition: &str| format!("rule R {{ when {condition} then log \"x\"; }}");
    too_deep(&rule(&"(".repeat(100_000)));
    too_deep(&rule(&format!("{}x", "!".repeat(100_000))));
    too_deep(&rule(&format!("{}x", "- ".repeat(100_000))));
    too_deep(&rule(&"[".repeat(100_000)));
    too_deep(&rule(&"{ a: ".repeat(100_000)));
    too_deep(&rule(&"f(".repeat(100_000)));
    too_deep(&rule(&format!("1{}", " + 1".repeat(100_000))));
    too_deep(&rule(&format!("x{}", " && x".repeat(100_000))));
    too_deep(&format!(
        "rule R {{ at 0ms then {} }}",
        "after 1ms { ".repeat(100_000)
    ));
    too_deep(&format!(
        "invariants {{ {} }}",
        "scoped (scene: \"s\") { ".repeat(100_000)
    ));
    assert!(decode_json("[".repeat(100_000).as_bytes()).is_err());
}

#[test]
fn trees_at_the_depth_limits_print_text_that_parses_back() {
    let deepest_not = format!("{}x", "!".repeat(MAX_EXPRESSION_DEPTH - 1));
    let chain = format!("1{}", " - 1".repeat(MAX_EXPRESSION_DEPTH - 1));
    let nested_arrays = format!(
        "{}{}",
        "[".repeat(MAX_EXPRESSION_DEPTH - 1),
        "]".repeat(MAX_EXPRESSION_DEPTH - 1)
    );
    for source in [deepest_not, chain, nested_arrays] {
        let expr = parse_expression(&source, "e").unwrap_or_else(|e| panic!("{e}"));
        let printed = print_expression(&expr);
        assert_eq!(parse_expression(&printed, "e"), Ok(expr), "{printed}");
    }
    assert!(parse_expression(&format!("{}x", "!".repeat(MAX_EXPRESSION_DEPTH)), "e").is_err());
    let blocks = format!(
        "rule R {{ at 0ms then {}log \"x\";{} }}",
        "after 1ms { ".repeat(MAX_BLOCK_DEPTH),
        " }".repeat(MAX_BLOCK_DEPTH)
    );
    assert!(check(&blocks, "deepest after blocks"));
}

#[test]
fn odd_characters_are_errors_or_text() {
    for source in [
        "\u{0}",
        "rule\u{0}R",
        "\"\u{0}\"",
        "é",
        "x\u{2028}y",
        "\u{feff}scenario \"S\" {}",
        "\\",
        "\"",
    ] {
        check(source, source);
    }
    check("log_\u{0301}", "combining mark");
}
