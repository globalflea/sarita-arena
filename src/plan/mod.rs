// Copyright (c) 2026 the Sarita project authors

//! The compiler from a scenario's syntax tree to an immutable run plan.
//!
//! A [`Plan`] holds everything a run reads and nothing a run changes: the links, the rules sorted as the run loop
//! takes them, the roles cast to nodes, barriers, invariants, the loaded mock templates and the source map. Runs
//! borrow it, so one plan can run any number of times with identical results.

mod compile;
mod documentation;
mod links;
mod names;

pub use compile::{CompileError, CompileErrorKind, CompileOptions, compile, compile_with};
pub use links::{DeclaredLink, Links};
pub use names::{NameDecl, NameKind};
/// The network model a plan's links are compiled into.
pub use sarita_sim::{LinkProperties, Routing, VirtualMesh};

use std::collections::{BTreeMap, BTreeSet};

use sarita_sim::{ChoiceError, ChoiceOracle};

use crate::mock::MockPlan;

use crate::VirtualTime;
use crate::lang::ast::{Expr, Rule, Trigger};
use crate::lang::{Invariant, SourceMap, SourcePath};

/// The node every scenario has: scenario-level rules act as `Coordinator`.
pub const COORDINATOR: &str = "Coordinator";

/// Which rule: a scenario rule or a rule of a role, by position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleId {
    /// The scenario rule at this position.
    Scenario(usize),
    /// Rule `rule` of role `role`.
    Role {
        /// The role's position.
        role: usize,
        /// The rule's position in the role.
        rule: usize,
    },
}

/// A role with its rules in firing order.
#[derive(Debug, Clone, PartialEq)]
pub struct RolePlan {
    /// The role's name.
    pub name: String,
    /// The role's rules, as declared.
    pub rules: Vec<Rule>,
    /// Positions in `rules`, by priority (salience descending, then name).
    pub order: Vec<usize>,
}

/// A barrier: who must arrive, and by when (measured from the start of the run).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarrierSpec {
    /// The barrier's name.
    pub name: String,
    /// The participants, as written.
    pub participants: Vec<String>,
    /// The deadline.
    pub timeout: VirtualTime,
    /// The documentation comment before it.
    pub documentation: Option<String>,
}

/// The compiled scenario. See the module documentation.
#[derive(Debug, Clone)]
pub struct Plan {
    /// The scenario's name.
    pub name: String,
    /// The scenario's documentation comment.
    pub documentation: Option<String>,
    /// Links: latency, jitter, loss.
    pub links: Links,
    /// Scenario rules as declared.
    pub rules: Vec<Rule>,
    /// Roles as declared, with their rules in firing order.
    pub roles: Vec<RolePlan>,
    /// Node → the role it plays (the last `cast` of a node wins, as in Swift).
    pub casts: BTreeMap<String, usize>,
    /// `when` rules without `Event`, by priority: edge-triggered after each round of an instant.
    pub condition_rules: Vec<usize>,
    /// `when` rules reading `Event`, by priority: run for each delivery.
    pub event_rules: Vec<usize>,
    /// `at` and `every` rules, by priority: scheduled when the run starts.
    pub timed_rules: Vec<usize>,
    /// Barrier declarations, in order.
    pub barriers: Vec<BarrierSpec>,
    /// The members of the `invariants` blocks.
    pub invariants: Vec<Invariant>,
    /// Where rules, actions, barriers and invariants are written.
    pub source_map: SourceMap,
    /// Every node a message can be sent to: nodes, cast actors, mock instances and `Coordinator`.
    pub node_names: BTreeSet<String>,
    /// The mock templates (loaded when compiling) and their instances.
    pub mocks: MockPlan,
    /// Some condition rule reads `Arena`, so its truth can change while nothing happens: the run loop then
    /// evaluates conditions every tick.
    pub time_conditions: bool,
    /// The named values (`as name`) and where each is declared.
    pub names: BTreeMap<String, NameDecl>,
}

impl Plan {
    /// Routes a message from `from` to `to` sent at `sent_at` over the plan's links (no faults).
    pub fn route(
        &self,
        from: &str,
        to: &str,
        sent_at: crate::VirtualTime,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<Routing, ChoiceError> {
        self.links.route(&self.mocks, from, to, sent_at, oracle)
    }

    /// The rule `id` refers to.
    pub fn rule(&self, id: RuleId) -> Option<&Rule> {
        match id {
            RuleId::Scenario(i) => self.rules.get(i),
            RuleId::Role { role, rule } => self.roles.get(role)?.rules.get(rule),
        }
    }

    /// The source path of rule `id` (`rule:R` or `role:Role/rule:R`).
    pub fn rule_path(&self, id: RuleId) -> Option<SourcePath> {
        let rule = self.rule(id)?;
        let role = match id {
            RuleId::Scenario(_) => None,
            RuleId::Role { role, .. } => Some(self.roles.get(role)?.name.as_str()),
        };
        Some(SourcePath::rule(role, &rule.name))
    }

    /// The label of rule `id` in failures: `R`, or `Role.R` for a role's rule.
    pub fn rule_label(&self, id: RuleId) -> String {
        match (id, self.rule(id)) {
            (RuleId::Scenario(_), Some(rule)) => rule.name.clone(),
            (RuleId::Role { role, .. }, Some(rule)) => {
                let role = self.roles.get(role).map_or("", |r| r.name.as_str());
                format!("{role}.{}", rule.name)
            }
            (_, None) => String::new(),
        }
    }
}

/// The condition of a rule as the run loop evaluates it: the `when` condition, or an `at`/`every` guard (`true`
/// when there is none).
pub fn rule_condition(rule: &Rule) -> &Expr {
    static ALWAYS: Expr = Expr::TRUE;
    rule.trigger.condition().unwrap_or(&ALWAYS)
}

/// Positions of `rules` in firing order: salience descending, then name ascending.
pub(crate) fn by_priority<'r>(rules: impl Iterator<Item = (usize, &'r Rule)>) -> Vec<usize> {
    let mut indexed: Vec<(usize, &Rule)> = rules.collect();
    indexed.sort_by(|(_, a), (_, b)| {
        b.salience
            .cmp(&a.salience)
            .then_with(|| a.name.cmp(&b.name))
    });
    indexed.into_iter().map(|(i, _)| i).collect()
}

/// Whether a rule's trigger is a `when` condition reading `Event`.
pub(crate) fn is_event_rule(rule: &Rule) -> bool {
    matches!(&rule.trigger, Trigger::When(condition) if condition.references_event())
}
