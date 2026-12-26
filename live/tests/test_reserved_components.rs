// Copyright (c) 2026 the Sarita project authors

//! `real` and `broker` components: accepted, documented, without effect on a run. A `real` component
//! that names a node of the scenario is refused, because that node would be left unbound.

// The run needs HTTP; in builds without it the helpers and imports go unused.
#![cfg_attr(not(feature = "http"), allow(unused_imports, dead_code))]

mod common;

use std::collections::BTreeMap;

use sarita_arena_live::env::{BoundPorts, resolve, resolve_uuts};
use sarita_arena_live::{LiveError, ReservedPorts};

use common::{environment, failures, millis, plan, run, temp_dir, write};

const RESERVED: &str = r#"
    real Database { url: "postgres://127.0.0.1:5432/test"; }
    broker Bus { url: "mqtt://127.0.0.1:1883"; }"#;

#[test]
#[cfg(feature = "http")]
fn a_run_with_real_and_broker_components_runs_and_they_bind_nothing() {
    let dir = temp_dir("env-real");
    write(
        &dir,
        "peer.grl",
        r#"rule Answer { when request.path == "/ping" then Respond(200, { "ok": true }); }"#,
    );
    let plan = plan(
        &dir,
        r#"scenario "Reserved" {
    topology { node Tester: "client"; mock Peer: "peer.grl"; }
    rule Go { at 20ms then
        emit Tester -> Peer: "GET" path "/ping" as ping;
        expect response ping within 1s { status == 200; body.ok == true; };
    }
}"#,
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "e" {{ mock Peer {{ protocol: "http"; listen: "127.0.0.1:0"; }}{RESERVED} }}"#
        ),
    );
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let live = resolve(&env, &plan, &BTreeMap::new(), &reserved.ports()).unwrap();
    assert!(live.real_nodes().is_empty(), "{:?}", live.real_nodes());
    assert!(live.uuts.is_empty());
    assert_eq!(live.listeners.len(), 1);
    assert!(
        resolve_uuts(&env, &BTreeMap::new(), &reserved.ports())
            .unwrap()
            .is_empty()
    );
    let outcome = run(&plan, &env, millis(400), &reserved);
    assert!(outcome.report.is_success, "{:?}", failures(&outcome));
}

#[test]
fn a_real_component_that_names_a_scenario_node_is_refused_with_its_location() {
    let dir = temp_dir("env-real-node");
    let plan = plan(&dir, r#"scenario "S" { topology { node Gateway: "gw"; } }"#);
    let env = environment(
        &dir,
        r#"environment "e" {
    real Gateway { url: "http://127.0.0.1:8080"; }
}"#,
    );
    let error = resolve(&env, &plan, &BTreeMap::new(), &BoundPorts::default()).unwrap_err();
    assert!(
        matches!(error, LiveError::RealIsANode(ref n, _) if n == "Gateway"),
        "{error}"
    );
    let text = error.to_string();
    assert!(
        text.starts_with("env.arena:2:5: real Gateway: 'Gateway' is a node of the scenario"),
        "{text}"
    );
    assert!(
        text.contains(r#"declare it `uut Gateway { protocol: "http"; url: …; }`"#),
        "{text}"
    );
}
