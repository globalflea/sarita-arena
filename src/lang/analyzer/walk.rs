// Copyright (c) 2026 the Sarita project authors

//! Walking a scenario's rules and actions with their source paths.

use crate::lang::ast::{Action, Expectation, Expr, Rule, Scenario};
use crate::lang::source_map::SourcePath;

/// A rule and the role it belongs to.
#[derive(Clone, Copy)]
pub(super) struct RuleRef<'a> {
    pub(super) role: Option<&'a str>,
    pub(super) rule: &'a Rule,
}

impl RuleRef<'_> {
    pub(super) fn path(&self) -> SourcePath {
        SourcePath::rule(self.role, &self.rule.name)
    }
}

/// Scenario rules, then the rules of each role, in declaration order.
pub(super) fn all_rules(scenario: &Scenario) -> impl Iterator<Item = RuleRef<'_>> {
    let scenario_rules = scenario
        .rules
        .iter()
        .map(|rule| RuleRef { role: None, rule });
    let role_rules = scenario.topology.roles.iter().flat_map(|role| {
        role.rules.iter().map(move |rule| RuleRef {
            role: Some(&role.name),
            rule,
        })
    });
    scenario_rules.chain(role_rules)
}

/// Calls `visit` for every action of `rule`, `after` blocks included (an `after` before its contents).
pub(super) fn for_each_action<'a>(
    rule: RuleRef<'a>,
    visit: &mut impl FnMut(&'a Action, SourcePath),
) {
    fn walk<'a>(
        rule: RuleRef<'a>,
        actions: &'a [Action],
        prefix: &[usize],
        visit: &mut impl FnMut(&'a Action, SourcePath),
    ) {
        for (index, action) in actions.iter().enumerate() {
            let mut indexes = prefix.to_vec();
            indexes.push(index);
            visit(
                action,
                SourcePath::action(rule.role, &rule.rule.name, indexes.clone()),
            );
            if let Action::After { actions, .. } = action {
                walk(rule, actions, &indexes, visit);
            }
        }
    }
    walk(rule, &rule.rule.actions, &[], visit);
}

/// The expressions an action evaluates itself (not those of nested actions). `with_deliveries` adds the `where`
/// conditions of delivery patterns.
pub(super) fn action_expressions(action: &Action, with_deliveries: bool) -> Vec<&Expr> {
    match action {
        Action::Emit(emit) => emit.payload.iter().collect(),
        Action::Share { payload, .. } => vec![payload],
        Action::Assert { condition, .. } => vec![condition],
        Action::Expect { expectation, .. } => match expectation {
            Expectation::That(condition) => vec![condition],
            Expectation::Response { checks, .. } => checks.iter().collect(),
            Expectation::Delivery { patterns, .. } if with_deliveries => patterns
                .iter()
                .filter_map(|p| p.condition.as_ref())
                .collect(),
            Expectation::Delivery { .. } => Vec::new(),
        },
        Action::Http(http) => http.payload.iter().collect(),
        Action::Scene(_)
        | Action::Shell(_)
        | Action::Arrive { .. }
        | Action::Chaos(_)
        | Action::After { .. }
        | Action::Log(_) => Vec::new(),
    }
}
