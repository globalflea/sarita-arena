// Copyright (c) 2026 the Sarita project authors

//! The settings of a component are checked against the pack that its `protocol:` names: a setting of another pack is
//! refused at its place, naming those it has; every property that the workspace's environments use is accepted.

// Some tests need a protocol; in builds without it their helpers and imports go unused.
#![cfg_attr(
    not(all(feature = "http", feature = "mqtt", feature = "adapter")),
    allow(unused_imports, dead_code)
)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sarita_arena_live::env::{BoundPorts, NEUTRAL_PROPERTIES, listen_specs, resolve_uuts};
use sarita_arena_live::{EnvironmentFile, LiveError, ReservedPorts};

use common::needs::whole_corpus;
use common::{environment, temp_dir};

/// Why the environment is refused, the same in a suite and when the ports are reserved.
fn refusal(text: &str) -> String {
    let env = environment(&temp_dir("settings"), text);
    let error = resolve_uuts(&env, &BTreeMap::new(), &BoundPorts::default()).expect_err(text);
    assert!(matches!(error, LiveError::Protocol(..)), "{error}");
    assert_eq!(ReservedPorts::reserve(&env).unwrap_err(), error);
    error.to_string()
}

#[test]
#[cfg(all(feature = "http", feature = "mqtt"))]
fn a_setting_of_another_pack_is_refused_at_its_place_with_those_the_pack_has() {
    let uut = "protocol: \"http\"; url: \"http://h\";";
    let mock = "protocol: \"http\"; listen: \"127.0.0.1:0\";";
    let mqtt = "protocol: \"mqtt\"; url: \"mqtt://h\";";
    for (component, text) in [
        (
            format!("uut Service {{ {uut}\n        qos: 1; }}"),
            "uut Service: `qos` is not a setting of protocol 'http' on a uut (it has: ready, reset, events)",
        ),
        // The first one as written, not by name.
        (
            format!("uut Service {{ {uut}\n        version: 5; qos: 1; }}"),
            "uut Service: `version` is not a setting of protocol 'http' on a uut (it has: ready, reset, events)",
        ),
        (
            format!("mock Dev[*] {{ {mock}\n        ready: \"GET /health\"; }}"),
            "mock Dev[*]: `ready` is not a setting of protocol 'http' on a mock (it has none there)",
        ),
        (
            format!("proxy Other {{ {mock}\n        events: \"/events\"; }}"),
            "proxy Other: `events` is not a setting of protocol 'http' on a proxy (it has none there)",
        ),
        (
            format!("mock Dev[*] {{ {mqtt}\n        reset: \"POST /reset\"; }}"),
            "mock Dev[*]: `reset` is not a setting of protocol 'mqtt' on a mock \
             (it has: version, commands, events, replies, qos)",
        ),
        // A word that no pack knows is refused too.
        (
            format!("uut Service {{ {uut}\n        raedy: \"GET /health\"; }}"),
            "uut Service: `raedy` is not a setting of protocol 'http' on a uut (it has: ready, reset, events)",
        ),
    ] {
        let env = format!("environment \"e\" {{\n    {component}\n}}");
        assert_eq!(refusal(&env), format!("env.arena:3:9: {text}"));
    }
}

#[test]
#[cfg(all(feature = "http", feature = "mqtt"))]
fn a_packs_own_settings_and_every_neutral_property_are_accepted() {
    let dir = temp_dir("settings-own");
    let accepted = |text: &str| {
        let env = environment(&dir, &format!("environment \"e\" {{ {text} }}"));
        listen_specs(&env).unwrap_or_else(|e| panic!("{e}"));
    };
    accepted(
        r#"uut Service { protocol: "http"; url: "http://h"; ready: "GET /a"; reset: "POST /b"; events: "/c"; }"#,
    );
    accepted(
        r#"mock Dev { protocol: "mqtt"; url: "h:1"; version: 5; commands: "c"; events: "e"; replies: "r"; qos: 0; }"#,
    );
    let of_uut = NEUTRAL_PROPERTIES
        .iter()
        .filter(|name| !["protocol", "url", "listen"].contains(name));
    for name in of_uut {
        accepted(&format!(
            "uut Service {{ protocol: \"http\"; url: \"http://h\"; {name}: \"x\"; }}"
        ));
    }
}

#[test]
#[cfg(all(feature = "http", feature = "mqtt", feature = "adapter"))]
fn a_node_behind_an_adapter_is_left_to_the_adapter() {
    let env = environment(
        &temp_dir("settings-adapter"),
        r#"environment "e" { adapter Link { start: "a"; } uut Service { protocol: "Link"; qos: 1; reset: true; } }"#,
    );
    listen_specs(&env).unwrap();
}

/// Every `.arena` file below `folder`, without build output and packages.
fn arena_files(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        let kind = entry.file_type().unwrap();
        let skipped = ["target", "node_modules", "ci-out", "dist", ".git", "traces"];
        if kind.is_dir() && !skipped.iter().any(|s| name == *s) {
            arena_files(&path, found);
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "arena") {
            found.push(path);
        }
    }
}

#[test]
#[cfg(all(feature = "http", feature = "mqtt", feature = "adapter"))]
fn no_environment_of_the_workspace_has_a_property_its_protocol_refuses() {
    let mut files = Vec::new();
    arena_files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join(".."),
        &mut files,
    );
    let (mut environments, mut refused) = (0, Vec::new());
    for file in files {
        // Scenarios and suites are no environments.
        let Ok(mut env) = EnvironmentFile::load(&file) else {
            continue;
        };
        // Runs are started in the workspace, which has the packs.
        env.protocols = vec![common::workspace().join("Protocols")];
        environments += 1;
        // Other errors come after the check of the settings: `${PORT}` that only a suite sets.
        if let Err(LiveError::Protocol(text, at)) = listen_specs(&env) {
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            let on_purpose = name == "setting.arena";
            assert!(
                on_purpose || !text.contains("is not a setting of"),
                "{at}: {text}"
            );
            refused.push(name);
        }
    }
    let least = if whole_corpus() { 90 } else { 60 };
    assert!(
        environments >= least,
        "only {environments} environments found"
    );
    // Only the self-test case `protocols` holds environments that are refused, on purpose.
    refused.sort();
    assert_eq!(
        refused,
        [
            "contradicted.arena",
            "described.arena",
            "missing.arena",
            "setting.arena"
        ]
    );
}
