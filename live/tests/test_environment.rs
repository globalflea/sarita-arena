// Copyright (c) 2026 the Sarita project authors

//! Environments bound to scenarios (Swift `LiveTests.parsesEnvironment`, `resolves`, `resolveErrors`,
//! `MQTTTopicTests.resolves`, `SuiteTests.environmentForSuites`, `LiveRobustnessTests.environmentDurations`).

// Some tests need a protocol; in builds without it their helpers and imports go unused.
#![cfg_attr(
    not(all(feature = "http", feature = "mqtt")),
    allow(unused_imports, dead_code)
)]

mod common;

use std::collections::BTreeMap;

use sarita_arena::VirtualTime;
use sarita_arena::lang::ast::{ComponentKind, Endpoint};
use sarita_arena_live::env::{BoundPorts, MqttBinding, resolve, resolve_uuts};
use sarita_arena_live::{LiveError, LiveRuntime, LiveUuts};

use common::{environment, plan, temp_dir};

fn process_env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn an_environment_file_parses_into_components_with_properties_and_env() {
    let dir = temp_dir("env-parse");
    let env = environment(
        &dir,
        r#"environment "local" {
    uut Service { protocol: "http"; url: "http://127.0.0.1:3000"; start: "node s.mjs"; env { A: "1"; B: "${Dev.url}"; } readyTimeout: 2s; logs: capture; }
    mock Dev[*] { protocol: "http"; listen: "127.0.0.1:4000"; }
}"#,
    );
    let e = &env.environment;
    assert_eq!(e.name, "local");
    let service = e.component(&Endpoint::Node("Service".into())).unwrap();
    assert_eq!(service.kind, ComponentKind::Uut);
    assert_eq!(
        service.properties.get("start").map(String::as_str),
        Some("node s.mjs")
    );
    assert_eq!(service.env.get("B").map(String::as_str), Some("${Dev.url}"));
    assert_eq!(service.location.line, 2);
}

#[test]
#[cfg(feature = "http")]
fn resolving_binds_mock_urls_and_interpolates_the_uut_env() {
    let dir = temp_dir("env-resolve");
    let plan = plan(
        &dir,
        r#"scenario "S" { topology { node Service: "uut"; mock Dev[1..2]: "d.grl"; mock Ctl: "c.grl"; } }"#,
    );
    let env = environment(
        &dir,
        r#"environment "t" {
    uut Service { protocol: "http"; url: "http://127.0.0.1:3000"; env { GW: "${Dev.url}"; ONE: "${Dev1.url}"; CTL: "${Ctl.url}"; HOME_DIR: "${HOME}"; } ready: "GET /health"; }
    mock Dev[*] { protocol: "http"; listen: "127.0.0.1:4000"; }
    mock Ctl { protocol: "http"; listen: "127.0.0.1:4001"; }
}"#,
    );
    let live = resolve(
        &env,
        &plan,
        &process_env(&[("HOME", "/home/user")]),
        &BoundPorts::default(),
    )
    .unwrap();
    let uut = &live.uuts[0];
    assert_eq!(
        uut.env,
        process_env(&[
            ("GW", "http://127.0.0.1:4000"),
            ("ONE", "http://127.0.0.1:4000/Dev1"),
            ("CTL", "http://127.0.0.1:4001"),
            ("HOME_DIR", "/home/user")
        ])
    );
    assert_eq!(uut.ready, Some(("GET".into(), "/health".into())));
    assert_eq!(uut.ready_timeout, std::time::Duration::from_secs(30));
    assert_eq!(
        live.listeners.iter().map(|l| l.port).collect::<Vec<_>>(),
        [4000, 4001]
    );
    assert_eq!(
        live.listeners[0]
            .instances
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        ["Dev1", "Dev2"]
    );
    assert_eq!(live.listeners[1].single.as_deref(), Some("Ctl"));
}

#[test]
#[cfg(feature = "http")]
fn a_listener_on_port_zero_takes_the_bound_port_into_every_url() {
    let dir = temp_dir("env-port0");
    let plan = plan(
        &dir,
        r#"scenario "S" { topology { node Service: "uut"; mock Dev[1..2]: "d.grl"; } }"#,
    );
    let env = environment(
        &dir,
        r#"environment "t" { uut Service { protocol: "http"; url: "http://127.0.0.1:3000"; env { GW: "${Dev2.url}"; } } mock Dev[*] { protocol: "http"; listen: "127.0.0.1:0"; } }"#,
    );
    let bound = BoundPorts([("mock Dev[*]".to_owned(), 45123)].into());
    let live = resolve(&env, &plan, &BTreeMap::new(), &bound).unwrap();
    assert_eq!(live.uuts[0].env["GW"], "http://127.0.0.1:45123/Dev2");
    assert_eq!(live.listeners[0].port, 45123);
}

