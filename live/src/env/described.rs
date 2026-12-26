// Copyright (c) 2026 the Sarita project authors

//! A component whose `protocol:` names a description: what a run can carry of it (a `uut` or a `mock`), and its
//! addresses.

use sarita_arena::lang::ast::{Component, ComponentKind, Endpoint};
use sarita_arena::plan::Plan;

use super::protocol::{adapter_of, problem};
use super::{EnvironmentFile, UutSpec, display};
use crate::LiveError;
use crate::packs::{BUILT_IN, Described, Pack, Registry, Source, search_path};

/// Whether a run can carry `component` with the valid description of `pack`.
pub(super) fn check(
    component: &Component,
    pack: &Pack,
    described: &Described,
) -> Result<(), LiveError> {
    let refused = |text: String| {
        let subject = format!(
            "protocol '{}' is described in '{}'",
            pack.name,
            pack.place()
        );
        Err(problem(component, &format!("{subject}, {text}")))
    };
    match (component.kind, &component.name) {
        (ComponentKind::Mock, Endpoint::Template(name)) => {
            return refused(format!(
                "and its instances cannot share one address, as those over HTTP do by the path: write a `mock` for each, \
                 with a `listen` of its own (`mock {name}1 {{ … }}`)"
            ));
        }
        (ComponentKind::Uut | ComponentKind::Mock, _) => {}
        (kind, _) => {
            return refused(format!(
                "which can carry a `uut` or a `mock`: a `{kind}` with a described protocol is not built yet"
            ));
        }
    }
    if !cfg!(feature = "wire") {
        return Err(LiveError::NotInBuild {
            subject: format!(
                "{}: {} {} (its `protocol`)",
                component.place("protocol"),
                component.kind,
                display(&component.name)
            ),
            protocol: "the transport for described protocols",
            feature: "wire",
        });
    }
    if component.tls.is_some() {
        return refused("and `tls { }` for a described protocol is not built yet".to_owned());
    }
    if component.properties.contains_key("contract") {
        return refused("and a `contract` cannot check it: the description does".to_owned());
    }
    super::settings::check(component, &pack.name, described)?;
    let bytes = component.properties.get("bytes");
    // Checked again once `${…}` is replaced.
    captures(
        component,
        bytes
            .map(String::as_str)
            .filter(|text| !text.contains("${")),
    )?;
    let as_written = |text: &str| Ok(text.to_owned());
    match component.kind {
        ComponentKind::Mock => mock_addresses(component, described, as_written).map(|_| ()),
        _ => addresses(component, described, as_written).map(|_| ()),
    }
}

/// Whether `bytes`, a setting of `component`, asks for the bytes of its messages: `capture` or left out.
pub(super) fn captures(component: &Component, bytes: Option<&str>) -> Result<bool, LiveError> {
    match bytes {
        None => Ok(false),
        Some("capture") => Ok(true),
        Some(other) => Err(LiveError::Protocol(
            format!(
                "{} {}: invalid bytes '{other}': write `bytes: capture;`, or leave it out",
                component.kind,
                display(&component.name)
            ),
            component.place("bytes").clone(),
        )),
    }
}

/// Where Arena sends to and where it receives: `url` and `listen`.
type Addresses = (Option<String>, Option<String>);

/// The addresses of `component`, with `${…}` replaced by `replaced`; what still has one is taken as it is. Over TCP the
/// unit listens, so `url` is needed and `listen` means nothing; over UDP either will do.
pub(super) fn addresses(
    component: &Component,
    described: &Described,
    replaced: impl Fn(&str) -> Result<String, LiveError>,
) -> Result<Addresses, LiveError> {
    let tcp = described.over_tcp();
    let read = |property: &str| {
        let text = component.properties.get(property);
        let address = text.map(|written| match replaced(written)? {
            text if text == *written && text.contains("${") => Ok(text),
            text => address(component, property, &text, tcp, false),
        });
        address.transpose()
    };
    match (read("url")?, if tcp { None } else { read("listen")? }) {
        (None, _) if tcp => Err(super::uut_specs::missing("url", component)),
        (None, None) => Err(LiveError::Protocol(
            format!(
                "uut {} needs `url`, `listen` or both: its protocol goes over UDP, and Arena sends to `url` and \
                 receives at `listen`",
                display(&component.name)
            ),
            component.location.clone(),
        )),
        found => Ok(found),
    }
}

