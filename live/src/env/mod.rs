// Copyright (c) 2026 the Sarita project authors

//! Environment files bound to a scenario (Swift `LiveEnvironment`): which nodes are real systems (and how to
//! start, check and reset them), which mocks listen on HTTP or talk MQTT, which nodes are proxied, the tolerance
//! and the contracts of conformance mode; and (Rust tool only) which nodes are reached through protocol adapters.

mod adapter;
mod adapter_plan;
mod built;
mod control;
mod described;
mod described_mock;
pub use control::UutControl;
pub(crate) use control::check_process_actions;
mod listen;
mod mqtt;
mod protocol;
mod required;
mod resolve;
mod resolve_uuts;
mod secret;
mod settings;
mod tls;
mod uut_specs;
mod values;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use sarita_arena::VirtualTime;
use sarita_arena::contract::ApiContract;
use sarita_arena::lang::ast::{ComponentKind, Endpoint, Environment};
use sarita_arena::lang::{SourceLocation, parse_environment};

#[cfg(feature = "adapter")]
pub(crate) use adapter::parse_remote;
pub use adapter::{
    AdapterNode, AdapterPlace, AdapterSpec, DEFAULT_MAX_RATE, NodeRole, RemoteAddress,
};
pub(crate) use built::require_protocols;
pub use described_mock::DescribedMock;
pub(crate) use described_mock::described_mocks;
#[cfg(any(feature = "http", feature = "mqtt"))]
pub(crate) use mqtt::mqtt_binding as mqtt_binding_of;
pub use mqtt::{MqttBinding, expand_topic, topic_path};
pub use resolve::{BoundPorts, resolve, resolve_with};
pub use resolve_uuts::resolve_uuts;
pub use secret::Secret;
pub use settings::NEUTRAL_PROPERTIES;
pub use tls::{ClientTls, ListenerTls};
pub use uut_specs::UutSpec;
pub use values::UrlNames;
pub(crate) use values::interpolate_names;
pub(crate) use values::swift_seconds;
#[cfg(any(feature = "http", feature = "mqtt"))]
pub(crate) use values::{
    duration as values_duration, endpoint as values_endpoint, host_port as values_host_port,
};

use crate::LiveError;

/// An environment file as read: its syntax tree and the folder relative paths in it resolve against.
#[derive(Debug, Clone, PartialEq)]
pub struct EnvironmentFile {
    /// The environment.
    pub environment: Environment,
    /// The file's folder.
    pub base: PathBuf,
    /// The file, for messages.
    pub path: PathBuf,
    /// Folders of protocol packs to look in first (`--protocols`), for a component's `protocol:`.
    pub protocols: Vec<PathBuf>,
}

impl EnvironmentFile {
    /// Reads and parses an environment file.
    pub fn load(path: &Path) -> Result<EnvironmentFile, LiveError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| LiveError::Load(format!("cannot read {}: {e}", path.display())))?;
        let file = path.display().to_string();
        let environment =
            parse_environment(&text, &file).map_err(|e| LiveError::Load(e.to_string()))?;
        Ok(EnvironmentFile::new(environment, path))
    }

    /// An environment parsed elsewhere, as if read from `path`.
    pub fn new(environment: Environment, path: &Path) -> EnvironmentFile {
        let base = path
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        EnvironmentFile {
            environment,
            base,
            path: path.to_path_buf(),
            protocols: Vec::new(),
        }
    }

    /// The environment's `tolerance` (zero when absent).
    pub fn tolerance(&self) -> Result<VirtualTime, LiveError> {
        let Some(text) = self.environment.properties.get("tolerance") else {
            return Ok(VirtualTime::ZERO);
        };
        let location = SourceLocation {
            file: self.path.display().to_string(),
            line: 1,
            column: 1,
        };
        let value = values::duration(text, "tolerance", &location)?;
        let micros = u64::try_from(value.as_micros()).unwrap_or(u64::MAX);
        Ok(VirtualTime::from_ticks(micros.saturating_mul(1_000)))
    }

    /// Conformance mode: `contract: "gateway.yaml"` on a `uut` or `proxy` checks every request to that real node
    /// and every answer it gives.
    pub fn contracts(&self) -> Result<BTreeMap<String, ApiContract>, LiveError> {
        let mut out = BTreeMap::new();
        for component in &self.environment.components {
            if !matches!(component.kind, ComponentKind::Uut | ComponentKind::Proxy) {
                continue;
            }
            let Some(file) = component.properties.get("contract") else {
                continue;
            };
            let path = self.relative(file);
            let contract = ApiContract::load(&path).map_err(|e| LiveError::InvalidValue {
                property: "contract".into(),
                value: format!("{file} ({e})"),
                location: component.location.clone(),
            })?;
            out.insert(component.name.name().to_owned(), contract);
        }
        Ok(out)
    }

    /// The names of the components, for refusals (`uut Service`, `mock Device[*]`).
    pub fn component_names(&self) -> Vec<String> {
        self.environment
            .components
            .iter()
            .map(|c| format!("{} {}", c.kind, display(&c.name)))
            .collect()
    }

    /// `path` against the environment's folder (an absolute path stays), with `.` and `..` removed.
    pub(crate) fn relative(&self, path: &str) -> PathBuf {
        let joined = if path.starts_with('/') {
            PathBuf::from(path)
        } else {
            self.base.join(path)
        };
        normalized(&joined)
    }
}

