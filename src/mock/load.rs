// Copyright (c) 2026 the Sarita project authors

//! Loading mock templates (rules and facts files) when a scenario is compiled, and the instances they declare.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sarita_arena_js::ScriptExports;
use sarita_stream::engine::KnowledgeBase;

use super::template::load_template;
use crate::contract::ApiContract;
use crate::lang::ast::{Endpoint, Mock, Properties};
use crate::value::Object;

/// Facts Arena owns: rules may read them, a facts file may not set them. In the guide's order, which is the order
/// a facts file is checked in.
pub const RESERVED_FACTS: [&str; 9] = [
    "state", "self", "arena", "start", "event", "request", "message", "timer", "response",
];

/// A loaded mock template: its compiled rules and seed facts, shared by all of its instances.
#[derive(Debug, Clone)]
pub struct MockTemplate {
    /// The declaration, with absolute paths.
    pub declaration: Mock,
    /// The compiled rules.
    pub rules: KnowledgeBase,
    /// The names of the rules, as declared.
    pub rule_names: Vec<String>,
    /// The top-level fields of the `facts` file.
    pub seed_facts: Object,
    /// The `tags` property as a map.
    pub tags: Properties,
    /// The JavaScript module: functions and handlers (`[script: …]`), or the machine the rules came from. It is
    /// loaded again in each run, once for all instances of the template (`SharedScript`); never across runs or
    /// threads.
    pub script: Option<ScriptSpec>,
    /// Rule → `file:line` of the `defineMachine` transition it was compiled from.
    pub rule_sources: BTreeMap<String, String>,
    /// The `contract` file: every request to and reply from the mock is checked against it.
    pub contract: Option<ApiContract>,
}

/// A mock's JavaScript module as loaded (and checked) when the scenario was compiled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptSpec {
    /// The module file.
    pub path: PathBuf,
    /// What it exports.
    pub exports: ScriptExports,
}

/// One mock instance: `Device3` is template `Device`, index 3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockInstance {
    /// The node name.
    pub name: String,
    /// The template's name.
    pub template: String,
    /// The instance number (1 for a single mock).
    pub index: u64,
}

/// A mock that could not be loaded: a failure at the mock's declaration when the run starts; the rest runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockLoadError {
    /// The template's name.
    pub mock: String,
    /// What went wrong.
    pub message: String,
}

/// The mocks of a compiled scenario.
#[derive(Debug, Clone, Default)]
pub struct MockPlan {
    /// Loaded templates by name.
    pub templates: BTreeMap<String, MockTemplate>,
    /// Every instance by name (the order of their `start` inputs), including those of templates that failed to load.
    pub instances: BTreeMap<String, MockInstance>,
    /// Templates that could not be loaded, in declaration order.
    pub load_errors: Vec<MockLoadError>,
}

impl MockPlan {
    /// Loads every template of `mocks`. Relative paths resolve against `base` (the current directory without one);
    /// the import resolver already makes them absolute.
    pub fn load(mocks: &[Mock], base: Option<&Path>) -> MockPlan {
        let mut plan = MockPlan::default();
        for mock in mocks {
            for (name, index) in mock.instances() {
                let template = mock.name.clone();
                plan.instances.insert(
                    name.clone(),
                    MockInstance {
                        name,
                        template,
                        index,
                    },
                );
            }
            match load_template(mock, base) {
                Ok(template) => {
                    plan.templates.insert(mock.name.clone(), template);
                }
                Err(message) => plan.load_errors.push(MockLoadError {
                    mock: mock.name.clone(),
                    message,
                }),
            }
        }
        plan
    }

    /// The template of instance `node`, if it is one.
    pub fn template_of(&self, node: &str) -> Option<&str> {
        self.instances.get(node).map(|i| i.template.as_str())
    }

    /// Whether `node` is `endpoint`: the node itself, or an instance of the template.
    pub fn matches(&self, endpoint: &Endpoint, node: &str) -> bool {
        match endpoint {
            Endpoint::Node(name) => name == node,
            Endpoint::Template(template) => self.template_of(node) == Some(template.as_str()),
        }
    }
}
