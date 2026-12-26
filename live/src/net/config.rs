// Copyright (c) 2026 the Sarita project authors

//! Reading a node's settings with the environment's own readers, so a value means in a node's `config { }` what it
//! means on a built-in mock or uut: addresses (`127.0.0.1:0`, `mqtt://host`), checks (`"GET /health"`), durations
//! (`30s`), and an MQTT mock's properties (`version`, `qos`, `commands`, `events`, `replies`, with the same defaults
//! and `{name}`/`{id}` in topics).

use std::collections::BTreeMap;

use sarita_arena::lang::SourceLocation;
use sarita_arena::lang::ast::{Component, ComponentKind, Endpoint};

use crate::LiveError;
use crate::env::MqttBinding;

/// `host:port` (port 0: any free port), as a mock's `listen`.
pub fn listen_address(text: &str) -> Result<(String, u16), String> {
    crate::env::values_host_port(text, "listen", &here(), None, true).map_err(plain)
}

/// `"GET /health"` → (`GET`, `/health`), as a uut's `ready` and `reset`.
pub fn endpoint(text: &str, property: &str) -> Result<(String, String), String> {
    crate::env::values_endpoint(text, property, &here()).map_err(plain)
}

/// `30s`, `500ms`, as the environment's durations.
pub fn duration(text: &str, property: &str) -> Result<std::time::Duration, String> {
    crate::env::values_duration(text, property, &here()).map_err(plain)
}

/// The MQTT binding of mock `instance` (of `template`, if it is one's instance) from `properties`: the broker is `mqtt`,
/// the others are those of a built-in MQTT mock (`version`, `qos`, `commands`, `events`, `replies`); requests that name no sender
/// get `default_source`.
pub fn mqtt_binding(
    instance: &str,
    template: Option<&str>,
    properties: BTreeMap<String, String>,
    default_source: &str,
) -> Result<MqttBinding, String> {
    let component = Component {
        kind: ComponentKind::Mock,
        name: match template {
            Some(t) => Endpoint::Template(t.to_owned()),
            None => Endpoint::Node(instance.to_owned()),
        },
        properties,
        places: BTreeMap::new(),
        env: BTreeMap::new(),
        config: None,
        tls: None,
        location: here(),
        documentation: None,
    };
    crate::env::mqtt_binding_of(&component, "mqtt", instance, template, default_source)
        .map_err(plain)
}

fn here() -> SourceLocation {
    SourceLocation {
        file: String::new(),
        line: 0,
        column: 0,
    }
}

/// The error without the (meaningless) place.
fn plain(error: LiveError) -> String {
    match error {
        LiveError::InvalidValue {
            property, value, ..
        } => format!("invalid {property} '{value}'"),
        other => other.to_string(),
    }
}
