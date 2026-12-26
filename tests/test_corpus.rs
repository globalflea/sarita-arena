// Copyright (c) 2026 the Sarita project authors

//! Every `.arena` file of the corpus (the guide's examples, `Examples/`, the test fixtures): parsed as the right
//! kind, imports resolved, analyzed with exactly the warnings the Swift version gives, and unchanged by print → parse.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use common::needs::{GUIDE, WORKED_EXAMPLE, needs};
use sarita_arena::lang::{ArenaFile, ImportResolver, WarningKind, analyze, parse_file, print_file};

#[derive(Debug, PartialEq)]
enum Kind {
    Scenario,
    Fragment,
    Environment,
    Suite,
}

/// The kind each file should parse as, from where it lives (the corpus's folder layout).
fn expected_kind(path: &Path) -> Kind {
    let text = path.to_string_lossy();
    if text.contains("/envs/") {
        Kind::Environment
    } else if text.ends_with("/suite.arena") || text.ends_with("live_suite.arena") {
        Kind::Suite
    } else if text.contains("/common/") {
        Kind::Fragment
    } else {
        Kind::Scenario
    }
}

fn kind(file: &ArenaFile) -> Kind {
    match file {
        ArenaFile::Scenario(s) if s.is_fragment() => Kind::Fragment,
        ArenaFile::Scenario(_) => Kind::Scenario,
        ArenaFile::Environment(_) => Kind::Environment,
        ArenaFile::Suite(_) => Kind::Suite,
    }
}

/// `all`, less what the parts of the corpus that are not in this copy would add.
fn in_this_copy(all: usize, of_the_guide: usize, of_the_worked_example: usize) -> usize {
    let missing = |part: &str, count: usize| if needs(part) { 0 } else { count };
    all - missing(GUIDE, of_the_guide) - missing(WORKED_EXAMPLE, of_the_worked_example)
}

#[test]
fn the_corpus_has_every_file_the_swift_package_shipped() {
    let files = common::corpus();
    // 47, the eight of the adapter examples (Rust tool only; chapters 18A and 18B), ex17 (a mock's own
    // requests, chapter 11.14; Rust tool only), the ten of the live examples (chapter 18.9 to 18.12: five
    // scenarios, five environments; Rust tool only), and ex18 (chapter 9.3) and live example with its
    // environment (chapter 18.13), and the eight of the described protocols (chapter 18C: four scenarios, four
    // environments).
    assert_eq!(files.len(), in_this_copy(77, 53, 16), "{files:#?}");
}

#[test]
fn every_corpus_file_parses_as_its_kind_and_survives_print_then_parse() {
    for relative in common::corpus() {
        let name = relative.display().to_string();
        let source = common::read(&relative);
        let parsed = parse_file(&source, &name).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(kind(&parsed), expected_kind(&relative), "{name}");
        let printed = print_file(&parsed);
        let again = parse_file(&printed, &name)
            .unwrap_or_else(|e| panic!("{name} printed:\n{printed}\n{e}"));
        assert_eq!(again, parsed, "{name} printed:\n{printed}");
        assert_eq!(
            print_file(&again),
            printed,
            "{name}: printing is not stable"
        );
    }
}

/// Scenario name → warning kinds, for the scenarios of the guide's examples and `Examples/` (the set Swift's
/// `SharedWarningTests.shippedExamples` checks), plus the test fixtures.
#[test]
fn scenarios_resolve_and_analyze_with_the_swift_warnings() {
    let mut warned: BTreeMap<String, Vec<WarningKind>> = BTreeMap::new();
    let mut analyzed = 0;
    for relative in common::corpus() {
        if !matches!(expected_kind(&relative), Kind::Scenario | Kind::Fragment) {
            continue;
        }
        let path = common::corpus_root().join(&relative);
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let scenario = ImportResolver::new(vec![folder])
            .resolve_file(&path)
            .unwrap_or_else(|e| panic!("{}: {e}", relative.display()));
        if scenario.is_fragment() {
            continue;
        }
        analyzed += 1;
        let file_name = relative
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let warnings = match analyze(&scenario) {
            Ok(warnings) => warnings,
            Err(errors) => panic!("{}: {errors}", relative.display()),
        };
        if !warnings.is_empty() {
            warned.insert(file_name, warnings.into_iter().map(|w| w.kind).collect());
        }
    }
    // 39, the four adapter examples of the guide (chapters 18A and 18B), ex17 (chapter 11.14), the five live
    // examples of chapters 18.9 to 18.12, ex18 (chapter 9.3) and the live example of chapter 18.13, and the
    // four of chapter 18C.
    assert_eq!(analyzed, in_this_copy(55, 37, 10));
    let strings = |names: &[&str]| names.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let mut expected = BTreeMap::from([
        (
            "ex04_shared.arena".to_owned(),
            vec![WarningKind::SharedNodeNeverWritten {
                node: "Hub".into(),
                writers: strings(&["Coordinator", "Sensor"]),
                stored_under: strings(&["Coordinator"]),
            }],
        ),
        (
            "ex14_expressions.arena".to_owned(),
            vec![WarningKind::SharedKeyNeverWritten {
                node: "Coordinator".into(),
                key: "missing".into(),
                written: strings(&["flag", "items", "n", "order", "r", "s"]),
            }],
        ),
    ]);
    if !needs(GUIDE) {
        expected.clear(); // both are examples of the guide
    }
    assert_eq!(warned, expected);
}
