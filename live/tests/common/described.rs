// Copyright (c) 2026 the Sarita project authors

//! Helpers for the tests of described protocols: the registers unit in this process on a port that the system picks, a
//! scenario that drives it, and the frames of a run.

#![allow(dead_code)]

use std::net::{TcpListener, UdpSocket};
use std::time::Duration;

use sarita_arena::run::RunOutcome;
use sarita_arena::value::{Value, decode_json};
use sarita_arena_live::{LiveError, LiveRuntime, LiveSettings, ReservedPorts, run_live};
use sarita_arena_test_adapters::registers;

use crate::common::{environment, millis, plan, temp_dir, workspace};

/// A listener on a port that the system picks, and the port.
pub fn listener() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, port)
}

/// A UDP port that was free a moment ago.
pub fn free_port() -> u16 {
    peer().1
}

/// A UDP socket of a test, which waits at most 20 s, and its port.
pub fn peer() -> (UdpSocket, u16) {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let port = socket.local_addr().unwrap().port();
    (socket, port)
}

/// The registers unit, served by a thread of this process; its port.
pub fn unit() -> u16 {
    let (listener, port) = listener();
    std::thread::spawn(move || registers::serve(&listener).unwrap());
    port
}

/// A test program next to this test's build, built by `cargo test --workspace`.
pub fn program(name: &str) -> std::path::PathBuf {
    let test = std::env::current_exe().unwrap();
    let mut found = test.ancestors().skip(1).map(|dir| dir.join(name));
    let program = found.find(|file| file.is_file());
    program.unwrap_or_else(|| panic!("{name} is built by `cargo test --workspace`"))
}

/// A run of at most `max` ms of the rules `rules` against `uut Device { protocol: "<protocol>"; <properties> }`, with the
/// packs of the workspace and those in `Protocols/` of `dir`. It ends early when a `require` fails.
pub fn try_run(
    dir: &std::path::Path,
    protocol: &str,
    properties: &str,
    rules: &str,
    max: u64,
) -> Result<RunOutcome, LiveError> {
    try_run_saying(dir, protocol, properties, rules, max, &mut |_| {})
}

/// [`try_run`], with each line that the run says handed to `say` before the run goes on.
pub fn try_run_saying(
    dir: &std::path::Path,
    protocol: &str,
    properties: &str,
    rules: &str,
    max: u64,
    say: &mut dyn FnMut(&str),
) -> Result<RunOutcome, LiveError> {
    let scenario = format!(
        "scenario \"S\" {{ topology {{ node Tester: \"client\"; node Other: \"client\"; node Device: \"uut\"; }}\n{rules}\n}}"
    );
    let plan = plan(dir, &scenario);
    let env =
        format!("environment \"e\" {{ uut Device {{ protocol: \"{protocol}\"; {properties} }} }}");
    let mut env = environment(dir, &env);
    env.protocols = vec![workspace().join("Protocols")];
    let settings = LiveSettings {
        seed: 42,
        max_duration: millis(max),
    };
    let runtime = LiveRuntime::new().unwrap();
    let reserved = ReservedPorts::default();
    run_live(&runtime, &plan, &env, settings, None, &reserved, say)
}

/// [`try_run`] with `modbus-tcp` against the unit on `port`.
pub fn run(port: u16, rules: &str, max: u64) -> RunOutcome {
    let dir = temp_dir("described");
    let url = format!("url: \"tcp://127.0.0.1:{port}\";");
    try_run(&dir, "modbus-tcp", &url, rules, max).unwrap()
}

/// `emit Tester -> Device` of a read of `quantity` registers at `address`, named `name`.
pub fn read(address: u64, quantity: u64, name: &str) -> String {
    format!(
        "emit Tester -> Device: \"ReadHoldingRequest\" payload {{ \"header\": {{ \"unit\": 1 }}, \"body\": {{ \
         \"address\": {address}, \"quantity\": {quantity} }} }} as {name};"
    )
}

/// The payloads of the frames of `kind` from `node`, as values.
pub fn payloads(outcome: &RunOutcome, node: &str, kind: &str) -> Vec<Value> {
    let frames = outcome.frames.iter();
    let wanted = frames.filter(|f| f.source_node == node && f.event_type == kind);
    wanted
        .map(|f| decode_json(f.payload.as_bytes()).unwrap_or(Value::String(f.payload.clone())))
        .collect()
}

/// What was delivered to `node` from `Device`: type, exchange and payload as JSON text; not what the tool says about the
/// unit itself (`UUT_…`).
pub fn delivered(outcome: &RunOutcome, node: &str) -> Vec<(String, Option<i64>, String)> {
    let all = payloads(outcome, node, "DELIVERED").into_iter();
    all.filter(|d| d.get("from") == Some(&Value::from("Device")))
        .filter(|d| {
            let kind = d.get("type").and_then(Value::as_str);
            kind.is_none_or(|kind| !kind.starts_with("UUT_"))
        })
        .map(|d| {
            let kind = d.get("type").and_then(Value::as_str).unwrap_or_default();
            let exchange = d.get("exchange").and_then(Value::as_integer);
            let payload = d.get("payload").map(Value::canonical_json);
            (kind.to_owned(), exchange, payload.unwrap_or_default())
        })
        .collect()
}

/// The whole trace, for a failed assertion.
pub fn trace(outcome: &RunOutcome) -> String {
    let lines = outcome.frames.iter();
    let lines = lines.map(|f| format!("{} {} {}", f.event_type, f.source_node, f.payload));
    lines.collect::<Vec<_>>().join("\n")
}
