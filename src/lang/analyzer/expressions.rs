// Copyright (c) 2026 the Sarita project authors

//! Expressions that can never be right: unknown functions, unknown types, patterns that do not compile.

use super::walk::{action_expressions, all_rules, for_each_action};
use super::{AnalysisError, AnalysisErrorKind};
use crate::expr::{FUNCTIONS, compile_pattern};
use crate::lang::ast::{BinaryOp, Expr, Invariant, Literal, Scenario, TypeName};
use crate::lang::printer::invariant_text;
use crate::lang::source_map::SourcePath;

/// Errors in every expression of `scenario`: rule conditions, action expressions (delivery `where` conditions
/// included), barrier guards and invariants.
pub(super) fn check_expressions(scenario: &Scenario) -> Vec<AnalysisError> {
    let mut found: Vec<(AnalysisErrorKind, SourcePath)> = Vec::new();
    for rule in all_rules(scenario) {
        if let Some(condition) = rule.rule.trigger.condition() {
            check(condition, &mut |kind| found.push((kind, rule.path())));
        }
        for_each_action(rule, &mut |action, path| {
            for expr in action_expressions(action, true) {
                check(expr, &mut |kind| found.push((kind, path.clone())));
            }
        });
    }
    for barrier in &scenario.barriers {
        if let Some(guard) = &barrier.guard {
            check(guard, &mut |kind| {
                found.push((kind, SourcePath::Barrier(barrier.name.clone())))
            });
        }
    }
    for invariant in &scenario.invariants {
        let path = SourcePath::Invariant(invariant_text(invariant));
        for expr in invariant_expressions(invariant) {
            check(expr, &mut |kind| found.push((kind, path.clone())));
        }
    }
    found
        .into_iter()
        .map(|(kind, path)| AnalysisError {
            kind,
            location: scenario.source_map.get(&path).cloned(),
            previous: None,
        })
        .collect()
}

/// The expressions of an invariant, nested `scoped` members included.
pub(super) fn invariant_expressions(invariant: &Invariant) -> Vec<&Expr> {
    match invariant {
        Invariant::Documented { invariant, .. } => invariant_expressions(invariant),
        Invariant::Always(condition) | Invariant::Eventually { condition, .. } => vec![condition],
        Invariant::Response {
            trigger, response, ..
        } => vec![trigger, response],
        Invariant::Scoped { invariants, .. } => {
            invariants.iter().flat_map(invariant_expressions).collect()
        }
    }
}

fn check(expr: &Expr, report: &mut impl FnMut(AnalysisErrorKind)) {
    match expr {
        Expr::Call { name, arguments } => {
            let lowered = name.to_lowercase();
            match FUNCTIONS.iter().find(|(known, _)| *known == lowered) {
                None => report(AnalysisErrorKind::UnknownFunction(name.clone())),
                Some((_, arity)) if *arity != arguments.len() => {
                    report(AnalysisErrorKind::WrongArgumentCount {
                        name: name.clone(),
                        expected: *arity,
                        found: arguments.len(),
                    })
                }
                Some(_) => {}
            }
            arguments
                .iter()
                .for_each(|argument| check(argument, report));
        }
        Expr::TypeCheck {
            type_name: TypeName::Unknown(word),
            ..
        } => report(AnalysisErrorKind::UnknownType(word.clone())),
        Expr::Binary { op, left, right } => {
            if *op == BinaryOp::Matches
                && let Expr::Literal(Literal::String(pattern)) = right.as_ref()
                && let Err(reason) = compile_pattern(pattern)
            {
                report(AnalysisErrorKind::InvalidPattern {
                    pattern: pattern.clone(),
                    reason,
                });
            }
            check(left, report);
            check(right, report);
        }
        Expr::Unary { operand, .. } => check(operand, report),
        Expr::Object(fields) => fields.values().for_each(|value| check(value, report)),
        Expr::Array(items) => items.iter().for_each(|item| check(item, report)),
        Expr::TypeCheck { .. } | Expr::Variable(_) | Expr::Literal(_) | Expr::Duration(_) => {}
    }
}
