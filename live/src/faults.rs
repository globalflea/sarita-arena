// Copyright (c) 2026 the Sarita project authors

//! The faults of a live run ([`LiveFaults`]): the scenario's `chaos` faults, decided and recorded by the run loop
//! exactly as in a virtual run, plus what only a live run has. `chaos disconnect` of a mock takes its transport down
//! (`Command::Connected`). A message fault window is also announced to the transports (`Command::Fault`), so an
//! adapter that declared `FAULTS` can apply a stall at its edge: it holds what reaches it
//! and says how long (`held_us`). For such a message the faults are evaluated at the time it reached the adapter
//! (its source time) rather than at its arrival, with the same draws in the same order and the same frames, and the
//! hold the adapter already applied is taken off the delay. When the adapter held a message that the run's faults
//! do not hold (its window and Arena's differ at an edge), Arena's decision stands: the message is delivered at
//! once, no `FAULT_APPLIED` frame is recorded for it, and the run says so once.
//!
//! `chaos crash|stop|start` of a `uut` Arena can stop and start is not a fault of the
//! network: it is sent to the node's keeper ([`Op`]), and the node is "down by the scenario" from the action until
//! its `UUT_READY` (what Arena sends it meanwhile is refused and a request answered 599). For every other node the
//! actions keep the virtual meaning.

use std::collections::{BTreeMap, BTreeSet};

use sarita_arena::VirtualTime;
use sarita_arena::lang::ast::{ChaosFault, Direction, Endpoint};
use sarita_arena::mock::MockPlan;
use sarita_arena::run::{Chaos, FaultHooks, FaultNote, Impairment, Message, Routed};
use sarita_sim::{ChoiceError, ChoiceOracle};

use tokio::sync::mpsc::UnboundedSender;

use crate::bridge::{Bridge, Command, FaultWindow};
use crate::keeper::Op;

/// The scenario's faults, plus mock transports taken down by `chaos disconnect` and fault windows announced to the
/// transports.
pub(crate) struct LiveFaults<'p> {
    pub(crate) chaos: Chaos<'p>,
    pub(crate) mocks: &'p MockPlan,
    pub(crate) bridge: Bridge,
    /// Whether a hold at an adapter that Arena's faults did not decide was already reported.
    pub(crate) told_mismatch: bool,
    /// The keepers of the nodes Arena can stop and start, by node.
    pub(crate) processes: BTreeMap<String, UnboundedSender<Op>>,
    /// Those of them down by the scenario's own action (until their `UUT_READY`).
    pub(crate) down: BTreeSet<String>,
    /// Those of them whose process ended by itself (until the scenario starts them again).
    pub(crate) exited: BTreeSet<String>,
}

impl<'p> LiveFaults<'p> {
    /// The faults of `mocks`' run, announced through `bridge`.
    pub(crate) fn new(mocks: &'p MockPlan, bridge: Bridge) -> LiveFaults<'p> {
        LiveFaults {
            chaos: Chaos::new(mocks),
            mocks,
            bridge,
            told_mismatch: false,
            processes: BTreeMap::new(),
            down: BTreeSet::new(),
            exited: BTreeSet::new(),
        }
    }

    /// The scenario's process actions go to these keepers.
    pub(crate) fn with_processes(
        mut self,
        processes: BTreeMap<String, UnboundedSender<Op>>,
    ) -> Self {
        self.processes = processes;
        self
    }

    /// Sends a process action to `node`'s keeper; false when Arena does not control the node.
    fn process_action(&mut self, fault: &ChaosFault) -> bool {
        let (node, op) = match fault {
            ChaosFault::Crash {
                target,
                restart_after,
            }
            | ChaosFault::Stop {
                target,
                restart_after,
            } => {
                let kill = matches!(fault, ChaosFault::Crash { .. });
                let restart_after =
                    restart_after.map(|d| std::time::Duration::from_micros(d.as_micros()));
                (
                    target,
                    Op::Stop {
                        kill,
                        restart_after,
                    },
                )
            }
            ChaosFault::Start { target } => (target, Op::Start),
            _ => return false,
        };
        let Some(keeper) = self.processes.get(node) else {
            return false;
        };
        match op {
            Op::Stop { .. } => {
                self.exited.remove(node);
                self.down.insert(node.clone());
            }
            Op::Start => {
                // A node that is up stays up (its keeper says so); one that is down comes back at `UUT_READY`.
                if self.exited.remove(node) {
                    self.down.insert(node.clone());
                }
            }
        }
        let _ = keeper.send(op);
        true
    }

    /// The nodes `endpoint` names (a template's instances).
    fn nodes(&self, endpoint: &Endpoint) -> BTreeSet<String> {
        let mut nodes: BTreeSet<String> = self
            .mocks
            .instances
            .keys()
            .filter(|node| self.mocks.matches(endpoint, node))
            .cloned()
            .collect();
        if let Endpoint::Node(name) = endpoint {
            nodes.insert(name.clone());
        }
        nodes
    }
}

impl FaultHooks for LiveFaults<'_> {
    fn blocked(&mut self, source: &str, target: &str, now: VirtualTime) -> Option<String> {
        self.chaos.blocked(source, target, now)
    }

