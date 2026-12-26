// Copyright (c) 2026 the Sarita project authors

//! Warnings for reads of `Shared[...]` that can never see a value.
//!
//! A `share` is stored under the node running the rule: `Coordinator` for scenario rules, the cast node for role
//! rules. Reading `Shared["X"]` when no share runs as `X`, or `Shared["X"].key` when every share running as `X`
//! writes a literal object without `key`, is almost certainly a mistake.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::expressions::invariant_expressions;
use super::semantics::COORDINATOR;
use super::walk::{action_expressions, all_rules, for_each_action};
use crate::lang::SourceLocation;
use crate::lang::ast::{Action, Expr, Scenario, ShareTarget};
use crate::lang::printer::invariant_text;
use crate::lang::source_map::SourcePath;
use crate::value::PathSegment;

/// Something legal but probably wrong. Warnings never stop a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    /// What is wrong.
    pub kind: WarningKind,
    /// Where: the rule (`rule:Check`, `role:Sensor/rule:Seen`) or invariant with the read, or the barrier.
    pub path: SourcePath,
    /// The location of that rule or invariant.
    pub location: Option<SourceLocation>,
}

/// The kinds of warning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WarningKind {
    /// `Shared["node"]` is read, but no `share` runs as `node`.
    SharedNodeNeverWritten {
        /// The node read.
        node: String,
        /// Every node some share runs as, sorted.
        writers: Vec<String>,
        /// The nodes whose shares name `node` after `to` (where the value really is), sorted.
        stored_under: Vec<String>,
    },
    /// `Shared["node"].key` is read, but every share running as `node` writes a literal object without `key`.
    SharedKeyNeverWritten {
        /// The node read.
        node: String,
        /// The key read.
        key: String,
        /// The keys that are written, sorted.
        written: Vec<String>,
    },
    /// A barrier has a `validate:` guard. Swift parses it but no runner evaluates it, and neither does this one:
    /// the guard has no effect.
    BarrierGuardIgnored {
        /// The barrier.
        barrier: String,
    },
}

impl fmt::Display for Warning {
    /// The Swift message, word for word.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(location) = &self.location {
            write!(f, "{location}: ")?;
        }
        let path = &self.path;
        match &self.kind {
            WarningKind::SharedNodeNeverWritten {
                node,
                writers,
                stored_under,
            } => {
                write!(
                    f,
                    "warning: Shared[\"{node}\"] is read in {path}, but nothing is ever shared under {node}"
                )?;
                if !stored_under.is_empty() {
                    let under: Vec<String> = stored_under
                        .iter()
                        .map(|n| format!("Shared[\"{n}\"]"))
                        .collect();
                    return write!(
                        f,
                        ". 'share … to [{node}]' stores under the node running the rule, not under {node}: read {}.",
                        under.join(" or ")
                    );
                }
                let who = if writers.is_empty() {
                    "no rule shares anything".to_owned()
                } else {
                    format!("values are shared only under {}", writers.join(", "))
                };
                write!(
                    f,
                    " ({who}). A share is stored under the node running the rule: Coordinator for scenario rules, \
                     the cast node for role rules."
                )
            }
            WarningKind::SharedKeyNeverWritten { node, key, written } => write!(
                f,
                "warning: Shared[\"{node}\"].{key} is read in {path}, but no share running as {node} writes '{key}' \
                 (it writes: {}).",
                written.join(", ")
            ),
            WarningKind::BarrierGuardIgnored { barrier } => write!(
                f,
                "warning: barrier '{barrier}' has a 'validate:' guard, which is never evaluated: it has no effect \
                 on when the barrier is satisfied."
            ),
        }
    }
}

/// Node → keys written there (`None` when some share's payload is not a literal object or scalar).
type Writes = BTreeMap<String, Option<BTreeSet<String>>>;

