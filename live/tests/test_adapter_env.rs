// Copyright (c) 2026 the Sarita project authors

//! Environments with protocol adapters: what is accepted, and every load error, word for word with its location
//! (the adapter blocks and the nodes bound to them are checked before anything starts, also without a scenario).

#![cfg(feature = "adapter")]

mod common;

use std::collections::BTreeMap;

use sarita_arena::value::Value;
use sarita_arena_live::env::{AdapterPlace, BoundPorts, NodeRole, resolve, resolve_uuts};

use common::{environment, plan, temp_dir};

const SCENARIO: &str = r#"scenario "S" {
    topology { node Tester: "client"; node Line: "uut"; node Gate: "gate"; mock Dev[1..2]: "d.grl"; }
}"#;

fn with_scenario(label: &str, env_text: &str) -> Result<sarita_arena_live::LivePlan, String> {
    let dir = temp_dir(label);
    common::write(
        &dir,
        "d.grl",
        r#"rule R { when request.method == "GET" then Respond(200, {}); Complete(); }"#,
    );
    let plan = plan(&dir, SCENARIO);
    let env = environment(&dir, env_text);
    let process_env: BTreeMap<String, String> = [
        ("TOKEN".to_owned(), "s3cret-token".to_owned()),
        ("PORT".to_owned(), "7400".to_owned()),
    ]
    .into();
    let with =
        resolve(&env, &plan, &process_env, &BoundPorts::default()).map_err(|e| e.to_string());
    let without = resolve_uuts(&env, &process_env, &BoundPorts::default())
        .map(|_| ())
        .map_err(|e| e.to_string());
    if let (Err(a), Err(b)) = (&with, &without) {
        assert_eq!(a, b, "the same refusal with and without a scenario");
    }
    with
}

#[test]
fn adapters_and_their_nodes_are_bound_to_the_scenario() {
    let live = with_scenario(
        "adapter-env-ok",
        r#"environment "t" {
    adapter Local { start: "my-adapter --flag"; cwd: "tools"; env { LEVEL: "${PORT}"; } readyTimeout: 2s; }
    adapter Far { connect: "tls://[::1]:${PORT}"; token: "${TOKEN}"; ca: "certs/ca.pem"; }
    mock Dev[*] { protocol: "Local"; config { port: 4840; url: "${PORT}"; } }
    uut Line { protocol: "Far"; reset: true; }
    uut Gate { protocol: "http"; url: "http://127.0.0.1:9"; }
}"#,
    )
    .unwrap();
    assert_eq!(live.adapters.len(), 2);
    let local = &live.adapters[0];
    assert_eq!(
        local
            .nodes
            .iter()
            .map(|n| (n.name.as_str(), n.role))
            .collect::<Vec<_>>(),
        [("Dev1", NodeRole::Mock), ("Dev2", NodeRole::Mock)]
    );
    let config = Value::Object(
        [
            ("port".to_owned(), Value::Integer(4840)),
            ("url".to_owned(), Value::String("7400".into())),
        ]
        .into(),
    );
    assert_eq!(local.nodes[0].config, config);
    assert_eq!(local.ready_timeout, std::time::Duration::from_secs(2));
    assert_eq!(local.start_timeout, std::time::Duration::from_secs(10));
    let AdapterPlace::Local { command, cwd, env } = &local.place else {
        panic!()
    };
    assert_eq!(command, "my-adapter --flag");
    assert!(cwd.as_ref().unwrap().ends_with("tools"));
    assert_eq!(env.get("LEVEL").map(String::as_str), Some("7400"));
    let far = &live.adapters[1];
    assert_eq!(far.nodes.len(), 1);
    assert!(far.nodes[0].reset);
    let AdapterPlace::Remote { address, token, ca } = &far.place else {
        panic!()
    };
    assert_eq!(
        (address.tls, address.host.as_str(), address.port),
        (true, "::1", 7400)
    );
    assert_eq!(token.reveal(), "s3cret-token");
    assert!(
        !format!("{:?}", live).contains("s3cret-token"),
        "the token never shows in a debug form"
    );
    assert!(ca.as_ref().unwrap().ends_with("certs/ca.pem"));
    // Nodes behind adapters are not HTTP nodes, but they are real nodes of the run.
    assert_eq!(live.base_urls().into_keys().collect::<Vec<_>>(), ["Gate"]);
    assert_eq!(
        live.real_nodes().into_iter().collect::<Vec<_>>(),
        ["Gate", "Line"]
    );
    assert!(live.listeners.is_empty());
    assert_eq!(live.uuts[0].via.as_deref(), Some("Far"));
}

