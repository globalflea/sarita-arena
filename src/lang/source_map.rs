// Copyright (c) 2026 the Sarita project authors

//! Where scenario elements were written, keyed by name-based paths that stay stable when files are merged.

use std::collections::BTreeMap;
use std::fmt;

use super::SourceLocation;
use super::ast::Endpoint;

/// A scenario element that has a recorded location. Shown in the Swift text form:
/// `rule:Name`, `role:Role/rule:Name`, `<rule>/then/<i>` with nested `…/after/<j>`, `barrier:Name`, `mock:Name`,
/// `invariant:<printed invariant>`; and, for load-time errors only (Rust tool), `node:Name`, `role:Name`,
/// `cast:Actor`, `link:A<->B`, `mesh:A,B` and `import:path`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SourcePath {
    /// A rule, scenario-level (`role` is `None`) or inside a role.
    Rule {
        /// The enclosing role.
        role: Option<String>,
        /// The rule's name.
        name: String,
    },
    /// An action: its position in the rule's `then` block, then in each enclosing `after` block.
    Action {
        /// The enclosing role.
        role: Option<String>,
        /// The rule's name.
        rule: String,
        /// `[i]` for `then/i`, `[i, j]` for `then/i/after/j`, and so on. Never empty.
        indexes: Vec<usize>,
    },
    /// A barrier declaration.
    Barrier(String),
    /// A mock declaration (the template name for `Name[1..N]`).
    Mock(String),
    /// An invariant, by its printed form.
    Invariant(String),
    /// A `node` declaration.
    Node(String),
    /// A `role` declaration.
    Role(String),
    /// A `cast` declaration, by its actor.
    Cast(String),
    /// A `link`, by its endpoints as written (`A<->B`, `T[*]<->B`).
    Link(String),
    /// A `mesh`, by its members (`A,B,C`).
    Mesh(String),
    /// An `import` (or `include`) statement, by its path as written.
    Import(String),
}

impl SourcePath {
    /// The path of a rule.
    pub fn rule(role: Option<&str>, name: &str) -> SourcePath {
        SourcePath::Rule {
            role: role.map(str::to_owned),
            name: name.to_owned(),
        }
    }

    /// The path of a link between `a` and `b` (`A<->B`).
    pub fn link(a: &Endpoint, b: &Endpoint) -> SourcePath {
        SourcePath::Link(format!("{a}<->{b}"))
    }

    /// The path of a mesh of `nodes` (`A,B,C`).
    pub fn mesh(nodes: &[String]) -> SourcePath {
        SourcePath::Mesh(nodes.join(","))
    }

    /// The path of the action at `indexes` in a rule.
    pub fn action(role: Option<&str>, rule: &str, indexes: Vec<usize>) -> SourcePath {
        SourcePath::Action {
            role: role.map(str::to_owned),
            rule: rule.to_owned(),
            indexes,
        }
    }
}

fn write_rule(f: &mut fmt::Formatter<'_>, role: &Option<String>, name: &str) -> fmt::Result {
    if let Some(role) = role {
        write!(f, "role:{role}/")?;
    }
    write!(f, "rule:{name}")
}

impl fmt::Display for SourcePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SourcePath::Rule { role, name } => write_rule(f, role, name),
            SourcePath::Action {
                role,
                rule,
                indexes,
            } => {
                write_rule(f, role, rule)?;
                for (depth, index) in indexes.iter().enumerate() {
                    let block = if depth == 0 { "then" } else { "after" };
                    write!(f, "/{block}/{index}")?;
                }
                Ok(())
            }
            SourcePath::Barrier(name) => write!(f, "barrier:{name}"),
            SourcePath::Mock(name) => write!(f, "mock:{name}"),
            SourcePath::Invariant(text) => write!(f, "invariant:{text}"),
            SourcePath::Node(name) => write!(f, "node:{name}"),
            SourcePath::Role(name) => write!(f, "role:{name}"),
            SourcePath::Cast(actor) => write!(f, "cast:{actor}"),
            SourcePath::Link(link) => write!(f, "link:{link}"),
            SourcePath::Mesh(members) => write!(f, "mesh:{members}"),
            SourcePath::Import(path) => write!(f, "import:{path}"),
        }
    }
}

/// Source locations of scenario elements. The first location recorded for a path wins, also when merging; the
/// later ones are kept too, in the order they were recorded (and, after merging, in the order the merged scenario
/// lists the elements), so an element declared twice can be located at each declaration.
#[derive(Debug, Clone, Default)]
pub struct SourceMap {
    locations: BTreeMap<SourcePath, Vec<SourceLocation>>,
}

impl SourceMap {
    /// The (first) location of `path`, if recorded.
    pub fn get(&self, path: &SourcePath) -> Option<&SourceLocation> {
        self.locations.get(path).and_then(|all| all.first())
    }

    /// Every location recorded for `path`, the first one first.
    pub fn all(&self, path: &SourcePath) -> &[SourceLocation] {
        self.locations.get(path).map_or(&[], Vec::as_slice)
    }

    /// Records a location of `path` (after those already recorded).
    pub fn record(&mut self, path: SourcePath, location: SourceLocation) {
        self.locations.entry(path).or_default().push(location);
    }

    /// Adds the locations of `other` after those recorded here.
    pub fn merge(&mut self, other: SourceMap) {
        for (path, locations) in other.locations {
            self.locations.entry(path).or_default().extend(locations);
        }
    }

    /// Every recorded path with its first location, in path order.
    pub fn iter(&self) -> impl Iterator<Item = (&SourcePath, &SourceLocation)> {
        self.locations
            .iter()
            .filter_map(|(path, all)| Some((path, all.first()?)))
    }

    /// The number of recorded paths.
    pub fn len(&self) -> usize {
        self.locations.len()
    }

    /// Whether nothing is recorded.
    pub fn is_empty(&self) -> bool {
        self.locations.is_empty()
    }
}
