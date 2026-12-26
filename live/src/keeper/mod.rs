// Copyright (c) 2026 the Sarita project authors

//! The real nodes while a scenario runs. Each `uut` is lent to a keeper, one task of the
//! live runtime that owns it until the end of the run: it carries out `chaos crash|stop|start` (an [`Op`] from the
//! run's faults, never awaited by the run loop), waits for readiness after a restart in the background, notices a
//! process that ends by itself, and reports each change through the run's inbox (`UUT_STOPPED`, `UUT_READY`,
//! `UUT_EXITED`, notes and errors). At the end of the run every keeper hands its node back ([`Keepers::finish`]):
//! a restart still waiting is cancelled, a readiness check still running is dropped, and the end-of-run stop then
//! applies to whatever is running.
//!
//! The states of a node: **up** (running and ready, or not started by Arena); **down by the scenario** (after
//! `chaos crash|stop`, until `UUT_READY`: what Arena sends it is refused, see the core's `process.rs`); **starting**
//! (a restart or `chaos start` began; still "down" for traffic until `UUT_READY`); **down by itself** (its process
//! ended without Arena stopping it: `UUT_EXITED`; traffic to it fails as to any unreachable node).

mod frames;
mod lend;
mod steps;
mod task;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use sarita_arena::run::Inbound;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::watch;
use tokio::task::JoinHandle;

pub(crate) use self::frames::clock;
use crate::bridge::Bridge;
use crate::process::UutProcess;
use crate::runtime::LiveRuntime;
use crate::uuts::Checks;

/// What the scenario asks of a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    /// `chaos crash` (`kill`: SIGKILL to the group) or `chaos stop` (SIGTERM, SIGKILL after 5 s); back after
    /// `restart_after` when given.
    Stop {
        kill: bool,
        restart_after: Option<Duration>,
    },
    /// `chaos start`.
    Start,
}

/// A node handed back at the end of the run.
pub(crate) struct Kept {
    /// The node.
    pub(crate) uut: UutProcess,
    /// Whether the scenario left it down (stopped, or not ready again).
    pub(crate) left_down: bool,
}

/// What every keeper of a run shares.
pub(crate) struct Context {
    /// The run's inbox.
    pub(crate) inbox: UnboundedSender<Inbound>,
    /// `ready` checks.
    pub(crate) checks: Arc<Checks>,
    /// The dispatcher, for `AwaitNode` of a node behind an adapter.
    pub(crate) bridge: Bridge,
}

/// The keepers of one run.
pub(crate) struct Keepers {
    ops: BTreeMap<String, UnboundedSender<Op>>,
    tasks: Vec<JoinHandle<Kept>>,
    finish: watch::Sender<bool>,
}

/// The longest wait for a keeper to hand its node back (a stop or command in progress ends well within it).
const HAND_BACK: Duration = Duration::from_secs(30);

impl Keepers {
    /// One keeper per node, in order, on `runtime`.
    pub(crate) fn spawn(
        runtime: &LiveRuntime,
        nodes: Vec<UutProcess>,
        context: Context,
    ) -> Keepers {
        let context = Arc::new(context);
        let (finish, finished) = watch::channel(false);
        let mut ops = BTreeMap::new();
        let mut tasks = Vec::new();
        for uut in nodes {
            let (sender, receiver) = unbounded_channel();
            if uut.spec().is_controllable() {
                ops.insert(uut.spec().name.clone(), sender);
            }
            let keeper = task::keep(uut, receiver, finished.clone(), Arc::clone(&context));
            tasks.push(runtime.handle().spawn(keeper));
        }
        Keepers { ops, tasks, finish }
    }

    /// Where the run's faults send the scenario's actions, by node (only nodes Arena can stop and start).
    pub(crate) fn senders(&self) -> BTreeMap<String, UnboundedSender<Op>> {
        self.ops.clone()
    }

    /// Ends every keeper and takes the nodes back, in order. A keeper that does not hand its node back in time is
    /// aborted: its node is dropped, which kills what it was running.
    pub(crate) fn finish(self, runtime: &LiveRuntime) -> Vec<Kept> {
        let _ = self.finish.send(true);
        let mut kept = Vec::new();
        for mut handle in self.tasks {
            let joined =
                runtime.block_on(async { tokio::time::timeout(HAND_BACK, &mut handle).await });
            match joined {
                Ok(Ok(node)) => kept.push(node),
                Ok(Err(_)) => {}
                Err(_) => handle.abort(),
            }
        }
        kept
    }
}
