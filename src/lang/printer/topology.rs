// Copyright (c) 2026 the Sarita project authors

//! The `topology` block: roles, nodes, mocks, casts, links and meshes.

use super::documentation::documented;
use super::expr::real_literal;
use super::{indent, print_rule, quoted, quoted_properties};
use crate::lang::ast::{Role, Topology};

pub(super) fn print_topology(topology: &Topology, level: usize) -> String {
    let inner = level + 1;
    let mut lines = vec![indent(level, "topology {")];
    lines.extend(topology.roles.iter().map(|role| print_role(role, inner)));
    for node in &topology.nodes {
        let properties = bracketed(&quoted_properties(&node.properties));
        let text = indent(
            inner,
            &format!(
                "node {}: {}{properties};",
                node.name,
                quoted(&node.role_type)
            ),
        );
        lines.push(documented(node.documentation.as_deref(), inner, text));
    }
    for mock in &topology.mocks {
        let range = mock
            .range
            .map(|r| format!("[{}..{}]", r.first, r.last))
            .unwrap_or_default();
        let items: Vec<String> = mock
            .properties
            .iter()
            .map(|(key, value)| {
                // A plain non-negative integer status reads back unchanged without quotes; anything else is quoted.
                let bare = key == "unhandledStatus"
                    && value.parse::<u64>().is_ok_and(|n| n.to_string() == *value);
                if bare {
                    format!("{key}: {value}")
                } else {
                    format!("{key}: {}", quoted(value))
                }
            })
            .collect();
        let properties = bracketed(&items.join(", "));
        let text = indent(
            inner,
            &format!(
                "mock {}{range}: {}{properties};",
                mock.name,
                quoted(&mock.source)
            ),
        );
        lines.push(documented(mock.documentation.as_deref(), inner, text));
    }
    for cast in &topology.casts {
        let arguments = if cast.arguments.is_empty() {
            String::new()
        } else {
            format!("({})", quoted_properties(&cast.arguments))
        };
        let text = indent(
            inner,
            &format!("cast {} plays {}{arguments};", cast.actor, cast.role),
        );
        lines.push(documented(cast.documentation.as_deref(), inner, text));
    }
    for link in &topology.links {
        let mut items = Vec::new();
        if link.latency.as_micros() > 0 {
            items.push(format!("latency: {}", link.latency));
        }
        if let Some(loss) = link.loss {
            items.push(format!("loss: {}", real_literal(loss)));
        }
        if link.jitter.as_micros() > 0 {
            items.push(format!("jitter: {}", link.jitter));
        }
        let text = indent(
            inner,
            &format!(
                "link {} <-> {}{};",
                link.a,
                link.b,
                bracketed(&items.join(", "))
            ),
        );
        lines.push(documented(link.documentation.as_deref(), inner, text));
    }
    for mesh in &topology.meshes {
        let mut items = Vec::new();
        if mesh.latency.as_micros() > 0 {
            items.push(format!("latency: {}", mesh.latency));
        }
        if mesh.jitter.as_micros() > 0 {
            items.push(format!("jitter: {}", mesh.jitter));
        }
        let text = indent(
            inner,
            &format!(
                "mesh [{}]{};",
                mesh.nodes.join(", "),
                bracketed(&items.join(", "))
            ),
        );
        lines.push(documented(mesh.documentation.as_deref(), inner, text));
    }
    lines.push(indent(level, "}"));
    lines.join("\n")
}

/// ` [items]`, or nothing for no items.
fn bracketed(items: &str) -> String {
    if items.is_empty() {
        String::new()
    } else {
        format!(" [{items}]")
    }
}

fn print_role(role: &Role, level: usize) -> String {
    let parameters = if role.parameters.is_empty() {
        String::new()
    } else {
        format!("({})", quoted_properties(&role.parameters))
    };
    let mut lines = vec![indent(level, &format!("role {}{parameters} {{", role.name))];
    for (key, value) in &role.attributes {
        lines.push(indent(level + 1, &format!("{key}: {};", quoted(value))));
    }
    for (signal, source) in &role.signals {
        lines.push(indent(
            level + 1,
            &format!("signal {signal} at {};", quoted(source)),
        ));
    }
    lines.extend(role.rules.iter().map(|rule| print_rule(rule, level + 1)));
    lines.push(indent(level, "}"));
    documented(role.documentation.as_deref(), level, lines.join("\n"))
}