#[test]
#[cfg(feature = "http")]
fn unknown_names_and_unresolved_variables_are_errors_with_locations() {
    let dir = temp_dir("env-errors");
    let plan = plan(
        &dir,
        r#"scenario "S" { topology { node Service: "uut"; mock Dev[1..2]: "d.grl"; } }"#,
    );
    let none = BTreeMap::new();
    let check = |text: &str| {
        resolve(
            &environment(&dir, text),
            &plan,
            &none,
            &BoundPorts::default(),
        )
        .unwrap_err()
    };
    let unknown = check(r#"environment "t" { uut Nobody { protocol: "http"; url: "http://x"; } }"#);
    assert!(
        matches!(unknown, LiveError::UnknownNode(ref n, _) if n == "Nobody"),
        "{unknown}"
    );
    assert_eq!(
        unknown.to_string(),
        "env.arena:1:19: 'Nobody' is not a node of the scenario"
    );
    let unset = check(
        r#"environment "t" { uut Service { protocol: "http"; url: "http://x"; env { A: "${NOPE_NOT_SET}"; } } }"#,
    );
    assert_eq!(
        unset.to_string(),
        "env.arena:1:19: cannot resolve ${NOPE_NOT_SET}"
    );
    let address =
        check(r#"environment "t" { mock Dev[*] { protocol: "http"; listen: "nowhere"; } }"#);
    assert_eq!(
        address.to_string(),
        "env.arena:1:19: invalid listen 'nowhere'"
    );
    let not_mock =
        check(r#"environment "t" { mock Service { protocol: "http"; listen: "127.0.0.1:1"; } }"#);
    assert!(matches!(not_mock, LiveError::NotAMock(..)), "{not_mock}");
}

#[test]
#[cfg(feature = "mqtt")]
fn an_mqtt_mock_binds_every_instance_and_its_url_is_the_broker() {
    let dir = temp_dir("env-mqtt");
    let plan = plan(
        &dir,
        r#"scenario "S" { topology { node Service: "uut"; mock Device[1..2]: "c.grl"; } }"#,
    );
    let env = |mock: &str| {
        environment(
            &dir,
            &format!(
                r#"environment "m" {{ uut Service {{ protocol: "http"; url: "http://127.0.0.1:1"; env {{ G: "${{Device.url}}"; }} }} mock Device[*] {{ {mock} }} }}"#
            ),
        )
    };
    let none = BTreeMap::new();
    let live = resolve(&env(r#"protocol: "mqtt"; url: "mqtt://broker"; commands: "p/{id}/c/#"; replies: "p/{id}/r"; version: 3; qos: 0;"#),
        &plan, &none, &BoundPorts::default()).unwrap();
    assert!(live.listeners.is_empty());
    assert_eq!(
        live.mqtt[1],
        MqttBinding {
            instance: "Device2".into(),
            host: "broker".into(),
            port: 1883,
            version5: false,
            commands: "p/2/c/#".into(),
            events: "arena/Device2/evt".into(),
            replies: Some("p/2/r".into()),
            qos: 0,
            default_source: "Service".into(),
        }
    );
    assert_eq!(live.uuts[0].env["G"], "mqtt://broker:1883");
    let uuts = resolve_uuts(
        &env(r#"protocol: "mqtt"; url: "h:1884";"#),
        &none,
        &BoundPorts::default(),
    )
    .unwrap();
    assert_eq!(uuts[0].env["G"], "mqtt://h:1884");
    assert!(
        resolve(
            &env(r#"protocol: "mqtt"; url: "h:1884"; version: 4;"#),
            &plan,
            &none,
            &BoundPorts::default()
        )
        .is_err()
    );
    assert!(
        resolve(
            &env(r#"protocol: "mqtt"; url: "h:x";"#),
            &plan,
            &none,
            &BoundPorts::default()
        )
        .is_err()
    );
}

#[test]
#[cfg(feature = "http")]
fn an_environments_tolerance_and_uuts_resolve_without_a_scenario() {
    let dir = temp_dir("env-suite");
    let env = environment(
        &dir,
        r#"environment "remote" {
    tolerance: 200ms;
    uut Service { protocol: "http"; url: "http://10.0.0.5:3000"; env { A: "${Device.url}"; B: "${Device3.url}"; } }
    mock Device[*] { protocol: "http"; listen: "0.0.0.0:3911"; }
}"#,
    );
    assert_eq!(
        env.tolerance().unwrap(),
        VirtualTime::from_ticks(200_000_000)
    );
    let uuts = resolve_uuts(&env, &BTreeMap::new(), &BoundPorts::default()).unwrap();
    assert_eq!(
        uuts[0].env,
        process_env(&[
            ("A", "http://0.0.0.0:3911"),
            ("B", "http://0.0.0.0:3911/Device3")
        ])
    );
    let runtime = LiveRuntime::new().unwrap();
    let live = LiveUuts::new(uuts, &runtime).unwrap();
    assert_eq!(live.url("Service"), Some("http://10.0.0.5:3000"));
}

#[test]
fn an_environment_duration_that_is_inf_nan_negative_or_too_large_is_an_invalid_value() {
    let dir = temp_dir("env-durations");
    let tolerance = |text: &str| {
        environment(
            &dir,
            &format!(r#"environment "e" {{ tolerance: "{text}"; }}"#),
        )
        .tolerance()
    };
    assert_eq!(
        tolerance("250ms").unwrap(),
        VirtualTime::from_ticks(250_000_000)
    );
    for bad in ["infs", "nanms", "1e20s", "-1s", "inf", "2m"] {
        assert!(
            matches!(tolerance(bad), Err(LiveError::InvalidValue { .. })),
            "{bad}"
        );
    }
}
