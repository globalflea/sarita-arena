// Copyright (c) 2026 the Sarita project authors

//! `protocol:` is required on every `uut`, `mock` and `proxy`: each refusal, word for word, with its place and what to
//! write; the properties that it replaced (`via`, `mqtt`); and the names that say the encryption.

mod common;

use std::collections::BTreeMap;

use sarita_arena_live::env::{BoundPorts, resolve, resolve_uuts};
use sarita_arena_live::{LiveError, ReservedPorts};

use common::{environment, plan, temp_dir};

const SCENARIO: &str = r#"scenario "S" {
    topology { node Service: "uut"; node Other: "peer"; mock Dev[1..2]: "d.grl"; }
}"#;

/// The column of a component's first property in [`refusal`]'s one-line environments: `mock Dev[*] { `, `uut Service { `
/// and `proxy Other { ` are equally long.
const PROPERTY: usize = 19 + 14;

/// Why `components` are refused, the same with a scenario, in a suite and when the ports are reserved.
fn refusal(components: &str) -> String {
    let dir = temp_dir("required");
    let env = environment(&dir, &format!("environment \"e\" {{ {components} }}"));
    let (none, bound) = (BTreeMap::new(), BoundPorts::default());
    let error = resolve(&env, &plan(&dir, SCENARIO), &none, &bound).expect_err(components);
    assert!(matches!(error, LiveError::Protocol(..)), "{error}");
    assert_eq!(resolve_uuts(&env, &none, &bound).unwrap_err(), error);
    assert_eq!(ReservedPorts::reserve(&env).unwrap_err(), error);
    error.to_string()
}

#[test]
fn a_component_without_a_protocol_is_refused_with_what_to_write() {
    let anything = "write `protocol: \"http\";` and `listen`, `protocol: \"mqtt\";` and `url`, or an adapter's name";
    for (component, hint) in [
        (
            r#"uut Service { url: "http://127.0.0.1:9"; ready: "GET /health"; }"#,
            r#"for this `url`, write `protocol: "http";`"#,
        ),
        (
            r#"uut Service { url: "https://h"; tls { ca: "ca.pem"; } }"#,
            r#"for this `url`, write `protocol: "http";`"#,
        ),
        (
            r#"uut Service { url: "${SERVICE_URL}"; }"#,
            r#"for this `url`, write `protocol: "http";`"#,
        ),
        (
            r#"uut Service { url: "tcp://127.0.0.1:9"; }"#,
            r#"for this `url`, write the name of the pack that describes its messages: `protocol: "name";`"#,
        ),
        (
            r#"uut Service { start: "service"; }"#,
            r#"write `protocol: "http";` and `url`, or an adapter's name alone"#,
        ),
        (
            r#"uut Service { reset: true; }"#,
            r#"for this `reset`, write the name of an `adapter` block: `protocol: "Name";`"#,
        ),
        (
            r#"uut Service { config { a: 1; } } adapter Link { start: "a"; }"#,
            r#"for this `config`, write `protocol: "Link";`"#,
        ),
        (
            r#"mock Dev[*] { config { a: 1; } } adapter A { start: "a"; } adapter B { start: "b"; }"#,
            r#"for this `config`, write `protocol: "A";` or `protocol: "B";`"#,
        ),
        (
            r#"mock Dev[*] { listen: "127.0.0.1:0"; }"#,
            r#"for this `listen`, write `protocol: "http";`"#,
        ),
        (
            r#"mock Dev[*] { url: "mqtt://127.0.0.1:1883"; commands: "c/#"; }"#,
            r#"for this `url`, write `protocol: "mqtt";`"#,
        ),
        (
            r#"mock Dev[*] { commands: "c/#"; }"#,
            r#"for this `commands`, write `protocol: "mqtt";` and the broker's `url`"#,
        ),
        ("mock Dev[*] { }", anything),
        (
            r#"proxy Other { listen: "127.0.0.1:0"; upstream: "http://h"; }"#,
            r#"for this `listen`, write `protocol: "http";`"#,
        ),
        (
            "proxy Other { }",
            r#"write `protocol: "http";`, `listen` and `upstream`"#,
        ),
    ] {
        let subject = component.split(" {").next().unwrap();
        assert_eq!(
            refusal(component),
            format!("env.arena:1:19: {subject} needs `protocol:` ({hint})")
        );
    }
}

