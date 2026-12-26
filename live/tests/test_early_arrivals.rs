// Copyright (c) 2026 the Sarita project authors

//! Traffic from real nodes that reaches Arena before the run's time 0 (between "ready" and the start) is delivered at
//! time 0 after the scenario's rules at 0 ms, so an expectation such a rule sets up sees it, and an early request is
//! answered once: over HTTP and MQTT from a real process that says hello at
//! start-up, before it even listens, and from an adapter that sends events as soon as it is ready. The process tests
//! need `node` (the MQTT one also a broker on 127.0.0.1:1883 and `npm ci` in `Examples/SampleUUT`) and skip without
//! them.

// The tests need their protocol; in builds without it their helpers and imports go unused.
#![cfg_attr(
    not(all(feature = "http", feature = "mqtt", feature = "adapter")),
    allow(unused_imports, dead_code)
)]

#[path = "common/adapters.rs"]
mod adapters;
mod common;

use std::path::Path;

use sarita_arena::VirtualTime;
use sarita_arena::run::RunOutcome;
use sarita_arena::trace::Frame;
use sarita_arena_live::ReservedPorts;

use common::{
    broker_available, environment, failures, millis, node_available, plan, run, temp_dir,
    workspace, write,
};

/// A service that says hello before it listens: over HTTP (`HELLO_URL`: a POST whose answer it logs) or MQTT
/// (`HELLO_MQTT` broker, `HELLO_TOPIC`), then serves GET /health on `PORT` after `HOLD_MS`.
const HELLO: &str = r#"const http = require("node:http");
const say = async () => {
  if (process.env.HELLO_URL) {
    const r = await fetch(`${process.env.HELLO_URL}/hello`, { method: "POST",
      headers: { "content-type": "application/json" }, body: JSON.stringify({ from: "svc" }) });
    console.log(`hello answered ${r.status}`);
  }
  if (process.env.HELLO_MQTT) {
    const mqtt = require("mqtt");
    const client = await mqtt.connectAsync(process.env.HELLO_MQTT, { protocolVersion: 5 });
    await client.publishAsync(process.env.HELLO_TOPIC, JSON.stringify({ from: "svc" }), { qos: 1 });
    console.log("hello published");
    await client.endAsync();
  }
};
say().catch((e) => console.log(`hello failed: ${e.message}`));
setTimeout(() => http.createServer((req, res) => { res.writeHead(200); res.end("{}"); })
  .listen(Number(process.env.PORT), "127.0.0.1"), Number(process.env.HOLD_MS ?? 300));
"#;

const HUB: &str = r#"rule Hello { when request.method == "POST" then Respond(200, { "hi": true }); Complete(); }"#;

/// A free port on 127.0.0.1 (bound, then released).
fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// The `DELIVERED` frames of `target` (a delivery's frame is the receiver's) whose payload contains `text`.
fn deliveries<'f>(frames: &'f [Frame], target: &str, text: &str) -> Vec<&'f Frame> {
    frames
        .iter()
        .filter(|f| f.event_type == "DELIVERED" && f.source_node == target)
        .filter(|f| f.payload.contains(text))
        .collect()
}

/// Delivered at time 0: it was there before the run started (anything later arrives at a later microsecond).
fn early(frames: &[&Frame]) -> bool {
    frames.iter().any(|f| f.timestamp == VirtualTime::ZERO)
}

/// A run of the hello service `Svc` against the mock `Hub` (declared by `hub`), with `hello_env` for the service.
fn hello_run(dir: &Path, hub: &str, hello_env: &str) -> RunOutcome {
    let rules = write(dir, "hub.grl", HUB);
    write(dir, "hello.cjs", HELLO);
    let plan = plan(
        dir,
        &format!(
            r#"scenario "Hello" {{
    topology {{ node Svc: "uut"; mock Hub: "{}"; }}
    rule Arm {{ at 0ms then expect delivery Svc -> Hub: POST "/hello" times 1 within 1s; }}
}}"#,
            rules.display()
        ),
    );
    let port = free_port();
    let node_path = workspace().join("Examples/SampleUUT/node_modules");
    let env = environment(
        dir,
        &format!(
            r#"environment "t" {{
    uut Svc {{ protocol: "http"; url: "http://127.0.0.1:{port}"; start: "node hello.cjs"; cwd: "{}";
        env {{ PORT: "{port}"; NODE_PATH: "{}"; {hello_env} }} ready: "GET /health"; logs: capture; }}
    {hub}
}}"#,
            dir.display(),
            node_path.display()
        ),
    );
    run(&plan, &env, millis(1200), &ReservedPorts::default())
}

