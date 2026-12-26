// Copyright (c) 2026 the Sarita project authors

//! Protocol adapters in an environment (Rust tool only):
//! `adapter Name { start: "…"; }` (local: Arena starts it) or `{ connect: "tls://host:port"; token: "${…}"; }`
//! (remote), and `protocol: "Name";` with `config { … }` on a `mock` or `uut`. Everything wrong with these is a load
//! error at the component, before anything starts. The types here are plain data, in every build: a build without
//! the Cargo feature `adapter` refuses them in [`require_protocols`](super::require_protocols) first.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use sarita_arena::lang::SourceLocation;
use sarita_arena::lang::ast::{Component, ComponentKind, Endpoint};
use sarita_arena::value::Value;

use super::protocol::adapter_of;
use super::secret::Secret;
use super::{EnvironmentFile, display};
use crate::LiveError;

/// The properties an `adapter` block may have.
const ADAPTER_PROPERTIES: [&str; 8] = [
    "start",
    "connect",
    "token",
    "ca",
    "cwd",
    "startTimeout",
    "readyTimeout",
    "maxRate",
];

/// The most messages an adapter may send in one second unless its block says otherwise (`maxRate`).
pub const DEFAULT_MAX_RATE: u32 = 10_000;

/// Where a remote adapter listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteAddress {
    /// `tls://` (true) or plain `tcp://` to a loopback address.
    pub tls: bool,
    /// The host (an IPv6 address without brackets).
    pub host: String,
    /// The port.
    pub port: u16,
}

/// How Arena reaches an adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdapterPlace {
    /// Arena starts the program and connects to its Unix domain socket.
    Local {
        /// The shell command (run as `exec <command>` in its own process group).
        command: String,
        /// Where it runs (Arena's working folder when not given).
        cwd: Option<PathBuf>,
        /// The `env { … }` block, interpolated (`ARENA_ADAPTER_SOCKET` is added).
        env: BTreeMap<String, String>,
    },
    /// An adapter that is already running.
    Remote {
        /// Its address.
        address: RemoteAddress,
        /// The shared secret sent in `Hello` (may be empty).
        token: Secret,
        /// A private certificate authority (PEM file) to trust besides the system's roots.
        ca: Option<PathBuf>,
    },
}

/// A node's part in a run, as the adapter is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeRole {
    /// A mock instance the adapter hosts.
    Mock,
    /// A real node the adapter reaches.
    Real,
}

/// One node an adapter serves in a run.
#[derive(Debug, Clone, PartialEq)]
pub struct AdapterNode {
    /// The node (a mock template's instance: `Plc3`).
    pub name: String,
    /// Mock or real.
    pub role: NodeRole,
    /// The node's `config` block (an object; empty when there is none), `${…}` replaced.
    pub config: Value,
    /// `reset: true`: reset through the adapter before the run.
    pub reset: bool,
    /// A real node whose process Arena starts after the adapter's `Ready` (a `uut` with `start` in a single run):
    /// told so in `Configure`, asked with `AwaitNode`, and reset only after that.
    pub awaited: bool,
    /// The mock template it is an instance of (`Device` for `Device3`), if any: `${Device.url}` is then the base the
    /// instances' addresses share (`…/Device3`), as for a built-in template.
    pub template: Option<String>,
}

/// An adapter used by a run.
#[derive(Debug, Clone, PartialEq)]
pub struct AdapterSpec {
    /// The adapter's name in the environment.
    pub name: String,
    /// Where its block is.
    pub location: SourceLocation,
    /// How Arena reaches it.
    pub place: AdapterPlace,
    /// Its nodes in this run, in environment order.
    pub nodes: Vec<AdapterNode>,
    /// The limit for starting and connecting, up to `Welcome` (`startTimeout`, default 10 s).
    pub start_timeout: Duration,
    /// The limit for `Ready` after `Configure` (`readyTimeout`, default 30 s).
    pub ready_timeout: Duration,
    /// The most messages it may send in one second before it counts as flooding (`maxRate`, default
    /// [`DEFAULT_MAX_RATE`]).
    pub max_rate: u32,
}

fn problem(component: &Component, text: impl fmt::Display) -> LiveError {
    LiveError::Adapter(
        format!("{} {}: {text}", component.kind, display(&component.name)),
        component.location.clone(),
    )
}

/// What can be checked without the process environment or a scenario: the `adapter` blocks.
pub(crate) fn check(file: &EnvironmentFile) -> Result<(), LiveError> {
    let components = &file.environment.components;
    let mut names = BTreeMap::new();
    for adapter in components
        .iter()
        .filter(|c| c.kind == ComponentKind::Adapter)
    {
        check_adapter(adapter)?;
        if names.insert(adapter.name.name(), ()).is_some() {
            return Err(problem(adapter, "is declared twice"));
        }
    }
    Ok(())
}

