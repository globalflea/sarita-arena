// Copyright (c) 2026 the Sarita project authors

//! The topology: nodes, roles, casts, links, meshes and mocks.

use std::collections::BTreeMap;
use std::fmt;

use super::Rule;
use crate::lang::Duration;

/// Text properties (`[latency: 10ms]`, `(speed: "2m/s")`), keys sorted. When a key is written twice, the last
/// value is kept.
pub type Properties = BTreeMap<String, String>;

/// Everything declared in `topology` blocks (and roles declared at the top level).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Topology {
    /// Role templates.
    pub roles: Vec<Role>,
    /// `node Name: "type" [...]`.
    pub nodes: Vec<Node>,
    /// `cast Actor plays Role(...)`.
    pub casts: Vec<Cast>,
    /// `link A <-> B [...]`.
    pub links: Vec<Link>,
    /// `mesh [A, B] [...]`.
    pub meshes: Vec<Mesh>,
    /// `mock Name[1..N]: "rules.grl" [...]`.
    pub mocks: Vec<Mock>,
}

impl Topology {
    /// Appends everything `other` declares.
    pub fn merge(&mut self, other: Topology) {
        self.roles.extend(other.roles);
        self.nodes.extend(other.nodes);
        self.casts.extend(other.casts);
        self.links.extend(other.links);
        self.meshes.extend(other.meshes);
        self.mocks.extend(other.mocks);
    }

    /// Whether nothing is declared.
    pub fn is_empty(&self) -> bool {
        self.roles.is_empty()
            && self.nodes.is_empty()
            && self.casts.is_empty()
            && self.links.is_empty()
            && self.meshes.is_empty()
            && self.mocks.is_empty()
    }
}

/// `role Name(params) { attributes; signals; rules }`: a template a node can play.
#[derive(Debug, Clone, PartialEq)]
pub struct Role {
    /// The role's name.
    pub name: String,
    /// `(key: value)` parameters.
    pub parameters: Properties,
    /// `key: value;` members.
    pub attributes: Properties,
    /// `signal Name at "source";` members.
    pub signals: Properties,
    /// Rules run by every node that plays the role.
    pub rules: Vec<Rule>,
    /// The documentation comment before it.
    pub documentation: Option<String>,
}

/// `cast Actor plays Role(arguments)`: a node playing a role.
#[derive(Debug, Clone, PartialEq)]
pub struct Cast {
    /// The node.
    pub actor: String,
    /// The role it plays.
    pub role: String,
    /// `(key: value)` arguments.
    pub arguments: Properties,
    /// The documentation comment before it.
    pub documentation: Option<String>,
}

/// `node Name: "type" [properties]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// The node's name.
    pub name: String,
    /// Its type, as written (string or word).
    pub role_type: String,
    /// `[key: value]` properties.
    pub properties: Properties,
    /// The documentation comment before it.
    pub documentation: Option<String>,
}

/// A node, or every instance of a mock template (`Device[*]`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Endpoint {
    /// One node.
    Node(String),
    /// `Name[*]`: every instance of the template `Name`.
    Template(String),
}

impl Endpoint {
    /// The node or template name.
    pub fn name(&self) -> &str {
        match self {
            Endpoint::Node(name) | Endpoint::Template(name) => name,
        }
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Endpoint::Node(name) => f.write_str(name),
            Endpoint::Template(name) => write!(f, "{name}[*]"),
        }
    }
}

/// `link A <-> B [latency: d, jitter: d, loss: p]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    /// One end.
    pub a: Endpoint,
    /// The other end.
    pub b: Endpoint,
    /// One-way delay.
    pub latency: Duration,
    /// The written `loss` (or older `dropRate`); `None` when not written, which exploration's `--assume-loss`
    /// fills in. `loss: 0` keeps a link reliable there.
    pub loss: Option<f64>,
    /// Random extra delay.
    pub jitter: Duration,
    /// The documentation comment before it.
    pub documentation: Option<String>,
}

impl Link {
    /// The drop probability (0 when no `loss` is written).
    pub fn drop_rate(&self) -> f64 {
        self.loss.unwrap_or(0.0)
    }
}

/// `mesh [A, B, C] [latency: d, jitter: d]`: links between every pair.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    /// The nodes.
    pub nodes: Vec<String>,
    /// One-way delay.
    pub latency: Duration,
    /// Random extra delay.
    pub jitter: Duration,
    /// The documentation comment before it.
    pub documentation: Option<String>,
}

/// `mock Name: "rules.grl" [...]`, or `mock Name[1..N]: …` for instances `Name1` … `NameN`.
#[derive(Debug, Clone, PartialEq)]
pub struct Mock {
    /// The template name; for a single mock, also its node name.
    pub name: String,
    /// `first..=last` for a template.
    pub range: Option<MockRange>,
    /// The rules file (made absolute by the import resolver).
    pub source: String,
    /// Properties: see [`Mock::KNOWN_PROPERTIES`].
    pub properties: Properties,
    /// The documentation comment before it.
    pub documentation: Option<String>,
}

/// The instance numbers of a mock template, `first..=last` (at most 10 000 instances).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MockRange {
    /// The first instance number.
    pub first: u64,
    /// The last instance number.
    pub last: u64,
}

impl Mock {
    /// The property names a mock accepts.
    pub const KNOWN_PROPERTIES: [&'static str; 6] = [
        "initialState",
        "facts",
        "unhandledStatus",
        "tags",
        "contract",
        "script",
    ];

    /// The properties holding file paths, made absolute by the import resolver (besides `source`).
    pub const PATH_PROPERTIES: [&'static str; 3] = ["facts", "contract", "script"];

    /// Instance names with their numbers: `[("Name", 1)]` for a single mock.
    pub fn instances(&self) -> Vec<(String, u64)> {
        match self.range {
            None => vec![(self.name.clone(), 1)],
            Some(range) => (range.first..=range.last)
                .map(|i| (format!("{}{i}", self.name), i))
                .collect(),
        }
    }

    /// `initialState` (default `Idle`).
    pub fn initial_state(&self) -> &str {
        self.properties
            .get("initialState")
            .map_or("Idle", String::as_str)
    }

    /// `facts`: the JSON facts file.
    pub fn facts_file(&self) -> Option<&str> {
        self.properties.get("facts").map(String::as_str)
    }

    /// `unhandledStatus` (default 501): the status sent when no rule answers a request.
    pub fn unhandled_status(&self) -> i64 {
        self.properties
            .get("unhandledStatus")
            .and_then(|s| s.parse().ok())
            .unwrap_or(501)
    }

    /// `tags: "area=Aisle3, line=2"` as a map; entries without `=`, with nothing on one side of it, or with a blank name are skipped (as in Swift).
    pub fn tags(&self) -> Properties {
        let text = self.properties.get("tags").map_or("", String::as_str);
        text.split(',')
            .filter_map(|item| item.split_once('='))
            .filter(|(k, v)| !k.is_empty() && !v.is_empty())
            .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
            .filter(|(k, _)| !k.is_empty())
            .collect()
    }
}
