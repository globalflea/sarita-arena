// Copyright (c) 2026 the Sarita project authors

//! A component that names a description: what a run carries, what it refuses and with which words, and the address.

#![cfg(feature = "wire")]

mod common;

use std::collections::BTreeMap;

use common::{environment, plan, temp_dir, write};
use sarita_arena_live::LiveError;
use sarita_arena_live::env::{BoundPorts, LivePlan, resolve};

const SCENARIO: &str = r#"scenario "S" {
    topology { node Unit: "uut"; mock Dev: "d.grl"; }
}"#;

/// Binds `component` to [`SCENARIO`], beside the packs `stream` (TCP) and `datagrams` (UDP).
fn bind(component: &str) -> Result<LivePlan, LiveError> {
    let dir = temp_dir("described-env");
    for (name, transport) in [("stream", "tcp"), ("datagrams", "udp")] {
        let text = format!(
            "protocol \"{name}\" {{ endian: big; bits: msb_first; transport: {transport}; message: M; }}\nmessage M {{ x: u8 }}\n"
        );
        write(&dir, &format!("Protocols/{name}/protocol.awire"), &text);
    }
    let plan = plan(&dir, SCENARIO);
    let env = environment(&dir, &format!("environment \"e\" {{ {component} }}"));
    let variables = BTreeMap::from([
        ("PLACE".to_owned(), "tcp://10.0.0.1:502".to_owned()),
        ("PORT".to_owned(), "4040".to_owned()),
    ]);
    resolve(&env, &plan, &variables, &BoundPorts::default())
}

#[test]
fn a_uut_over_tcp_is_carried_by_its_description_alone() {
    for (url, address) in [
        ("tcp://127.0.0.1:1502", "tcp://127.0.0.1:1502"),
        ("unit.local:502", "tcp://unit.local:502"),
        ("tcp://[::1]:502", "tcp://[::1]:502"),
        ("${PLACE}", "tcp://10.0.0.1:502"),
    ] {
        let live = bind(&format!(
            "uut Unit {{ protocol: \"stream\"; url: \"{url}\"; }}"
        ));
        let live = live.unwrap_or_else(|e| panic!("{url}: {e}"));
        assert_eq!(live.uuts[0].url, address);
        assert!(live.uuts[0].described.is_some());
        assert!(live.base_urls().is_empty(), "HTTP does not reach it");
        assert!(live.real_nodes().contains("Unit"));
    }
}

#[test]
fn an_address_that_is_not_one_of_tcp_is_refused_at_its_place() {
    for url in [
        "http://127.0.0.1:80",
        "udp://127.0.0.1:80",
        "tcp://127.0.0.1",
        "tcp://127.0.0.1:0",
        "tcp://127.0.0.1:+80",
        "tcp://127.0.0.1:70000",
        "tcp://:502",
        "tcp://::1:502",
        "tcp://[unit]:502",
        "tcp://unit:502/path",
        "",
    ] {
        let error = bind(&format!(
            "uut Unit {{ protocol: \"stream\"; url: \"{url}\"; }}"
        ));
        assert_eq!(
            error.unwrap_err().to_string(),
            format!(
                "env.arena:1:50: uut Unit: invalid url '{url}': a described protocol over TCP needs `tcp://host:port`"
            )
        );
    }
    let error = bind("uut Unit { protocol: \"stream\"; }").unwrap_err();
    assert_eq!(error.to_string(), "env.arena:1:19: Unit needs 'url'");
}

#[test]
fn a_uut_over_udp_has_url_or_listen_or_both() {
    for (addresses, url, listen) in [
        (
            "listen: \"udp://127.0.0.1:4040\";",
            "",
            "udp://127.0.0.1:4040",
        ),
        ("listen: \"127.0.0.1:${PORT}\";", "", "udp://127.0.0.1:4040"),
        ("url: \"unit.local:9\";", "udp://unit.local:9", ""),
        (
            "url: \"udp://[::1]:9\"; listen: \"udp://[::1]:${PORT}\";",
            "udp://[::1]:9",
            "udp://[::1]:4040",
        ),
    ] {
        let live = bind(&format!(
            "uut Unit {{ protocol: \"datagrams\"; {addresses} }}"
        ));
        let live = live.unwrap_or_else(|e| panic!("{addresses}: {e}"));
        assert_eq!(live.uuts[0].url, url);
        let given = Some(listen.to_owned()).filter(|l| !l.is_empty());
        assert_eq!(live.uuts[0].listen, given);
        assert!(live.base_urls().is_empty() && live.real_nodes().contains("Unit"));
    }
}

#[test]
fn addresses_that_are_not_of_udp_are_refused_at_their_place_and_neither_at_the_component() {
    let error = bind("uut Unit { protocol: \"datagrams\"; }").unwrap_err();
    assert_eq!(
        error.to_string(),
        "env.arena:1:19: uut Unit needs `url`, `listen` or both: its protocol goes over UDP, and Arena sends to `url` and receives at `listen`"
    );
    for property in ["url", "listen"] {
        for address in ["tcp://127.0.0.1:1", "udp://127.0.0.1", "udp://127.0.0.1:0"] {
            let error = bind(&format!(
                "uut Unit {{ protocol: \"datagrams\"; {property}: \"{address}\"; }}"
            ));
            assert_eq!(
                error.unwrap_err().to_string(),
                format!(
                    "env.arena:1:53: uut Unit: invalid {property} '{address}': a described protocol over UDP needs `udp://host:port`"
                )
            );
        }
    }
}

