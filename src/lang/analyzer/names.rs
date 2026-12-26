// Copyright (c) 2026 the Sarita project authors

//! Named values: the `as name` of an emit (its exchange), of an `expect delivery` (the first matching delivery) and
//! of a `shell` or `http` action (its result). One namespace for the whole scenario, role rules included.

use std::collections::BTreeMap;

use super::declarations::Sites;
use super::expressions::invariant_expressions;
use super::walk::{all_rules, for_each_action};
use super::{AnalysisError, AnalysisErrorKind};
use crate::expr::variables;
use crate::lang::SourceLocation;
use crate::lang::ast::{Action, Expectation, Scenario};
use crate::lang::printer::invariant_text;
use crate::lang::source_map::SourcePath;

/// Names expressions already give a meaning to (the roots of the run's context, a delivery's `body`, the fields
/// of an `expect response` check): none of them can name a value.
pub(super) const RESERVED_NAMES: &[&str] = &[
    "Shared", "Arena", "Event", "body", "status", "headers", "elapsed",
];

/// Errors in the scenario's `as` names: a name declared twice (two emits keep their own error, `duplicateExchange`),
/// a reserved name for a delivery or an action, `as` after `no delivery`, and an invariant that reads a name.
pub(super) fn check_names(scenario: &Scenario) -> Vec<AnalysisError> {
    let mut errors = Vec::new();
    let mut declared: BTreeMap<&str, (bool, Option<SourceLocation>)> = BTreeMap::new();
    let mut actions = Vec::new();
    for rule in all_rules(scenario) {
        for_each_action(rule, &mut |action, path| actions.push((action, path)));
    }
    let mut sites = Sites::default();
    let mut error = |kind, location, previous| {
        errors.push(AnalysisError {
            kind,
            location,
            previous,
        })
    };
    for (action, path) in actions {
        let at = sites.next(&scenario.source_map, path);
        let (name, emit, negated) = match action {
            Action::Emit(emit) => match &emit.exchange {
                Some(name) => (name.as_str(), true, false),
                None => continue,
            },
            Action::Expect {
                expectation:
                    Expectation::Delivery {
                        name: Some(name),
                        negated,
                        ..
                    },
                ..
            } => (name.as_str(), false, *negated),
            Action::Shell(shell) => (shell.name.as_str(), false, false),
            Action::Http(http) => (http.name.as_str(), false, false),
            _ => continue,
        };
        if negated {
            error(
                AnalysisErrorKind::NamedNoDelivery(name.to_owned()),
                at.clone(),
                None,
            );
        }
        // An emit's name keeps its earlier rules (guide 9.3: such a name hides a field in its response checks).
        if !emit && RESERVED_NAMES.contains(&name) {
            error(
                AnalysisErrorKind::ReservedName(name.to_owned()),
                at.clone(),
                None,
            );
        }
        match declared.get(name) {
            // Two emits: `duplicateExchange`, reported with the other name checks.
            Some((true, _)) if emit => {}
            Some((_, first)) => error(
                AnalysisErrorKind::DuplicateName(name.to_owned()),
                at,
                first.clone(),
            ),
            None => {
                declared.insert(name, (emit, at));
            }
        }
    }
    for invariant in &scenario.invariants {
        let path = SourcePath::Invariant(invariant_text(invariant));
        for expr in invariant_expressions(invariant) {
            for variable in variables(expr) {
                if declared.contains_key(variable.root()) {
                    error(
                        AnalysisErrorKind::NameInInvariant(variable.root().to_owned()),
                        scenario.source_map.get(&path).cloned(),
                        None,
                    );
                }
            }
        }
    }
    errors
}