/// Where Arena serves the mock `component` (`listen`, on any free port when that is 0), and over UDP where goes what it
/// sends without being asked (`url`), as [`addresses`].
pub(super) fn mock_addresses(
    component: &Component,
    described: &Described,
    replaced: impl Fn(&str) -> Result<String, LiveError>,
) -> Result<(String, Option<String>), LiveError> {
    let tcp = described.over_tcp();
    let read = |property: &str, free: bool| {
        let text = component.properties.get(property);
        let address = text.map(|written| match replaced(written)? {
            text if text == *written && text.contains("${") => Ok(text),
            text => address(component, property, &text, tcp, free),
        });
        address.transpose()
    };
    if tcp && component.properties.contains_key("url") {
        return Err(LiveError::Protocol(
            format!(
                "mock {}: `url` has no meaning over TCP: units connect to `listen`, and the mock sends on their connections",
                display(&component.name)
            ),
            component.place("url").clone(),
        ));
    }
    let listen = read("listen", true)?;
    let listen = listen.ok_or_else(|| super::uut_specs::missing("listen", component))?;
    Ok((listen, read("url", false)?))
}

/// The host, without the brackets of an IPv6 address, and the port of an address that was checked.
pub(super) fn host_port(address: &str) -> (String, u16) {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let (host, port) = rest.rsplit_once(':').unwrap_or((rest, ""));
    let host = host.trim_start_matches('[').trim_end_matches(']');
    (host.to_owned(), port.parse().unwrap_or_default())
}

/// The description that carries `component`, which has passed [`check`]; `None` for one that something else carries.
pub(super) fn of(
    file: &EnvironmentFile,
    component: &Component,
) -> Result<Option<Described>, LiveError> {
    let Some(name) = component.properties.get("protocol") else {
        return Ok(None);
    };
    if BUILT_IN.iter().any(|b| b.name == name) || adapter_of(file, component).is_some() {
        return Ok(None);
    }
    let mut registry = Registry::default();
    registry.add_descriptions(&search_path(&file.protocols, Some(file)))?;
    let pack = registry
        .find(name)
        .map_err(|clash| problem(component, &clash))?;
    match pack.map(|pack| &pack.source) {
        Some(Source::Description {
            capabilities: Some(described),
            ..
        }) => Ok(Some(described.clone())),
        _ => Err(problem(
            component,
            &format!("the description of protocol '{name}' is no longer there"),
        )),
    }
}

/// Whether every `receiver` of `uuts` is a node of `plan`, and not the unit itself, which would get its own messages back.
pub(super) fn receivers(
    file: &EnvironmentFile,
    plan: &Plan,
    uuts: &[UutSpec],
) -> Result<(), LiveError> {
    for uut in uuts {
        let Some(receiver) = &uut.receiver else {
            continue;
        };
        let problem = if *receiver == uut.name {
            "is the unit itself"
        } else if plan.node_names.contains(receiver) {
            continue;
        } else {
            "is not a node of the scenario"
        };
        let mut components = file.environment.components.iter();
        let written = components
            .find(|c| c.kind == ComponentKind::Uut && c.name.name() == uut.name)
            .map(|c| c.place("receiver").clone());
        return Err(LiveError::Protocol(
            format!(
                "uut {}: `receiver` '{receiver}' {problem} (without `receiver`, what the unit sends without being \
                 asked goes to `Arena`)",
                uut.name
            ),
            written.unwrap_or_default(),
        ));
    }
    Ok(())
}

/// `tcp://host:port` (`udp://…` over UDP) or `host:port`, the scheme added; port 0 only where any `free` one will do.
fn address(
    component: &Component,
    property: &str,
    text: &str,
    tcp: bool,
    free: bool,
) -> Result<String, LiveError> {
    let scheme = if tcp { "tcp" } else { "udp" };
    let own = text.strip_prefix(scheme);
    let rest = own.and_then(|t| t.strip_prefix("://")).unwrap_or(text);
    let valid = rest.rsplit_once(':').is_some_and(|(host, port)| {
        let name = match host.strip_prefix('[').map(|h| h.strip_suffix(']')) {
            Some(inside) => inside.is_some_and(|h| h.parse::<std::net::Ipv6Addr>().is_ok()),
            None => {
                !host.is_empty()
                    && !host.contains([':', '/', '@', ']'])
                    && !host.contains(char::is_whitespace)
            }
        };
        let digits = port.bytes().all(|b| b.is_ascii_digit());
        name && digits && port.parse::<u16>().is_ok_and(|port| free || port > 0)
    });
    if valid {
        return Ok(format!("{scheme}://{rest}"));
    }
    Err(LiveError::Protocol(
        format!(
            "{} {}: invalid {property} '{text}': a described protocol over {} needs `{scheme}://host:port`",
            component.kind,
            display(&component.name),
            scheme.to_uppercase()
        ),
        component.place(property).clone(),
    ))
}
