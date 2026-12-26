// Copyright (c) 2026 the Sarita project authors

//! Document symbols (`textDocument/documentSymbol`) for `.arena` and `.grl` files.

use sarita_arena::lang::ast::{Component, Environment, Role, Rule, Scenario, Suite, Trigger};
use sarita_arena::lang::{ArenaFile, SourceMap, SourcePath, parse_file, print_expression};
use sarita_stream::parser::parse_rules;

use crate::protocol::{DocumentSymbol, LspRange, token_range_at};

const KIND_MODULE: u8 = 2;
const KIND_NAMESPACE: u8 = 3;
const KIND_CLASS: u8 = 5;
const KIND_FUNCTION: u8 = 12;
const KIND_VARIABLE: u8 = 13;
const KIND_CONSTANT: u8 = 14;
const KIND_EVENT: u8 = 24;

/// Extracts hierarchical [`DocumentSymbol`] entries for an `.arena` or `.grl` buffer.
pub fn document_symbols(uri: &str, text: &str) -> Vec<DocumentSymbol> {
    if uri.ends_with(".grl") {
        return grl_symbols(text);
    }
    let Ok(parsed) = parse_file(text, uri) else {
        return Vec::new();
    };
    match parsed {
        ArenaFile::Scenario(scenario) => scenario_symbols(text, &scenario),
        ArenaFile::Environment(env) => environment_symbols(text, &env),
        ArenaFile::Suite(suite) => suite_symbols(text, &suite),
    }
}

fn grl_symbols(text: &str) -> Vec<DocumentSymbol> {
    let Ok(rules) = parse_rules(text) else {
        return Vec::new();
    };
    rules
        .into_iter()
        .map(|rule| {
            let range =
                token_range_at(text, rule.location.line.max(1), rule.location.column.max(1));
            let detail = if rule.description.is_empty() {
                Some(format!("salience {}", rule.salience))
            } else {
                Some(format!("{} (salience {})", rule.description, rule.salience))
            };
            DocumentSymbol {
                name: rule.name,
                detail,
                kind: KIND_FUNCTION,
                range,
                selection_range: range,
                children: Vec::new(),
            }
        })
        .collect()
}

fn scenario_symbols(text: &str, scenario: &Scenario) -> Vec<DocumentSymbol> {
    let map = &scenario.source_map;
    let mut children = Vec::new();

    for import in &scenario.imports {
        let range = map_range(text, map, &SourcePath::Import(import.clone()));
        children.push(leaf(
            format!("import \"{import}\""),
            None,
            KIND_MODULE,
            range,
        ));
    }

    let mut topo = Vec::new();
    for role in &scenario.topology.roles {
        topo.push(role_symbol(text, map, role));
    }
    for node in &scenario.topology.nodes {
        let range = map_range(text, map, &SourcePath::Node(node.name.clone()));
        topo.push(leaf(
            node.name.clone(),
            Some(format!("node: {}", node.role_type)),
            KIND_VARIABLE,
            range,
        ));
    }
    for mock in &scenario.topology.mocks {
        let range = map_range(text, map, &SourcePath::Mock(mock.name.clone()));
        let label = match mock.range {
            Some(r) => format!("{}[{}..{}]", mock.name, r.first, r.last),
            None => mock.name.clone(),
        };
        topo.push(leaf(label, Some(mock.source.clone()), KIND_CLASS, range));
    }
    for cast in &scenario.topology.casts {
        let range = map_range(text, map, &SourcePath::Cast(cast.actor.clone()));
        topo.push(leaf(
            format!("{} plays {}", cast.actor, cast.role),
            None,
            KIND_VARIABLE,
            range,
        ));
    }
    if !topo.is_empty() {
        let first = topo.first().map_or_else(|| top_range(text), |s| s.range);
        children.push(DocumentSymbol {
            name: "topology".to_owned(),
            detail: None,
            kind: KIND_NAMESPACE,
            range: first,
            selection_range: first,
            children: topo,
        });
    }

    for barrier in &scenario.barriers {
        let range = map_range(text, map, &SourcePath::Barrier(barrier.name.clone()));
        children.push(leaf(
            format!("barrier \"{}\"", barrier.name),
            Some(format!("timeout {}", barrier.timeout)),
            KIND_EVENT,
            range,
        ));
    }
    for rule in &scenario.rules {
        children.push(rule_symbol(text, map, None, rule));
    }
    for inv in &scenario.invariants {
        let label = sarita_arena::lang::invariant_text(inv);
        let range = map_range(text, map, &SourcePath::Invariant(label.clone()));
        children.push(leaf(
            label,
            Some("invariant".to_owned()),
            KIND_CONSTANT,
            range,
        ));
    }

    if scenario.name.is_empty() {
        return children;
    }
    let root_range = top_range(text);
    vec![DocumentSymbol {
        name: format!("scenario \"{}\"", scenario.name),
        detail: (!scenario.description.is_empty()).then(|| scenario.description.clone()),
        kind: KIND_MODULE,
        range: root_range,
        selection_range: root_range,
        children,
    }]
}

