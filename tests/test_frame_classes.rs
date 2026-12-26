// Copyright (c) 2026 the Sarita project authors

//! Every frame type the tool records has a deliberate class: the all-caps names in the sources of the core and the
//! live crate are either in `FRAME_TYPES` or listed here as names that are not frame types. A new frame type
//! fails this test until it is classified (guide 17, "Frame classes").

use std::collections::BTreeSet;
use std::path::Path;

use sarita_arena::trace::{FRAME_TYPES, FrameClass, class_of};

/// All-caps names in the sources that are not frame types (environment variables, protocols, report words, …).
const NOT_FRAME_TYPES: &[&str] = &[
    "ARENA_ADAPTER_SOCKET",
    "ARENA_ADAPTER_TOKEN",
    "ARENA_SCENARIO",
    "ARENA_SUITE_DIR",
    "AWAIT",
    "CARGO_PKG_VERSION",
    "CLOSE",
    // What a stop sent on Windows (`live/src/process/group/windows.rs`), as SIGTERM on Unix.
    "CTRL_BREAK",
    "ERROR",
    "FAILED",
    "HTTP",
    "MAIN",
    "MESSAGE",
    "SARITA_ARENA_PROTOCOLS",
    "MQTT",
    "OFFLINE",
    "OUT_DIR",
    "PASSED",
    // An example message type in a comment (`report/choice.rs`).
    "REQ",
    "RESET",
    "SIGKILL",
    "SIGTERM",
    "UNKNOWN",
];

fn rust_files(folder: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

/// Every string literal of all-caps words joined by `_` in the sources (`"LOG"`, `"UUT_READY"`).
fn names_in_sources() -> BTreeSet<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for folder in ["src", "live/src"] {
        rust_files(&root.join(folder), &mut files);
    }
    let quoted = regex::Regex::new(r#""([A-Z][A-Z0-9]*(?:_[A-Z0-9]+)*)""#).unwrap();
    let mut names = BTreeSet::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for found in quoted.captures_iter(&text) {
            if found[1].len() >= 3 {
                names.insert(found[1].to_owned());
            }
        }
    }
    names
}

#[test]
fn every_frame_type_in_the_sources_has_a_deliberate_class() {
    let classified: BTreeSet<&str> = FRAME_TYPES.iter().map(|(name, _)| *name).collect();
    let unclassified: Vec<String> = names_in_sources()
        .into_iter()
        .filter(|n| !classified.contains(n.as_str()) && !NOT_FRAME_TYPES.contains(&n.as_str()))
        .collect();
    assert!(
        unclassified.is_empty(),
        "classify these in src/trace/class.rs (FRAME_TYPES), or list them in NOT_FRAME_TYPES: {unclassified:?}"
    );
}

#[test]
fn error_frames_of_every_node_kind_are_classified() {
    // `NodeBehaviour::kind` names the `<KIND>_ERROR` frame: `node` (the default), `mock`, `real` (live).
    for kind in ["NODE_ERROR", "MOCK_ERROR", "REAL_ERROR", "LIVE_ERROR"] {
        assert_eq!(class_of(kind), FrameClass::Checks, "{kind}");
    }
}

#[test]
fn the_table_has_no_duplicates_and_known_types_land_in_their_class() {
    let mut seen = BTreeSet::new();
    for (name, _) in FRAME_TYPES {
        assert!(seen.insert(*name), "{name} twice");
    }
    let cases = [
        ("DELIVERED", "messages"),
        ("POST", "messages"),
        ("PACKET_BLOCKED", "faults"),
        ("CLIENT_GAVE_UP", "faults"),
        ("UUT_READY", "lifecycle"),
        ("UUT_CONNECTED", "lifecycle"),
        ("UUT_DISCONNECTED", "lifecycle"),
        ("UUT_LISTEN", "lifecycle"),
        ("MOCK_CONNECTED", "lifecycle"),
        ("MOCK_DISCONNECTED", "lifecycle"),
        ("MOCK_LISTEN", "lifecycle"),
        ("DISCONNECTED", "faults"),
        ("RULE_FIRED", "rules"),
        ("EXPECTATION_FAILED", "checks"),
        ("ACTION_DONE", "actions"),
        ("NAME_BOUND", "actions"),
        ("BARRIER_ARRIVAL", "internal"),
        ("PING", "messages"),
        ("delivered", "messages"),
    ];
    for (name, class) in cases {
        assert_eq!(class_of(name).as_str(), class, "{name}");
    }
    let names: Vec<&str> = FrameClass::ALL.iter().map(|c| c.as_str()).collect();
    assert_eq!(
        names,
        [
            "messages",
            "faults",
            "lifecycle",
            "rules",
            "checks",
            "actions",
            "internal",
        ]
    );
}

#[test]
fn classes_are_found_by_their_exact_name_only() {
    for class in FrameClass::ALL {
        assert_eq!(FrameClass::from_name(class.as_str()), Some(class));
    }
    for unknown in ["other", "fault", "Faults", "", " messages"] {
        assert_eq!(FrameClass::from_name(unknown), None, "{unknown:?}");
    }
}
