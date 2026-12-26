// Copyright (c) 2026 the Sarita project authors

//! The real nodes of an environment as Arena drives them: `start`, `cwd`, `env`, `ready`, `reset`, `events` and
//! `logs`, with `${…}` replaced.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use sarita_arena::lang::SourceLocation;
use sarita_arena::lang::ast::{Component, ComponentKind};

use super::values::{Urls, duration, endpoint, interpolate, interpolate_from};
use super::{ClientTls, EnvironmentFile, UutControl, display};
use crate::LiveError;
use crate::packs::Described;

/// A real node to drive (and possibly launch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UutSpec {
    /// The node.
    pub name: String,
    /// Its base URL (for a node behind an adapter, the first address the adapter gave, or empty).
    pub url: String,
    /// Its `protocol`: the pack that carries it.
    pub protocol: String,
    /// The adapter that carries its traffic (its `protocol`); Arena then sends it nothing over HTTP.
    pub via: Option<String>,
    /// The description that carries its traffic (its `protocol`); its `url` is then `tcp://host:port`, or
    /// `udp://host:port`, or empty for a unit that is only heard.
    pub described: Option<Described>,
    /// Where Arena receives the datagrams of a unit of a description over UDP: `udp://host:port`.
    pub listen: Option<String>,
    /// The node that gets what a unit of a description sends without being asked (`receiver`); `None` for `Arena`.
    pub receiver: Option<String>,
    /// `bytes: capture`: the frames of a unit of a description show the bytes of its messages.
    pub capture_bytes: bool,
    /// The shell command that starts it, if Arena starts it.
    pub start: Option<String>,
    /// Where `start` runs.
    pub cwd: Option<PathBuf>,
    /// Environment variables for `start`, interpolated.
    pub env: BTreeMap<String, String>,
    /// `GET /health`: polled until it answers 2xx.
    pub ready: Option<(String, String)>,
    /// How long to poll `ready` (default 30 s).
    pub ready_timeout: Duration,
    /// `POST /test/reset`: called before each scenario; must answer 2xx.
    pub reset: Option<(String, String)>,
    /// The path that receives mock `Send`s (default `/events`).
    pub events_path: String,
    /// `logs: capture`: output lines become `UUT_LOG` frames.
    pub capture_logs: bool,
    /// `tls { ca; cert; key; }`: how Arena's requests to it, of every kind, make HTTPS connections.
    pub tls: Option<ClientTls>,
    /// How the scenario may stop and start it, and what its own end means (`exit`, `stop`, `startAgain`).
    pub control: UutControl,
}

pub(super) fn missing(property: &str, component: &Component) -> LiveError {
    LiveError::Missing {
        property: property.into(),
        component: display(&component.name),
        location: component.location.clone(),
    }
}

pub(super) fn uut_specs(
    file: &EnvironmentFile,
    urls: &Urls,
    process_env: &BTreeMap<String, String>,
) -> Result<Vec<UutSpec>, LiveError> {
    let mut specs = Vec::new();
    // With several `uut`s, a listener's URL in a uut's `env` names that uut (guide 18, instances).
    let several = file
        .environment
        .components
        .iter()
        .filter(|c| c.kind == ComponentKind::Uut)
        .count()
        > 1;
    for component in file.environment.components.iter() {
        if component.kind != ComponentKind::Uut {
            continue;
        }
        let at: &SourceLocation = &component.location;
        let value = |key: &str| -> Result<Option<String>, LiveError> {
            component
                .properties
                .get(key)
                .map(|v| interpolate(v, urls, process_env, at))
                .transpose()
        };
        let mut env = BTreeMap::new();
        let source = several.then(|| component.name.name());
        for (name, text) in &component.env {
            let value = interpolate_from(text, urls, process_env, at, source)?;
            env.insert(name.clone(), value);
        }
        // A node behind an adapter is reset through it (`reset: true`), never by a request of Arena's own.
        let via = super::protocol::adapter_of(file, component).cloned();
        let reset = match via {
            Some(_) => None,
            None => value("reset")?
                .map(|t| endpoint(&t, "reset", at))
                .transpose()?,
        };
        let ready_timeout = match value("readyTimeout")? {
            Some(text) => duration(&text, "readyTimeout", at)?,
            None => Duration::from_secs(30),
        };
        let url = match &via {
            Some(_) => urls
                .by_name
                .get(component.name.name())
                .cloned()
                .unwrap_or_default(),
            None => value("url")?.unwrap_or_default(),
        };
        let described = super::described::of(file, component)?;
        let (url, listen) = match &described {
            Some(described) => {
                let replaced = |text: &str| interpolate(text, urls, process_env, at);
                let (url, listen) = super::described::addresses(component, described, replaced)?;
                (url.unwrap_or_default(), listen)
            }
            None => (url, None),
        };
        let (receiver, capture_bytes) = match &described {
            Some(_) => {
                let bytes = value("bytes")?;
                let capture = super::described::captures(component, bytes.as_deref())?;
                (value("receiver")?, capture)
            }
            None => (None, false),
        };
        let tls = super::tls::client_tls(component, &url, file, urls, process_env)?;
        specs.push(UutSpec {
            name: component.name.name().to_owned(),
            url,
            protocol: component
                .properties
                .get("protocol")
                .cloned()
                .unwrap_or_default(),
            via,
            described,
            listen,
            receiver,
            capture_bytes,
            start: value("start")?,
            cwd: value("cwd")?.map(|path| file.relative(&path)),
            env,
            ready: value("ready")?
                .map(|t| endpoint(&t, "ready", at))
                .transpose()?,
            ready_timeout,
            reset,
            events_path: value("events")?.unwrap_or_else(|| crate::packs::http::EVENTS.into()),
            capture_logs: value("logs")?.as_deref() == Some("capture"),
            tls,
            control: super::control::uut_control(file, component, &value("start")?, &value)?,
        });
    }
    Ok(specs)
}
