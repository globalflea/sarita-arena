// Copyright (c) 2026 the Sarita project authors

//! One session of the net adapter: `Configure` starts the built-in HTTP listeners, HTTP client and MQTT clients for
//! the run's nodes (and checks the real nodes that should already be up), the session's messages drive them through
//! the session's task (`pump.rs`), `Reset` and `AwaitNode` are the built-in `reset` call and `ready` check, and
//! `Finish` closes everything.

use std::net::TcpListener as StdListener;
use std::sync::Arc;
use std::time::Duration;

use sarita_arena_adapter::proto::{Capability, Hello};
use sarita_arena_adapter::{Adapter, Arena, Capabilities, Delivery, Failure, Node, Ready, Waiting};
use sarita_arena_live::net::{self, NetEnd};
use tokio::sync::{mpsc, oneshot};

use crate::gate::{Gate, Pass};
use crate::nodes::{self, Nodes, Real};
use crate::options::Settings;
use crate::pump::{self, Control};

/// How long `Finish` waits for the session's task to close everything.
const CLOSE_LIMIT: Duration = Duration::from_secs(10);

/// The adapter of one session.
pub(crate) struct NetAdapter {
    settings: Arc<Settings>,
    gate: Gate,
    pass: Option<Pass>,
    seed: u64,
    reals: std::collections::BTreeMap<String, Real>,
    control: Option<mpsc::Sender<Control>>,
}

impl NetAdapter {
    /// A session's adapter under `settings`, one session at a time through `gate`.
    pub(crate) fn new(settings: Arc<Settings>, gate: Gate) -> NetAdapter {
        NetAdapter {
            settings,
            gate,
            pass: None,
            seed: 0,
            reals: Default::default(),
            control: None,
        }
    }

    async fn send(&self, control: Control) {
        if let Some(sender) = &self.control {
            let _ = sender.send(control).await;
        }
    }

    fn real(&self, node: &str) -> Result<Real, Failure> {
        self.reals
            .get(node)
            .cloned()
            .ok_or_else(|| Failure::new(node, format!("{node} is not a real node of this run")))
    }
}

impl Adapter for NetAdapter {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
            .with(Capability::Disconnect)
            .with(Capability::Reset)
            .with(Capability::Await)
            .with(Capability::Close)
    }

    fn hello(&mut self, hello: &Hello) -> Result<(), String> {
        let run = hello.run.clone().unwrap_or_default();
        let shown = format!("{} ({})", run.id, run.scenario);
        self.pass = Some(self.gate.enter(&shown)?);
        self.seed = run.seed;
        eprintln!("session: run {shown}, seed {}", run.seed);
        Ok(())
    }

    async fn configure(&mut self, nodes: Vec<Node>, arena: Arena) -> Result<Vec<Ready>, Failure> {
        let read: Nodes = nodes::read(&nodes, &self.settings)?;
        let mut sockets = Vec::new();
        let mut bound = Vec::new();
        for spec in &read.plan.listeners {
            let socket = StdListener::bind((spec.host.as_str(), spec.port)).map_err(|e| {
                let node = spec
                    .single
                    .clone()
                    .or_else(|| spec.instances.first().cloned());
                let node = node.unwrap_or_default();
                Failure::new(
                    &node,
                    format!("cannot listen on {}:{}: {e}", spec.host, spec.port),
                )
            })?;
            let port = socket.local_addr().map(|a| a.port()).unwrap_or(spec.port);
            bound.push((spec.clone(), port));
            sockets.push(socket);
        }
        let mut plan = read.plan.plan();
        for (listener, (_, port)) in plan.listeners.iter_mut().zip(&bound) {
            listener.port = *port;
        }
        let (end, said) = NetEnd::start(&plan, sockets, self.seed)
            .await
            .map_err(|e| Failure::new("", e.to_string()))?;
        for line in said {
            eprintln!("{line}");
        }
        let addresses = nodes::addresses(&read, &bound, &self.settings);
        let (control, controlled) = mpsc::channel(256);
        tokio::spawn(pump::run(end, arena, controlled));
        self.control = Some(control);
        self.reals = read.reals;
        // Real nodes that should already be up (not started by Arena after `Ready`), with the mocks listening.
        // (A failure here ends the session start; the library then calls `finish`, which closes them.)
        for (name, real) in &self.reals {
            if let (Some((method, path)), false) = (&real.ready, real.awaited) {
                net::wait_until_ready_with(
                    &real.url,
                    method,
                    path,
                    real.ready_timeout,
                    real.tls.as_ref(),
                )
                .await
                .map_err(|why| Failure::new(name, format!("did not become ready: {why}")))?;
            }
        }
        Ok(nodes
            .iter()
            .map(|node| {
                let mut ready = Ready::new(&node.name);
                for address in addresses.get(&node.name).into_iter().flatten() {
                    ready = ready.address(address.clone());
                }
                ready
            })
            .collect())
    }

    async fn deliver(&mut self, delivery: Delivery) {
        self.send(Control::Deliver(Box::new(delivery))).await;
    }

    async fn link(&mut self, node: &str, up: bool) {
        self.send(Control::Link(node.to_owned(), up)).await;
    }

    async fn reset(&mut self, node: &str) -> Result<(), Failure> {
        let real = self.real(node)?;
        let Some((method, path)) = real.reset else {
            return Err(Failure::new(
                node,
                format!("{node} has no `reset` in its config"),
            ));
        };
        net::reset_with(&real.url, &method, &path, real.tls.as_ref())
            .await
            .map_err(|why| Failure::new(node, why))
    }

    fn await_node(&mut self, node: &str) -> Waiting {
        let real = self.real(node);
        let name = node.to_owned();
        Box::pin(async move {
            let real = real?;
            let Some((method, path)) = real.ready else {
                // As a started uut without `ready`: ready once its process started.
                return Ok(());
            };
            net::wait_until_ready_with(
                &real.url,
                &method,
                &path,
                real.ready_timeout,
                real.tls.as_ref(),
            )
            .await
            .map_err(|why| Failure::new(&name, why))
        })
    }

    async fn finish(&mut self) {
        if let Some(control) = self.control.take() {
            let (done, closed) = oneshot::channel();
            if control.send(Control::Finish(done)).await.is_ok() {
                let _ = tokio::time::timeout(CLOSE_LIMIT, closed).await;
            }
        }
        if self.pass.take().is_some() {
            eprintln!("session ended");
        }
    }
}
