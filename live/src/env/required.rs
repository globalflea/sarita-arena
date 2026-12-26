// Copyright (c) 2026 the Sarita project authors

//! Every `uut`, `mock` and `proxy` says its protocol: what is refused before `protocol:` is looked up (`protocol.rs`),
//! each time with what to write. No `protocol:` at all; `via:` and a mock's `mqtt:`, which it replaced; and `https`
//! or `mqtts`, since encryption is a setting of a connection and never part of a protocol's name.

use sarita_arena::lang::ast::{Component, ComponentKind};

use super::{EnvironmentFile, display};
use crate::LiveError;

/// Checks the components of `file` in order.
pub(super) fn check(file: &EnvironmentFile) -> Result<(), LiveError> {
    let components = &file.environment.components;
    let adapters: Vec<&str> = components
        .iter()
        .filter(|c| c.kind == ComponentKind::Adapter)
        .map(|c| c.name.name())
        .collect();
    for component in components {
        let carried = matches!(
            component.kind,
            ComponentKind::Uut | ComponentKind::Mock | ComponentKind::Proxy
        );
        let subject = format!("{} {}", component.kind, display(&component.name));
        let refused = |property: &str, text: String| {
            let at = component.place(property).clone();
            Err(LiveError::Protocol(format!("{subject}: {text}"), at))
        };
        if component.kind != ComponentKind::Adapter
            && let Some(adapter) = component.properties.get("via")
        {
            return refused("via", replaced_via(component.kind, adapter));
        }
        if !carried {
            continue;
        }
        if let Some(broker) = component.properties.get("mqtt") {
            return refused("mqtt", replaced_mqtt(component.kind, broker));
        }
        let Some(name) = component.properties.get("protocol") else {
            let text = format!(
                "{subject} needs `protocol:` ({})",
                hint(component, &adapters)
            );
            return Err(LiveError::Protocol(text, component.location.clone()));
        };
        if let Some(instead) = encrypted(component.kind, name) {
            let text = format!("there is no protocol '{name}': {instead}");
            return refused("protocol", text);
        }
    }
    Ok(())
}

fn replaced_via(kind: ComponentKind, adapter: &str) -> String {
    if matches!(kind, ComponentKind::Mock | ComponentKind::Uut) {
        format!("`via` is no longer a property: write `protocol: \"{adapter}\";` instead")
    } else {
        "`via` is no longer a property, and an adapter carries only a `mock` or a `uut`: remove it"
            .to_owned()
    }
}

fn replaced_mqtt(kind: ComponentKind, broker: &str) -> String {
    if kind != ComponentKind::Mock {
        return "`mqtt` is no longer a property, and MQTT carries only a `mock`: remove it"
            .to_owned();
    }
    let address = broker.strip_prefix("mqtt://").unwrap_or(broker);
    format!(
        "`mqtt` is no longer a property: write `protocol: \"mqtt\"; url: \"mqtt://{address}\";` instead"
    )
}

/// What to write for the name of a protocol with its encryption in it.
fn encrypted(kind: ComponentKind, name: &str) -> Option<&'static str> {
    match (name, kind) {
        ("https", ComponentKind::Uut) => {
            Some("write `protocol: \"http\";` and an `https://` address")
        }
        ("https", _) => Some("write `protocol: \"http\";` and a `tls { }` block"),
        ("mqtts", _) => {
            Some("write `protocol: \"mqtt\";` (an MQTT mock has no TLS in this version)")
        }
        _ => None,
    }
}

/// What to write in a component without `protocol:`, from its other properties.
fn hint(component: &Component, adapters: &[&str]) -> String {
    let property = |key: &str| component.properties.get(key).map(String::as_str);
    let write = |key: &str, name: &str| format!("for this `{key}`, write `protocol: \"{name}\";`");
    if component.kind == ComponentKind::Proxy {
        return if property("listen").is_some() {
            write("listen", "http")
        } else {
            "write `protocol: \"http\";`, `listen` and `upstream`".to_owned()
        };
    }
    let behind = if component.config.is_some() {
        Some("config")
    } else {
        (property("reset") == Some("true")).then_some("reset")
    };
    if let Some(key) = behind {
        return if adapters.is_empty() {
            format!("for this `{key}`, write the name of an `adapter` block: `protocol: \"Name\";`")
        } else {
            let names: Vec<String> = adapters
                .iter()
                .map(|name| format!("`protocol: \"{name}\";`"))
                .collect();
            format!("for this `{key}`, write {}", names.join(" or "))
        };
    }
    if component.kind == ComponentKind::Mock {
        if property("listen").is_some() {
            return write("listen", "http");
        }
        if property("url").is_some() {
            return write("url", "mqtt");
        }
        let topics = ["commands", "events", "replies", "qos", "version"];
        return match topics.into_iter().find(|key| property(key).is_some()) {
            Some(key) => format!("{} and the broker's `url`", write(key, "mqtt")),
            None => {
                "write `protocol: \"http\";` and `listen`, `protocol: \"mqtt\";` and `url`, or \
                     an adapter's name"
                    .to_owned()
            }
        };
    }
    match property("url") {
        Some(url) if carried_by_http(url) => write("url", "http"),
        Some(_) => "for this `url`, write the name of the pack that describes its messages: \
                    `protocol: \"name\";`"
            .to_owned(),
        None => "write `protocol: \"http\";` and `url`, or an adapter's name alone".to_owned(),
    }
}

/// An `http://` or `https://` address, or one that does not say (`${SERVICE}`).
fn carried_by_http(url: &str) -> bool {
    match url.split_once("://") {
        Some((scheme, _)) => matches!(scheme, "http" | "https") || scheme.contains("${"),
        None => true,
    }
}