/// The nodes bound to an adapter, once every `protocol:` is known to name something.
pub(crate) fn check_nodes(file: &EnvironmentFile) -> Result<(), LiveError> {
    let components = &file.environment.components;
    for component in components
        .iter()
        .filter(|c| c.kind != ComponentKind::Adapter)
    {
        let has = |key: &str| component.properties.contains_key(key);
        let Some(adapter) = adapter_of(file, component) else {
            if component.config.is_some() {
                return Err(problem(
                    component,
                    "`config` is only for a node bound to an adapter (`protocol: \"Name\";` with the adapter's name)",
                ));
            }
            continue;
        };
        if let Some(other) = ["listen", "url"].into_iter().find(|key| has(key)) {
            let text = format!(
                "{} {}: `protocol: \"{adapter}\"` and `{other}` both bind the node; a node has exactly one binding",
                component.kind,
                display(&component.name)
            );
            return Err(LiveError::Adapter(
                text,
                component.place("protocol").clone(),
            ));
        }
        if has("ready") {
            return Err(problem(
                component,
                "`ready` cannot be used behind an adapter (the adapter's Ready is the node's readiness)",
            ));
        }
        if let Some(reset) = component.properties.get("reset")
            && (component.kind != ComponentKind::Uut || reset != "true")
        {
            return Err(problem(
                component,
                "`reset` of a node behind an adapter takes no request: write `reset: true` (on a `uut`)",
            ));
        }
    }
    Ok(())
}

fn check_adapter(adapter: &Component) -> Result<(), LiveError> {
    if matches!(adapter.name, Endpoint::Template(_)) {
        return Err(problem(
            adapter,
            "an adapter is one program: its name takes no [*]",
        ));
    }
    if let Some(unknown) = adapter
        .properties
        .keys()
        .find(|key| !ADAPTER_PROPERTIES.contains(&key.as_str()))
    {
        return Err(problem(
            adapter,
            format!(
                "unknown property '{unknown}' (known: {})",
                ADAPTER_PROPERTIES.join(", ")
            ),
        ));
    }
    if adapter.config.is_some() {
        return Err(problem(
            adapter,
            "`config` belongs on the nodes that use the adapter",
        ));
    }
    let has = |key: &str| adapter.properties.contains_key(key);
    match (has("start"), has("connect")) {
        (true, true) => Err(problem(
            adapter,
            "give either `start` (a local adapter) or `connect` (a remote one), not both",
        )),
        (false, false) => Err(problem(
            adapter,
            "needs `start` (a local adapter) or `connect` (a remote one)",
        )),
        (true, false) if has("token") || has("ca") => Err(problem(
            adapter,
            "`token` and `ca` are only for a remote adapter (`connect`); a local one is reached over a private socket",
        )),
        (false, true) if has("cwd") || !adapter.env.is_empty() => Err(problem(
            adapter,
            "`cwd` and `env` are only for a local adapter (`start`)",
        )),
        (false, true) => match adapter.properties.get("connect") {
            // Checked again once `${…}` is replaced.
            Some(connect) if !connect.contains("${") => {
                remote_address(connect, adapter, has("ca")).map(|_| ())
            }
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}

/// `tls://host:port` or `tcp://host:port` (loopback only), after interpolation.
pub(crate) fn remote_address(
    text: &str,
    adapter: &Component,
    has_ca: bool,
) -> Result<RemoteAddress, LiveError> {
    parse_remote(text, has_ca).map_err(|text| problem(adapter, text))
}

/// `tls://host:port` or `tcp://host:port` (loopback only); the error is a sentence part (also used by `adapter
/// check`).
pub(crate) fn parse_remote(text: &str, has_ca: bool) -> Result<RemoteAddress, String> {
    let (tls, rest) = if let Some(rest) = text.strip_prefix("tls://") {
        (true, rest)
    } else if let Some(rest) = text.strip_prefix("tcp://") {
        (false, rest)
    } else {
        return Err(format!(
            "`connect` must be tls://host:port, or tcp://host:port to a loopback address, not '{text}'"
        ));
    };
    let invalid = || format!("invalid `connect` address '{text}' (host:port)");
    let (host, port) = match rest.strip_prefix('[') {
        Some(v6) => {
            let (host, port) = v6.split_once("]:").ok_or_else(invalid)?;
            (host, port)
        }
        None => rest.rsplit_once(':').ok_or_else(invalid)?,
    };
    let port: u16 = port.parse().map_err(|_| invalid())?;
    if host.is_empty() || port == 0 {
        return Err(invalid());
    }
    if !tls && !is_loopback(host) {
        return Err(format!(
            "plain `tcp://` is only allowed to a loopback address (127.0.0.1, ::1, localhost); use `tls://` for {host}"
        ));
    }
    if !tls && has_ca {
        return Err("`ca` needs a `tls://` address".to_owned());
    }
    Ok(RemoteAddress {
        tls,
        host: host.to_owned(),
        port,
    })
}

fn is_loopback(host: &str) -> bool {
    host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}
