// Copyright (c) 2026 the Sarita project authors

//! What an environment needs of the build: an environment that uses a protocol the build was made without is
//! refused before anything is bound or started, naming the component, the protocol and the Cargo feature. Before
//! that, every component is checked to say its `protocol:` (`required.rs`); after it, the adapter blocks (`adapter.rs`),
//! what each `protocol:` names (`protocol.rs`) and the nodes behind adapters.

use sarita_arena::lang::ast::{Component, ComponentKind};

use super::protocol::{adapter_of, is_http, is_mqtt};
use super::{EnvironmentFile, display};
use crate::LiveError;
use crate::packs::{BuiltIn, HTTP, MQTT};

/// The first component of `file` that needs a protocol this build lacks: an MQTT mock (`mqtt`); an HTTP mock or a
/// proxy (`http`); a UUT's `ready` or `reset` check (`http`); an adapter or a node bound to one (`adapter`). A UUT
/// itself is allowed without HTTP (Arena can start, watch and stop it); a message of the run to it is then reported
/// as a `LIVE_ERROR`. Before that, a component without `protocol:`;
/// after it, what is wrong with the adapters, with a `protocol:` and with the nodes behind adapters, if anything.
pub(crate) fn require_protocols(file: &EnvironmentFile) -> Result<(), LiveError> {
    super::required::check(file)?;
    let components = &file.environment.components;
    for component in components {
        let behind = adapter_of(file, component).is_some_and(|name| {
            let mut adapters = components
                .iter()
                .filter(|c| c.kind == ComponentKind::Adapter);
            adapters.any(|adapter| adapter.name.name() == name)
        });
        if let Some(error) = super::tls::misplaced(component, behind) {
            return Err(error);
        }
        if let Some((detail, protocol, feature)) = missing(component, behind) {
            return Err(LiveError::NotInBuild {
                subject: format!(
                    "{}: {} {}{detail}",
                    component.place(if behind { "protocol" } else { "" }),
                    component.kind,
                    display(&component.name)
                ),
                protocol,
                feature,
            });
        }
    }
    super::adapter::check(file)?;
    super::protocol::check(file)?;
    super::adapter::check_nodes(file)
}

/// Protocol, Cargo feature, and whether this build has it.
type Protocol = (&'static str, &'static str, bool);
const ADAPTER: Protocol = ("adapter links", "adapter", cfg!(feature = "adapter"));

/// What the registry's built-in pack needs of the build.
const fn needs(pack: &BuiltIn) -> Protocol {
    (pack.label, pack.feature, pack.built)
}

fn missing(
    component: &Component,
    behind: bool,
) -> Option<(&'static str, &'static str, &'static str)> {
    let has = |key: &str| component.properties.contains_key(key);
    let (detail, (protocol, feature, built)) = match component.kind {
        ComponentKind::Adapter => ("", ADAPTER),
        ComponentKind::Mock | ComponentKind::Uut if behind => (" (its `protocol`)", ADAPTER),
        ComponentKind::Mock if is_mqtt(component) => ("", needs(&MQTT)),
        ComponentKind::Mock | ComponentKind::Proxy if is_http(component) => ("", needs(&HTTP)),
        ComponentKind::Uut if is_http(component) && has("ready") => {
            (" (its `ready` check)", needs(&HTTP))
        }
        ComponentKind::Uut if is_http(component) && has("reset") => {
            (" (its `reset` call)", needs(&HTTP))
        }
        ComponentKind::Uut if is_http(component) && component.tls.is_some() => {
            (" (its `tls` block)", needs(&HTTP))
        }
        _ => return None,
    };
    (!built).then_some((detail, protocol, feature))
}