/// Reads of `Shared[...]` that can never see a value, without duplicates, in the order they are written: scenario
/// rules, role rules, invariants. Reads in delivery `where` conditions are included (the Swift version misses them).
pub fn shared_warnings(scenario: &Scenario) -> Vec<Warning> {
    let (writes, named) = shared_writes(scenario);
    let mut warnings: Vec<Warning> = Vec::new();
    for read in shared_reads(scenario) {
        let kind = match writes.get(&read.node) {
            None => WarningKind::SharedNodeNeverWritten {
                stored_under: named
                    .get(&read.node)
                    .map(|s| s.iter().cloned().collect())
                    .unwrap_or_default(),
                writers: writes.keys().cloned().collect(),
                node: read.node,
            },
            Some(Some(keys)) => match read.key {
                Some(key) if !keys.contains(&key) => WarningKind::SharedKeyNeverWritten {
                    node: read.node,
                    key,
                    written: keys.iter().cloned().collect(),
                },
                _ => continue,
            },
            Some(None) => continue,
        };
        let warning = Warning {
            location: scenario.source_map.get(&read.path).cloned(),
            path: read.path,
            kind,
        };
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
    warnings
}

fn shared_writes(scenario: &Scenario) -> (Writes, BTreeMap<String, BTreeSet<String>>) {
    let mut writes = Writes::new();
    let mut named: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut add = |node: &str, payload: &Expr, destinations: &[ShareTarget]| {
        for destination in destinations {
            if let ShareTarget::Node(target) = destination
                && target != node
            {
                named
                    .entry(target.clone())
                    .or_default()
                    .insert(node.to_owned());
            }
        }
        let keys = match payload {
            Expr::Object(fields) => Some(fields.keys().cloned().collect()),
            Expr::Literal(_) | Expr::Array(_) | Expr::Duration(_) | Expr::TypeCheck { .. } => {
                Some(BTreeSet::from(["value".to_owned()]))
            }
            Expr::Variable(_) | Expr::Binary { .. } | Expr::Unary { .. } | Expr::Call { .. } => {
                None
            }
        };
        let entry = writes
            .entry(node.to_owned())
            .or_insert_with(|| Some(BTreeSet::new()));
        match (entry.as_mut(), keys) {
            (Some(known), Some(new)) => known.extend(new),
            _ => *entry = None,
        }
    };
    for rule in all_rules(scenario) {
        let mut shares = Vec::new();
        for_each_action(rule, &mut |action, _| {
            if let Action::Share {
                payload,
                destinations,
            } = action
            {
                shares.push((payload, destinations));
            }
        });
        let runners: Vec<&str> = match rule.role {
            None => vec![COORDINATOR],
            Some(role) => scenario
                .topology
                .casts
                .iter()
                .filter(|cast| cast.role == role)
                .map(|cast| cast.actor.as_str())
                .collect(),
        };
        for runner in runners {
            for (payload, destinations) in &shares {
                add(runner, payload, destinations);
            }
        }
    }
    (writes, named)
}

struct SharedRead {
    node: String,
    key: Option<String>,
    path: SourcePath,
}

fn shared_reads(scenario: &Scenario) -> Vec<SharedRead> {
    let mut reads = Vec::new();
    for rule in all_rules(scenario) {
        let path = rule.path();
        if let Some(condition) = rule.rule.trigger.condition() {
            collect(condition, &path, &mut reads);
        }
        for_each_action(rule, &mut |action, _| {
            for expr in action_expressions(action, true) {
                collect(expr, &path, &mut reads);
            }
        });
    }
    for invariant in &scenario.invariants {
        let path = SourcePath::Invariant(invariant_text(invariant));
        for expr in invariant_expressions(invariant) {
            collect(expr, &path, &mut reads);
        }
    }
    reads
}

fn collect(expr: &Expr, path: &SourcePath, reads: &mut Vec<SharedRead>) {
    match expr {
        Expr::Variable(var) | Expr::TypeCheck { path: var, .. } => {
            if var.root() != "Shared" {
                return;
            }
            let Some(PathSegment::Key(node)) = var.rest().first() else {
                return;
            };
            let key = match var.rest().get(1) {
                Some(PathSegment::Key(key)) => Some(key.clone()),
                _ => None,
            };
            reads.push(SharedRead {
                node: node.clone(),
                key,
                path: path.clone(),
            });
        }
        Expr::Binary { left, right, .. } => {
            collect(left, path, reads);
            collect(right, path, reads);
        }
        Expr::Unary { operand, .. } => collect(operand, path, reads),
        Expr::Object(fields) => fields
            .values()
            .for_each(|value| collect(value, path, reads)),
        Expr::Array(items)
        | Expr::Call {
            arguments: items, ..
        } => items.iter().for_each(|item| collect(item, path, reads)),
        Expr::Literal(_) | Expr::Duration(_) => {}
    }
}
