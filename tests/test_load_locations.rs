// Copyright (c) 2026 the Sarita project authors

//! Load errors carry a location: a name declared twice is shown at the second declaration with the
//! first one named; a link, mesh or cast that names something undeclared at the link, mesh or cast; a missing,
//! circular, too deep or unreadable import at its `import` statement.

mod common;

use sarita_arena::lang::{
    ImportResolver, LoadError, MAX_IMPORT_DEPTH, check_semantics, parse_scenario,
};

/// The analyzer's messages for `text` (a file named `s.arena`), one per error.
fn errors(text: &str) -> Vec<String> {
    let scenario = parse_scenario(text, "s.arena").unwrap();
    check_semantics(&scenario)
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn a_name_declared_twice_is_located_at_the_second_declaration_and_names_the_first() {
    let text = r#"scenario "S" {
    topology {
        node A: "a";
        node A: "a";
        mock M: "m.grl";
        mock M: "m.grl";
        role R { rule X { when Event.Type == "x" then log "x"; } rule X { when Event.Type == "y" then log "y"; } }
        role R { }
        cast A plays R;
    }
    barrier "B" requires [A] timeout 1s;
    barrier "B" requires [A] timeout 1s;
    rule Go { at 1ms then log "a"; }
    rule Go { at 2ms then emit A -> A: "P" as p; emit A -> A: "Q" as p; }
}"#;
    assert_eq!(
        errors(text),
        [
            "s.arena:4:9: duplicateNodeName: 'A' is declared more than once (first declared at s.arena:3:9)",
            "s.arena:6:9: duplicateNodeName: 'M' is declared more than once (first declared at s.arena:5:9)",
            "s.arena:7:66: duplicateRule: rule 'R.X' is declared more than once (first declared at s.arena:7:18)",
            "s.arena:8:9: duplicateRole: role 'R' is declared more than once (first declared at s.arena:7:9)",
            "s.arena:14:5: duplicateRule: rule 'Go' is declared more than once (first declared at s.arena:13:5)",
            "s.arena:9:9: duplicateNodeName: 'A' is declared more than once (first declared at s.arena:3:9)",
            "s.arena:12:5: duplicateBarrier: barrier 'B' is declared more than once (first declared at s.arena:11:5)",
            "s.arena:14:50: duplicateExchange: 'as p' is used by more than one emit (first declared at s.arena:14:27)",
        ]
    );
}

#[test]
fn undeclared_names_in_links_meshes_and_casts_are_located_there() {
    let text = r#"scenario "S" {
    topology {
        node A: "a";
        link A <-> Nobody;
        mesh [A, Ghost];
        cast Actor plays Missing;
    }
}"#;
    assert_eq!(
        errors(text),
        [
            "s.arena:6:9: undefinedRole: 'Actor' plays 'Missing', which is not declared",
            "s.arena:4:9: undefinedNode: 'Nobody' is not a declared node",
            "s.arena:5:9: undefinedNode: 'Ghost' is not a declared node",
        ]
    );
}

#[test]
fn a_duplicate_from_an_imported_file_names_both_files() {
    let dir = common::scratch_folder("dup-import");
    common::write(&dir, "lib.arena", "topology {\n    node A: \"a\";\n}\n");
    let root = common::write(
        &dir,
        "s.arena",
        "import \"lib.arena\";\nscenario \"S\" { topology { node A: \"a\"; } }",
    );
    let scenario = ImportResolver::default().resolve_file(&root).unwrap();
    let errors: Vec<String> = check_semantics(&scenario)
        .iter()
        .map(ToString::to_string)
        .collect();
    let (lib, s) = (dir.join("lib.arena"), dir.join("s.arena"));
    assert_eq!(
        errors,
        [format!(
            "{}:2:5: duplicateNodeName: 'A' is declared more than once (first declared at {}:2:27)",
            lib.display(),
            s.display()
        )]
    );
}

#[test]
fn import_errors_are_located_at_the_import_statement() {
    let dir = common::scratch_folder("import-sites");
    let missing = common::write(&dir, "missing.arena", "// a comment\nimport \"nowhere\";\n");
    let error = ImportResolver::default()
        .resolve_file(&missing)
        .unwrap_err();
    assert!(matches!(error, LoadError::NotFound { .. }), "{error:?}");
    let text = error.to_string();
    let expected = format!(
        "{}:2:1: import \"nowhere\" not found (looked in ",
        missing.display()
    );
    assert!(text.starts_with(&expected), "{text}");

    common::write(&dir, "a.arena", "import \"b.arena\";\n");
    common::write(&dir, "b.arena", "\n\n  import \"a.arena\";\n");
    let error = ImportResolver::default()
        .resolve_file(&dir.join("a.arena"))
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "{}:3:3: circular import: a.arena -> b.arena -> a.arena",
            dir.join("b.arena").display()
        )
    );

    std::fs::write(dir.join("bin.arena"), [0xff, 0xfe, 0x00]).unwrap();
    let reads = common::write(&dir, "reads.arena", "import \"bin.arena\";");
    let error = ImportResolver::default().resolve_file(&reads).unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with(&format!("{}:1:1: cannot read ", reads.display())),
        "{error}"
    );
    // The file being loaded has no statement naming it.
    let error = ImportResolver::default()
        .resolve_file(&dir.join("bin.arena"))
        .unwrap_err();
    assert!(error.to_string().starts_with("cannot read "), "{error}");
}

#[test]
fn imports_nested_too_deep_are_located_at_the_import_one_level_too_deep() {
    let dir = common::scratch_folder("deep-sites");
    for level in 0..=MAX_IMPORT_DEPTH {
        let text = format!("import \"f{}.arena\";", level + 1);
        common::write(&dir, &format!("f{level}.arena"), &text);
    }
    let error = ImportResolver::default()
        .resolve_file(&dir.join("f0.arena"))
        .unwrap_err();
    let last = dir.join(format!("f{}.arena", MAX_IMPORT_DEPTH - 1));
    assert!(
        error
            .to_string()
            .starts_with(&format!("{}:1:1: imports nested more than", last.display())),
        "{error}"
    );
}

#[test]
fn the_same_path_imported_twice_is_located_at_each_statement() {
    let dir = common::scratch_folder("twice");
    let root = common::write(&dir, "s.arena", "import \"x\";\nimport \"x\";\n");
    let error = ImportResolver::default().resolve_file(&root).unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with(&format!("{}:1:1:", root.display())),
        "{error}"
    );
}
