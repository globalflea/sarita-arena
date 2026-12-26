// Copyright (c) 2026 the Sarita project authors

//! The line a run says before it starts about each mock or proxy that other machines can reach. Every port is one that
//! the system picks, and nothing connects.

#![cfg(all(feature = "http", feature = "wire"))]

mod common;

use common::{environment, millis, plan, temp_dir, write};
use sarita_arena_live::{LiveRuntime, LiveSettings, ReservedPorts, run_live};

/// Everything that a run with the environment `components` says; HTTP mocks `Panel` and `Gauge[*]`, a proxied node
/// `Service`, and the protocols `stream` (TCP) and `datagrams` (UDP).
fn said(components: &str) -> Vec<String> {
    let dir = temp_dir("reachable");
    for (name, transport) in [("stream", "tcp"), ("datagrams", "udp")] {
        let text = format!(
            "protocol \"{name}\" {{ endian: big; bits: msb_first; transport: {transport}; message: M; }}\nmessage M {{ x: u8 }}\n"
        );
        write(&dir, &format!("Protocols/{name}/protocol.awire"), &text);
    }
    let rule = r#"rule Any { when event.type == "ANY" then Complete(); }"#;
    write(&dir, "any.grl", rule);
    let scenario = r#"scenario "S" { topology {
        node Client: "asks"; node Service: "real"; mock Panel: "any.grl"; mock Gauge[1..2]: "any.grl"; } }"#;
    let plan = plan(&dir, scenario);
    let env = environment(&dir, &format!("environment \"e\" {{ {components} }}"));
    let settings = LiveSettings {
        seed: 42,
        max_duration: millis(20),
    };
    let runtime = LiveRuntime::new().unwrap();
    let (reserved, mut lines) = (ReservedPorts::default(), Vec::new());
    let mut say = |line: &str| lines.push(line.to_owned());
    run_live(&runtime, &plan, &env, settings, None, &reserved, &mut say).unwrap();
    lines
}

/// The lines about addresses that others can reach, each with its port, which is not 0, written as `PORT`.
fn reachable(components: &str) -> Vec<String> {
    let lines = said(components).into_iter();
    let lines = lines.filter(|l| l.contains("reachable from other machines"));
    lines
        .map(|line| {
            let (before, after) = line.split_once(": reachable").unwrap();
            let (address, port) = before.rsplit_once(':').unwrap();
            assert_ne!(port.parse::<u16>().unwrap(), 0, "{line}");
            format!("{address}:PORT: reachable{after}")
        })
        .collect()
}

fn line(who: &str, host: &str) -> String {
    format!("   • {who} listens on {host}:PORT: reachable from other machines")
}

#[test]
fn an_http_mock_and_a_proxy_on_every_interface_are_said_once_each_before_the_run() {
    let all = r#"mock Panel { protocol: "http"; listen: "0.0.0.0:0"; }
        mock Gauge[*] { protocol: "http"; listen: "0.0.0.0:0"; }
        proxy Service { protocol: "http"; listen: "0.0.0.0:0"; upstream: "http://127.0.0.1:9"; }"#;
    let expected = ["mock Panel", "mock Gauge[*]", "proxy Service"];
    assert_eq!(reachable(all), expected.map(|who| line(who, "0.0.0.0")));
    let lines = said(all);
    let first = |text: &str| lines.iter().position(|l| l.contains(text)).unwrap();
    assert!(first("reachable") < first("• Mock listener:"), "{lines:?}");
}

#[test]
fn a_mock_with_a_described_protocol_is_said_too_over_tcp_and_udp() {
    for protocol in ["stream", "datagrams"] {
        let mock = |listen: &str| {
            format!(
                "mock Panel {{ protocol: \"{protocol}\"; listen: \"{listen}\"; source: Client; }}"
            )
        };
        let expected = [line("mock Panel", "0.0.0.0")];
        assert_eq!(reachable(&mock("0.0.0.0:0")), expected, "{protocol}");
        for loopback in ["127.0.0.1:0", "localhost:0"] {
            assert_eq!(reachable(&mock(loopback)), [""; 0], "{protocol} {loopback}");
        }
        if std::net::UdpSocket::bind("[::]:0").is_ok() {
            let expected = [line("mock Panel", "[::]")];
            assert_eq!(reachable(&mock("[::]:0")), expected, "{protocol}");
        }
    }
}

#[test]
fn a_loopback_address_and_the_unit_under_test_are_not_mentioned() {
    let quiet = r#"uut Client { protocol: "datagrams"; listen: "udp://0.0.0.0:PORT"; }
        mock Panel { protocol: "http"; listen: "127.0.0.1:0"; }
        proxy Service { protocol: "http"; listen: "localhost:0"; upstream: "http://127.0.0.1:9"; }"#;
    // A unit's `listen` needs a port of its own; port 0 is refused.
    let port = std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|socket| socket.local_addr())
        .unwrap()
        .port();
    let quiet = quiet.replace("PORT", &port.to_string());
    assert_eq!(reachable(&quiet), [""; 0]);
}
