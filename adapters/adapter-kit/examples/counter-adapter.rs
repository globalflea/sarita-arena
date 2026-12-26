// Copyright (c) 2026 the Sarita project authors

//! A complete adapter, the one the User Guide's adapter chapter shows. Its "protocol" is a counter kept in memory:
//! - a `REAL` node answers every request with how many requests it has had (`{ "count": n, "path": … }`), with the
//!   status from its config (`status`, default 200), and `Reset` sets the count back to 0;
//! - a `MOCK` node with `ticks: n` in its config receives n `Tick` events from outside, `everyMs` apart (default
//!   100), starting at the run's first message (not at `Ready`, so no tick arrives before the scenario's first rule).
//!
//! Build it with `cargo build --example counter-adapter -p sarita-arena-adapter`; Arena starts it from an
//! environment's `adapter` block (`start: "target/debug/examples/counter-adapter";`).

use std::collections::BTreeMap;
use std::time::Duration;

use sarita_arena_adapter::proto::Capability;
use sarita_arena_adapter::{
    Adapter, Answer, Arena, Capabilities, Delivery, Event, Failure, Listen, Node, Ready, Server,
    Value,
};
use tokio::task::JoinHandle;

/// One session: the real nodes' counts and the mocks' tick plans.
#[derive(Default)]
struct Counter {
    counts: BTreeMap<String, i64>,
    statuses: BTreeMap<String, i32>,
    ticks: Vec<(String, i64, u64)>,
    arena: Option<Arena>,
    timers: Vec<JoinHandle<()>>,
}

impl Adapter for Counter {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default().with(Capability::Reset)
    }

    async fn configure(&mut self, nodes: Vec<Node>, arena: Arena) -> Result<Vec<Ready>, Failure> {
        for node in &nodes {
            if node.is_mock() {
                let every = u64::try_from(node.int("everyMs").unwrap_or(100)).unwrap_or(100);
                self.ticks
                    .push((node.name.clone(), node.int("ticks").unwrap_or(0), every));
            } else {
                let status = node.int("status").and_then(|s| i32::try_from(s).ok());
                self.statuses
                    .insert(node.name.clone(), status.unwrap_or(200));
                self.counts.insert(node.name.clone(), 0);
            }
        }
        self.arena = Some(arena);
        Ok(nodes
            .iter()
            .map(|n| Ready::new(&n.name).address(format!("counter://{}", n.name)))
            .collect())
    }

    async fn deliver(&mut self, mut delivery: Delivery) {
        self.start_ticking();
        let Some(responder) = delivery.responder() else {
            return; // a message that expects no answer
        };
        let count = self.counts.entry(delivery.node.clone()).or_insert(0);
        *count = count.saturating_add(1);
        let status = self.statuses.get(&delivery.node).copied().unwrap_or(200);
        let body = Value::object([
            ("count", Value::Int(*count)),
            ("path", Value::from(delivery.path)),
        ]);
        let _ = responder.respond(Answer::new(status, body)).await;
    }

    async fn reset(&mut self, node: &str) -> Result<(), Failure> {
        match self.counts.get_mut(node) {
            Some(count) => {
                *count = 0;
                Ok(())
            }
            None => Err(Failure::new(node, "not a counter")),
        }
    }

    async fn finish(&mut self) {
        for timer in self.timers.drain(..) {
            timer.abort();
        }
    }
}

impl Counter {
    /// Starts each mock's ticks, once.
    fn start_ticking(&mut self) {
        let Some(arena) = &self.arena else { return };
        for (node, ticks, every) in self.ticks.drain(..) {
            let arena = arena.clone();
            self.timers.push(tokio::spawn(async move {
                for n in 1..=ticks {
                    tokio::time::sleep(Duration::from_millis(every)).await;
                    let tick = Event {
                        node: node.clone(),
                        kind: "Tick".into(),
                        body: Value::object([("n", Value::Int(n))]),
                        ..Event::default()
                    };
                    if arena.event(tick).await.is_err() {
                        return; // the session has ended
                    }
                }
            }));
        }
    }
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let served = match Listen::from_env() {
        Ok(listen) => {
            Server::new("counter-adapter", "0.1.0", Counter::default)
                .serve(listen)
                .await
        }
        Err(error) => Err(error),
    };
    match served {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("counter-adapter: {error}");
            std::process::ExitCode::from(2)
        }
    }
}
