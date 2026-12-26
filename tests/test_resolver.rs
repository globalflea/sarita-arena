// Copyright (c) 2026 the Sarita project authors

//! The import resolver: the Swift resolver tests, mock paths, cycles, depth and missing files.

mod common;

use std::path::Path;

use sarita_arena::lang::{
    ImportResolver, LoadError, MAX_IMPORT_DEPTH, SourcePath, SyntaxErrorKind,
};

#[test]
fn transitive_imports_merge_topologies_and_keep_the_root_name() {
    let dir = common::scratch_folder("transitive");
    common::write(
        &dir,
        "base_nodes.arena",
        "topology {\n    node Database: \"db_node\";\n}\n",
    );
    common::write(
        &dir,
        "app_topology.arena",
        "import \"base_nodes\";\ntopology { node AppServer: \"app_node\"; link AppServer <-> Database; }\n",
    );
    let root = common::write(
        &dir,
        "main_scenario.arena",
        "import \"app_topology.arena\";\nscenario \"ThreeTierTest\" { barrier \"sync\" requires [AppServer, Database] timeout 10s; }\n",
    );
    let merged = ImportResolver::new(vec![dir.clone()])
        .resolve_file(&root)
        .expect("resolves");
    assert_eq!(merged.name, "ThreeTierTest");
    assert_eq!(merged.topology.nodes.len(), 2);
    assert_eq!(merged.topology.links.len(), 1);
    assert_eq!(merged.barriers.len(), 1);
    assert_eq!(merged.imports, ["app_topology.arena"]);
}

#[test]
fn a_file_imported_twice_is_merged_once() {
    let dir = common::scratch_folder("diamond");
    common::write(
        &dir,
        "common_types.arena",
        "topology { role WorkerRole { capacity: \"10\"; } }",
    );
    common::write(
        &dir,
        "branch_b.arena",
        "import \"common_types.arena\";\ntopology { node Worker1: WorkerRole; }",
    );
    common::write(
        &dir,
        "branch_c.arena",
        "import \"./common_types.arena\";\ntopology { node Worker2: WorkerRole; }",
    );
    let root = common::write(
        &dir,
        "root.arena",
        "import \"branch_b.arena\";\nimport \"branch_c.arena\";\nscenario \"DiamondScenario\" {}",
    );
    let merged = ImportResolver::default()
        .resolve_file(&root)
        .expect("resolves");
    assert_eq!(merged.name, "DiamondScenario");
    assert_eq!(merged.topology.roles.len(), 1);
    assert_eq!(merged.topology.nodes.len(), 2);
}

#[test]
fn an_import_cycle_is_an_error_showing_the_chain() {
    let dir = common::scratch_folder("cycle");
    let a = common::write(
        &dir,
        "cycle_a.arena",
        "import \"cycle_b.arena\";\nscenario \"CycleA\" {}",
    );
    common::write(
        &dir,
        "cycle_b.arena",
        "import \"sub/../cycle_a.arena\";\nscenario \"CycleB\" {}",
    );
    let error = ImportResolver::default()
        .resolve_file(&a)
        .expect_err("cycle");
    match error {
        LoadError::Circular { chain, .. } => {
            assert_eq!(chain, "cycle_a.arena -> cycle_b.arena -> cycle_a.arena");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn mock_paths_become_absolute_against_the_declaring_file() {
    let fleet = "scenario \"S\" { topology { mock Dev[1..3]: \"dev.grl\" [facts: \"dev.json\", script: \"../js/m.mjs\", contract: \"/abs/c.yaml\"]; } }";
    let ast = ImportResolver::default()
        .resolve_source(fleet, "inline.arena", Path::new("/opt/arena-scenarios"))
        .expect("resolves");
    let mock = &ast.topology.mocks[0];
    assert_eq!(mock.source, "/opt/arena-scenarios/dev.grl");
    assert_eq!(mock.facts_file(), Some("/opt/arena-scenarios/dev.json"));
    assert_eq!(mock.properties["script"], "/opt/js/m.mjs");
    assert_eq!(mock.properties["contract"], "/abs/c.yaml");

    let dir = common::scratch_folder("mocks");
    common::write(
        &dir,
        "lib/devices.arena",
        "topology { mock Device: \"mocks/device.grl\"; }",
    );
    let root = common::write(
        &dir,
        "s.arena",
        "include \"lib/devices\";\nscenario \"S\" {}",
    );
    let merged = ImportResolver::default()
        .resolve_file(&root)
        .expect("resolves");
    assert_eq!(
        Path::new(&merged.topology.mocks[0].source),
        dir.join("lib/mocks/device.grl")
    );
    assert!(
        merged
            .source_map
            .get(&SourcePath::Mock("Device".into()))
            .is_some_and(|l| l.file.ends_with("devices.arena"))
    );
}

#[test]
fn a_missing_import_names_the_path_and_folder() {
    let dir = common::scratch_folder("missing");
    let root = common::write(&dir, "s.arena", "import \"nowhere\";");
    match ImportResolver::default().resolve_file(&root) {
        Err(LoadError::NotFound {
            path,
            base_directory,
            ..
        }) => {
            assert_eq!(path, "nowhere");
            assert_eq!(Path::new(&base_directory), dir);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_syntax_error_in_an_imported_file_carries_that_file() {
    let dir = common::scratch_folder("syntax");
    common::write(&dir, "bad.arena", "topology {\n  node ;\n}");
    let root = common::write(&dir, "s.arena", "import \"bad.arena\";");
    match ImportResolver::default().resolve_file(&root) {
        Err(LoadError::Syntax(error)) => {
            assert!(error.location.file.ends_with("bad.arena"));
            assert_eq!((error.location.line, error.location.column), (2, 8));
            assert!(matches!(
                error.kind,
                SyntaxErrorKind::UnexpectedToken { .. }
            ));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn imports_nest_at_most_thirty_two_levels() {
    let dir = common::scratch_folder("depth");
    for level in 0..=MAX_IMPORT_DEPTH {
        common::write(
            &dir,
            &format!("f{level}.arena"),
            &format!("import \"f{}.arena\";", level + 1),
        );
    }
    common::write(&dir, &format!("f{}.arena", MAX_IMPORT_DEPTH + 1), "");
    let error = ImportResolver::default()
        .resolve_file(&dir.join("f0.arena"))
        .expect_err("too deep");
    assert!(
        matches!(error, LoadError::TooDeep { depth: 32, .. }),
        "{error}"
    );
    let ok = ImportResolver::default().resolve_file(&dir.join("f2.arena")); // 32 files: depths 0 to 31
    assert!(ok.is_ok(), "{ok:?}");
}

#[test]
fn a_file_that_is_not_text_is_unreadable() {
    let dir = common::scratch_folder("binary");
    std::fs::write(dir.join("bin.arena"), [0xff, 0xfe, 0x00]).expect("write");
    let root = common::write(&dir, "s.arena", "import \"bin.arena\";");
    assert!(matches!(
        ImportResolver::default().resolve_file(&root),
        Err(LoadError::Unreadable { .. })
    ));
}
