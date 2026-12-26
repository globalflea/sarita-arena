// Copyright (c) 2026 the Sarita project authors

//! The static analyzer: checks a merged scenario before it runs.
//!
//! **Errors** stop the load: names that are declared twice or never declared, and expressions that can never be
//! right (an unknown function, a type name no value has, a `matches` pattern that does not compile). **Warnings**
//! are legal but almost certainly wrong: reads of `Shared[...]` that nothing writes, and barrier `validate:`
//! guards, which no runner evaluates.

mod declarations;
mod expressions;
mod names;
mod semantics;
mod shared;
mod walk;

use std::fmt;

use thiserror::Error;

pub use semantics::check_semantics;
pub use shared::{Warning, WarningKind, shared_warnings};

use super::SourcePath;

use super::SourceLocation;
use super::ast::Scenario;

/// A semantic error, with the location of the element at fault when it is known.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub struct AnalysisError {
    /// What is wrong.
    pub kind: AnalysisErrorKind,
    /// Where: the declaration, rule, action, barrier, mock or invariant concerned (for a name declared twice, the
    /// second declaration), when the source map knows it.
    pub location: Option<SourceLocation>,
    /// For a name declared twice: where the first declaration is.
    pub previous: Option<SourceLocation>,
}

impl fmt::Display for AnalysisError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(location) = &self.location {
            write!(f, "{location}: ")?;
        }
        write!(f, "{}", self.kind)?;
        if let Some(previous) = &self.previous {
            write!(f, " (first declared at {previous})")?;
        }
        Ok(())
    }
}

/// The kinds of semantic error. Each message starts with the Swift error's name, which the guide uses.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AnalysisErrorKind {
    /// A node, mock, mock instance or cast actor declared twice.
    #[error("duplicateNodeName: '{0}' is declared more than once")]
    DuplicateNodeName(String),
    /// A cast names a role that does not exist.
    #[error("undefinedRole: '{actor}' plays '{role}', which is not declared")]
    UndefinedRole {
        /// The role named.
        role: String,
        /// The cast actor.
        actor: String,
    },
    /// A link, mesh, emit, share, arrive, fault or expectation names an unknown node or template.
    #[error("undefinedNode: '{0}' is not a declared node")]
    UndefinedNode(String),
    /// A barrier lists an unknown participant.
    #[error(
        "invalidBarrierParticipant: '{participant}' in barrier '{barrier}' is not a declared node"
    )]
    InvalidBarrierParticipant {
        /// The participant.
        participant: String,
        /// The barrier.
        barrier: String,
    },
    /// A barrier lists no participants.
    #[error("emptyBarrier: barrier '{0}' has no participants")]
    EmptyBarrier(String),
    /// Two barriers share a name.
    #[error("duplicateBarrier: barrier '{0}' is declared more than once")]
    DuplicateBarrier(String),
    /// `arrive` names an unknown barrier.
    #[error("undefinedBarrier: '{actor}' arrives at '{barrier}', which is not declared")]
    UndefinedBarrier {
        /// The barrier named.
        barrier: String,
        /// The arriving node.
        actor: String,
    },
    /// Two rules (or two rules of one role, shown `Role.Rule`) share a name.
    #[error("duplicateRule: rule '{0}' is declared more than once")]
    DuplicateRule(String),
    /// Two roles share a name.
    #[error("duplicateRole: role '{0}' is declared more than once")]
    DuplicateRole(String),
    /// `expect response x` without any `emit … as x`.
    #[error("undefinedExchange: no 'emit … as {0}'")]
    UndefinedExchange(String),
    /// Two emits use the same `as` name.
    #[error("duplicateExchange: 'as {0}' is used by more than one emit")]
    DuplicateExchange(String),
    /// An `as` name used twice by a delivery, a `shell` or `http` action, or one of those and an emit.
    #[error("duplicateName: '{0}' is declared more than once")]
    DuplicateName(String),
    /// An `as` name that expressions already use (`body`, `Shared`, …).
    #[error("reservedName: '{0}' cannot name a value: expressions already give it a meaning")]
    ReservedName(String),
    /// `no delivery … as name`.
    #[error(
        "namedNoDelivery: 'as {0}' after 'no delivery': a delivery that must not happen cannot be named"
    )]
    NamedNoDelivery(String),
    /// An invariant reading a named value.
    #[error(
        "nameInInvariant: an invariant reads '{0}', a named value; named values are read by rules and checks, not by \
         invariants"
    )]
    NameInInvariant(String),
    /// A call of a function that does not exist (the only function is `math.abs`).
    #[error("unknownFunction: '{0}' is not a function (scenario expressions have only math.abs)")]
    UnknownFunction(String),
    /// A call with the wrong number of arguments.
    #[error("wrongArgumentCount: '{name}' takes {expected} argument(s), not {found}")]
    WrongArgumentCount {
        /// The function.
        name: String,
        /// How many it takes.
        expected: usize,
        /// How many were given.
        found: usize,
    },
    /// `is` followed by a word that is not a type (`string`, `number`, `integer`, `real`, `boolean`, `array`,
    /// `object`); such a check is always false.
    #[error("unknownType: '{0}' is not a type")]
    UnknownType(String),
    /// A literal `matches` pattern that is not a valid regular expression; such a match is always false.
    #[error("invalidPattern: {pattern:?} is not a valid regular expression: {reason}")]
    InvalidPattern {
        /// The pattern.
        pattern: String,
        /// Why it does not compile.
        reason: String,
    },
}

/// Every semantic error found in a scenario (never empty).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub struct AnalysisErrors(pub Vec<AnalysisError>);

impl fmt::Display for AnalysisErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, error) in self.0.iter().enumerate() {
            if i > 0 {
                writeln!(f)?;
            }
            write!(f, "{error}")?;
        }
        Ok(())
    }
}

/// Checks a merged scenario: every error found (in the order the Swift analyzer would meet them), or else the
/// warnings.
pub fn analyze(scenario: &Scenario) -> Result<Vec<Warning>, AnalysisErrors> {
    let errors = check_semantics(scenario);
    if errors.is_empty() {
        let mut warnings = shared_warnings(scenario);
        warnings.extend(barrier_guard_warnings(scenario));
        Ok(warnings)
    } else {
        Err(AnalysisErrors(errors))
    }
}

/// A warning for each barrier with a `validate:` guard: the guard is parsed but never evaluated.
pub fn barrier_guard_warnings(scenario: &Scenario) -> Vec<Warning> {
    scenario
        .barriers
        .iter()
        .filter(|barrier| barrier.guard.is_some())
        .map(|barrier| {
            let path = SourcePath::Barrier(barrier.name.clone());
            Warning {
                kind: WarningKind::BarrierGuardIgnored {
                    barrier: barrier.name.clone(),
                },
                location: scenario.source_map.get(&path).cloned(),
                path,
            }
        })
        .collect()
}
