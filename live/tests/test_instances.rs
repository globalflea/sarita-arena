// Copyright (c) 2026 the Sarita project authors

//! Telling several instances apart: with more than one `uut`, `${Mock.url}` in a uut's
//! `env` carries `/~from/<Uut>`; the listener takes the prefix off and attributes the request to that uut, so
//! `expect delivery ServiceA -> Device` and `ServiceB -> Device` count separately; `X-Arena-Source` keeps priority;
//! a template's listener routes after the prefix; a prefix naming no uut is left in the path and noted once; with
//! one `uut` nothing changes. Also `listen` takes `${NAME}`.

#![cfg(feature = "http")]

mod common;

use std::collections::BTreeMap;
use std::thread;
use std::time::Duration;

use common::{environment, failures, http, millis, plan, port, run, temp_dir, write};
use sarita_arena_live::ReservedPorts;
use sarita_arena_live::env::{BoundPorts, resolve, resolve_uuts};

const ECHO: &str = r#"rule Any { when request.method == "GET" || request.method == "POST" then Respond(200, { "path": request.path, "q": request.query, "from": request.origin }); Complete(); }"#;

#[test]
fn listener_urls_in_each_uuts_env_name_that_uut_and_only_when_there_are_several() {
    let dir = temp_dir("instances-env");
    let two = environment(
        &dir,
        r#"environment "t" {
    uut ServiceA { protocol: "http"; url: "http://127.0.0.1:1"; env { DEVICE: "${Device.url}"; ONE: "${Dev3.url}/x?y=1"; SELF: "${ServiceB.url}"; } }
    uut ServiceB { protocol: "http"; url: "http://127.0.0.1:2"; env { DEVICE: "${Device.url}"; } }
    mock Device { protocol: "http"; listen: "127.0.0.1:4100"; }
    mock Dev[*] { protocol: "http"; listen: "127.0.0.1:4101"; } }"#,
    );
    let specs = resolve_uuts(&two, &BTreeMap::new(), &BoundPorts::default()).unwrap();
    assert_eq!(
        specs[0].env["DEVICE"],
        "http://127.0.0.1:4100/~from/ServiceA"
    );
    assert_eq!(
        specs[0].env["ONE"],
        "http://127.0.0.1:4101/~from/ServiceA/Dev3/x?y=1"
    );
    // A uut's own url is no listener: unchanged.
    assert_eq!(specs[0].env["SELF"], "http://127.0.0.1:2");
    assert_eq!(
        specs[1].env["DEVICE"],
        "http://127.0.0.1:4100/~from/ServiceB"
    );
    let one = environment(
        &dir,
        r#"environment "t" { uut ServiceA { protocol: "http"; url: "http://127.0.0.1:1"; env { DEVICE: "${Device.url}"; } }
    mock Device { protocol: "http"; listen: "127.0.0.1:4100"; } }"#,
    );
    let specs = resolve_uuts(&one, &BTreeMap::new(), &BoundPorts::default()).unwrap();
    assert_eq!(specs[0].env["DEVICE"], "http://127.0.0.1:4100");
}

#[test]
fn listen_takes_names_from_the_process_environment() {
    let dir = temp_dir("instances-listen");
    write(&dir, "d.grl", ECHO);
    let plan = plan(
        &dir,
        r#"scenario "S" { topology { node ServiceA: "uut"; mock Device: "d.grl"; } }"#,
    );
    let env = environment(
        &dir,
        r#"environment "t" { uut ServiceA { protocol: "http"; url: "http://127.0.0.1:1"; } mock Device { protocol: "http"; listen: "127.0.0.1:${DEVICE_PORT}"; } }"#,
    );
    let process = BTreeMap::from([("DEVICE_PORT".to_owned(), "4123".to_owned())]);
    let live = resolve(&env, &plan, &process, &BoundPorts::default()).unwrap();
    assert_eq!(live.listeners[0].port, 4123);
    let error = resolve(&env, &plan, &BTreeMap::new(), &BoundPorts::default()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "env.arena:1:81: cannot resolve ${DEVICE_PORT}"
    );
}

#[test]
fn two_instances_are_told_apart_and_counted_separately() {
    let dir = temp_dir("instances-run");
    let rules = write(&dir, "d.grl", ECHO);
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "S" {{
    topology {{ node ServiceA: "uut"; node ServiceB: "uut"; node ServiceC: "uut"; mock Device: "{0}"; mock Dev[1..2]: "{0}"; }}
    rule Watch agenda "Init" {{ at 0ms then
        expect delivery ServiceA -> Device: POST times 2 within 2s;
        expect delivery ServiceB -> Device: POST times 1 within 2s;
        expect delivery ServiceC -> Dev2: POST times 1 within 2s; }}
}}"#,
            rules.display()
        ),
    );
    let env = environment(
        &dir,
        r#"environment "t" { uut ServiceA { protocol: "http"; url: "http://127.0.0.1:1"; } uut ServiceB { protocol: "http"; url: "http://127.0.0.1:2"; }
    uut ServiceC { protocol: "http"; url: "http://127.0.0.1:3"; }
    mock Device { protocol: "http"; listen: "127.0.0.1:0"; } mock Dev[*] { protocol: "http"; listen: "127.0.0.1:0"; } }"#,
    );
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let (device, dev) = (
        port(&reserved, "mock Device"),
        port(&reserved, "mock Dev[*]"),
    );
    let live = thread::spawn(move || run(&plan, &env, millis(2000), &reserved));
    thread::sleep(Duration::from_millis(300));
    let a = http("POST", device, "/~from/ServiceA/jobs?n=1", Some("{}"), &[]).unwrap();
    let b = http("POST", device, "/~from/ServiceB/jobs", Some("{}"), &[]).unwrap();
    // The header keeps priority over the prefix.
    let header = http(
        "POST",
        device,
        "/~from/ServiceB/jobs",
        Some("{}"),
        &[("X-Arena-Source", "ServiceA")],
    )
    .unwrap();
    let template = http("POST", dev, "/~from/ServiceC/Dev2/jobs", Some("{}"), &[]).unwrap();
    // A prefix that names no uut: kept in the path, attributed as usual (the first uut), noted once.
    let unknown = http("GET", device, "/~from/Nobody/jobs", None, &[]).unwrap();
    let outcome = live.join().unwrap();
    assert_eq!(a.1, r#"{"from":"ServiceA","path":"/jobs","q":{"n":"1"}}"#);
    assert_eq!(b.1, r#"{"from":"ServiceB","path":"/jobs","q":{}}"#);
    assert_eq!(header.1, r#"{"from":"ServiceA","path":"/jobs","q":{}}"#);
    assert_eq!(template.1, r#"{"from":"ServiceC","path":"/jobs","q":{}}"#);
    assert_eq!(
        unknown.1,
        r#"{"from":"ServiceA","path":"/~from/Nobody/jobs","q":{}}"#
    );
    assert!(outcome.report.is_success, "{:?}", failures(&outcome));
    let notes: Vec<_> = outcome
        .frames
        .iter()
        .filter(|f| f.event_type == "LOG" && f.payload.contains("Nobody is not a uut"))
        .collect();
    assert_eq!(notes.len(), 1);
}