#[test]
fn what_is_not_built_yet_is_refused_saying_so() {
    for (component, place, expected) in [
        (
            r#"proxy Unit { protocol: "stream"; listen: "127.0.0.1:0"; upstream: "tcp://127.0.0.1:1"; }"#,
            "1:32: proxy Unit",
            "which can carry a `uut` or a `mock`: a `proxy` with a described protocol is not built yet",
        ),
        (
            r#"proxy Unit { protocol: "datagrams"; listen: "udp://127.0.0.1:1"; upstream: "udp://127.0.0.1:2"; }"#,
            "1:32: proxy Unit",
            "which can carry a `uut` or a `mock`: a `proxy` with a described protocol is not built yet",
        ),
        (
            r#"mock Dev[*] { protocol: "stream"; listen: "127.0.0.1:0"; }"#,
            "1:33: mock Dev[*]",
            "and its instances cannot share one address, as those over HTTP do by the path: write a `mock` for each, with a `listen` of its own (`mock Dev1 { … }`)",
        ),
        (
            r#"mock Dev { protocol: "stream"; listen: "127.0.0.1:0"; tls { cert: "a.pem"; key: "b.pem"; } }"#,
            "1:30: mock Dev",
            "and `tls { }` for a described protocol is not built yet",
        ),
        (
            r#"mock Dev { protocol: "stream"; listen: "127.0.0.1:0"; contract: "api.yaml"; }"#,
            "1:30: mock Dev",
            "and a `contract` cannot check it: the description does",
        ),
        (
            r#"uut Unit { protocol: "datagrams"; listen: "udp://127.0.0.1:1"; tls { ca: "ca.pem"; } }"#,
            "1:30: uut Unit",
            "and `tls { }` for a described protocol is not built yet",
        ),
        (
            r#"uut Unit { protocol: "stream"; url: "tcp://127.0.0.1:1"; tls { ca: "ca.pem"; } }"#,
            "1:30: uut Unit",
            "and `tls { }` for a described protocol is not built yet",
        ),
        (
            r#"uut Unit { protocol: "stream"; url: "tcp://127.0.0.1:1"; contract: "api.yaml"; }"#,
            "1:30: uut Unit",
            "and a `contract` cannot check it: the description does",
        ),
    ] {
        let error = bind(component).unwrap_err().to_string();
        let start = format!("env.arena:{place}: protocol '");
        assert!(error.starts_with(&start), "{error}");
        assert!(error.ends_with(&format!("', {expected}")), "{error}");
    }
}

#[test]
fn a_setting_of_another_protocol_is_refused() {
    let error =
        bind(r#"uut Unit { protocol: "stream"; url: "tcp://127.0.0.1:1"; ready: "GET /up"; }"#);
    assert_eq!(
        error.unwrap_err().to_string(),
        "env.arena:1:76: uut Unit: `ready` is not a setting of protocol 'stream' on a uut (it has: receiver, bytes)"
    );
}

#[test]
fn a_receiver_is_a_node_of_the_scenario_and_not_the_unit() {
    for protocol in ["stream", "datagrams"] {
        let uut = |receiver: &str| {
            bind(&format!(
                "uut Unit {{ protocol: \"{protocol}\"; url: \"10.0.0.1:1\"; {receiver} }}"
            ))
        };
        assert_eq!(uut("").unwrap().uuts[0].receiver, None);
        // A mock will do.
        let named = uut("receiver: Dev;").unwrap();
        assert_eq!(named.uuts[0].receiver.as_deref(), Some("Dev"));
        for (name, problem) in [
            ("Nobody", "is not a node of the scenario"),
            ("Unit", "is the unit itself"),
        ] {
            let error = uut(&format!("receiver: {name};")).unwrap_err().to_string();
            let column = 63 + protocol.len();
            assert_eq!(
                error,
                format!(
                    "env.arena:1:{column}: uut Unit: `receiver` '{name}' {problem} (without `receiver`, what the unit sends without being asked goes to `Arena`)"
                )
            );
        }
    }
}

#[test]
fn the_bytes_of_messages_are_captured_or_the_setting_is_refused_at_its_place() {
    for protocol in ["stream", "datagrams"] {
        let uut = |bytes: &str| {
            bind(&format!(
                "uut Unit {{ protocol: \"{protocol}\"; url: \"10.0.0.1:1\"; {bytes} }}"
            ))
        };
        assert!(!uut("").unwrap().uuts[0].capture_bytes);
        assert!(uut("bytes: capture;").unwrap().uuts[0].capture_bytes);
        let error = uut("bytes: whole;").unwrap_err().to_string();
        let column = 63 + protocol.len();
        assert_eq!(
            error,
            format!(
                "env.arena:1:{column}: uut Unit: invalid bytes 'whole': write `bytes: capture;`, or leave it out"
            )
        );
    }
}
