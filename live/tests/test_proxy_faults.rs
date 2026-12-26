// Copyright (c) 2026 the Sarita project authors

//! Message faults on a proxy's answers: the answer a
//! proxied service sends back goes through the same message faults as every other message. Every listener binds
//! port 0.

#![cfg(feature = "http")]

mod common;

use std::thread;
use std::time::Duration;

use sarita_arena_live::ReservedPorts;

use common::{environment, failures, millis, plan, port, run, temp_dir, write};

#[test]
fn a_proxied_answer_is_dropped_by_a_drop_fault_on_its_link() {
    let dir = temp_dir("proxy-fault");
    let rules = write(
        &dir,
        "gw.grl",
        r#"rule Store { when request.method == "POST" then Respond(202, { "job": request.body.id }); Complete(); }"#,
    );
    let gateway_dir = temp_dir("proxy-fault-gw");
    let gateway_plan = plan(
        &gateway_dir,
        &format!(
            r#"scenario "G" {{ topology {{ node Up: "x"; mock Gw: "{}"; }} }}"#,
            rules.display()
        ),
    );
    let gateway_env = environment(
        &gateway_dir,
        r#"environment "g" { uut Up { protocol: "http"; url: "http://127.0.0.1:1"; } mock Gw { protocol: "http"; listen: "127.0.0.1:0"; } }"#,
    );
    let gateway_reserved = ReservedPorts::reserve(&gateway_env).unwrap();
    let gateway_port = port(&gateway_reserved, "mock Gw");
    let gateway =
        thread::spawn(move || run(&gateway_plan, &gateway_env, millis(3000), &gateway_reserved));
    // Every answer from the proxied gateway to the UUT is dropped; the UUT's requests are not touched.
    let plan = plan(
        &dir,
        r#"scenario "P" {
    topology { node Service: "uut"; node Gateway: "gateway"; }
    rule R agenda "Init" { at 0ms then chaos drop from Gateway rate 1 for 5s; }
}"#,
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "p" {{ uut Service {{ protocol: "http"; url: "http://127.0.0.1:1"; }}
    proxy Gateway {{ protocol: "http"; listen: "127.0.0.1:0"; upstream: "http://127.0.0.1:{gateway_port}"; }} }}"#
        ),
    );
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let proxy_port = port(&reserved, "proxy Gateway");
    let live = thread::spawn(move || run(&plan, &env, millis(1500), &reserved));
    thread::sleep(Duration::from_millis(300));
    // The answer never reaches the UUT: the request was left without an answer by a fault, so when the run ends its
    // connection is closed without an answer.
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], proxy_port));
    let mut stream =
        std::net::TcpStream::connect_timeout(&address, Duration::from_secs(2)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let body = r#"{"id": "J1"}"#;
    let request = format!(
        "POST /devices/4/store HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    std::io::Write::write_all(&mut stream, request.as_bytes()).unwrap();
    let mut answer = Vec::new();
    let read = std::io::Read::read_to_end(&mut stream, &mut answer);
    assert!(
        answer.is_empty(),
        "an answer came: {}",
        String::from_utf8_lossy(&answer)
    );
    assert!(read.is_ok() || answer.is_empty());
    let outcome = live.join().unwrap();
    gateway.join().unwrap();
    assert!(
        outcome
            .frames
            .iter()
            .any(|f| f.event_type == "PACKET_BLOCKED"
                && f.source_node == "Gateway"
                && f.payload == "to:Service|RESPONSE|dropped by chaos drop"),
        "{:?}",
        failures(&outcome)
    );
    assert!(
        !outcome
            .frames
            .iter()
            .any(|f| f.event_type == "DELIVERED" && f.payload.contains("\"type\":\"RESPONSE\""))
    );
}
