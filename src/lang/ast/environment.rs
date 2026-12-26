// Copyright (c) 2026 the Sarita project authors

//! Environment files: where each node of a scenario is in one live setup.

use std::collections::BTreeMap;
use std::fmt;

use super::{Endpoint, Properties};
use crate::lang::SourceLocation;
use crate::value::Object;

/// `environment "local" { uut Service { … } mock Device[*] { … } tolerance: 200ms; }`.
///
/// Values are kept as text, as written (a duration as `<n>us`); `${…}` interpolation happens when a run is prepared.
#[derive(Debug, Clone, PartialEq)]
pub struct Environment {
    /// The environment's name.
    pub name: String,
    /// The components, in order.
    pub components: Vec<Component>,
    /// Environment-wide `key: value;` settings (`tolerance`).
    pub properties: Properties,
    /// The documentation comment before it.
    pub documentation: Option<String>,
}

impl Environment {
    /// The first component named `name` (`Service`, `Device[*]`).
    pub fn component(&self, name: &Endpoint) -> Option<&Component> {
        self.components.iter().find(|c| &c.name == name)
    }
}

/// One component: `uut Service { protocol: "http"; url: "…"; env { PORT: "1"; } }`, or a protocol adapter (Rust tool only):
/// `adapter Plc { start: "plc-adapter"; }` and `mock Dev[*] { protocol: "Plc"; config { port: 4840; } }`.
///
/// Equality ignores the locations.
#[derive(Debug, Clone)]
pub struct Component {
    /// What it is.
    pub kind: ComponentKind,
    /// The node, or `Template[*]` for every instance of a mock template.
    pub name: Endpoint,
    /// `key: value;` members.
    pub properties: Properties,
    /// Where each of `properties` is written.
    pub places: BTreeMap<String, SourceLocation>,
    /// The `env { KEY: "value"; }` block.
    pub env: Properties,
    /// The `config { key: value; }` block of a node bound to an adapter, passed to the adapter as data:
    /// strings, integers, reals and booleans keep their kind; a duration is its text (`500ms`). `None` when absent.
    pub config: Option<Object>,
    /// The `tls { key: value; }` block (live runs: HTTPS on a listener, or for Arena's requests to a `uut`), as
    /// written, each member with its place; `None` when absent. What the members mean is checked by the live runner.
    pub tls: Option<TlsBlock>,
    /// Where the component starts.
    pub location: SourceLocation,
    /// The documentation comment before it.
    pub documentation: Option<String>,
}

/// A `tls { cert: "server.pem"; key: "server.key"; }` block: its members in order, values as text, as written.
#[derive(Debug, Clone)]
pub struct TlsBlock {
    /// `(name, value, where the member starts)`, in order.
    pub members: Vec<(String, String, SourceLocation)>,
    /// Where the block starts (the word `tls`).
    pub location: SourceLocation,
}

impl TlsBlock {
    /// The value of member `name` and its place (the last one written, as for other members).
    pub fn get(&self, name: &str) -> Option<(&str, &SourceLocation)> {
        self.members
            .iter()
            .rev()
            .find(|(n, _, _)| n == name)
            .map(|(_, value, at)| (value.as_str(), at))
    }
}

impl Component {
    /// Where `property` is written; the component's own place when it is not.
    pub fn place(&self, property: &str) -> &SourceLocation {
        self.places.get(property).unwrap_or(&self.location)
    }
}

impl PartialEq for TlsBlock {
    fn eq(&self, other: &Self) -> bool {
        let names = |b: &TlsBlock| -> Vec<(String, String)> {
            b.members
                .iter()
                .map(|(n, v, _)| (n.clone(), v.clone()))
                .collect()
        };
        names(self) == names(other)
    }
}

impl PartialEq for Component {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.name == other.name
            && self.properties == other.properties
            && self.env == other.env
            && self.config == other.config
            && self.tls == other.tls
            && self.documentation == other.documentation
    }
}

/// The kinds of environment component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ComponentKind {
    /// The unit under test.
    Uut,
    /// A mock served by Arena.
    Mock,
    /// A real external system the scenario does not model (a database, a cache): written down for the reader and
    /// for wiring (`${Name.url}` is not bound to it); a run neither starts nor reaches it. Its name may not be a
    /// node of the scenario (declare such a node `uut` to reach it at its `url`).
    Real,
    /// A proxy in front of a node.
    Proxy,
    /// A message broker.
    Broker,
    /// A protocol adapter: a separate program reached over gRPC (Rust tool only).
    Adapter,
}

impl ComponentKind {
    /// Every kind.
    pub const ALL: [ComponentKind; 6] = [
        ComponentKind::Uut,
        ComponentKind::Mock,
        ComponentKind::Real,
        ComponentKind::Proxy,
        ComponentKind::Broker,
        ComponentKind::Adapter,
    ];

    /// The word as written.
    pub const fn as_str(self) -> &'static str {
        match self {
            ComponentKind::Uut => "uut",
            ComponentKind::Mock => "mock",
            ComponentKind::Real => "real",
            ComponentKind::Proxy => "proxy",
            ComponentKind::Broker => "broker",
            ComponentKind::Adapter => "adapter",
        }
    }

    /// The kind spelled `word`.
    pub fn from_word(word: &str) -> Option<ComponentKind> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == word)
    }
}

impl fmt::Display for ComponentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