fn role_symbol(text: &str, map: &SourceMap, role: &Role) -> DocumentSymbol {
    let range = map_range(text, map, &SourcePath::Role(role.name.clone()));
    let children = role
        .rules
        .iter()
        .map(|r| rule_symbol(text, map, Some(&role.name), r))
        .collect();
    DocumentSymbol {
        name: format!("role {}", role.name),
        detail: None,
        kind: KIND_CLASS,
        range,
        selection_range: range,
        children,
    }
}

fn rule_symbol(text: &str, map: &SourceMap, role: Option<&str>, rule: &Rule) -> DocumentSymbol {
    let range = map_range(text, map, &SourcePath::rule(role, &rule.name));
    let trigger_text = match &rule.trigger {
        Trigger::At { time, .. } => format!("at {time}"),
        Trigger::Every { period, .. } => format!("every {period}"),
        Trigger::When(expr) => format!("when {}", print_expression(expr)),
    };
    DocumentSymbol {
        name: rule.name.clone(),
        detail: Some(trigger_text),
        kind: KIND_FUNCTION,
        range,
        selection_range: range,
        children: Vec::new(),
    }
}

fn environment_symbols(text: &str, env: &Environment) -> Vec<DocumentSymbol> {
    let root_range = top_range(text);
    let children: Vec<DocumentSymbol> = env
        .components
        .iter()
        .map(|comp: &Component| {
            let range = token_range_at(text, comp.location.line, comp.location.column);
            let detail = comp
                .properties
                .get("url")
                .or_else(|| comp.properties.get("listen"))
                .or_else(|| comp.properties.get("protocol"))
                .cloned();
            leaf(
                format!("{} {}", comp.kind, comp.name),
                detail,
                KIND_CLASS,
                range,
            )
        })
        .collect();
    vec![DocumentSymbol {
        name: format!("environment \"{}\"", env.name),
        detail: None,
        kind: KIND_MODULE,
        range: root_range,
        selection_range: root_range,
        children,
    }]
}

fn suite_symbols(text: &str, suite: &Suite) -> Vec<DocumentSymbol> {
    let root_range = token_range_at(text, suite.location.line, suite.location.column);
    let mut children = Vec::new();
    if let Some(env) = &suite.environment {
        children.push(leaf(
            format!("environment: \"{env}\""),
            None,
            KIND_VARIABLE,
            root_range,
        ));
    }
    for s in &suite.scenarios {
        children.push(leaf(
            s.clone(),
            Some("scenario".to_owned()),
            KIND_MODULE,
            root_range,
        ));
    }
    vec![DocumentSymbol {
        name: format!("suite \"{}\"", suite.name),
        detail: suite.timeout.map(|d| format!("timeout {d}")),
        kind: KIND_MODULE,
        range: root_range,
        selection_range: root_range,
        children,
    }]
}

fn leaf(name: String, detail: Option<String>, kind: u8, range: LspRange) -> DocumentSymbol {
    DocumentSymbol {
        name,
        detail,
        kind,
        range,
        selection_range: range,
        children: Vec::new(),
    }
}

fn map_range(text: &str, map: &SourceMap, path: &SourcePath) -> LspRange {
    match map.get(path) {
        Some(loc) => token_range_at(text, loc.line, loc.column),
        None => top_range(text),
    }
}

fn top_range(text: &str) -> LspRange {
    token_range_at(text, 1, 1)
}
