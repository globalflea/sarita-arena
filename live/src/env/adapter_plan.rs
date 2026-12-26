// Copyright (c) 2026 the Sarita project authors

//! The adapters a run uses, bound to the scenario: each adapter with its nodes (a mock template's instances, or a
//! uut), their `config` and `${…}` replaced in `start`, `connect`, `token`, `ca`, `cwd`, `env` and config text.

use std::collections::BTreeMap;
use std::time::Duration;

use sarita_arena::lang::ast::{Component, ComponentKind, Endpoint};
use sarita_arena::value::{Object, Value};

use super::EnvironmentFile;
use super::adapter::{
    AdapterNode, AdapterPlace, AdapterSpec, DEFAULT_MAX_RATE, NodeRole, remote_address,
};
use super::protocol::adapter_of;
use super::secret::Secret;
use super::values::{Urls, duration, interpolate};
use crate::LiveError;

/// What `${Node.url}` gives for a node behind an adapter before the adapter said `Ready` (only while the
/// environment is checked; the values resolved then are not used).
pub(crate) const PENDING_ADDRESS: &str = "adapter://pending";

/// The adapters used by at least one node of `file`, with their nodes in environment order. `instances` gives a
/// mock component's instances in the scenario.
pub(crate) fn adapter_specs(
    file: &EnvironmentFile,
    instances: &dyn Fn(&Endpoint) -> Vec<String>,
    urls: &Urls,
    process_env: &BTreeMap<String, String>,
) -> Result<Vec<AdapterSpec>, LiveError> {
    let components = &file.environment.components;
    let mut specs = Vec::new();
    for adapter in components
        .iter()
        .filter(|c| c.kind == ComponentKind::Adapter)
    {
        let name = adapter.name.name();
        let mut nodes = Vec::new();
        for component in components
            .iter()
            .filter(|c| adapter_of(file, c).is_some_and(|v| v == name))
        {
            let config = config(component, urls, process_env)?;
            let (role, names) = match component.kind {
                ComponentKind::Mock => (NodeRole::Mock, instances(&component.name)),
                _ => (NodeRole::Real, vec![component.name.name().to_owned()]),
            };
            let template = match &component.name {
                Endpoint::Template(t) if component.kind == ComponentKind::Mock => Some(t.clone()),
                _ => None,
            };
            let reset = component
                .properties
                .get("reset")
                .is_some_and(|r| r == "true");
            for node in names {
                nodes.push(AdapterNode {
                    name: node,
                    role,
                    config: config.clone(),
                    reset,
                    awaited: false,
                    template: template.clone(),
                });
            }
        }
        if nodes.is_empty() {
            continue;
        }
        specs.push(spec(file, adapter, nodes, urls, process_env)?);
    }
    Ok(specs)
}

fn spec(
    file: &EnvironmentFile,
    adapter: &Component,
    nodes: Vec<AdapterNode>,
    urls: &Urls,
    process_env: &BTreeMap<String, String>,
) -> Result<AdapterSpec, LiveError> {
    let at = &adapter.location;
    let value = |key: &str| -> Result<Option<String>, LiveError> {
        adapter
            .properties
            .get(key)
            .map(|v| interpolate(v, urls, process_env, at))
            .transpose()
    };
    let limit = |key: &str, default: u64| -> Result<Duration, LiveError> {
        match value(key)? {
            Some(text) => duration(&text, key, at),
            None => Ok(Duration::from_secs(default)),
        }
    };
    let place = match (value("start")?, value("connect")?) {
        (Some(command), _) => {
            let mut env = BTreeMap::new();
            for (name, text) in &adapter.env {
                env.insert(name.clone(), interpolate(text, urls, process_env, at)?);
            }
            AdapterPlace::Local {
                command,
                cwd: value("cwd")?.map(|path| file.relative(&path)),
                env,
            }
        }
        (None, Some(connect)) => {
            let ca = value("ca")?.map(|path| file.relative(&path));
            AdapterPlace::Remote {
                address: remote_address(&connect, adapter, ca.is_some())?,
                token: Secret::new(value("token")?.unwrap_or_default()),
                ca,
            }
        }
        (None, None) => {
            return Err(LiveError::Missing {
                property: "start or connect".into(),
                component: format!("adapter {}", adapter.name.name()),
                location: at.clone(),
            });
        }
    };
    let max_rate = match value("maxRate")? {
        Some(text) => match text.parse::<u32>() {
            Ok(rate) if (1..=1_000_000).contains(&rate) => rate,
            _ => {
                let name = adapter.name.name();
                let text = format!(
                    "adapter {name}: `maxRate` is a whole number of messages a second from 1 to 1000000, not '{text}'"
                );
                return Err(LiveError::Adapter(text, at.clone()));
            }
        },
        None => DEFAULT_MAX_RATE,
    };
    Ok(AdapterSpec {
        name: adapter.name.name().to_owned(),
        location: at.clone(),
        place,
        nodes,
        start_timeout: limit("startTimeout", 10)?,
        ready_timeout: limit("readyTimeout", 30)?,
        max_rate,
    })
}

/// The node's `config` as an object, `${…}` replaced in its text values.
fn config(
    component: &Component,
    urls: &Urls,
    process_env: &BTreeMap<String, String>,
) -> Result<Value, LiveError> {
    let mut out = Object::new();
    for (key, value) in component.config.iter().flatten() {
        let value = match value {
            Value::String(text) => {
                Value::String(interpolate(text, urls, process_env, &component.location)?)
            }
            other => other.clone(),
        };
        out.insert(key.clone(), value);
    }
    Ok(Value::Object(out))
}

/// Makes `${Node.url}` of the nodes behind adapters resolvable: with `addresses` (after `Ready`), each node's first
/// address; without, a placeholder for every such node. A mock template's `${Device.url}` is the base its instances'
/// addresses share when each is that base and `/<instance>` (as a built-in template's listener), else unresolved.
pub(crate) fn add_addresses(
    urls: &mut Urls,
    specs: &[AdapterSpec],
    addresses: Option<&BTreeMap<String, String>>,
) {
    let mut bases: BTreeMap<String, Option<String>> = BTreeMap::new();
    for node in specs.iter().flat_map(|s| &s.nodes) {
        let url = match addresses {
            Some(known) => known.get(&node.name).cloned(),
            None => Some(PENDING_ADDRESS.to_owned()),
        };
        if let Some(template) = &node.template {
            let base = url.as_deref().and_then(|u| match addresses {
                Some(_) => u
                    .strip_suffix(&format!("/{}", node.name))
                    .map(str::to_owned),
                None => Some(PENDING_ADDRESS.to_owned()),
            });
            let shared = bases
                .entry(template.clone())
                .or_insert_with(|| base.clone());
            if *shared != base {
                *shared = None;
            }
        }
        if let Some(url) = url {
            // A mock's HTTP address from its adapter is a listener: in a uut's `env` it carries the source prefix
            // when there are several uuts (the net adapter takes it off and names the sender).
            if node.role == super::NodeRole::Mock && url.starts_with("http") {
                urls.listeners.insert(node.name.clone());
                if let Some(template) = &node.template {
                    urls.listeners.insert(template.clone());
                }
            }
            urls.by_name.insert(node.name.clone(), url);
        }
    }
    for (template, base) in bases {
        if let Some(base) = base {
            urls.by_name.insert(template, base);
        }
    }
}
