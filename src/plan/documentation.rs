// Copyright (c) 2026 the Sarita project authors

//! The documentation comments a failure carries, found by where the failing element is in the plan.

use super::Plan;
use crate::lang::SourcePath;
use crate::lang::ast::{Action, Rule};

impl Plan {
    /// The documentation of the check (`assert`, `expect`, `require`) at `path`.
    pub(crate) fn check_documentation(&self, path: &SourcePath) -> Option<String> {
        let SourcePath::Action {
            role,
            rule,
            indexes,
        } = path
        else {
            return None;
        };
        let (first, nested) = indexes.split_first()?;
        let mut action = self
            .rule_named(role.as_deref(), rule)?
            .actions
            .get(*first)?;
        for index in nested {
            let Action::After { actions, .. } = action else {
                return None;
            };
            action = actions.get(*index)?;
        }
        action.documentation().map(str::to_owned)
    }

    /// The documentation of the rule a failure names by its label (`Rule`, or `Role.Rule`).
    pub(crate) fn rule_documentation(&self, label: &str) -> Option<String> {
        let (role, name) = match label.split_once('.') {
            Some((role, name)) => (Some(role), name),
            None => (None, label),
        };
        self.rule_named(role, name)?.documentation.clone()
    }

    fn rule_named(&self, role: Option<&str>, name: &str) -> Option<&Rule> {
        let rules = match role {
            None => &self.rules,
            Some(role) => &self.roles.iter().find(|r| r.name == role)?.rules,
        };
        rules.iter().find(|rule| rule.name == name)
    }
}