#[cfg(feature = "http")]
#[test]
fn an_http_hello_sent_at_start_up_meets_a_rule_at_0ms_and_is_answered_once() {
    if !node_available() {
        eprintln!("skipped: needs node");
        return;
    }
    let dir = temp_dir("early-http");
    let outcome = hello_run(
        &dir,
        r#"mock Hub { protocol: "http"; listen: "127.0.0.1:0"; }"#,
        r#"HELLO_URL: "${Hub.url}";"#,
    );
    assert!(outcome.report.is_success, "{:?}", failures(&outcome));
    let hello = deliveries(&outcome.frames, "Hub", "/hello");
    assert_eq!(hello.len(), 1, "{hello:?}");
    assert!(early(&hello), "the hello came after the start: {hello:?}");
    let answered: Vec<&Frame> = outcome
        .frames
        .iter()
        .filter(|f| f.event_type == "UUT_LOG" && f.payload.contains("hello answered"))
        .collect();
    assert_eq!(answered.len(), 1, "{answered:?}");
    assert!(answered[0].payload.contains("hello answered 200"));
}

#[cfg(feature = "mqtt")]
#[test]
fn an_mqtt_hello_published_at_start_up_meets_a_rule_at_0ms() {
    let mqtt = workspace().join("Examples/SampleUUT/node_modules/mqtt");
    if !node_available() || !broker_available() || !mqtt.exists() {
        eprintln!(
            "skipped: needs node, a broker on 127.0.0.1:1883 and `npm ci` in Examples/SampleUUT"
        );
        return;
    }
    let dir = temp_dir("early-mqtt");
    let prefix = format!("early-{}", std::process::id());
    let outcome = hello_run(
        &dir,
        &format!(
            r#"mock Hub {{ protocol: "mqtt"; url: "mqtt://127.0.0.1:1883"; version: 5; commands: "{prefix}/{{name}}/cmd/#"; events: "{prefix}/{{name}}/evt"; }}"#
        ),
        &format!(r#"HELLO_MQTT: "mqtt://127.0.0.1:1883"; HELLO_TOPIC: "{prefix}/Hub/cmd/hello";"#),
    );
    assert!(outcome.report.is_success, "{:?}", failures(&outcome));
    let hello = deliveries(&outcome.frames, "Hub", "/hello");
    assert_eq!(hello.len(), 1, "{hello:?}");
    assert!(early(&hello), "the hello came after the start: {hello:?}");
}

#[cfg(feature = "adapter")]
#[test]
fn events_an_adapter_sends_as_soon_as_it_is_ready_meet_a_rule_at_0ms() {
    let dir = temp_dir("early-adapter");
    let rules = write(&dir, "dev.grl", HUB);
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "Ready" {{
    topology {{ node Line: "uut"; mock Dev: "{}"; }}
    rule Arm {{ at 0ms then expect delivery Line -> Dev: "Tick" times 3 within 1s; }}
}}"#,
            rules.display()
        ),
    );
    let echo = adapters::program("echo-adapter");
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{ adapter A {{ start: "{}"; }} uut Line {{ protocol: "A"; }}
    mock Dev {{ protocol: "A"; config {{ events: 3; every: 1; from: "Line"; }} }} }}"#,
            echo.display()
        ),
    );
    let ran = adapters::try_run(&plan, &env, millis(1000));
    let outcome = ran.outcome();
    assert!(outcome.report.is_success, "{:?}", failures(outcome));
    let ticks = deliveries(&outcome.frames, "Dev", "Tick");
    assert_eq!(ticks.len(), 3, "{ticks:?}");
    assert!(early(&ticks), "no tick came before the start: {ticks:?}");
    ran.left_nothing();
}
