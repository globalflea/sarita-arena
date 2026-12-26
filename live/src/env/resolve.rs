// Copyright (c) 2026 the Sarita project authors

//! Binding an environment to a scenario's nodes and mocks, and resolving `${…}` (Swift
//! `LiveEnvironment.resolve`).

use std::collections::{BTreeMap, BTreeSet};

use sarita_arena::lang::ast::{Component, ComponentKind, Endpoint};
use sarita_arena::plan::Plan;

use super::adapter_plan::{adapter_specs, add_addresses};
use super::listen::{listen, listener_base};
use super::mqtt::mqtt_binding;
use super::protocol::{adapter_of, is_http, is_mqtt};
use super::uut_specs::{missing, uut_specs};
use super::values::{Urls, interpolate};
use super::{EnvironmentFile, ListenerSpec, LivePlan, described_mock, display, require_protocols};
use crate::LiveError;

/// The ports listeners were actually bound to, by listener key (`mock Device[*]`); a listener not listed uses the
/// port its environment gives. A listener on port 0 gets its port from the system, so `${Device.url}` is only known
/// once it is bound.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BoundPorts(pub BTreeMap<String, u16>);

impl BoundPorts {
    pub(super) fn port(&self, key: &str, configured: u16) -> u16 {
        self.0.get(key).copied().unwrap_or(configured)
    }
}

const DEFAULT_SOURCE: &str = "External";

pub(super) fn key(component: &Component) -> String {
    format!("{} {}", component.kind, display(&component.name))
}

fn is_node(plan: &Plan, name: &str) -> bool {
    plan.node_names.contains(name) && !plan.mocks.instances.contains_key(name)
}

/// The instances of a mock component, in index order.
fn instances(plan: &Plan, name: &Endpoint) -> Vec<String> {
    let mut found: Vec<(u64, String)> = plan
        .mocks
        .instances
        .values()
        .filter(|i| match name {
            Endpoint::Template(t) => &i.template == t,
            Endpoint::Node(n) => &i.name == n,
        })
        .map(|i| (i.index, i.name.clone()))
        .collect();
    found.sort();
    found.into_iter().map(|(_, name)| name).collect()
}

/// Binds the environment of `file` to `plan`: listeners, MQTT bindings, proxies, adapters and real nodes, with `${…}`
/// taken from `process_env` and the listeners' `bound` ports. An environment that needs a protocol the build lacks
/// is refused first. `${Node.url}` of a node behind an adapter is only known once the adapter is ready: see
/// [`resolve_with`].
pub fn resolve(
    file: &EnvironmentFile,
    plan: &Plan,
    process_env: &BTreeMap<String, String>,
    bound: &BoundPorts,
) -> Result<LivePlan, LiveError> {
    resolve_with(file, plan, process_env, bound, None)
}

