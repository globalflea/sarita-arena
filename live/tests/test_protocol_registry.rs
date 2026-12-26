// Copyright (c) 2026 the Sarita project authors

//! The registry of protocol packs: the built-in ones follow the Cargo features, descriptions are found on the search
//! path in its order.

mod common;

use std::path::{Path, PathBuf};

use sarita_arena_live::packs::{Registry, SearchPath, Source};

use common::{temp_dir, write};

/// A description of protocol `name` in `dir/folder/protocol.awire`.
fn description(dir: &Path, folder: &str, name: &str) {
    let text = format!(
        "protocol \"{name}\" {{ endian: big; bits: msb_first; transport: udp; message: M; }}\nmessage M {{ x: u8 }}\n"
    );
    write(dir, &format!("{folder}/protocol.awire"), &text);
}

fn registry(path: &SearchPath) -> Registry {
    let mut registry = Registry::built_in();
    registry.add_descriptions(path).unwrap();
    registry
}

#[test]
fn the_built_in_packs_are_those_of_the_cargo_features() {
    let registry = Registry::built_in();
    let names: Vec<&str> = registry.packs().iter().map(|p| p.name.as_str()).collect();
    let mut expected = Vec::new();
    if cfg!(feature = "http") {
        expected.push("http");
    }
    if cfg!(feature = "mqtt") {
        expected.push("mqtt");
    }
    assert_eq!(names, expected);
    for pack in registry.packs() {
        assert!(pack.provides.request_and_answer.is_some());
        assert!(pack.provides.unsolicited.is_some());
        let http = pack.name == "http";
        assert_eq!(pack.provides.readiness.is_some(), http);
        assert_eq!(pack.provides.reset.is_some(), http);
    }
    assert_eq!(registry.clashes(), Vec::<String>::new());
}

#[test]
fn folders_are_searched_in_order_and_each_pack_is_read_once() {
    let dir = temp_dir("packs-order");
    for (folder, name) in [
        ("given/z", "one"),
        ("listed/b", "three"),
        ("listed/a", "two"),
        ("env/Protocols/c", "four"),
    ] {
        description(&dir, folder, name);
    }
    write(&dir, "given/no-pack/README.md", "nothing");
    let given = [dir.join("given"), dir.join("env/../given")];
    let listed = std::env::join_paths([dir.join("listed")]).unwrap();
    let path = SearchPath::new(&given, Some(&listed), Some(&dir.join("env")));
    let folders: Vec<PathBuf> = path.folders().map(Path::to_path_buf).collect();
    let mut expected = given.to_vec();
    expected.extend([
        dir.join("listed"),
        dir.join("env/Protocols"),
        PathBuf::from("Protocols"),
    ]);
    assert_eq!(folders, expected);
    let registry = registry(&path);
    let found: Vec<&str> = registry
        .packs()
        .iter()
        .filter(|p| matches!(p.source, Source::Description { .. }))
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(found, ["one", "two", "three", "four"]);
    let one = registry.find("one").unwrap().unwrap();
    assert_eq!(one.provides.unsolicited.as_deref(), Some("M"));
    assert_eq!(one.provides.request_and_answer, None);
}

#[test]
fn a_folder_asked_for_by_name_must_be_there() {
    let dir = temp_dir("packs-missing");
    let gone = dir.join("gone");
    let mut registry = Registry::default();
    let path = SearchPath::new(std::slice::from_ref(&gone), None, None);
    let error = registry.add_descriptions(&path).unwrap_err().to_string();
    let start = format!(
        "cannot read the folder of protocol packs '{}' (--protocols): ",
        gone.display()
    );
    assert!(error.starts_with(&start), "{error}");
    let path = SearchPath::new(&[], Some(gone.as_os_str()), None);
    let error = registry.add_descriptions(&path).unwrap_err().to_string();
    assert!(error.contains("(SARITA_ARENA_PROTOCOLS)"), "{error}");
    // `Protocols/` beside an environment need not exist.
    let path = SearchPath::new(&[], None, Some(&dir));
    registry.add_descriptions(&path).unwrap();
}