/// `Device[*]` or `Service`.
pub(crate) fn display(endpoint: &Endpoint) -> String {
    match endpoint {
        Endpoint::Node(name) => name.clone(),
        Endpoint::Template(name) => format!("{name}[*]"),
    }
}

/// A path with `.` and `..` removed, without touching the file system.
pub(crate) fn normalized(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// One HTTP listener: a single mock, every instance of a template (by path prefix), or a proxied node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenerSpec {
    /// `mock Payments`, `mock Device[*]`, `proxy Gateway`: the component, which keys its bound port.
    pub key: String,
    /// The address to bind.
    pub host: String,
    /// The port (0: any free port).
    pub port: u16,
    /// A single mock or proxied node: requests reach it unchanged.
    pub single: Option<String>,
    /// A template's instances, reachable by their name as the first path segment.
    pub instances: BTreeSet<String>,
    /// The sender requests are attributed to; `X-Arena-Source` overrides it.
    pub default_source: String,
    /// The senders a path prefix `/~from/<Name>` may name (the environment's `uut`s, when it has more than one;
    /// guide 18): the listener strips the prefix and attributes the request to that name. Empty: no prefix is
    /// recognised.
    pub sources: BTreeSet<String>,
    /// `tls { … }`: the listener serves HTTPS.
    pub tls: Option<ListenerTls>,
}

impl ListenerSpec {
    /// `http://host:port`, or `https://…` when the listener serves TLS.
    pub fn base_url(&self) -> String {
        let scheme = if self.tls.is_some() { "https" } else { "http" };
        format!("{scheme}://{}:{}", self.host, self.port)
    }
}

/// An environment bound to a compiled scenario.
#[derive(Debug, Clone, PartialEq)]
pub struct LivePlan {
    /// HTTP listeners of mocks (in environment order), then of proxies.
    pub listeners: Vec<ListenerSpec>,
    /// MQTT mock instances.
    pub mqtt: Vec<MqttBinding>,
    /// The mocks of described protocols.
    pub described_mocks: Vec<DescribedMock>,
    /// Proxied nodes that are not UUTs: node → upstream URL. They are real nodes, like UUTs.
    pub proxied: BTreeMap<String, String>,
    /// The real nodes, in environment order.
    pub uuts: Vec<UutSpec>,
    /// The adapters the run uses, with their nodes.
    pub adapters: Vec<AdapterSpec>,
    /// What `${Node.url}` names in this run.
    pub urls: UrlNames,
}

impl LivePlan {
    /// Real node reached over HTTP → base URL: every UUT's `url`, then proxied nodes (a UUT keeps its own). Nodes
    /// behind an adapter, and those of a described protocol, are not in it.
    pub fn base_urls(&self) -> BTreeMap<String, String> {
        let mut urls = self.proxied.clone();
        for uut in self
            .uuts
            .iter()
            .filter(|u| u.via.is_none() && u.described.is_none())
        {
            urls.insert(uut.name.clone(), uut.url.clone());
        }
        urls
    }

    /// Whether the real node `node` speaks a described protocol of requests and answers.
    pub(crate) fn answers_messages(&self, node: &str) -> bool {
        let mut uuts = self.uuts.iter().filter(|u| u.name == node);
        uuts.any(|u| u.described.as_ref().is_some_and(|d| d.answers()))
    }

    /// Every real node of the run: those reached over HTTP, those of a described protocol, the clients of mocks of one,
    /// and those behind an adapter.
    pub fn real_nodes(&self) -> BTreeSet<String> {
        let behind = self.adapters.iter().flat_map(|a| &a.nodes);
        let adapter_nodes = behind
            .filter(|n| n.role == NodeRole::Real)
            .map(|n| n.name.clone());
        let described = self.uuts.iter().filter(|u| u.described.is_some());
        let described = described.map(|u| u.name.clone());
        let clients = self.described_mocks.iter().map(|m| m.source.clone());
        let nodes = self.base_urls().into_keys().chain(described);
        nodes.chain(clients).chain(adapter_nodes).collect()
    }
}

/// The listeners of `file` (HTTP mocks, and proxies) before any scenario is known; one the build cannot run is refused.
pub fn listen_specs(file: &EnvironmentFile) -> Result<Vec<ListenerSpec>, LiveError> {
    require_protocols(file)?;
    let process_env = crate::process_environment();
    let mut specs = Vec::new();
    for component in &file.environment.components {
        let is_http_mock = component.kind == ComponentKind::Mock && protocol::is_http(component);
        if !is_http_mock && component.kind != ComponentKind::Proxy {
            continue;
        }
        let (host, port) = listen::listen(component, &process_env)?;
        specs.push(ListenerSpec {
            key: resolve::key(component),
            host,
            port,
            single: None,
            instances: BTreeSet::new(),
            default_source: String::new(),
            sources: BTreeSet::new(),
            tls: None,
        });
    }
    Ok(specs)
}