#[test]
fn the_properties_that_protocol_replaced_are_refused_at_their_place_with_the_replacement() {
    for (component, text) in [
        (
            r#"uut Service { via: Link; } adapter Link { start: "a"; }"#,
            r#"uut Service: `via` is no longer a property: write `protocol: "Link";` instead"#,
        ),
        (
            r#"proxy Other { via: Link; } adapter Link { start: "a"; }"#,
            "proxy Other: `via` is no longer a property, and an adapter carries only a `mock` or a `uut`: remove it",
        ),
        (
            r#"mock Dev[*] { mqtt: "127.0.0.1:1883"; commands: "c/#"; }"#,
            r#"mock Dev[*]: `mqtt` is no longer a property: write `protocol: "mqtt"; url: "mqtt://127.0.0.1:1883";` instead"#,
        ),
        (
            r#"mock Dev[*] { mqtt: "mqtt://broker"; protocol: "mqtt"; }"#,
            r#"mock Dev[*]: `mqtt` is no longer a property: write `protocol: "mqtt"; url: "mqtt://broker";` instead"#,
        ),
        (
            r#"uut Service { mqtt: "127.0.0.1:1883"; }"#,
            "uut Service: `mqtt` is no longer a property, and MQTT carries only a `mock`: remove it",
        ),
    ] {
        assert_eq!(
            refusal(component),
            format!("env.arena:1:{PROPERTY}: {text}")
        );
    }
}

#[test]
fn encryption_is_not_part_of_a_protocols_name() {
    for (component, text) in [
        (
            r#"uut Service { protocol: "https"; url: "https://h"; }"#,
            r#"uut Service: there is no protocol 'https': write `protocol: "http";` and an `https://` address"#,
        ),
        (
            r#"mock Dev[*] { protocol: "https"; listen: "127.0.0.1:0"; }"#,
            r#"mock Dev[*]: there is no protocol 'https': write `protocol: "http";` and a `tls { }` block"#,
        ),
        (
            r#"mock Dev[*] { protocol: "mqtts"; url: "mqtts://h"; }"#,
            r#"mock Dev[*]: there is no protocol 'mqtts': write `protocol: "mqtt";` (an MQTT mock has no TLS in this version)"#,
        ),
    ] {
        assert_eq!(
            refusal(component),
            format!("env.arena:1:{PROPERTY}: {text}")
        );
    }
}

#[test]
fn a_real_and_a_broker_need_none() {
    let dir = temp_dir("required-not");
    let text = r#"environment "e" { real Database { } broker Bus { url: "mqtt://h"; } }"#;
    let env = environment(&dir, text);
    let bound = BoundPorts::default();
    resolve(&env, &plan(&dir, SCENARIO), &BTreeMap::new(), &bound).unwrap();
}

#[test]
#[cfg(feature = "mqtt")]
fn the_url_of_an_mqtt_mock_is_its_broker_with_or_without_the_scheme() {
    let dir = temp_dir("required-mqtt");
    let plan = plan(&dir, SCENARIO);
    let bind = |url: &str| {
        let text = format!(
            "environment \"e\" {{ mock Dev[*] {{ protocol: \"mqtt\"; url: \"{url}\"; }} \
             uut Service {{ protocol: \"http\"; url: \"http://h\"; start: \"run ${{Dev.url}}\"; }} }}"
        );
        let env = environment(&dir, &text);
        resolve(&env, &plan, &BTreeMap::new(), &BoundPorts::default())
    };
    for (url, address) in [
        ("mqtt://broker:1884", "mqtt://broker:1884"),
        ("mqtt://broker", "mqtt://broker:1883"),
        ("broker:1884", "mqtt://broker:1884"),
    ] {
        let live = bind(url).unwrap();
        assert_eq!(live.mqtt.len(), 2, "{url}");
        assert_eq!(
            live.uuts[0].start.as_deref(),
            Some(format!("run {address}").as_str())
        );
    }
    for url in ["http://broker:1883", "mqtts://broker:8883", "broker:x"] {
        assert_eq!(
            bind(url).unwrap_err().to_string(),
            format!("env.arena:1:19: invalid url '{url}'")
        );
    }
}
