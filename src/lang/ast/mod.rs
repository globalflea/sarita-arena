// Copyright (c) 2026 the Sarita project authors

//! The syntax tree of `.arena` files: scenarios (and the fragments they import), environments and suites.

mod action;
mod documentation;
mod environment;
mod expr;
mod fault;
mod suite;
mod topology;

pub use action::{
    Action, DeliveryPattern, Emit, ExpectCount, Expectation, HttpAction, NodePattern, ShareTarget,
    ShellAction,
};
pub use environment::{Component, ComponentKind, Environment, TlsBlock};
pub use expr::{BinaryOp, Expr, Literal, TypeName, UnaryOp, VarPath};
pub use fault::{ChaosFault, DeviceTarget, Direction, MessageFault, MessageFaultKind};
pub use suite::{Hook, HookPhase, Suite};
pub use topology::{Cast, Endpoint, Link, Mesh, Mock, MockRange, Node, Properties, Role, Topology};

use super::Duration;
use super::source_map::SourceMap;

/// The agenda of a rule that names none.
pub const DEFAULT_AGENDA: &str = "MAIN";

/// A parsed scenario file, or a fragment (a file without a `scenario` block, meant to be imported).
///
/// Equality ignores the source map: two scenarios with the same content are equal wherever they were written.
#[derive(Debug, Clone, Default)]
pub struct Scenario {
    /// The name after `scenario`; empty for a fragment.
    pub name: String,
    /// `description: "…"`.
    pub description: String,
    /// The documentation comment before `scenario`.
    pub documentation: Option<String>,
    /// `import "path";` (or `include`), as written.
    pub imports: Vec<String>,
    /// Nodes, roles, casts, links, meshes and mocks.
    pub topology: Topology,
    /// `barrier "name" requires [...] timeout d`.
    pub barriers: Vec<Barrier>,
    /// `timeline { … }`.
    pub timeline: Option<Timeline>,
    /// Scenario rules (they run as `Coordinator`).
    pub rules: Vec<Rule>,
    /// The members of all `invariants` blocks, in order.
    pub invariants: Vec<Invariant>,
    /// Where rules, actions, barriers, mocks and invariants were written.
    pub source_map: SourceMap,
}

impl PartialEq for Scenario {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.description == other.description
            && self.documentation == other.documentation
            && self.imports == other.imports
            && self.topology == other.topology
            && self.barriers == other.barriers
            && self.timeline == other.timeline
            && self.rules == other.rules
            && self.invariants == other.invariants
    }
}

impl Scenario {
    /// Whether this is a fragment: a file without a named `scenario` block.
    pub fn is_fragment(&self) -> bool {
        self.name.is_empty()
    }

    /// Merges an imported file into this one, as the Swift resolver does: the name and description are taken
    /// only if this file has none (the documentation comes with the name); topology, barriers, rules and invariants are appended; source locations
    /// already known are kept. The imported file's own imports and its timeline are not merged.
    pub fn merge(&mut self, other: Scenario) {
        if self.name.is_empty() {
            self.name = other.name;
            self.documentation = self.documentation.take().or(other.documentation);
        }
        if self.description.is_empty() {
            self.description = other.description;
        }
        self.topology.merge(other.topology);
        self.barriers.extend(other.barriers);
        self.rules.extend(other.rules);
        self.invariants.extend(other.invariants);
        self.source_map.merge(other.source_map);
    }
}

/// `barrier "name" requires [A, B] timeout d { validate: expr; }`.
#[derive(Debug, Clone, PartialEq)]
pub struct Barrier {
    /// The barrier's name.
    pub name: String,
    /// The nodes that must arrive.
    pub participants: Vec<String>,
    /// How long to wait.
    pub timeout: Duration,
    /// `validate:` condition (parsed but, as in Swift, not yet used by any runner).
    pub guard: Option<Expr>,
    /// The documentation comment before it.
    pub documentation: Option<String>,
}

/// `timeline { tempo d; storyline Actor: "grid"; }`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Timeline {
    /// The length of one grid column.
    pub tempo: Option<Duration>,
    /// Actor → grid text.
    pub storylines: Properties,
}

/// `rule Name "description" agenda "A" salience N { trigger then actions }`.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    /// The rule's name.
    pub name: String,
    /// The optional description string.
    pub description: String,
    /// The agenda (default [`DEFAULT_AGENDA`]).
    pub agenda: String,
    /// Priority among rules ready at once; higher first.
    pub salience: i64,
    /// What makes the rule fire.
    pub trigger: Trigger,
    /// What it does.
    pub actions: Vec<Action>,
    /// The documentation comment before it.
    pub documentation: Option<String>,
}

/// What makes a rule fire.
#[derive(Debug, Clone, PartialEq)]
pub enum Trigger {
    /// `when expr`: when the condition becomes true (event rules: per matching delivery).
    When(Expr),
    /// `at d [when guard]`: once at that time, if the guard holds.
    At {
        /// The time.
        time: Duration,
        /// The optional guard.
        guard: Option<Expr>,
    },
    /// `every d [when guard]`: at each multiple of the period, if the guard holds.
    Every {
        /// The period (greater than zero).
        period: Duration,
        /// The optional guard.
        guard: Option<Expr>,
    },
}

impl Trigger {
    /// The condition (`when`) or guard, if any.
    pub fn condition(&self) -> Option<&Expr> {
        match self {
            Trigger::When(condition) => Some(condition),
            Trigger::At { guard, .. } | Trigger::Every { guard, .. } => guard.as_ref(),
        }
    }
}

/// One member of an `invariants` block.
#[derive(Debug, Clone, PartialEq)]
pub enum Invariant {
    /// `always expr;`
    Always(Expr),
    /// `response trigger: (t), response: (r), within: d;`
    Response {
        /// What starts the clock.
        trigger: Expr,
        /// What must follow.
        response: Expr,
        /// The deadline.
        within: Duration,
    },
    /// `eventually within d: (expr);`
    Eventually {
        /// The deadline.
        within: Duration,
        /// What must become true.
        condition: Expr,
    },
    /// `scoped (scene: "name") { invariants }`: checked during each visit of the scene.
    Scoped {
        /// The scene.
        scene: String,
        /// The invariants.
        invariants: Vec<Invariant>,
    },
    /// An invariant with a documentation comment before it. The parser never nests one directly in another.
    Documented {
        /// The documentation.
        documentation: String,
        /// The invariant.
        invariant: Box<Invariant>,
    },
}
