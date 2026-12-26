// Copyright (c) 2026 the Sarita project authors

//! The HTTP listeners of the node's mocks: a template's instances share one (by path prefix), a single mock has its
//! own; with its TLS settings, and the source prefix any name may give (the adapter does not know the run's uuts).

use std::collections::BTreeSet;

use sarita_arena_adapter::Node;
use sarita_arena_live::net::{ListenerSpec, ListenerTls};

/// One more mock on a listener: a template's instances share theirs (by path prefix), a single mock has its own.
pub(crate) fn add_listener(
    listeners: &mut Vec<ListenerSpec>,
    node: &Node,
    host: String,
    port: u16,
    template: Option<String>,
    tls: Option<ListenerTls>,
) -> Result<(), String> {
    let key = match &template {
        Some(t) => format!("mock {t}[*] {host}:{port}"),
        None => format!("mock {} {host}:{port}", node.name),
    };
    if let Some(shared) = listeners.iter_mut().find(|l| l.key == key) {
        shared.instances.insert(node.name.clone());
        return Ok(());
    }
    if port != 0
        && let Some(taken) = listeners.iter().find(|l| l.host == host && l.port == port)
    {
        return Err(format!(
            "{host}:{port} is already the listener of {}",
            taken.key
        ));
    }
    let single = template.is_none().then(|| node.name.clone());
    let instances = match template {
        Some(_) => BTreeSet::from([node.name.clone()]),
        None => BTreeSet::new(),
    };
    listeners.push(ListenerSpec {
        key,
        host,
        port,
        single,
        instances,
        // The adapter does not know the run's uuts: any `/~from/<Name>` prefix names the sender.
        sources: BTreeSet::from(["*".to_owned()]),
        tls,
        default_source: String::new(),
    });
    Ok(())
}
