// Copyright (c) 2026 the Sarita project authors

//! Documentation comments as `///` lines above their declaration, and the actions and invariants whose blocks are
//! written over several lines when something inside is documented.

use super::action::{invariant_text, print_action};
use super::{indent, quoted};
use crate::lang::ast::{Action, Invariant};

/// `text` (a declaration, already indented) below its documentation at the same `level`.
pub(super) fn documented(documentation: Option<&str>, level: usize, text: String) -> String {
    let Some(documentation) = documentation else {
        return text;
    };
    let mut lines: Vec<String> = documentation
        .split('\n')
        .map(|line| {
            let space = if line.is_empty() { "" } else { " " };
            indent(level, &format!("///{space}{line}"))
        })
        .collect();
    lines.push(text);
    lines.join("\n")
}

/// An action at `level`: on one line, except an `after` block with a documented check inside.
pub(super) fn print_statement(action: &Action, level: usize) -> String {
    let text = match action {
        Action::After { delay, actions } if action.has_documentation() => {
            let mut lines = vec![indent(level, &format!("after {delay} {{"))];
            let inner = level.saturating_add(1);
            lines.extend(actions.iter().map(|nested| print_statement(nested, inner)));
            lines.push(indent(level, "}"));
            lines.join("\n")
        }
        _ => indent(level, &print_action(action)),
    };
    documented(action.documentation(), level, text)
}

/// An invariant at `level`: on one line, except a `scoped` block with a documented member.
pub(super) fn print_invariant(invariant: &Invariant, level: usize) -> String {
    let text = match invariant.undocumented() {
        Invariant::Scoped { scene, invariants }
            if invariants.iter().any(Invariant::has_documentation) =>
        {
            let header = format!("scoped (scene: {}) {{", quoted(scene));
            let mut lines = vec![indent(level, &header)];
            let inner = level.saturating_add(1);
            lines.extend(
                invariants
                    .iter()
                    .map(|member| print_invariant(member, inner)),
            );
            lines.push(indent(level, "}"));
            lines.join("\n")
        }
        plain => indent(level, &invariant_text(plain)),
    };
    documented(invariant.documentation(), level, text)
}
