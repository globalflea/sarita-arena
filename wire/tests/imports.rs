// Copyright (c) 2026 the Sarita project authors

//! `import`: relative to the importing file, each file once, cycles and unreadable files reported at the import.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use common::UDP;
use sarita_arena_wire::{Failure, Protocol, load, load_with, parse};

fn read(files: &[(&str, &str)]) -> Result<Protocol, Failure> {
    let files: BTreeMap<&str, &str> = files.iter().copied().collect();
    let mut reader = |path: &Path| {
        let name = path.display().to_string();
        let text = files.get(name.as_str()).map(|t| (*t).to_owned());
        text.ok_or_else(|| "no such file".to_owned())
    };
    load_with(Path::new("packs/one/main.awire"), &mut reader)
}

#[test]
fn an_import_brings_in_another_files_types_once() {
    let main = format!(
        "import \"../common/types.awire\";\nimport \"near.awire\";\n{UDP}message M {{ a: A, b: B }}"
    );
    let protocol = read(&[
        ("packs/one/main.awire", &main),
        (
            "packs/one/near.awire",
            "import \"../common/types.awire\";\nstruct B { a: A }",
        ),
        ("packs/common/types.awire", "struct A { x: u8 }"),
    ])
    .unwrap_or_else(|e| panic!("{e}"));
    let names: Vec<&str> = protocol.types.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["M", "A", "B"]);
    assert_eq!(
        protocol.files,
        [
            "packs/one/main.awire",
            "packs/common/types.awire",
            "packs/one/near.awire"
        ]
    );
    let places: Vec<usize> = protocol.types.iter().map(|t| t.at.file).collect();
    assert_eq!(places, [0, 1, 2]);
}

#[test]
fn a_circular_import_is_reported_with_its_chain() {
    let main = format!("import \"a.awire\";\n{UDP}message M {{ x: u8 }}");
    let failure = read(&[
        ("packs/one/main.awire", &main),
        ("packs/one/a.awire", "\n  import \"b.awire\";"),
        ("packs/one/b.awire", "import \"./a.awire\";"),
    ])
    .expect_err("a cycle");
    assert_eq!(
        failure.to_string(),
        "packs/one/b.awire:1:8: circular import: packs/one/a.awire → packs/one/b.awire → packs/one/a.awire"
    );
}

#[test]
fn a_mistake_in_an_imported_file_names_that_file() {
    let main = format!("import \"a.awire\";\n{UDP}message M {{ x: A }}");
    let failure = read(&[
        ("packs/one/main.awire", &main),
        (
            "packs/one/a.awire",
            "struct A { x: u65 }\nprotocol \"q\" { }",
        ),
    ])
    .expect_err("mistakes");
    let text = failure.to_string();
    assert!(
        text.contains("packs/one/a.awire:1:15: the width of `u65`"),
        "{text}"
    );
    assert!(
        text.contains("packs/one/a.awire:2:10: an imported file has a `protocol` block"),
        "{text}"
    );
}

#[test]
fn an_import_that_cannot_be_followed_is_reported_where_it_is_written() {
    for (path, message) in [
        (
            "missing.awire",
            "cannot read 'packs/one/missing.awire': no such file",
        ),
        (
            "/etc/hosts",
            "(expected a relative path to a file ending in `.awire`)",
        ),
        ("types.txt", "cannot import \"types.txt\""),
    ] {
        let main = format!("import \"{path}\";\n{UDP}message M {{ x: u8 }}");
        let failure = read(&[("packs/one/main.awire", &main)]).expect_err("unreadable");
        let text = failure.to_string();
        assert!(text.starts_with("packs/one/main.awire:1:8: "), "{text}");
        assert!(text.contains(message), "{text}");
    }
    let failure = parse(
        "t.awire",
        &format!("import \"a.awire\";{UDP}message M {{ x: u8 }}"),
    );
    assert!(
        failure
            .expect_err("text alone")
            .to_string()
            .contains("cannot import files")
    );
}

#[test]
fn endless_imports_stop_at_the_limit() {
    let mut count = 0;
    let mut reader = |_: &Path| {
        count += 1;
        Ok(format!("import \"f{count}.awire\";"))
    };
    let failure = load_with(Path::new("main.awire"), &mut reader).expect_err("too deep");
    assert!(failure.to_string().contains("too many imports"));
}

#[test]
fn a_file_that_cannot_be_read_is_not_a_list_of_mistakes() {
    let failure = load(Path::new("no/such/file.awire")).expect_err("missing");
    assert!(matches!(failure, Failure::Unreadable { .. }));
    assert!(failure.errors().is_empty());
}
