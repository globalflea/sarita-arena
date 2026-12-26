// Copyright (c) 2026 the Sarita project authors

//! The canonical printer used by `fmt`.
//!
//! Printing then parsing gives back an equal syntax tree (locations aside) for every tree the parser produces;
//! documentation comments are printed as `///` lines above their declaration; ordinary comments are not part of the
//! tree and are lost. The scenario layout follows the Swift printer: one statement per
//! line, four-space indentation, `when` and `then` on their own lines, conditions fully parenthesised.

mod action;
mod documentation;
mod expr;
mod files;
mod outside;
mod topology;

use documentation::{documented, print_invariant, print_statement};
use topology::print_topology;

pub use action::{describe_expectation, invariant_text, print_action, print_expectation};
pub use expr::{literal_text, path_text, print_expression, quoted};
pub use files::{print_environment, print_file, print_suite};

use crate::lang::ast::{Barrier, DEFAULT_AGENDA, Properties, Rule, Scenario, Timeline, Trigger};

const INDENT: &str = "    ";

fn indent(level: usize, text: &str) -> String {
    format!("{}{text}", INDENT.repeat(level))
}

/// `key: "value", …` with values quoted.
fn quoted_properties(properties: &Properties) -> String {
    let items: Vec<String> = properties
        .iter()
        .map(|(k, v)| format!("{k}: {}", quoted(v)))
        .collect();
    items.join(", ")
}

/// A scenario (or fragment) in canonical form. A file with a name or description gets a `scenario` block around
/// its contents; imports come first.
pub fn print_scenario(scenario: &Scenario) -> String {
    let mut lines = Vec::new();
    for import in &scenario.imports {
        lines.push(format!("import {};", quoted(import)));
    }
    if !scenario.imports.is_empty() {
        lines.push(String::new());
    }
    let wrapped = !scenario.name.is_empty()
        || !scenario.description.is_empty()
        || scenario.documentation.is_some();
    let level = usize::from(wrapped);
    if wrapped {
        let header = format!("scenario {} {{", quoted(&scenario.name));
        lines.push(documented(scenario.documentation.as_deref(), 0, header));
        if !scenario.description.is_empty() {
            lines.push(indent(
                1,
                &format!("description: {};", quoted(&scenario.description)),
            ));
            lines.push(String::new());
        }
    }
    if !scenario.topology.is_empty() {
        lines.push(print_topology(&scenario.topology, level));
        lines.push(String::new());
    }
    for barrier in &scenario.barriers {
        lines.push(print_barrier(barrier, level));
    }
    if !scenario.barriers.is_empty() {
        lines.push(String::new());
    }
    if let Some(timeline) = &scenario.timeline {
        lines.push(print_timeline(timeline, level));
        lines.push(String::new());
    }
    for rule in &scenario.rules {
        lines.push(print_rule(rule, level));
        lines.push(String::new());
    }
    if !scenario.invariants.is_empty() {
        lines.push(indent(level, "invariants {"));
        for invariant in &scenario.invariants {
            lines.push(print_invariant(invariant, level + 1));
        }
        lines.push(indent(level, "}"));
        lines.push(String::new());
    }
    if wrapped {
        lines.push("}".to_owned());
    }
    lines.join("\n") + "\n"
}

fn print_barrier(barrier: &Barrier, level: usize) -> String {
    let mut text = format!(
        "barrier {} requires [{}] timeout {}",
        quoted(&barrier.name),
        barrier.participants.join(", "),
        barrier.timeout
    );
    if let Some(guard) = &barrier.guard {
        text.push_str(&format!(" {{ validate: {}; }}", print_expression(guard)));
    }
    documented(
        barrier.documentation.as_deref(),
        level,
        indent(level, &(text + ";")),
    )
}

fn print_timeline(timeline: &Timeline, level: usize) -> String {
    let mut lines = vec![indent(level, "timeline {")];
    if let Some(tempo) = timeline.tempo {
        lines.push(indent(level + 1, &format!("tempo {tempo};")));
    }
    for (actor, grid) in &timeline.storylines {
        lines.push(indent(
            level + 1,
            &format!("storyline {actor}: {};", quoted(grid)),
        ));
    }
    lines.push(indent(level, "}"));
    lines.join("\n")
}

/// A rule: header, trigger, `then`, one action per line.
pub fn print_rule(rule: &Rule, level: usize) -> String {
    let mut header = format!("rule {}", rule.name);
    if !rule.description.is_empty() {
        header.push_str(&format!(" {}", quoted(&rule.description)));
    }
    if rule.agenda != DEFAULT_AGENDA {
        header.push_str(&format!(" agenda {}", quoted(&rule.agenda)));
    }
    if rule.salience != 0 {
        header.push_str(&format!(" salience {}", rule.salience));
    }
    let mut lines = vec![indent(level, &(header + " {"))];
    let guard = match &rule.trigger {
        Trigger::When(condition) => Some(condition),
        Trigger::At { time, guard } => {
            lines.push(indent(level + 1, &format!("at {time}")));
            guard.as_ref()
        }
        Trigger::Every { period, guard } => {
            lines.push(indent(level + 1, &format!("every {period}")));
            guard.as_ref()
        }
    };
    if let Some(condition) = guard {
        lines.push(indent(level + 1, "when"));
        lines.push(indent(level + 2, &print_expression(condition)));
    }
    lines.push(indent(level + 1, "then"));
    lines.extend(
        rule.actions
            .iter()
            .map(|action| print_statement(action, level + 2)),
    );
    lines.push(indent(level, "}"));
    documented(rule.documentation.as_deref(), level, lines.join("\n"))
}
