// Copyright (c) 2026 the Sarita project authors

//! The echo adapter, built on the adapter library: the reference "template" for an adapter. A `REAL` node answers
//! every request delivered to it with a `Response` that echoes it (method, path, headers, body, sender, node, type;
//! status from its config's `status`, default 200; after `delayMs`). A node's `config` can make it drive the run
//! without any outside protocol:
//! - on a `MOCK` node: `events: n` sends n `Event`s (`eventType`, default `Tick`; body `{ "n": i }`), and
//!   `requests: n` sends n `Incoming` requests (`method`, default `POST`; `path`, default `/echo`), one every
//!   `every` ms (default 100) from `from` (default: Arena's default sender), starting at `Ready`, or with
//!   `startAfter: "deliver"` at the first message the run delivers to the adapter (so nothing arrives before the
//!   scenario's first rule); a node taken down by `Link` sends nothing until it is up again;
//! - on a `REAL` node: `forwardTo: "<mock>"` also sends what is delivered to the node on to that mock, as an
//!   `Event` of type `Forwarded` (`forwardAs: "request"`: as an `Incoming`); `unreachable: true` makes `Configure`
//!   fail; `resetFails: true` makes `Reset` fail; `awaitFails: true` makes `AwaitNode` fail and `awaitNever: true`
//!   leaves it unanswered (otherwise it is answered `Reachable` at once); `awaitFailsAgain: true` answers the first
//!   `AwaitNode` and fails every later one (a node the scenario restarts).
//!
//! What it receives that has no answer (events, replies, links, resets) is logged as `Log` lines, so the run's
//! trace shows it. The library applies fault windows (`FAULTS`, declared with `--faults`) and answers `Ping`.

mod drive;

use std::collections::{BTreeMap, BTreeSet};

use sarita_arena_adapter::proto::Capability;
use sarita_arena_adapter::{Adapter, Arena, Capabilities, Delivery, Failure, Node, Ready, Waiting};
use tokio::task::JoinHandle;

use self::drive::Ticks;

/// What the echo adapter declares and checks.
#[derive(Debug, Clone, Default)]
pub struct EchoSettings {
    /// The token `Hello` must carry (`--token`); empty: any.
    pub token: String,
    /// Capabilities to leave out (`--without BINARY,RESET,…`).
    pub without: BTreeSet<i32>,
    /// Declare `FAULTS` (`--faults`; off by default, so the tests can compare both).
    pub faults: bool,
}

/// One session of the echo adapter.
pub struct Echo {
    settings: EchoSettings,
    nodes: BTreeMap<String, Node>,
    arena: Option<Arena>,
    /// Mock timers that start at the first delivery (`startAfter: "deliver"`).
    later: Vec<Ticks>,
    timers: Vec<JoinHandle<()>>,
    /// The nodes asked about with `AwaitNode` so far.
    awaited: BTreeSet<String>,
}

impl Echo {
    /// A session with `settings`.
    pub fn new(settings: EchoSettings) -> Echo {
        Echo {
            settings,
            nodes: BTreeMap::new(),
            arena: None,
            later: Vec::new(),
            awaited: BTreeSet::new(),
            timers: Vec::new(),
        }
    }

    fn arena(&self) -> Option<Arena> {
        self.arena.clone()
    }

    /// A log line about the adapter (lost only when the session has ended).
    async fn log(&self, node: &str, line: String) {
        if let Some(arena) = &self.arena {
            let _ = arena.log(node, line).await;
        }
    }
}

impl Adapter for Echo {
    fn capabilities(&self) -> Capabilities {
        let mut capabilities = Capabilities::default()
            .with(Capability::Disconnect)
            .with(Capability::Binary)
            .with(Capability::Reset)
            .with(Capability::Await)
            .with(Capability::Close);
        if !self.settings.faults {
            capabilities = capabilities.without(Capability::Faults);
        }
        for left_out in &self.settings.without {
            if let Ok(capability) = Capability::try_from(*left_out) {
                capabilities = capabilities.without(capability);
            }
        }
        capabilities
    }

    async fn configure(&mut self, nodes: Vec<Node>, arena: Arena) -> Result<Vec<Ready>, Failure> {
        let mut ready = Vec::new();
        for node in nodes {
            if node.flag("unreachable") {
                return Err(Failure::new(node.name, "cannot reach it"));
            }
            if node.is_mock() {
                let ticks = Ticks::from_config(&node);
                if node.text("startAfter") == Some("deliver") {
                    self.later.push(ticks);
                } else {
                    self.timers.push(ticks.start(arena.clone()));
                }
            }
            ready.push(Ready::new(&node.name).address(format!("echo://{}", node.name)));
            self.nodes.insert(node.name.clone(), node);
        }
        self.arena = Some(arena);
        Ok(ready)
    }

    async fn deliver(&mut self, delivery: Delivery) {
        if let Some(arena) = self.arena() {
            for ticks in std::mem::take(&mut self.later) {
                self.timers.push(ticks.start(arena.clone()));
            }
        }
        self.echo(delivery).await;
    }

    async fn link(&mut self, node: &str, up: bool) {
        let state = if up { "up" } else { "down" };
        self.log("", format!("link {node} {state}")).await;
    }

    async fn reset(&mut self, node: &str) -> Result<(), Failure> {
        if self.nodes.get(node).is_some_and(|n| n.flag("resetFails")) {
            return Err(Failure::new(node, "the reset failed"));
        }
        self.log(node, format!("reset {node}")).await;
        Ok(())
    }

    fn await_node(&mut self, node: &str) -> Waiting {
        let flag = |key: &str| self.nodes.get(node).is_some_and(|n| n.flag(key));
        let again = !self.awaited.insert(node.to_owned());
        if flag("awaitFailsAgain") && again {
            let failure = Failure::new(node, "the device does not answer again");
            Box::pin(async move { Err(failure) })
        } else if flag("awaitNever") {
            Box::pin(std::future::pending())
        } else if flag("awaitFails") {
            let failure = Failure::new(node, "the device does not answer");
            Box::pin(async move { Err(failure) })
        } else {
            Box::pin(async { Ok(()) })
        }
    }

    async fn finish(&mut self) {
        for timer in self.timers.drain(..) {
            timer.abort();
        }
    }
}
