// Copyright (c) 2026 the Sarita project authors

//! Actions (what a rule does) and expectations.

use std::collections::BTreeMap;
use std::fmt;

use super::{ChaosFault, Endpoint, Expr};
use crate::lang::Duration;

/// One statement of a rule's `then` block.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// `scene "name";` (or `phase`): enter a scene.
    Scene(String),
    /// `emit Src -> Dst: "MESSAGE" …;`
    Emit(Emit),
    /// `share expr to [A, *];`: write to the blackboard under the node running the rule.
    Share {
        /// The value shared.
        payload: Expr,
        /// The destinations written after `to` (recorded in the trace only).
        destinations: Vec<ShareTarget>,
    },
    /// `arrive Actor at "barrier";`
    Arrive {
        /// The node arriving.
        actor: String,
        /// The barrier's name.
        barrier: String,
    },
    /// `assert(condition, "message");`
    Assert {
        /// The condition that must be true.
        condition: Expr,
        /// The message shown when it is not.
        message: Option<String>,
        /// The documentation comment before it.
        documentation: Option<String>,
    },
    /// `chaos …;`
    Chaos(ChaosFault),
    /// `after 50ms { actions }`
    After {
        /// How long to wait.
        delay: Duration,
        /// What to do then.
        actions: Vec<Action>,
    },
    /// `log "text";`
    Log(String),
    /// `expect …;` (soft: recorded, the run goes on) or `require …;` (hard: stops the run).
    Expect {
        /// What is expected.
        expectation: Expectation,
        /// `require` rather than `expect`.
        hard: bool,
        /// The text of `else fail "…"`.
        label: Option<String>,
        /// The documentation comment before it.
        documentation: Option<String>,
    },
    /// `shell "command" timeout D as name;` (live runs only): runs a command; its result is the named value.
    Shell(ShellAction),
    /// `http METHOD "url" [headers {…}] [payload expr] timeout D as name;` (live runs only): sends one request; its
    /// answer is the named value.
    Http(HttpAction),
}

/// `shell "command" timeout D as name;`
#[derive(Debug, Clone, PartialEq)]
pub struct ShellAction {
    /// The command, run by `/bin/sh -c` after `${…}` interpolation.
    pub command: String,
    /// How long it may run before its process group is ended.
    pub timeout: Duration,
    /// The name its result is read by.
    pub name: String,
}

/// `http METHOD "url" [headers {…}] [payload expr] timeout D as name;`
#[derive(Debug, Clone, PartialEq)]
pub struct HttpAction {
    /// The method, in capitals.
    pub method: String,
    /// The URL, after `${…}` interpolation.
    pub url: String,
    /// Request headers (string values).
    pub headers: Option<BTreeMap<String, String>>,
    /// The body.
    pub payload: Option<Expr>,
    /// How long to wait for the whole answer.
    pub timeout: Duration,
    /// The name its answer is read by.
    pub name: String,
}

impl Action {
    /// The name an action gives its result (`shell`, `http`), with the action's word.
    pub fn result_name(&self) -> Option<(&'static str, &str)> {
        match self {
            Action::Shell(shell) => Some(("shell", &shell.name)),
            Action::Http(http) => Some(("http", &http.name)),
            _ => None,
        }
    }
}

/// `emit Src -> Dst: "MESSAGE" [path "/x"] [headers {…}] [payload expr] [as name];`
#[derive(Debug, Clone, PartialEq)]
pub struct Emit {
    /// The sending node.
    pub source: String,
    /// The receiving node.
    pub target: String,
    /// The message type, or a request's method.
    pub message: String,
    /// A request path.
    pub path: Option<String>,
    /// Request headers (string values).
    pub headers: Option<BTreeMap<String, String>>,
    /// The payload.
    pub payload: Option<Expr>,
    /// `as name`: names the exchange for `expect response name`.
    pub exchange: Option<String>,
}

/// A destination after `share … to`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ShareTarget {
    /// `*`
    All,
    /// A node name.
    Node(String),
}

impl fmt::Display for ShareTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShareTarget::All => f.write_str("*"),
            ShareTarget::Node(name) => f.write_str(name),
        }
    }
}

/// The forms of `expect` and `require`.
#[derive(Debug, Clone, PartialEq)]
pub enum Expectation {
    /// `[no] delivery P [then P …] [times N | atLeast N | atMost N] [within d]`
    Delivery {
        /// The deliveries, in order when there are several (then the count is not used).
        patterns: Vec<DeliveryPattern>,
        /// How many matches are wanted.
        count: ExpectCount,
        /// The time allowed.
        within: Option<Duration>,
        /// `no delivery`.
        negated: bool,
        /// `as name`: names the first matching delivery.
        name: Option<String>,
    },
    /// `response name [within d] { checks }`, or the short form `response name.<check>`.
    Response {
        /// The exchange named by `emit … as name`.
        exchange: String,
        /// The time allowed.
        within: Option<Duration>,
        /// Conditions on `status`, `headers`, `body` and `elapsed`.
        checks: Vec<Expr>,
    },
    /// `that expr`: checked at once.
    That(Expr),
}

/// How many matching deliveries an expectation wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExpectCount {
    /// `atLeast N` (the default is at least 1).
    AtLeast(u32),
    /// `atMost N`
    AtMost(u32),
    /// `times N`
    Exactly(u32),
}

impl Default for ExpectCount {
    fn default() -> Self {
        ExpectCount::AtLeast(1)
    }
}

/// One delivery to match: `Src -> Dst: MESSAGE "/path/{id}" where condition`.
#[derive(Debug, Clone, PartialEq)]
pub struct DeliveryPattern {
    /// The sender.
    pub source: NodePattern,
    /// The receiver.
    pub target: NodePattern,
    /// The message type or request method; `None` matches any.
    pub message: Option<String>,
    /// A request path template.
    pub path: Option<String>,
    /// `where` condition, with `Event` and `body` bound to the delivery.
    pub condition: Option<Expr>,
}

/// A node in a delivery pattern.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NodePattern {
    /// `*`: any node.
    Any,
    /// A node, or every instance of a template.
    Endpoint(Endpoint),
}

impl fmt::Display for NodePattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NodePattern::Any => f.write_str("*"),
            NodePattern::Endpoint(endpoint) => write!(f, "{endpoint}"),
        }
    }
}