/// [`resolve`], with the first address each adapter gave for its nodes in `Ready` (`adapters`): `${Node.url}` of a
/// node behind an adapter is that address, and naming a node whose adapter gave none is an error there. Without
/// `adapters` (before the adapters are started), such a `${Node.url}` stands for a placeholder.
pub fn resolve_with(
    file: &EnvironmentFile,
    plan: &Plan,
    process_env: &BTreeMap<String, String>,
    bound: &BoundPorts,
    adapters_ready: Option<&BTreeMap<String, String>>,
) -> Result<LivePlan, LiveError> {
    require_protocols(file)?;
    let components = &file.environment.components;
    let uut_names: Vec<&str> = components
        .iter()
        .filter(|c| c.kind == ComponentKind::Uut)
        .map(|c| c.name.name())
        .collect();
    let default_source = uut_names.first().copied().unwrap_or(DEFAULT_SOURCE);
    // With several `uut`s a listener recognises the source prefix naming one of them (guide 18, instances).
    let sources: BTreeSet<String> = if uut_names.len() > 1 {
        uut_names.iter().map(|n| (*n).to_owned()).collect()
    } else {
        BTreeSet::new()
    };
    // `real` (and `broker`) components have no effect on a run; a `real` that names a scenario node is a mistake.
    if let Some(real) = components
        .iter()
        .find(|c| c.kind == ComponentKind::Real && plan.node_names.contains(c.name.name()))
    {
        let name = display(&real.name);
        return Err(LiveError::RealIsANode(name, real.location.clone()));
    }
    let mut urls = Urls::default();
    let mut listeners = Vec::new();
    let mut mqtt = Vec::new();
    let mut described_mocks = Vec::new();
    for component in components.iter().filter(|c| c.kind == ComponentKind::Mock) {
        let names = instances(plan, &component.name);
        if names.is_empty() {
            return Err(LiveError::NotAMock(
                display(&component.name),
                component.location.clone(),
            ));
        }
        if adapter_of(file, component).is_some() {
            continue;
        }
        let url_key = component.name.name().to_owned();
        if let Some(mock) = described_mock::read(file, component, process_env, bound)? {
            described_mock::check_source(component, &mock, |name| is_node(plan, name))?;
            urls.by_name.insert(url_key, mock.base_url());
            described_mocks.push(mock);
            continue;
        }
        urls.mocks.insert(url_key.clone());
        if is_mqtt(component) {
            let template = match &component.name {
                Endpoint::Template(t) => Some(t.as_str()),
                Endpoint::Node(_) => None,
            };
            let mut first = None;
            for instance in &names {
                let binding = mqtt_binding(component, "url", instance, template, default_source)?;
                first.get_or_insert_with(|| format!("mqtt://{}:{}", binding.host, binding.port));
                mqtt.push(binding);
            }
            if let Some(url) = first {
                urls.by_name.insert(url_key, url);
            }
            continue;
        }
        let (host, configured) = listen(component, process_env)?;
        let port = bound.port(&key(component), configured);
        let base = listener_base(component, &host, port);
        let tls = super::tls::listener_tls(component, file, &urls, process_env)?;
        urls.listeners.insert(url_key.clone());
        let (single, set) = match &component.name {
            Endpoint::Template(_) => {
                for instance in &names {
                    urls.by_name
                        .insert(instance.clone(), format!("{base}/{instance}"));
                    urls.listeners.insert(instance.clone());
                }
                (None, names.iter().cloned().collect())
            }
            Endpoint::Node(name) => (Some(name.clone()), BTreeSet::new()),
        };
        urls.by_name.insert(url_key, base);
        listeners.push(ListenerSpec {
            key: key(component),
            host,
            port,
            single,
            instances: set,
            default_source: default_source.to_owned(),
            sources: sources.clone(),
            tls,
        });
    }
    for component in components.iter().filter(|c| c.kind == ComponentKind::Uut) {
        let name = component.name.name();
        if matches!(component.name, Endpoint::Template(_)) || !is_node(plan, name) {
            let shown = display(&component.name);
            return Err(LiveError::UnknownNode(shown, component.location.clone()));
        }
        if adapter_of(file, component).is_some() {
            continue;
        }
        let Some(url) = component.properties.get("url") else {
            // A unit of a description over UDP may have only `listen` (checked with its protocol).
            if component.properties.contains_key("listen") && !is_http(component) {
                continue;
            }
            return Err(missing("url", component));
        };
        urls.by_name.insert(name.to_owned(), url.clone());
    }
    // `proxy X { listen; upstream; source; }`: traffic to X goes through Arena and on to X's upstream. For a UUT the
    // upstream is its `url` (the other system's callbacks to it); otherwise X becomes a real node at `upstream`.
    let mut proxied = BTreeMap::new();
    for component in components.iter().filter(|c| c.kind == ComponentKind::Proxy) {
        let name = component.name.name();
        if matches!(component.name, Endpoint::Template(_)) || !is_node(plan, name) {
            let shown = display(&component.name);
            return Err(LiveError::UnknownNode(shown, component.location.clone()));
        }
        let (host, configured) = listen(component, process_env)?;
        let port = bound.port(&key(component), configured);
        let tls = super::tls::listener_tls(component, file, &urls, process_env)?;
        let is_uut = uut_names.contains(&name);
        if !is_uut {
            let Some(upstream) = component.properties.get("upstream") else {
                return Err(missing("upstream", component));
            };
            let target = interpolate(upstream, &urls, process_env, &component.location)?;
            proxied.insert(name.to_owned(), target);
            urls.by_name
                .insert(name.to_owned(), listener_base(component, &host, port));
        }
        let fallback = if is_uut {
            DEFAULT_SOURCE
        } else {
            default_source
        };
        let source = component
            .properties
            .get("source")
            .map_or(fallback, String::as_str);
        listeners.push(ListenerSpec {
            key: key(component),
            host,
            port,
            single: Some(name.to_owned()),
            instances: BTreeSet::new(),
            default_source: source.to_owned(),
            sources: sources.clone(),
            tls,
        });
    }
    let adapters = adapter_specs(file, &|name| instances(plan, name), &urls, process_env)?;
    add_addresses(&mut urls, &adapters, adapters_ready);
    let uuts = uut_specs(file, &urls, process_env)?;
    super::described::receivers(file, plan, &uuts)?;
    Ok(LivePlan {
        listeners,
        mqtt,
        described_mocks,
        proxied,
        uuts,
        adapters,
        urls: super::UrlNames(urls),
    })
}