    fn partitioned(&mut self, source: &str, target: &str, now: VirtualTime) -> bool {
        self.chaos.partitioned(source, target, now)
    }

    fn impairment(&mut self, source: &str, target: &str, now: VirtualTime) -> Impairment {
        self.chaos.impairment(source, target, now)
    }

    fn copies(
        &mut self,
        message: &Message,
        now: VirtualTime,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<Routed, ChoiceError> {
        let Some(stamp) = message.source_time.filter(|s| s.held > VirtualTime::ZERO) else {
            return self.chaos.copies(message, now, oracle);
        };
        // Held at the adapter: decided as of when it reached the adapter, the hold already served.
        let mut routed = self.chaos.copies(message, stamp.at.min(now), oracle)?;
        let stalled = routed
            .notes
            .iter()
            .any(|n| n.event_type == "FAULT_APPLIED" && n.payload.starts_with("stall|"));
        for copy in &mut routed.copies {
            copy.delay = copy.delay - stamp.held;
        }
        if !stalled && !self.told_mismatch {
            self.told_mismatch = true;
            routed.notes.push(FaultNote {
                source: "Chaos".into(),
                event_type: "LOG".into(),
                payload: format!(
                    "a message to {} was held {} at its adapter, outside the stall the run decided: the run's decision is recorded (said once)",
                    message.target,
                    stamp.held.clock_string()
                ),
            });
        }
        Ok(routed)
    }

    fn down_at_delivery(&mut self, target: &str, now: VirtualTime) -> bool {
        self.chaos.down_at_delivery(target, now)
    }

    fn inject(&mut self, fault: &ChaosFault, now: VirtualTime) {
        if self.process_action(fault) {
            return;
        }
        self.chaos.inject(fault, now);
        let window = match fault {
            ChaosFault::Message(fault) => FaultWindow::Message {
                nodes: self.nodes(&fault.target),
                to: fault.direction == Direction::To,
                kind: fault.kind.clone(),
                duration: fault.duration.to_virtual_time(),
            },
            ChaosFault::HealAll => FaultWindow::Heal,
            _ => return,
        };
        self.bridge.send(Command::Fault(window));
    }

    fn stopped(&mut self, node: &str, now: VirtualTime) -> bool {
        self.down.contains(node) || self.chaos.stopped(node, now)
    }

    fn controls_process(&self, node: &str) -> bool {
        self.processes.contains_key(node)
    }

    fn process_changed(&mut self, node: &str, event_type: &str, _now: VirtualTime) {
        match event_type {
            "UUT_READY" => {
                self.down.remove(node);
            }
            "UUT_EXITED" => {
                self.down.remove(node);
                self.exited.insert(node.to_owned());
            }
            _ => {}
        }
    }

    fn connection_changed(&mut self, node: &str, connected: bool, now: VirtualTime) {
        self.chaos.connection_changed(node, connected, now);
        self.bridge
            .send(Command::Connected(node.to_owned(), connected));
    }
}
