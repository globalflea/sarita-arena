// Copyright (c) 2026 the Sarita project authors

//! A `mock` whose `protocol:` names a description: Arena serves it at `listen`, and units under test connect or send to it.

use std::collections::BTreeMap;

use sarita_arena::lang::ast::{Component, ComponentKind};

use super::resolve::BoundPorts;
use super::values::{Urls, interpolate};
use super::{EnvironmentFile, described, display, resolve};
use crate::LiveError;
use crate::packs::Described;

/// A mock that speaks a described protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescribedMock {
    /// The mock.
    pub name: String,
    /// `mock Panel`: the component, which keys its bound port.
    pub key: String,
    /// The description.
    pub described: Described,
    /// The address to bind.
    pub host: String,
    /// The port (0: any free port).
    pub port: u16,
    /// Over UDP, where goes what the mock sends without being asked: `udp://host:port`; `None` for the address that the
    /// last datagram came from.
    pub url: Option<String>,
    /// The node that its clients are taken for: `source`, or the environment's first `uut`; empty without either.
    pub source: String,
    /// `bytes: capture`: frames show the bytes of its messages.
    pub capture_bytes: bool,
}

impl DescribedMock {
    /// `tcp://host:port` or `udp://host:port`.
    pub fn base_url(&self) -> String {
        let scheme = if self.described.over_tcp() {
            "tcp"
        } else {
            "udp"
        };
        // An IPv6 address needs its brackets.
        if self.host.contains(':') {
            format!("{scheme}://[{}]:{}", self.host, self.port)
        } else {
            format!("{scheme}://{}:{}", self.host, self.port)
        }
    }
}

/// `component` as such a mock, on the port it was `bound` to; `None` for one that something else carries.
pub(super) fn read(
    file: &EnvironmentFile,
    component: &Component,
    process_env: &BTreeMap<String, String>,
    bound: &BoundPorts,
) -> Result<Option<DescribedMock>, LiveError> {
    if component.kind != ComponentKind::Mock {
        return Ok(None);
    }
    let Some(pack) = described::of(file, component)? else {
        return Ok(None);
    };
    let replaced =
        |text: &str| interpolate(text, &Urls::default(), process_env, &component.location);
    let (listen, url) = described::mock_addresses(component, &pack, replaced)?;
    let (host, port) = described::host_port(&listen);
    let bytes = component.properties.get("bytes");
    let bytes = bytes.map(|text| replaced(text)).transpose()?;
    let mut components = file.environment.components.iter();
    let first = components.find(|c| c.kind == ComponentKind::Uut);
    let source = component.properties.get("source").map(String::as_str);
    let source = source.or(first.map(|c| c.name.name()));
    let key = resolve::key(component);
    Ok(Some(DescribedMock {
        name: component.name.name().to_owned(),
        port: bound.port(&key, port),
        key,
        described: pack,
        host,
        url,
        source: source.unwrap_or_default().to_owned(),
        capture_bytes: described::captures(component, bytes.as_deref())?,
    }))
}

/// Checks that the clients of `mock` are a node of the scenario (`is_node`: and not a mock of it).
pub(super) fn check_source(
    component: &Component,
    mock: &DescribedMock,
    is_node: impl Fn(&str) -> bool,
) -> Result<(), LiveError> {
    let name = display(&component.name);
    if mock.source.is_empty() {
        let text = format!(
            "mock {name} needs `source: Node;`, the node of the scenario that connects to it: the environment has no \
             `uut`, which would be it"
        );
        return Err(LiveError::Protocol(text, component.location.clone()));
    }
    // A `uut` that is no node is reported as such.
    if !component.properties.contains_key("source") || is_node(&mock.source) {
        return Ok(());
    }
    let text = format!(
        "mock {name}: `source` '{}' is not a node of the scenario that a system outside can be (without `source`, it is \
         the environment's first `uut`)",
        mock.source
    );
    Err(LiveError::Protocol(text, component.place("source").clone()))
}

/// The mocks of `file` that a description carries, before any scenario is known.
pub(crate) fn described_mocks(file: &EnvironmentFile) -> Result<Vec<DescribedMock>, LiveError> {
    let process_env = crate::process_environment();
    let mut mocks = Vec::new();
    for component in &file.environment.components {
        mocks.extend(read(file, component, &process_env, &BoundPorts::default())?);
    }
    Ok(mocks)
}
