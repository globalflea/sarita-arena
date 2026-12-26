// Copyright (c) 2026 the Sarita project authors

//! The named values a plan declares (`as name`), and the actions that need a live run.

use std::collections::BTreeMap;

use super::{Plan, RolePlan};
use crate::lang::ast::{Action, Expectation, Rule};
use crate::lang::{SourceLocation, SourcePath};

/// What gives a named value its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameKind {
    /// `emit … path … as name`: the answer to the request (`status`, `headers`, `body`, `elapsed`).
    Exchange,
    /// `expect delivery … as name`: the first delivery the expectation matched.
    Delivery,
    /// `shell … as name`: the command's result (`exit`, `output`, `json`).
    Shell,
    /// `http … as name`: the answer (`status`, `headers`, `body`).
    Http,
}

/// Where a name is declared, and by what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameDecl {
    /// What gives it its value.
    pub kind: NameKind,
    /// The declaring action.
    pub path: SourcePath,
}

impl Plan {
    /// Calls `visit` for every action of every rule (scenario rules, then each role's), `after` blocks included,
    /// with its source path.
    pub fn for_each_action<'a>(&'a self, visit: &mut impl FnMut(&'a Action, SourcePath)) {
        for rule in &self.rules {
            walk(None, rule, &rule.actions, &[], visit);
        }
        for RolePlan { name, rules, .. } in &self.roles {
            for rule in rules {
                walk(Some(name), rule, &rule.actions, &[], visit);
            }
        }
    }

    /// The first `shell` or `http` action, in the order the rules are written: its word, its name and where it is.
    /// Such a scenario runs only against an environment.
    pub fn first_live_action(&self) -> Option<(&'static str, String, Option<SourceLocation>)> {
        let mut found = None;
        self.for_each_action(&mut |action, path| {
            if found.is_none()
                && let Some((word, name)) = action.result_name()
            {
                found = Some((word, name.to_owned(), self.source_map.get(&path).cloned()));
            }
        });
        found
    }

    /// The message refusing such a scenario outside a live run: `s.arena:12:9: shell action 'rows' runs only in a
    /// live run (run --env); <what> cannot run it`.
    pub fn live_only_refusal(&self, what: &str) -> Option<String> {
        let (word, name, location) = self.first_live_action()?;
        let at = location.map_or_else(String::new, |l| format!("{l}: "));
        Some(format!(
            "{at}{word} action '{name}' runs only in a live run (run --env); {what} cannot run it"
        ))
    }
}

/// Every `as` name of `plan` with its declaration (the first one, should the analyzer not have run).
pub(super) fn declared(plan: &Plan) -> BTreeMap<String, NameDecl> {
    let mut names = BTreeMap::new();
    plan.for_each_action(&mut |action, path| {
        let (name, kind) = match action {
            Action::Emit(emit) => match &emit.exchange {
                Some(name) => (name, NameKind::Exchange),
                None => return,
            },
            Action::Expect {
                expectation:
                    Expectation::Delivery {
                        name: Some(name), ..
                    },
                ..
            } => (name, NameKind::Delivery),
            Action::Shell(shell) => (&shell.name, NameKind::Shell),
            Action::Http(http) => (&http.name, NameKind::Http),
            _ => return,
        };
        names.entry(name.clone()).or_insert(NameDecl { kind, path });
    });
    names
}

fn walk<'a>(
    role: Option<&str>,
    rule: &'a Rule,
    actions: &'a [Action],
    prefix: &[usize],
    visit: &mut impl FnMut(&'a Action, SourcePath),
) {
    for (index, action) in actions.iter().enumerate() {
        let mut indexes = prefix.to_vec();
        indexes.push(index);
        visit(
            action,
            SourcePath::action(role, &rule.name, indexes.clone()),
        );
        if let Action::After { actions, .. } = action {
            walk(role, rule, actions, &indexes, visit);
        }
    }
}
