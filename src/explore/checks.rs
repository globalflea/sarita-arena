// Copyright (c) 2026 the Sarita project authors

//! The warning for scenarios whose checks a lost message cannot trip.

use crate::lang::Scenario;
use crate::lang::ast::{Action, Expectation};

/// The warning, or `None`: a scenario with no `expect … within` (nor `expect response`, which always has a
/// deadline), no `invariants` and no LTL check can only fail on its success path, so a lost message makes it stop
/// early and "pass".
pub fn weak_check_warning(scenario: &Scenario) -> Option<String> {
    if !scenario.invariants.is_empty() {
        return None;
    }
    let rules = scenario.rules.iter().chain(
        scenario
            .topology
            .roles
            .iter()
            .flat_map(|role| role.rules.iter()),
    );
    let mut actions = rules.flat_map(|rule| rule.actions.iter());
    if actions.any(|action| has_deadline_check(action, 0)) {
        return None;
    }
    Some(format!(
        "⚠️ '{}' has no `expect … within`, no `invariants` and no LTL check: a lost message makes it stop early and \
         pass. Add liveness checks such as `expect delivery A -> B: \"X\" within 30s else fail` before trusting a \
         clean exploration.",
        scenario.name
    ))
}

/// `after` blocks nest at most as deep as the parser allows; the depth bound keeps this total anyway.
fn has_deadline_check(action: &Action, depth: usize) -> bool {
    match action {
        Action::Expect { expectation, .. } => match expectation {
            Expectation::Delivery {
                within, negated, ..
            } => within.is_some() && !negated,
            Expectation::Response { .. } => true,
            Expectation::That(_) => false,
        },
        Action::After { actions, .. } if depth < 64 => actions
            .iter()
            .any(|nested| has_deadline_check(nested, depth.saturating_add(1))),
        Action::After { .. }
        | Action::Scene(_)
        | Action::Emit(_)
        | Action::Share { .. }
        | Action::Arrive { .. }
        | Action::Assert { .. }
        | Action::Chaos(_)
        | Action::Log(_)
        | Action::Shell(_)
        | Action::Http(_) => false,
    }
}
