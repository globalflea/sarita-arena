// Copyright (c) 2026 the Sarita project authors

//! The trait an adapter author implements, and what its methods are given and return.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

use crate::arena::Arena;
use crate::capabilities::Capabilities;
use crate::delivery::Delivery;
use crate::proto::{Hello, Role};
use crate::value::Value;

/// One adapter session's behaviour: Arena's messages, translated into calls. A [`Server`](crate::Server) makes a
/// new value for every session (one session runs one scenario), so a session's state lives in `self`.
///
/// Only [`configure`](Adapter::configure) and [`deliver`](Adapter::deliver) are required. The other methods have
/// defaults that mean "not supported"; Arena calls them only when [`capabilities`](Adapter::capabilities) declares
/// the matching capability, so implement the method and declare its capability together (each method says which).
/// The library itself answers `Ping`, numbers every message (`seq`, `at_us`), keeps the session's order, applies
/// fault windows (`FAULTS`, declared by default) and answers `Describe`.
///
/// The methods are called one at a time, in the order of Arena's messages; return quickly and move slow work
/// (waiting for a device) into a task: a [`Responder`](crate::Responder) and the [`Arena`] handle can be moved
/// there.
///
/// ```
/// use sarita_arena_adapter::{Adapter, Answer, Arena, Delivery, Failure, Node, Ready};
///
/// /// Answers every request to a real node with the request's own body.
/// struct Mirror;
///
/// impl Adapter for Mirror {
///     async fn configure(&mut self, nodes: Vec<Node>, _arena: Arena) -> Result<Vec<Ready>, Failure> {
///         Ok(nodes.iter().map(|node| Ready::new(&node.name)).collect())
///     }
///
///     async fn deliver(&mut self, mut delivery: Delivery) {
///         if let Some(responder) = delivery.responder() {
///             let _ = responder.respond(Answer::ok(delivery.body)).await;
///         }
///     }
/// }
/// ```
pub trait Adapter: Send + 'static {
    /// What this adapter declares in `Welcome` and `Describe`. Default: `REQUESTS`, `EVENTS` and `FAULTS` (the
    /// library applies fault windows). Add `RESET`, `AWAIT`, `DISCONNECT` or `BINARY` when you implement
    /// [`reset`](Adapter::reset), [`await_node`](Adapter::await_node), [`link`](Adapter::link) or carry bytes.
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    /// Accepts or refuses a session (`Hello`) beyond the token check the [`Server`](crate::Server) makes; an
    /// `Err` is sent as `Refuse` with that reason. Default: accept.
    fn hello(&mut self, hello: &Hello) -> Result<(), String> {
        let _ = hello;
        Ok(())
    }

    /// Sets up this run's nodes (`Configure`): answer once every node is usable (a `REAL` node reachable, a `MOCK`
    /// node listening), with each node's addresses (the first is `${Node.url}` in the environment), or fail naming
    /// the node. Keep `arena` to send events, requests and log lines during the run.
    fn configure(
        &mut self,
        nodes: Vec<Node>,
        arena: Arena,
    ) -> impl Future<Output = Result<Vec<Ready>, Failure>> + Send;

    /// A message of the run for the outside: to one of this adapter's `REAL` nodes, or sent by one of its `MOCK`
    /// nodes (`from`). A request carries a [`Responder`](crate::Responder) that must answer it; one dropped without
    /// answering answers `599` for you.
    fn deliver(&mut self, delivery: Delivery) -> impl Future<Output = ()> + Send;

    /// `chaos disconnect` took `node`'s connection down (`up` false) or brought it back (capability
    /// `DISCONNECT`). The library already tracks it ([`Arena::is_up`]). Default: nothing more.
    fn link(&mut self, node: &str, up: bool) -> impl Future<Output = ()> + Send {
        let _ = (node, up);
        async {}
    }

    /// Resets a `REAL` node to its known state before a run (capability `RESET`; `reset: true` in the environment).
    /// Default: not supported.
    fn reset(&mut self, node: &str) -> impl Future<Output = Result<(), Failure>> + Send {
        let failure = Failure::unsupported(node, "Reset");
        async move { Err(failure) }
    }

    /// Arena started `node`'s process: the returned future ends once the node is reachable, or fails (capability
    /// `AWAIT`). It runs in its own task, so the session goes on meanwhile; Arena bounds the wait. Default: not
    /// supported.
    fn await_node(&mut self, node: &str) -> Waiting {
        let failure = Failure::unsupported(node, "AwaitNode");
        Box::pin(async move { Err(failure) })
    }

    /// The run is over (or Arena went away, or the adapter is stopping): stop timers and release ports and
    /// connections. Requests still waiting for a reply then fail with
    /// [`AdapterError::SessionEnded`](crate::AdapterError::SessionEnded). Default: nothing.
    fn finish(&mut self) -> impl Future<Output = ()> + Send {
        async {}
    }
}

/// What [`Adapter::await_node`] returns: a future that may outlive the call.
pub type Waiting = Pin<Box<dyn Future<Output = Result<(), Failure>> + Send + 'static>>;

/// One node this adapter serves in a run (an entry of `Configure`).
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// The node's name in the scenario (`Plc3` for an instance of a mock template).
    pub name: String,
    /// `MOCK` (the run plays it) or `REAL` (the run sends it messages).
    pub role: Role,
    /// Its `config { … }` block from the environment, `${…}` already replaced.
    pub config: BTreeMap<String, Value>,
    /// A `REAL` node whose process Arena starts only after `Ready` (it then sends `AwaitNode`, and its `Reset` after
    /// that): not expected to be reachable during [`Adapter::configure`].
    pub awaited: bool,
}

impl Node {
    /// Whether the run plays this node (a mock): what the outside sends it goes to Arena.
    pub fn is_mock(&self) -> bool {
        self.role == Role::Mock
    }

    /// `config[key]` as an integer.
    pub fn int(&self, key: &str) -> Option<i64> {
        self.config.get(key).and_then(Value::as_int)
    }

    /// `config[key]` as text.
    pub fn text(&self, key: &str) -> Option<&str> {
        self.config.get(key).and_then(Value::as_text)
    }

    /// Whether `config[key]` is `true`.
    pub fn flag(&self, key: &str) -> bool {
        self.config.get(key).and_then(Value::as_bool) == Some(true)
    }
}

/// One node is usable (an entry of `Ready`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    /// The node.
    pub node: String,
    /// Where it can be reached; the first is `${Node.url}` in the environment.
    pub addresses: Vec<String>,
}

impl Ready {
    /// `node` is usable, with no address.
    pub fn new(node: &str) -> Ready {
        Ready {
            node: node.to_owned(),
            addresses: Vec::new(),
        }
    }

    /// With one more address.
    #[must_use]
    pub fn address(mut self, address: impl Into<String>) -> Ready {
        self.addresses.push(address.into());
        self
    }
}

/// Something failed: `Configure`, `Reset` or `AwaitNode` (sent as `Failed`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// The node that failed (empty: the adapter as a whole).
    pub node: String,
    /// Why, for the user.
    pub reason: String,
}

impl Failure {
    /// `node` failed for `reason`.
    pub fn new(node: impl Into<String>, reason: impl Into<String>) -> Failure {
        Failure {
            node: node.into(),
            reason: reason.into(),
        }
    }

    /// The adapter does not support `what` (a default method was called).
    pub fn unsupported(node: &str, what: &str) -> Failure {
        Failure::new(node, format!("this adapter does not support {what}"))
    }
}
