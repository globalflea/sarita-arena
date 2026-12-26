// Copyright (c) 2026 the Sarita project authors

//! MQTT bindings of mocks (`mock Device[*] { protocol: "mqtt"; url: …; }`) and their topics (Swift `MQTTBinding`, `MQTTTopics`).

use sarita_arena::lang::ast::Component;

use super::values::host_port;
use crate::LiveError;

/// One mock instance on an MQTT broker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MqttBinding {
    /// The mock instance.
    pub instance: String,
    /// The broker's host.
    pub host: String,
    /// The broker's port.
    pub port: u16,
    /// MQTT 5 (default) or 3.1.1.
    pub version5: bool,
    /// Subscribed; a message on it becomes a request to the mock. The levels a trailing `#` matched are its path.
    pub commands: String,
    /// The mock's `Send`s are published here as `{type, source, payload}`; also its Last Will (`OFFLINE`).
    pub events: String,
    /// Where answers go when a command names no MQTT 5 response topic (the only route in 3.1.1).
    pub replies: Option<String>,
    /// 0, 1 or 2.
    pub qos: u8,
    /// The sender of commands that name none (`source` user property): the environment's first UUT.
    pub default_source: String,
}

/// `{name}` is the instance (`Device3`), `{id}` its index (`3`; the name for a mock without a template).
pub fn expand_topic(template: &str, instance: &str, mock_template: Option<&str>) -> String {
    let index = mock_template
        .and_then(|t| instance.strip_prefix(t))
        .unwrap_or(instance);
    template.replace("{name}", instance).replace("{id}", index)
}

/// The request path of `topic` under `filter`: the levels matched by a trailing `#` (`/devices/1/store`), `/` for
/// an exact or `+` match, `None` when the filter does not match.
pub fn topic_path(topic: &str, filter: &str) -> Option<String> {
    let levels: Vec<&str> = topic.split('/').collect();
    let pattern: Vec<&str> = filter.split('/').collect();
    for (i, part) in pattern.iter().enumerate() {
        if *part == "#" {
            let rest: Vec<&str> = levels.iter().skip(i).copied().collect();
            return Some(format!("/{}", rest.join("/")));
        }
        match levels.get(i) {
            Some(level) if *part == "+" || part == level => {}
            _ => return None,
        }
    }
    (levels.len() == pattern.len()).then(|| "/".to_owned())
}

/// `mock Device[*] { url: …; version: 5; commands: …; events: …; replies: …; qos: 1; }` for one instance; `broker` is the
/// property with the broker's address (`url`; `mqtt` in the net adapter's `config`).
pub(crate) fn mqtt_binding(
    component: &Component,
    broker: &str,
    instance: &str,
    template: Option<&str>,
    default_source: &str,
) -> Result<MqttBinding, LiveError> {
    let p = &component.properties;
    let at = &component.location;
    let address = p.get(broker).map_or("", String::as_str);
    let (host, port) = host_port(address, broker, at, Some(1883), false)?;
    let version = p.get("version").map_or("5", String::as_str);
    if !["5", "3", "3.1.1"].contains(&version) {
        return Err(invalid("version", version, component));
    }
    let qos_text = p.get("qos").map_or("1", String::as_str);
    let qos = match qos_text.parse::<u8>() {
        Ok(q) if q <= 2 => q,
        _ => return Err(invalid("qos", qos_text, component)),
    };
    let topic = |key: &str, fallback: Option<&str>| {
        p.get(key)
            .map(String::as_str)
            .or(fallback)
            .map(|t| expand_topic(t, instance, template))
    };
    Ok(MqttBinding {
        instance: instance.to_owned(),
        host,
        port,
        version5: version == "5",
        commands: topic("commands", Some("arena/{name}/cmd/#")).unwrap_or_default(),
        events: topic("events", Some(crate::packs::mqtt::EVENTS)).unwrap_or_default(),
        replies: topic("replies", None),
        qos,
        default_source: default_source.to_owned(),
    })
}

fn invalid(property: &str, value: &str, component: &Component) -> LiveError {
    LiveError::InvalidValue {
        property: property.into(),
        value: value.into(),
        location: component.location.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trailing_hash_gives_the_request_path_and_plus_and_exact_levels_must_match() {
        let path = |t, f| topic_path(t, f);
        assert_eq!(
            path("arena/Device1/cmd/devices/1/store", "arena/Device1/cmd/#").as_deref(),
            Some("/devices/1/store")
        );
        assert_eq!(
            path("arena/Device1/cmd", "arena/Device1/cmd/#").as_deref(),
            Some("/")
        );
        assert_eq!(
            path("arena/Device1/cmd/", "arena/Device1/cmd/#").as_deref(),
            Some("/")
        );
        assert_eq!(path("plant/7/cmd", "plant/+/cmd").as_deref(), Some("/"));
        assert_eq!(path("plant/7/evt", "plant/+/cmd"), None);
        assert_eq!(path("plant/7/cmd/x", "plant/+/cmd"), None);
        assert_eq!(
            expand_topic("plant/{id}/cmd/#", "Device12", Some("Device")),
            "plant/12/cmd/#"
        );
        assert_eq!(expand_topic("x/{name}/{id}", "Gate", None), "x/Gate/Gate");
    }
}
