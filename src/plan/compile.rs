// Copyright (c) 2026 the Sarita project authors

//! Compiling a scenario into a [`Plan`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use sarita_sim::{LinkProperties, VirtualMesh};
use thiserror::Error;

use super::{
    BarrierSpec, COORDINATOR, DeclaredLink, Links, Plan, RolePlan, by_priority, is_event_rule,
};
use crate::VirtualTime;
use crate::lang::ast::{Endpoint, Expr, Trigger};
use crate::lang::{Scenario, SourceLocation};
use crate::mock::MockPlan;

/// Options of the compiler.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CompileOptions {
    /// The loss of every link that does not write one (exploration's `--assume-loss`); `None` is 0.
    pub assumed_loss: Option<f64>,
    /// Where relative mock file paths are taken from (the current directory when `None`); the import resolver
    /// already makes them absolute.
    pub base_directory: Option<PathBuf>,
}

/// A scenario that cannot be compiled, with the location of the element at fault when it is known.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{}{kind}", location.as_ref().map(|l| format!("{l}: ")).unwrap_or_default())]
pub struct CompileError {
    /// What is wrong.
    pub kind: CompileErrorKind,
    /// Where.
    pub location: Option<SourceLocation>,
}

/// Why a scenario cannot be compiled. Since stages 12 and 13 (JavaScript mocks, contracts) every analyzed
/// scenario compiles (a mock that cannot be loaded fails the run at its declaration); the type stays for the
/// features of later stages (environments, stage 14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileErrorKind {}

impl std::fmt::Display for CompileErrorKind {
    fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {}
    }
}

impl std::error::Error for CompileErrorKind {}

/// Compiles `scenario` with default options.
pub fn compile(scenario: &Scenario) -> Result<Plan, CompileError> {
    compile_with(scenario, &CompileOptions::default())
}

/// Compiles `scenario` and loads its mock templates (a mock that cannot be loaded is not a compile error: the run
/// reports it at the mock's declaration).
///
/// # Errors
/// None at present (see [`CompileErrorKind`]).
pub fn compile_with(scenario: &Scenario, options: &CompileOptions) -> Result<Plan, CompileError> {
    let unwritten_loss = options.assumed_loss.unwrap_or(0.0);
    let micros = |us: u64| VirtualTime::from_ticks(us.saturating_mul(1_000));
    let mut mesh = VirtualMesh::new(LinkProperties::new(
        micros(1_000),
        VirtualTime::ZERO,
        unwritten_loss,
    ));
    // Meshes first, so explicit links override mesh defaults for the same pair.
    for declared in &scenario.topology.meshes {
        let link = LinkProperties::new(
            declared.latency.to_virtual_time(),
            declared.jitter.to_virtual_time(),
            unwritten_loss,
        );
        for (i, a) in declared.nodes.iter().enumerate() {
            for b in declared.nodes.iter().skip(i.saturating_add(1)) {
                mesh.set_bidirectional_link(a, b, link);
            }
        }
    }
    let mut declared = Vec::new();
    for link in &scenario.topology.links {
        let properties = LinkProperties::new(
            link.latency.to_virtual_time(),
            link.jitter.to_virtual_time(),
            link.loss.unwrap_or(unwritten_loss),
        );
        if let (Endpoint::Node(a), Endpoint::Node(b)) = (&link.a, &link.b) {
            mesh.set_bidirectional_link(a, b, properties);
        }
        declared.push(DeclaredLink {
            a: link.a.clone(),
            b: link.b.clone(),
            properties,
        });
    }
    // Only templates need the declared list; without one, the mesh alone answers.
    let templated = declared.iter().any(|l| {
        matches!(
            (&l.a, &l.b),
            (Endpoint::Template(_), _) | (_, Endpoint::Template(_))
        )
    });
    if !templated {
        declared.clear();
    }
    let mocks = MockPlan::load(&scenario.topology.mocks, options.base_directory.as_deref());

    let roles: Vec<RolePlan> = scenario
        .topology
        .roles
        .iter()
        .map(|role| RolePlan {
            name: role.name.clone(),
            rules: role.rules.clone(),
            order: by_priority(role.rules.iter().enumerate()),
        })
        .collect();
    let mut casts = BTreeMap::new();
    for cast in &scenario.topology.casts {
        // The last role of that name, as Swift's lookup table keeps it.
        if let Some(index) = roles.iter().rposition(|r| r.name == cast.role) {
            casts.insert(cast.actor.clone(), index);
        }
    }

    let rules = &scenario.rules;
    let condition_rules = by_priority(
        rules
            .iter()
            .enumerate()
            .filter(|(_, r)| matches!(r.trigger, Trigger::When(_)) && !is_event_rule(r)),
    );
    let event_rules = by_priority(rules.iter().enumerate().filter(|(_, r)| is_event_rule(r)));
    let timed_rules = by_priority(
        rules
            .iter()
            .enumerate()
            .filter(|(_, r)| !matches!(r.trigger, Trigger::When(_))),
    );
    let time_conditions = condition_rules
        .iter()
        .filter_map(|&i| rules.get(i))
        .any(|rule| reads_root(super::rule_condition(rule), "Arena"));

    let mut node_names: BTreeSet<String> = BTreeSet::from([COORDINATOR.to_owned()]);
    node_names.extend(scenario.topology.nodes.iter().map(|n| n.name.clone()));
    node_names.extend(scenario.topology.casts.iter().map(|c| c.actor.clone()));
    node_names.extend(mocks.instances.keys().cloned());

    let mut plan = Plan {
        name: scenario.name.clone(),
        documentation: scenario.documentation.clone(),
        links: Links { mesh, declared },
        rules: rules.clone(),
        roles,
        casts,
        condition_rules,
        event_rules,
        timed_rules,
        barriers: scenario
            .barriers
            .iter()
            .map(|b| BarrierSpec {
                name: b.name.clone(),
                participants: b.participants.clone(),
                timeout: b.timeout.to_virtual_time(),
                documentation: b.documentation.clone(),
            })
            .collect(),
        invariants: scenario.invariants.clone(),
        source_map: scenario.source_map.clone(),
        node_names,
        mocks,
        time_conditions,
        names: BTreeMap::new(),
    };
    plan.names = super::names::declared(&plan);
    Ok(plan)
}

/// Whether `expr` reads a path starting at `root`.
fn reads_root(expr: &Expr, root: &str) -> bool {
    match expr {
        Expr::Variable(path) | Expr::TypeCheck { path, .. } => path.root() == root,
        Expr::Binary { left, right, .. } => reads_root(left, root) || reads_root(right, root),
        Expr::Unary { operand, .. } => reads_root(operand, root),
        Expr::Object(fields) => fields.values().any(|e| reads_root(e, root)),
        Expr::Array(items)
        | Expr::Call {
            arguments: items, ..
        } => items.iter().any(|e| reads_root(e, root)),
        Expr::Literal(_) | Expr::Duration(_) => false,
    }
}
