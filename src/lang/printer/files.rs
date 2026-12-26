// Copyright (c) 2026 the Sarita project authors

//! Environment and suite files (the Swift version has no printer for these; the layout follows the guide's examples).

use super::documentation::documented;
use super::{indent, print_expression, print_scenario, quoted};
use crate::lang::ast::{Environment, Hook, HookPhase, Suite};
use crate::lang::parser::ArenaFile;
use crate::value::{Value, real_text};

/// Any `.arena` file in canonical form.
pub fn print_file(file: &ArenaFile) -> String {
    match file {
        ArenaFile::Scenario(scenario) => print_scenario(scenario),
        ArenaFile::Environment(environment) => print_environment(environment),
        ArenaFile::Suite(suite) => print_suite(suite),
    }
}

/// An environment: settings first, then each component. Every value is written as a string (values are text).
pub fn print_environment(environment: &Environment) -> String {
    let header = format!("environment {} {{", quoted(&environment.name));
    let mut lines = vec![documented(environment.documentation.as_deref(), 0, header)];
    for (key, value) in &environment.properties {
        lines.push(indent(1, &format!("{key}: {};", quoted(value))));
    }
    for component in &environment.components {
        let header = indent(1, &format!("{} {} {{", component.kind, component.name));
        lines.push(documented(component.documentation.as_deref(), 1, header));
        for (key, value) in &component.properties {
            lines.push(indent(2, &format!("{key}: {};", quoted(value))));
        }
        if !component.env.is_empty() {
            let items: Vec<String> = component
                .env
                .iter()
                .map(|(k, v)| format!("{k}: {};", quoted(v)))
                .collect();
            lines.push(indent(2, &format!("env {{ {} }}", items.join(" "))));
        }
        if let Some(config) = &component.config {
            let items: Vec<String> = config
                .iter()
                .map(|(k, v)| format!("{k}: {};", config_value(v)))
                .collect();
            lines.push(indent(2, &format!("config {{ {} }}", items.join(" "))));
        }
        if let Some(tls) = &component.tls {
            let items: Vec<String> = tls
                .members
                .iter()
                .map(|(k, v, _)| format!("{k}: {};", quoted(v)))
                .collect();
            lines.push(indent(2, &format!("tls {{ {} }}", items.join(" "))));
        }
        lines.push(indent(1, "}"));
    }
    lines.push("}".to_owned());
    lines.join("\n") + "\n"
}

/// A `config` value as written: text quoted, numbers and booleans bare.
fn config_value(value: &Value) -> String {
    match value {
        Value::String(text) => quoted(text),
        Value::Integer(i) => i.to_string(),
        Value::Real(r) => real_text(*r),
        Value::Boolean(b) => b.to_string(),
        other => quoted(&other.canonical_json()),
    }
}

/// A suite: settings, then hooks in run order.
pub fn print_suite(suite: &Suite) -> String {
    let header = format!("suite {} {{", quoted(&suite.name));
    let mut lines = vec![documented(suite.documentation.as_deref(), 0, header)];
    if let Some(environment) = &suite.environment {
        lines.push(indent(1, &format!("environment: {};", quoted(environment))));
    }
    if !suite.scenarios.is_empty() {
        let items: Vec<String> = suite.scenarios.iter().map(|s| quoted(s)).collect();
        lines.push(indent(1, &format!("scenarios: [{}];", items.join(", "))));
    }
    if let Some(timeout) = suite.timeout {
        lines.push(indent(1, &format!("timeout: {timeout};")));
    }
    if suite.hook_timeout != Suite::DEFAULT_HOOK_TIMEOUT {
        lines.push(indent(1, &format!("hookTimeout: {};", suite.hook_timeout)));
    }
    if let Some(retries) = suite.retries {
        lines.push(indent(1, &format!("retries: {retries};")));
    }
    if let Some(seed) = suite.seed {
        lines.push(indent(1, &format!("seed: {seed};")));
    }
    for phase in HookPhase::ALL {
        let hooks = suite.hooks(phase);
        if !hooks.is_empty() {
            let items: Vec<String> = hooks.iter().map(print_hook).collect();
            lines.push(indent(
                1,
                &format!("{} {{ {} }}", phase.as_str(), items.join(" ")),
            ));
        }
    }
    lines.push("}".to_owned());
    lines.join("\n") + "\n"
}

fn print_hook(hook: &Hook) -> String {
    match hook {
        Hook::Shell { command, .. } => format!("shell {};", quoted(command)),
        Hook::Http {
            node,
            method,
            path,
            payload,
            status,
            ..
        } => {
            let mut out = format!("http {node}: {method} {}", quoted(path));
            if let Some(payload) = payload {
                out.push_str(&format!(" payload {}", print_expression(payload)));
            }
            if let Some(status) = status {
                out.push_str(&format!(" expect {status}"));
            }
            out + ";"
        }
    }
}
