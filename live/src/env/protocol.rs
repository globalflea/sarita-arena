// Copyright (c) 2026 the Sarita project authors

//! `protocol: "name";` on a `uut`, `mock` or `proxy`: which protocol pack carries the node. It alone decides; the other
//! properties are then checked against it. The name has to be known to the registry (`crate::packs`). That every such
//! component has one is checked before (`required.rs`).

use sarita_arena::lang::ast::{Component, ComponentKind};

use super::{EnvironmentFile, display};
use crate::LiveError;
use crate::packs::{BUILT_IN, BuiltIn, HTTP, MQTT, Pack, Registry, Source, search_path};

/// The adapter of `file` that carries `component`: the one its `protocol:` names, when that is not a built-in protocol.
pub(super) fn adapter_of<'a>(
    file: &EnvironmentFile,
    component: &'a Component,
) -> Option<&'a String> {
    let name = component.properties.get("protocol")?;
    let node = matches!(component.kind, ComponentKind::Uut | ComponentKind::Mock);
    let mut others = file.environment.components.iter();
    let named = !BUILT_IN.iter().any(|b| b.name == name)
        && others.any(|c| c.kind == ComponentKind::Adapter && c.name.name() == name);
    (node && named).then_some(name)
}

fn names(component: &Component, pack: &BuiltIn) -> bool {
    let name = component.properties.get("protocol");
    name.is_some_and(|name| name == pack.name)
}

/// Whether HTTP carries `component`.
pub(super) fn is_http(component: &Component) -> bool {
    names(component, &HTTP)
}

/// Whether MQTT carries `component`.
pub(super) fn is_mqtt(component: &Component) -> bool {
    names(component, &MQTT)
}

/// What is wrong with a `protocol:`, at its place.
pub(super) fn problem(component: &Component, text: &str) -> LiveError {
    let subject = format!("{} {}", component.kind, display(&component.name));
    let at = component.place("protocol").clone();
    LiveError::Protocol(format!("{subject}: {text}"), at)
}

/// Checks every `protocol:` of `file`. Folders of packs are read only for a name that is neither built in nor an adapter
/// of the environment. A `uut` may name `http` in a build without it: Arena can start, watch and stop it.
pub(super) fn check(file: &EnvironmentFile) -> Result<(), LiveError> {
    let mut registry = Registry::built_in();
    registry.add_adapters(file)?;
    let mut searched = false;
    for component in &file.environment.components {
        let carried = matches!(
            component.kind,
            ComponentKind::Uut | ComponentKind::Mock | ComponentKind::Proxy
        );
        let Some(name) = component.properties.get("protocol").filter(|_| carried) else {
            continue;
        };
        let known = BUILT_IN.into_iter().find(|b| b.name == name);
        let without = component.kind == ComponentKind::Uut && is_http(component);
        if let Some(lacking) = known.filter(|b| !b.built && !without) {
            return Err(LiveError::NotInBuild {
                subject: format!(
                    "{}: {} {} (its `protocol`)",
                    component.place("protocol"),
                    component.kind,
                    display(&component.name)
                ),
                protocol: lacking.label,
                feature: lacking.feature,
            });
        }
        let unknown_yet = known.is_none() && matches!(registry.find(name), Ok(None));
        if !searched && unknown_yet {
            registry
                .add_descriptions(&search_path(&file.protocols, Some(file)))
                .map_err(|error| problem(component, &error.to_string()))?;
            searched = true;
        }
        let pack = registry
            .find(name)
            .map_err(|clash| problem(component, &clash))?;
        match (known, pack) {
            (Some(pack), _) => {
                built_in(component, pack)?;
                super::settings::check(component, pack.name, pack.capabilities)?;
            }
            (None, Some(pack)) => other(component, pack)?,
            (None, None) => return Err(problem(component, &unknown(name, &registry, file))),
        }
    }
    Ok(())
}

fn unknown(name: &str, registry: &Registry, file: &EnvironmentFile) -> String {
    let known: Vec<&str> = registry.packs().iter().map(|p| p.name.as_str()).collect();
    let known = if known.is_empty() {
        "none".to_owned()
    } else {
        known.join(", ")
    };
    let path = search_path(&file.protocols, Some(file));
    let folders: Vec<String> = path.folders().map(|f| f.display().to_string()).collect();
    format!(
        "no protocol pack is called '{name}' (known: {known}; looked in: {})",
        folders.join(", ")
    )
}

/// Whether `pack`, which is not built in, can carry the component.
fn other(component: &Component, pack: &Pack) -> Result<(), LiveError> {
    let name = &pack.name;
    match &pack.source {
        Source::Description {
            file,
            checked: Err(failure),
            ..
        } => {
            let report = failure.report(&file.display().to_string());
            let text = format!("the description of protocol '{name}' cannot be used:\n{report}");
            Err(problem(component, &text))
        }
        Source::Description {
            capabilities: Some(described),
            ..
        } => super::described::check(component, pack, described),
        Source::Adapter { .. } if component.kind == ComponentKind::Proxy => Err(problem(
            component,
            &format!(
                "`protocol: \"{name}\"` names an adapter, which carries only a `mock` or a `uut`"
            ),
        )),
        Source::Adapter { .. } | Source::BuiltIn(_) | Source::Description { .. } => Ok(()),
    }
}

/// Whether the component's other properties are those of the built-in `pack`.
fn built_in(component: &Component, pack: &BuiltIn) -> Result<(), LiveError> {
    let name = pack.name;
    let Some(property) = pack.property(component.kind) else {
        let kinds: Vec<&str> = pack.binds.iter().map(|(kind, _)| kind.as_str()).collect();
        let text = format!(
            "`protocol: \"{name}\"` is not for a `{}`: the built-in {} carries only `{}`",
            component.kind,
            pack.label,
            kinds.join("`, `")
        );
        return Err(problem(component, &text));
    };
    let has = |property: &str| component.properties.contains_key(property);
    for other in BUILT_IN.iter().filter(|b| b.name != name) {
        if let Some(theirs) = other.property(component.kind).filter(|p| has(p)) {
            let text = format!(
                "`protocol: \"{name}\"` contradicts `{theirs}`, which binds a {} to {} ({} is bound with `{property}`)",
                component.kind, other.label, pack.label
            );
            return Err(problem(component, &text));
        }
    }
    if has(property) {
        return Ok(());
    }
    Err(super::uut_specs::missing(property, component))
}
