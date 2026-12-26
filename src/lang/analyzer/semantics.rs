// Copyright (c) 2026 the Sarita project authors

//! Name checks: every reference resolves, nothing is declared twice.

use std::collections::{BTreeMap, BTreeSet};

use super::declarations::Sites;
use super::expressions::check_expressions;
use super::walk::{RuleRef, all_rules, for_each_action};
use super::{AnalysisError, AnalysisErrorKind};
use crate::lang::SourceLocation;
use crate::lang::ast::{
    Action, ChaosFault, DeviceTarget, Endpoint, Expectation, NodePattern, Scenario, ShareTarget,
};

/// The implicit node that runs scenario rules.
pub(super) const COORDINATOR: &str = "Coordinator";

/// Every semantic error of `scenario`, in the order the Swift analyzer checks (it stops at the first).
pub fn check_semantics(scenario: &Scenario) -> Vec<AnalysisError> {
    let mut checker = Checker {
        scenario,
        errors: Vec::new(),
        nodes: BTreeSet::from([COORDINATOR.to_owned()]),
        node_sites: BTreeMap::new(),
        sites: Sites::default(),
        templates: BTreeSet::new(),
        barriers: BTreeSet::new(),
        exchanges: BTreeMap::new(),
    };
    checker.declarations();
    checker.actions();
    checker.errors.extend(super::names::check_names(scenario));
    checker.errors.extend(check_expressions(scenario));
    checker.errors
}

/// The state of one check: what is declared so far, and the errors found.
pub(super) struct Checker<'a> {
    pub(super) scenario: &'a Scenario,
    errors: Vec<AnalysisError>,
    /// Nodes, mock instances and cast actors declared so far.
    pub(super) nodes: BTreeSet<String>,
    /// Where each of `nodes` was declared (`None` for the implicit `Coordinator`).
    pub(super) node_sites: BTreeMap<String, Option<SourceLocation>>,
    /// The locations of declarations, in declaration order.
    pub(super) sites: Sites,
    /// Mock templates declared with a range (usable as `Name[*]`).
    pub(super) templates: BTreeSet<String>,
    pub(super) barriers: BTreeSet<String>,
    /// `as` names of emits, with where each was first used.
    exchanges: BTreeMap<String, Option<SourceLocation>>,
}

impl<'a> Checker<'a> {
    /// Records an error at `location`; `previous` is where the first of two declarations is.
    pub(super) fn report_at(
        &mut self,
        kind: AnalysisErrorKind,
        location: Option<SourceLocation>,
        previous: Option<SourceLocation>,
    ) {
        self.errors.push(AnalysisError {
            kind,
            location,
            previous,
        });
    }

    fn report(&mut self, kind: AnalysisErrorKind, at: Option<&SourceLocation>) {
        self.report_at(kind, at.cloned(), None);
    }

    pub(super) fn check_node(&mut self, node: &str, at: Option<&SourceLocation>) {
        if !self.nodes.contains(node) {
            self.report(AnalysisErrorKind::UndefinedNode(node.to_owned()), at);
        }
    }

    /// A node, or `Template[*]` for a mock template declared with a range.
    pub(super) fn check_endpoint(&mut self, endpoint: &Endpoint, at: Option<&SourceLocation>) {
        match endpoint {
            Endpoint::Node(node) => self.check_node(node, at),
            Endpoint::Template(name) if self.templates.contains(name) => {}
            Endpoint::Template(_) => {
                self.report(AnalysisErrorKind::UndefinedNode(endpoint.to_string()), at)
            }
        }
    }

    fn actions(&mut self) {
        let rules: Vec<RuleRef<'a>> = all_rules(self.scenario).collect();
        let mut actions = Vec::new();
        for rule in &rules {
            for_each_action(*rule, &mut |action, path| actions.push((action, path)));
        }
        // Each action with its own location: the actions of a rule declared twice share their paths.
        let scenario = self.scenario;
        let mut sites = Sites::default();
        let actions: Vec<(&Action, Option<SourceLocation>)> = actions
            .into_iter()
            .map(|(action, path)| (action, sites.next(&scenario.source_map, path)))
            .collect();
        for (action, at) in &actions {
            let Action::Emit(emit) = action else {
                continue;
            };
            let Some(exchange) = &emit.exchange else {
                continue;
            };
            match self.exchanges.get(exchange) {
                Some(first) => {
                    let first = first.clone();
                    let kind = AnalysisErrorKind::DuplicateExchange(exchange.clone());
                    self.report_at(kind, at.clone(), first);
                }
                None => {
                    self.exchanges.insert(exchange.clone(), at.clone());
                }
            }
        }
        for (action, at) in &actions {
            self.action(action, at.as_ref());
        }
    }

    fn action(&mut self, action: &Action, at: Option<&SourceLocation>) {
        match action {
            Action::Emit(emit) => {
                self.check_node(&emit.source, at);
                self.check_node(&emit.target, at);
            }
            Action::Share { destinations, .. } => {
                for destination in destinations {
                    if let ShareTarget::Node(node) = destination {
                        self.check_node(node, at);
                    }
                }
            }
            Action::Arrive { actor, barrier } => {
                self.check_node(actor, at);
                if !self.barriers.contains(barrier) {
                    let kind = AnalysisErrorKind::UndefinedBarrier {
                        barrier: barrier.clone(),
                        actor: actor.clone(),
                    };
                    self.report(kind, at);
                }
            }
            Action::Chaos(fault) => match fault {
                ChaosFault::Partition {
                    group_a, group_b, ..
                } => {
                    for node in group_a.iter().chain(group_b) {
                        self.check_node(node, at);
                    }
                }
                ChaosFault::Drop { target, .. }
                | ChaosFault::Crash { target, .. }
                | ChaosFault::Stop { target, .. }
                | ChaosFault::Start { target }
                | ChaosFault::Latency { target, .. } => {
                    self.check_node(target, at);
                }
                ChaosFault::Message(fault) => self.check_endpoint(&fault.target, at),
                ChaosFault::Disconnect { target, .. }
                | ChaosFault::Device {
                    target: DeviceTarget::Node(target),
                    ..
                } => {
                    self.check_endpoint(target, at);
                }
                ChaosFault::HealAll | ChaosFault::Device { .. } => {}
            },
            Action::Expect {
                expectation: Expectation::Delivery { patterns, .. },
                ..
            } => {
                for pattern in patterns {
                    for node in [&pattern.source, &pattern.target] {
                        if let NodePattern::Endpoint(endpoint) = node {
                            self.check_endpoint(endpoint, at);
                        }
                    }
                }
            }
            Action::Expect {
                expectation: Expectation::Response { exchange, .. },
                ..
            } => {
                if !self.exchanges.contains_key(exchange) {
                    self.report(AnalysisErrorKind::UndefinedExchange(exchange.clone()), at);
                }
            }
            // Nested actions are visited on their own.
            Action::After { .. }
            | Action::Scene(_)
            | Action::Assert { .. }
            | Action::Log(_)
            | Action::Shell(_)
            | Action::Http(_) => {}
            Action::Expect { .. } => {}
        }
    }
}
