// Copyright (c) 2026 the Sarita project authors

//! The environment of a mock with a described protocol: its addresses, its clients and its settings, and what is refused.

#![cfg(feature = "wire")]

mod common;

use std::collections::BTreeMap;

use common::{environment, plan, temp_dir, write};
use sarita_arena_live::env::{BoundPorts, LivePlan, resolve, resolve_uuts};
use sarita_arena_live::{EnvironmentFile, LiveError, ReservedPorts};

fn file(components: &str) -> (std::path::PathBuf, EnvironmentFile) {
    let dir = temp_dir("mock-env");
    for (name, transport) in [("stream", "tcp"), ("datagrams", "udp")] {
        let text = format!(
            "protocol \"{name}\" {{ endian: big; bits: msb_first; transport: {transport}; message: M; }}\nmessage M {{ x: u8 }}\n"
        );
        write(&dir, &format!("Protocols/{name}/protocol.awire"), &text);
    }
    let env = environment(&dir, &format!("environment \"e\" {{ {components} }}"));
    (dir, env)
}

/// Binds `components` to a scenario with the nodes `Unit` and `Other` and the mocks `Dev` and `Third`.
fn bind(components: &str) -> Result<LivePlan, LiveError> {
    let (dir, env) = file(components);
    let scenario = r#"scenario "S" {
        topology { node Unit: "uut"; node Other: "n"; mock Dev: "d.grl"; mock Third: "d.grl"; }
    }"#;
    let variables = BTreeMap::from([("PORT".to_owned(), "4040".to_owned())]);
    let plan = plan(&dir, scenario);
    resolve(&env, &plan, &variables, &BoundPorts::default())
}

fn refused(components: &str) -> String {
    bind(components).unwrap_err().to_string()
}

const UNIT: &str = r#"uut Unit { protocol: "http"; url: "http://127.0.0.1:1"; }"#;

#[test]
fn a_mock_listens_where_it_says_and_its_clients_are_the_first_uut_or_its_source() {
    let live = bind(&format!(
        r#"{UNIT} mock Dev {{ protocol: "stream"; listen: "tcp://127.0.0.1:${{PORT}}"; bytes: capture; }}
           mock Third {{ protocol: "datagrams"; listen: "[::1]:0"; url: "10.0.0.1:9"; source: Other; }}"#
    ))
    .unwrap();
    let [first, second] = live.described_mocks.as_slice() else {
        panic!("{:?}", live.described_mocks);
    };
    assert_eq!(first.base_url(), "tcp://127.0.0.1:4040");
    assert_eq!((first.source.as_str(), first.capture_bytes), ("Unit", true));
    assert_eq!(second.base_url(), "udp://[::1]:0");
    assert_eq!(second.url.as_deref(), Some("udp://10.0.0.1:9"));
    assert_eq!(second.source, "Other");
    assert!(!second.capture_bytes);
    assert!(live.listeners.is_empty(), "HTTP does not serve them");
    // What the mocks send to their clients leaves the run.
    let real: Vec<String> = live.real_nodes().into_iter().collect();
    assert_eq!(real, ["Other", "Unit"]);
}

#[test]
fn what_is_wrong_with_a_mock_is_refused_at_its_place() {
    for (component, expected) in [
        (
            r#"mock Dev { protocol: "stream"; source: Unit; }"#,
            "env.arena:1:19: Dev needs 'listen'",
        ),
        (
            r#"mock Dev { protocol: "stream"; listen: "udp://127.0.0.1:1"; source: Unit; }"#,
            "env.arena:1:50: mock Dev: invalid listen 'udp://127.0.0.1:1': a described protocol over TCP needs `tcp://host:port`",
        ),
        (
            r#"mock Dev { protocol: "stream"; listen: ":1502"; source: Unit; }"#,
            "env.arena:1:50: mock Dev: invalid listen ':1502': a described protocol over TCP needs `tcp://host:port`",
        ),
        (
            r#"mock Dev { protocol: "stream"; url: "tcp://127.0.0.1:1"; listen: "127.0.0.1:1"; }"#,
            "env.arena:1:50: mock Dev: `url` has no meaning over TCP: units connect to `listen`, and the mock sends on their connections",
        ),
        (
            r#"mock Dev { protocol: "stream"; listen: "127.0.0.1:0"; }"#,
            "env.arena:1:19: mock Dev needs `source: Node;`, the node of the scenario that connects to it: the environment has no `uut`, which would be it",
        ),
        (
            r#"mock Dev { protocol: "stream"; source: Third; listen: "127.0.0.1:0"; }"#,
            "env.arena:1:50: mock Dev: `source` 'Third' is not a node of the scenario that a system outside can be (without `source`, it is the environment's first `uut`)",
        ),
        (
            r#"mock Dev { protocol: "stream"; bytes: whole; listen: "127.0.0.1:0"; }"#,
            "env.arena:1:50: mock Dev: invalid bytes 'whole': write `bytes: capture;`, or leave it out",
        ),
        (
            r#"mock Dev { protocol: "stream"; receiver: Unit; listen: "127.0.0.1:0"; }"#,
            "env.arena:1:50: mock Dev: `receiver` is not a setting of protocol 'stream' on a mock (it has: bytes)",
        ),
    ] {
        assert_eq!(refused(component), expected);
    }
}

#[test]
fn a_suite_keeps_a_free_port_for_its_units_whatever_the_transport() {
    let (_, env) = file(
        r#"uut Unit { protocol: "http"; url: "http://127.0.0.1:1"; env { A: "${Dev.url}"; B: "${Third.url}"; } }
           mock Dev { protocol: "stream"; listen: "127.0.0.1:0"; }
           mock Third { protocol: "datagrams"; listen: "127.0.0.1:0"; }"#,
    );
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let ports = reserved.ports();
    let uuts = resolve_uuts(&env, &BTreeMap::new(), &ports).unwrap();
    let (first, second) = (ports.0["mock Dev"], ports.0["mock Third"]);
    assert!(first > 0 && second > 0);
    assert_eq!(uuts[0].env["A"], format!("tcp://127.0.0.1:{first}"));
    assert_eq!(uuts[0].env["B"], format!("udp://127.0.0.1:{second}"));
}
