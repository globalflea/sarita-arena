// Copyright (c) 2026 the Sarita project authors

//! Declaration checks: nothing is declared twice, casts name declared roles, links and meshes name declared nodes.
//! Each error is located at the declaration at fault; a second declaration also names where the first one is.

use std::collections::BTreeMap;

use super::AnalysisErrorKind;
use super::semantics::{COORDINATOR, Checker};
use crate::lang::SourceLocation;
use crate::lang::source_map::{SourceMap, SourcePath};

/// Where each declaration is: asked for a path the n-th time, the n-th location recorded for it. The source map
/// keeps every location of a path in the order the merged scenario lists the declarations, so walking them in that
/// order pairs each with its own location.
#[derive(Debug, Default)]
pub(super) struct Sites {
    seen: BTreeMap<SourcePath, usize>,
}

impl Sites {
    /// The location of the next declaration of `path`.
    pub(super) fn next(&mut self, map: &SourceMap, path: SourcePath) -> Option<SourceLocation> {
        let all = map.all(&path);
        let seen = self.seen.entry(path).or_default();
        let location = all.get(*seen).cloned();
        *seen = seen.saturating_add(1);
        location
    }
}

/// Names declared so far, with where each was declared first.
type Declared = BTreeMap<String, Option<SourceLocation>>;

impl Checker<'_> {
    fn site(&mut self, path: SourcePath) -> Option<SourceLocation> {
        self.sites.next(&self.scenario.source_map, path)
    }

    /// Declares a node (or mock instance, or cast actor) at `at`; a name already declared is a duplicate.
    fn declare_node(&mut self, name: &str, at: Option<SourceLocation>) {
        match self.node_sites.get(name) {
            Some(first) => {
                let first = first.clone();
                let kind = AnalysisErrorKind::DuplicateNodeName(name.to_owned());
                self.report_at(kind, at, first);
            }
            None => {
                self.nodes.insert(name.to_owned());
                self.node_sites.insert(name.to_owned(), at);
            }
        }
    }

    /// Declares `name` in `declared` at `at`; when it is there already, reports `kind` at `at`, naming the first.
    fn declare_once(
        &mut self,
        declared: &mut Declared,
        name: &str,
        at: Option<SourceLocation>,
        kind: impl FnOnce() -> AnalysisErrorKind,
    ) -> bool {
        if let Some(first) = declared.get(name) {
            let first = first.clone();
            self.report_at(kind(), at, first);
            return false;
        }
        declared.insert(name.to_owned(), at);
        true
    }

    pub(super) fn declarations(&mut self) {
        self.node_sites.insert(COORDINATOR.to_owned(), None);
        let scenario = self.scenario;
        let topology = &scenario.topology;
        for node in &topology.nodes {
            let at = self.site(SourcePath::Node(node.name.clone()));
            if node.name != COORDINATOR {
                self.declare_node(&node.name, at);
            }
        }
        let mut mocks = Declared::new();
        for mock in &topology.mocks {
            let at = self.site(SourcePath::Mock(mock.name.clone()));
            let duplicate = || AnalysisErrorKind::DuplicateNodeName(mock.name.clone());
            if !self.declare_once(&mut mocks, &mock.name, at.clone(), duplicate) {
                continue;
            }
            if mock.range.is_some() {
                self.templates.insert(mock.name.clone());
            }
            for (instance, _) in mock.instances() {
                self.declare_node(&instance, at.clone());
            }
        }
        let mut roles = Declared::new();
        for role in &topology.roles {
            let at = self.site(SourcePath::Role(role.name.clone()));
            let duplicate = || AnalysisErrorKind::DuplicateRole(role.name.clone());
            self.declare_once(&mut roles, &role.name, at, duplicate);
            let mut rules = Declared::new();
            for rule in &role.rules {
                let at = self.site(SourcePath::rule(Some(&role.name), &rule.name));
                let duplicate =
                    || AnalysisErrorKind::DuplicateRule(format!("{}.{}", role.name, rule.name));
                self.declare_once(&mut rules, &rule.name, at, duplicate);
            }
        }
        let mut rules = Declared::new();
        for rule in &scenario.rules {
            let at = self.site(SourcePath::rule(None, &rule.name));
            let duplicate = || AnalysisErrorKind::DuplicateRule(rule.name.clone());
            self.declare_once(&mut rules, &rule.name, at, duplicate);
        }
        for cast in &topology.casts {
            let at = self.site(SourcePath::Cast(cast.actor.clone()));
            if self.nodes.contains(&cast.actor) {
                self.declare_node(&cast.actor, at);
            } else if !roles.contains_key(&cast.role) {
                let kind = AnalysisErrorKind::UndefinedRole {
                    role: cast.role.clone(),
                    actor: cast.actor.clone(),
                };
                self.report_at(kind, at, None);
            } else {
                self.declare_node(&cast.actor, at);
            }
        }
        for link in &topology.links {
            let at = self.site(SourcePath::link(&link.a, &link.b));
            for endpoint in [&link.a, &link.b] {
                self.check_endpoint(endpoint, at.as_ref());
            }
        }
        for mesh in &topology.meshes {
            let at = self.site(SourcePath::mesh(&mesh.nodes));
            for member in &mesh.nodes {
                self.check_node(member, at.as_ref());
            }
        }
        self.barrier_declarations();
    }

    fn barrier_declarations(&mut self) {
        let mut barriers = Declared::new();
        let scenario = self.scenario;
        for barrier in &scenario.barriers {
            let at = self.site(SourcePath::Barrier(barrier.name.clone()));
            let duplicate = || AnalysisErrorKind::DuplicateBarrier(barrier.name.clone());
            if !self.declare_once(&mut barriers, &barrier.name, at.clone(), duplicate) {
                continue;
            }
            self.barriers.insert(barrier.name.clone());
            if barrier.participants.is_empty() {
                let kind = AnalysisErrorKind::EmptyBarrier(barrier.name.clone());
                self.report_at(kind, at.clone(), None);
            }
            for participant in &barrier.participants {
                if !self.nodes.contains(participant) {
                    let kind = AnalysisErrorKind::InvalidBarrierParticipant {
                        participant: participant.clone(),
                        barrier: barrier.name.clone(),
                    };
                    self.report_at(kind, at.clone(), None);
                }
            }
        }
    }
}
