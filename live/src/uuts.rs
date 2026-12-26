// Copyright (c) 2026 the Sarita project authors

//! The real nodes of an environment (Swift `LiveUUTs`): launched once and shared by the scenarios of a suite, or
//! by one run. A node without `start` is not launched: Arena only waits for its `ready` check (it was started by a
//! hook or by hand).

use sarita_arena::run::Inbound;
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::Instant;

use crate::LiveError;
use crate::bridge::{Bridge, Command};
use crate::env::UutSpec;
use crate::packs::{Clients, carrier_of};
use crate::process::UutProcess;
use crate::runtime::LiveRuntime;

/// The real nodes, in environment order.
pub struct LiveUuts {
    pub(crate) processes: Vec<UutProcess>,
    pub(crate) checks: std::sync::Arc<Checks>,
    /// The nodes the last scenario left down (a suite starts them again before the next one).
    pub(crate) left_down: Vec<String>,
}

/// The `ready` checks and resets of the real nodes, each done as the pack named by the node's `protocol:` does it
/// (`packs::Capabilities`). A node behind an adapter has none here: its adapter does them.
pub(crate) struct Checks {
    clients: Clients,
}

impl Checks {
    fn new() -> Result<Checks, LiveError> {
        Ok(Checks {
            clients: Clients::new()?,
        })
    }

    /// Waits until `uut` is up, at most its `readyTimeout`.
    pub(crate) async fn ready(&self, uut: &mut UutProcess) -> Result<(), LiveError> {
        let deadline = Instant::now() + uut.spec().ready_timeout;
        self.ready_by(uut, deadline).await
    }

    /// Waits until `uut` is up or `deadline` passes (at once without a probe).
    pub(crate) async fn ready_by(
        &self,
        uut: &mut UutProcess,
        deadline: Instant,
    ) -> Result<(), LiveError> {
        let carrier = carrier_of(uut.spec())?;
        match carrier.as_ref().and_then(|c| c.capabilities().probe()) {
            Some(probe) => probe.wait(uut, &self.clients, deadline).await,
            None => Ok(()),
        }
    }

    async fn reset(&self, uut: &UutProcess) -> Result<(), LiveError> {
        let carrier = carrier_of(uut.spec())?;
        match carrier.as_ref().and_then(|c| c.capabilities().reset()) {
            Some(reset) => reset.reset(uut, &self.clients).await,
            None => Ok(()),
        }
    }
}

impl LiveUuts {
    /// Nodes for `specs`, not started; registered with the runtime's interrupt watcher when it has one.
    pub fn new(specs: Vec<UutSpec>, runtime: &LiveRuntime) -> Result<LiveUuts, LiveError> {
        let interrupts = runtime.interrupts();
        Ok(LiveUuts {
            processes: specs
                .into_iter()
                .map(|spec| UutProcess::new(spec, interrupts.clone()))
                .collect(),
            checks: std::sync::Arc::new(Checks::new()?),
            left_down: Vec::new(),
        })
    }

    /// Starts every node that has a `start` command and waits for its `ready` check, one after another.
    pub fn launch(
        &mut self,
        runtime: &LiveRuntime,
        say: &mut dyn FnMut(&str),
    ) -> Result<(), LiveError> {
        self.launch_with(runtime, None, say)
    }

    /// [`launch`](Self::launch); with `bridge` (a run whose adapters are already `Ready`), a node behind an adapter
    /// is then confirmed reachable by its adapter (`AwaitNode`) before the next one starts.
    pub(crate) fn launch_with(
        &mut self,
        runtime: &LiveRuntime,
        bridge: Option<&Bridge>,
        say: &mut dyn FnMut(&str),
    ) -> Result<(), LiveError> {
        let checks = &*self.checks;
        for uut in &mut self.processes {
            let started = uut.spec().start.is_some();
            let via = uut.spec().via.clone().filter(|_| started);
            let confirmed = runtime.block_on(async {
                uut.start()?;
                checks.ready(uut).await?;
                match (via.as_deref(), bridge) {
                    (Some(adapter), Some(bridge)) => {
                        let (answer, answered) = tokio::sync::oneshot::channel();
                        let node = uut.spec().name.clone();
                        let _ = bridge.commands.send(Command::Await(node, answer));
                        uut.wait_until_reachable(adapter, answered).await
                    }
                    _ => Ok(false),
                }
            })?;
            let spec = uut.spec();
            let place = match &spec.via {
                Some(adapter) if confirmed => format!("via adapter {adapter} (reachable)"),
                Some(adapter) => format!("via adapter {adapter}"),
                None => match &spec.listen {
                    Some(listen) if spec.url.is_empty() => format!("heard at {listen}"),
                    _ => format!("at {}", spec.url),
                },
            };
            say(&format!("   • UUT ready:       {} {place}", spec.name));
        }
        Ok(())
    }

    /// Sends output lines to `inbox` from now on (`None`: only keep them).
    pub fn attach(&self, inbox: Option<UnboundedSender<Inbound>>) {
        for uut in &self.processes {
            uut.attach(inbox.clone());
        }
    }

    /// Calls every node's `reset`.
    pub fn reset(&self, runtime: &LiveRuntime) -> Result<(), LiveError> {
        for uut in &self.processes {
            runtime.block_on(self.checks.reset(uut))?;
        }
        Ok(())
    }

    /// Stops the nodes Arena started.
    pub fn stop(&mut self, runtime: &LiveRuntime) {
        for uut in &mut self.processes {
            runtime.block_on(uut.stop());
        }
    }

    /// The base URL of a node, for `http` hooks.
    pub fn url(&self, node: &str) -> Option<&str> {
        self.processes
            .iter()
            .find(|p| p.spec().name == node)
            .map(|p| p.spec().url.as_str())
    }

    /// A node's `tls { }` settings, for `http` hooks.
    pub fn tls(&self, node: &str) -> Option<&crate::env::ClientTls> {
        self.processes
            .iter()
            .find(|p| p.spec().name == node)
            .and_then(|p| p.spec().tls.as_ref())
    }

    /// The adapter a node is reached through (its `protocol`), if any.
    pub fn via(&self, node: &str) -> Option<&str> {
        self.processes
            .iter()
            .find(|p| p.spec().name == node)
            .and_then(|p| p.spec().via.as_deref())
    }

    /// The nodes, for tests and diagnostics.
    pub fn processes(&self) -> &[UutProcess] {
        &self.processes
    }
}
