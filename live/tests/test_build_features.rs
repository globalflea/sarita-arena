// Copyright (c) 2026 the Sarita project authors

//! Builds without a protocol (Cargo features `http`, `mqtt`, `adapter`, `wire`): what needs the missing protocol is refused before
//! anything starts, naming the protocol and the feature; a message to a real node in a build without HTTP is a
//! `LIVE_ERROR`. Each test runs only in the builds it is about; the default build has none of them.

// Helpers and imports are used only by the builds that lack a protocol.
#![cfg_attr(
    all(feature = "http", feature = "mqtt", feature = "adapter"),
    allow(unused_imports, dead_code)
)]

mod common;

use std::collections::BTreeMap;

use sarita_arena_live::LiveError;
use sarita_arena_live::env::{BoundPorts, resolve, resolve_uuts};

use common::{environment, plan, temp_dir};

const SCENARIO: &str = r#"scenario "S" {
    topology { node Tester: "client"; node Service: "uut"; }
    rule Go agenda "Init" { at 0ms then emit Tester -> Service: "GET" path "/x" as r; }
}"#;

/// The refusal of `env_text` resolved against [`SCENARIO`], also without a scenario (suites).
fn refusal(label: &str, env_text: &str) -> (String, String) {
    let dir = temp_dir(label);
    let plan = plan(&dir, SCENARIO);
    let env = environment(&dir, env_text);
    let none = BTreeMap::new();
    let with = resolve(&env, &plan, &none, &BoundPorts::default()).unwrap_err();
    let without = resolve_uuts(&env, &none, &BoundPorts::default()).unwrap_err();
    assert!(matches!(with, LiveError::NotInBuild { .. }), "{with}");
    (with.to_string(), without.to_string())
}

#[test]
#[cfg(not(feature = "http"))]
fn without_http_mocks_proxies_and_uut_checks_are_refused_naming_the_feature() {
    let tail = "needs HTTP, which is not in this build of sarita-arena-runner (built without the Cargo feature `http`)";
    for (env_text, subject) in [
        (
            r#"environment "t" { mock Dev { protocol: "http"; listen: "127.0.0.1:0"; } }"#,
            "env.arena:1:19: mock Dev",
        ),
        (
            r#"environment "t" { proxy Service { protocol: "http"; listen: "127.0.0.1:0"; upstream: "http://x"; } }"#,
            "env.arena:1:19: proxy Service",
        ),
        (
            r#"environment "t" { uut Service { protocol: "http"; url: "http://127.0.0.1:9"; ready: "GET /health"; } }"#,
            "env.arena:1:19: uut Service (its `ready` check)",
        ),
        (
            r#"environment "t" { uut Service { protocol: "http"; url: "http://127.0.0.1:9"; reset: "POST /reset"; } }"#,
            "env.arena:1:19: uut Service (its `reset` call)",
        ),
        (
            r#"environment "t" { uut Service { protocol: "http"; url: "https://127.0.0.1:9"; tls { ca: "ca.pem"; } } }"#,
            "env.arena:1:19: uut Service (its `tls` block)",
        ),
    ] {
        let (with, without) = refusal("no-http", env_text);
        assert_eq!(with, format!("{subject} {tail}"));
        assert_eq!(without, with);
    }
}

#[test]
#[cfg(not(feature = "mqtt"))]
fn without_mqtt_an_mqtt_mock_is_refused_naming_the_feature() {
    let (with, without) = refusal(
        "no-mqtt",
        r#"environment "t" { mock Dev[*] { protocol: "mqtt"; url: "mqtt://127.0.0.1:1883"; } }"#,
    );
    assert_eq!(
        with,
        "env.arena:1:19: mock Dev[*] needs MQTT, which is not in this build of sarita-arena-runner (built without the Cargo feature `mqtt`)"
    );
    assert_eq!(without, with);
}

#[test]
#[cfg(not(feature = "http"))]
fn without_http_a_message_to_a_real_node_is_a_live_error_naming_the_feature() {
    let dir = temp_dir("no-http-send");
    let plan = plan(&dir, SCENARIO);
    let env = environment(
        &dir,
        r#"environment "t" { uut Service { protocol: "http"; url: "http://127.0.0.1:9"; } }"#,
    );
    let reserved = sarita_arena_live::ReservedPorts::default();
    let outcome = common::run(&plan, &env, common::millis(300), &reserved);
    let failures = common::failures(&outcome);
    assert!(
        failures.iter().any(|f| f.contains(
            "cannot send GET to Service: real nodes are reached over HTTP, which is not in this build of sarita-arena-runner (built without the Cargo feature `http`)"
        )),
        "{failures:?}"
    );
}

#[test]
#[cfg(not(feature = "http"))]
fn without_http_a_suite_with_an_http_hook_is_refused_before_it_starts() {
    use sarita_arena_live::LiveRuntime;
    use sarita_arena_live::suite::{SuiteError, SuiteFile, SuiteOptions, run_suite};
    let dir = temp_dir("no-http-suite");
    common::write(&dir, "a.arena", SCENARIO);
    let path = common::write(
        &dir,
        "suite.arena",
        r#"suite "S" { scenarios: "a.arena"; beforeEach { http Service: GET "/x"; } }"#,
    );
    let suite = SuiteFile::load(&path).unwrap();
    let options = SuiteOptions {
        project_root: dir.clone(),
        ..SuiteOptions::default()
    };
    let runtime = LiveRuntime::new().unwrap();
    let error = run_suite(&suite, &options, &runtime, &mut |_| {}).unwrap_err();
    assert!(matches!(
        error,
        SuiteError::Live(LiveError::NotInBuild { .. })
    ));
    assert!(
        error.to_string().ends_with(
            ": an http hook needs HTTP, which is not in this build of sarita-arena-runner (built without the Cargo feature `http`)"
        ),
        "{error}"
    );
}

#[test]
#[cfg(not(feature = "adapter"))]
fn without_adapter_an_adapter_block_and_a_node_bound_to_one_are_refused_naming_the_feature() {
    let tail = "needs adapter links, which is not in this build of sarita-arena-runner (built without the Cargo feature `adapter`)";
    for (env_text, subject) in [
        (
            r#"environment "t" { adapter A { start: "a"; } }"#,
            "env.arena:1:19: adapter A",
        ),
        (
            r#"environment "t" { mock Dev { protocol: "A"; } adapter A { start: "a"; } }"#,
            "env.arena:1:30: mock Dev (its `protocol`)",
        ),
        (
            r#"environment "t" { uut Service { protocol: "A"; } adapter A { start: "a"; } }"#,
            "env.arena:1:33: uut Service (its `protocol`)",
        ),
    ] {
        let (with, without) = refusal("no-adapter", env_text);
        assert_eq!(with, format!("{subject} {tail}"));
        assert_eq!(without, with);
    }
}

#[test]
#[cfg(not(feature = "wire"))]
fn without_wire_a_described_protocol_is_refused_naming_the_feature() {
    let dir = temp_dir("no-wire");
    let text = "protocol \"p\" { endian: big; bits: msb_first; transport: tcp; message: M; }\nmessage M { x: u8 }\n";
    common::write(&dir, "Protocols/p/protocol.awire", text);
    let env = environment(
        &dir,
        r#"environment "t" { uut Service { protocol: "p"; url: "tcp://127.0.0.1:9"; } }"#,
    );
    let error = resolve_uuts(&env, &BTreeMap::new(), &BoundPorts::default()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "env.arena:1:33: uut Service (its `protocol`) needs the transport for described protocols, which is not in this build of sarita-arena-runner (built without the Cargo feature `wire`)"
    );
}