#[test]
fn every_adapter_load_error_is_reported_at_its_component() {
    let a = r#"adapter A { start: "x"; }"#;
    for (body, error) in [
        (
            format!(r#"mock Dev[*] {{ via: A; }} {a}"#),
            "env.arena:1:33: mock Dev[*]: `via` is no longer a property: write `protocol: \"A\";` instead",
        ),
        (
            format!(r#"mock Dev[*] {{ protocol: "A"; listen: "127.0.0.1:0"; }} {a}"#),
            "env.arena:1:33: mock Dev[*]: `protocol: \"A\"` and `listen` both bind the node; a node has exactly one binding",
        ),
        (
            format!(r#"mock Dev[*] {{ protocol: "A"; url: "mqtt://127.0.0.1"; }} {a}"#),
            "env.arena:1:33: mock Dev[*]: `protocol: \"A\"` and `url` both bind the node; a node has exactly one binding",
        ),
        (
            format!(r#"uut Line {{ protocol: "A"; url: "http://x"; }} {a}"#),
            "env.arena:1:30: uut Line: `protocol: \"A\"` and `url` both bind the node; a node has exactly one binding",
        ),
        (
            format!(r#"uut Line {{ protocol: "A"; ready: "GET /health"; }} {a}"#),
            "env.arena:1:19: uut Line: `ready` cannot be used behind an adapter (the adapter's Ready is the node's readiness)",
        ),
        (
            format!(r#"uut Line {{ protocol: "A"; reset: "POST /reset"; }} {a}"#),
            "env.arena:1:19: uut Line: `reset` of a node behind an adapter takes no request: write `reset: true` (on a `uut`)",
        ),
        (
            format!(r#"mock Dev[*] {{ protocol: "A"; reset: true; }} {a}"#),
            "env.arena:1:19: mock Dev[*]: `reset` of a node behind an adapter takes no request: write `reset: true` (on a `uut`)",
        ),
        (
            format!(r#"proxy Gate {{ protocol: "A"; }} {a}"#),
            "env.arena:1:32: proxy Gate: `protocol: \"A\"` names an adapter, which carries only a `mock` or a `uut`",
        ),
        (
            r#"mock Dev[*] { protocol: "http"; listen: "127.0.0.1:0"; config { a: 1; } }"#
                .to_owned(),
            "env.arena:1:19: mock Dev[*]: `config` is only for a node bound to an adapter (`protocol: \"Name\";` with the adapter's name)",
        ),
        (
            r#"adapter A { start: "x"; connect: "tls://h:1"; }"#.to_owned(),
            "env.arena:1:19: adapter A: give either `start` (a local adapter) or `connect` (a remote one), not both",
        ),
        (
            r#"adapter A { startTimeout: 1s; }"#.to_owned(),
            "env.arena:1:19: adapter A: needs `start` (a local adapter) or `connect` (a remote one)",
        ),
        (
            r#"adapter A { start: "x"; token: "${TOKEN}"; }"#.to_owned(),
            "env.arena:1:19: adapter A: `token` and `ca` are only for a remote adapter (`connect`); a local one is reached over a private socket",
        ),
        (
            r#"adapter A { connect: "tls://h:1"; cwd: "."; }"#.to_owned(),
            "env.arena:1:19: adapter A: `cwd` and `env` are only for a local adapter (`start`)",
        ),
        (
            r#"adapter A { connect: "tcp://10.0.4.7:7400"; }"#.to_owned(),
            "env.arena:1:19: adapter A: plain `tcp://` is only allowed to a loopback address (127.0.0.1, ::1, localhost); use `tls://` for 10.0.4.7",
        ),
        (
            r#"adapter A { connect: "udp://10.0.4.7:7400"; }"#.to_owned(),
            "env.arena:1:19: adapter A: `connect` must be tls://host:port, or tcp://host:port to a loopback address, not 'udp://10.0.4.7:7400'",
        ),
        (
            r#"adapter A { connect: "tls://10.0.4.7"; }"#.to_owned(),
            "env.arena:1:19: adapter A: invalid `connect` address 'tls://10.0.4.7' (host:port)",
        ),
        (
            r#"adapter A { connect: "tcp://127.0.0.1:7400"; ca: "ca.pem"; }"#.to_owned(),
            "env.arena:1:19: adapter A: `ca` needs a `tls://` address",
        ),
        (
            r#"adapter A[*] { start: "x"; }"#.to_owned(),
            "env.arena:1:19: adapter A[*]: an adapter is one program: its name takes no [*]",
        ),
        (
            r#"adapter A { start: "x"; maxRate: 0; } mock Dev[*] { protocol: "A"; }"#.to_owned(),
            "env.arena:1:19: adapter A: `maxRate` is a whole number of messages a second from 1 to 1000000, not '0'",
        ),
        (
            r#"adapter A { start: "x"; port: 1; }"#.to_owned(),
            "env.arena:1:19: adapter A: unknown property 'port' (known: start, connect, token, ca, cwd, startTimeout, readyTimeout, maxRate)",
        ),
        (
            r#"adapter A { start: "x"; config { a: 1; } }"#.to_owned(),
            "env.arena:1:19: adapter A: `config` belongs on the nodes that use the adapter",
        ),
        (
            format!(r#"{a} adapter A {{ start: "y"; }}"#),
            "env.arena:1:45: adapter A: is declared twice",
        ),
    ] {
        // A mock of HTTP needs it first.
        if body.contains(r#"protocol: "http""#) && !cfg!(feature = "http") {
            continue;
        }
        let text = format!(r#"environment "t" {{ {body} }}"#);
        assert_eq!(
            with_scenario("adapter-env-error", &text).unwrap_err(),
            error,
            "{text}"
        );
    }
}

#[test]
fn an_address_after_interpolation_is_checked_too_and_a_missing_token_variable_is_named_not_shown() {
    let error = with_scenario(
        "adapter-env-late",
        r#"environment "t" { adapter A { connect: "tcp://${HOST}:1"; } uut Line { protocol: "A"; } }"#,
    )
    .unwrap_err();
    assert_eq!(error, "env.arena:1:19: cannot resolve ${HOST}");
    let error = with_scenario(
        "adapter-env-token",
        r#"environment "t" { adapter A { connect: "tls://h:1"; token: "${NO_SUCH_TOKEN}"; } uut Line { protocol: "A"; } }"#,
    )
    .unwrap_err();
    assert_eq!(error, "env.arena:1:19: cannot resolve ${NO_SUCH_TOKEN}");
}

#[test]
fn a_node_url_behind_an_adapter_is_only_known_once_it_is_ready() {
    let error = with_scenario(
        "adapter-env-url",
        r#"environment "t" { adapter A { start: "x"; } mock Dev[*] { protocol: "A"; } uut Gate { protocol: "http"; url: "http://x"; start: "run ${Dev1.url}"; } }"#,
    );
    // Before the adapter is ready, a placeholder stands in (the run resolves again with the real address).
    let live = error.unwrap();
    assert_eq!(live.uuts[0].start.as_deref(), Some("run adapter://pending"));
}
