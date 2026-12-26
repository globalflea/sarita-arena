// Copyright (c) 2026 the Sarita project authors

//! The real nodes of an environment before any scenario is known, for a suite (Swift `resolveUUTs`).

use std::collections::{BTreeMap, BTreeSet};

use sarita_arena::lang::ast::ComponentKind;

use super::listen::{listen, listener_base};
use super::protocol::{adapter_of, is_http, is_mqtt};
use super::resolve::{BoundPorts, key};
use super::uut_specs::{missing, uut_specs};
use super::values::{Urls, host_port};
use super::{EnvironmentFile, UutSpec, described_mock, require_protocols};
use crate::LiveError;

/// The real nodes of an environment without a scenario (a suite starts them once, before any scenario is
/// compiled): `${T.url}` is a mock template's listener and `${T3.url}` its instance 3. An environment that needs a
/// protocol the build lacks is refused first.
pub fn resolve_uuts(
    file: &EnvironmentFile,
    process_env: &BTreeMap<String, String>,
    bound: &BoundPorts,
) -> Result<Vec<UutSpec>, LiveError> {
    require_protocols(file)?;
    let components = &file.environment.components;
    let mut urls = Urls::default();
    for component in components
        .iter()
        .filter(|c| c.kind == ComponentKind::Mock && adapter_of(file, c).is_none())
    {
        let name = component.name.name().to_owned();
        if let Some(mock) = described_mock::read(file, component, process_env, bound)? {
            urls.by_name.insert(name, mock.base_url());
            continue;
        }
        urls.mocks.insert(name.clone());
        let url = if is_mqtt(component) {
            let broker = component.properties.get("url");
            let broker = broker.map_or("", String::as_str);
            let (host, port) = host_port(broker, "url", &component.location, Some(1883), false)?;
            format!("mqtt://{host}:{port}")
        } else {
            let (host, configured) = listen(component, process_env)?;
            urls.listeners.insert(name.clone());
            listener_base(component, &host, bound.port(&key(component), configured))
        };
        urls.by_name.insert(name, url);
    }
    let mut uut_names = BTreeSet::new();
    for component in components.iter().filter(|c| c.kind == ComponentKind::Uut) {
        uut_names.insert(component.name.name().to_owned());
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
        urls.by_name
            .insert(component.name.name().to_owned(), url.clone());
    }
    for component in components.iter().filter(|c| c.kind == ComponentKind::Proxy) {
        if !uut_names.contains(component.name.name()) {
            let (host, configured) = listen(component, process_env)?;
            let url = listener_base(component, &host, bound.port(&key(component), configured));
            urls.by_name.insert(component.name.name().to_owned(), url);
        }
    }
    uut_specs(file, &urls, process_env)
}
