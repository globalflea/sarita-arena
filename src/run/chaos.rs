// Copyright (c) 2026 the Sarita project authors

//! The scenario's faults (guide chapter 10), as the run's [`FaultHooks`]: `chaos` actions inject them, each active
//! in the half-open window [start, start + duration) of virtual time, until `heal all` ends them all.
//!
//! The faults are state of one run (the plan stays immutable). Random decisions go through the oracle in Swift's
//! order and only while a matching fault is active, so a run without faults keeps its generator words.

use std::collections::BTreeSet;

use sarita_sim::{ChoiceError, ChoiceOracle};

use super::hooks::{FaultHooks, Impairment, Routed};
use super::message::Message;
use crate::VirtualTime;
use crate::lang::ast::{ChaosFault, Endpoint, MessageFault};
use crate::mock::MockPlan;

/// How long a crash without `restart after` lasts: 10^15 µs, effectively the rest of the run.
const UNTIL_END_OF_RUN: VirtualTime = VirtualTime::from_ticks(1_000_000_000_000_000_000);

/// A fault while it is active.
#[derive(Debug, Clone, PartialEq)]
enum Active {
    /// No message passes between the groups, either way.
    Partition(BTreeSet<String>, BTreeSet<String>),
    /// `drop on`: loss on all traffic to and from the node.
    Drop { target: String, rate: f64 },
    /// `latency on`: extra delay on all traffic to and from the node.
    Latency { target: String, delay: VirtualTime },
    /// The node neither sends nor receives; its timers do not fire.
    Crash(String),
    /// `chaos stop`: as a crash, and messages to it are refused (a request is answered 599); `heal all` does not
    /// end it.
    Stopped(String),
    /// A message fault in one direction.
    Message(MessageFault),
    /// The node (or every instance of a template) is offline.
    Disconnect(Endpoint),
}

#[derive(Debug, Clone, PartialEq)]
struct Scheduled {
    fault: Active,
    start: VirtualTime,
    end: VirtualTime,
}

/// The faults of one run.
#[derive(Debug, Clone)]
pub struct Chaos<'p> {
    pub(super) mocks: &'p MockPlan,
    faults: Vec<Scheduled>,
}

impl<'p> Chaos<'p> {
    /// No faults yet; `mocks` tells which nodes `Template[*]` names.
    pub fn new(mocks: &'p MockPlan) -> Chaos<'p> {
        Chaos {
            mocks,
            faults: Vec::new(),
        }
    }

    /// The faults active at `now`, in the order they were injected.
    fn active(&self, now: VirtualTime) -> impl Iterator<Item = &Active> {
        self.faults
            .iter()
            .filter(move |s| s.start <= now && now < s.end)
            .map(|s| &s.fault)
    }

    /// Whether `node` is crashed at `now`.
    pub fn is_crashed(&self, node: &str, now: VirtualTime) -> bool {
        self.active(now)
            .any(|f| matches!(f, Active::Crash(target) if target == node))
    }

    /// Whether `node` was stopped by `chaos stop` and has not come back at `now`.
    pub fn is_stopped(&self, node: &str, now: VirtualTime) -> bool {
        self.active(now)
            .any(|f| matches!(f, Active::Stopped(target) if target == node))
    }

    /// Ends, at `now`, the active crashes (when `crashes`) and stops of `node`.
    fn end_down(&mut self, node: &str, crashes: bool, now: VirtualTime) {
        for scheduled in &mut self.faults {
            let down = match &scheduled.fault {
                Active::Stopped(target) => target == node,
                Active::Crash(target) => crashes && target == node,
                _ => false,
            };
            if down && scheduled.start <= now && now < scheduled.end {
                scheduled.end = now;
            }
        }
    }

    /// Whether `node` is disconnected at `now`.
    pub fn is_disconnected(&self, node: &str, now: VirtualTime) -> bool {
        self.active(now)
            .any(|f| matches!(f, Active::Disconnect(target) if self.mocks.matches(target, node)))
    }

    /// The message faults active at `now` that act on a message from `source` to `target`, in injection order.
    pub(super) fn message_faults(
        &self,
        source: &str,
        target: &str,
        now: VirtualTime,
    ) -> Vec<&MessageFault> {
        self.active(now)
            .filter_map(|f| match f {
                Active::Message(m) => Some(m),
                _ => None,
            })
            .filter(|m| {
                let node = match m.direction {
                    crate::lang::ast::Direction::To => target,
                    crate::lang::ast::Direction::From => source,
                };
                self.mocks.matches(&m.target, node)
            })
            .collect()
    }

    /// Drop probability and extra delay that `drop on` and `latency on` impose on traffic to or from `node`: drop
    /// rates combine as independent losses, delays add up.
    fn at_node(&self, node: &str, now: VirtualTime) -> (f64, VirtualTime) {
        let mut survive = 1.0;
        let mut delay = VirtualTime::ZERO;
        for fault in self.active(now) {
            match fault {
                Active::Drop { target, rate } if target == node => {
                    survive *= 1.0 - rate.clamp(0.0, 1.0);
                }
                Active::Latency {
                    target,
                    delay: extra,
                } if target == node => {
                    delay = delay.saturating_add(*extra);
                }
                _ => {}
            }
        }
        (1.0 - survive, delay)
    }

    fn schedule(&mut self, fault: Active, now: VirtualTime, duration: VirtualTime) {
        self.faults.push(Scheduled {
            fault,
            start: now,
            end: now.saturating_add(duration),
        });
    }
}

impl FaultHooks for Chaos<'_> {
    fn blocked(&mut self, source: &str, target: &str, now: VirtualTime) -> Option<String> {
        if self.is_stopped(source, now) || self.is_stopped(target, now) {
            return Some(super::process::STOPPED.to_owned());
        }
        (self.is_crashed(source, now) || self.is_crashed(target, now))
            .then(|| "node crashed".to_owned())
    }

    fn partitioned(&mut self, source: &str, target: &str, now: VirtualTime) -> bool {
        self.active(now).any(|f| match f {
            Active::Partition(a, b) => {
                (a.contains(source) && b.contains(target))
                    || (b.contains(source) && a.contains(target))
            }
            _ => false,
        })
    }

    fn impairment(&mut self, source: &str, target: &str, now: VirtualTime) -> Impairment {
        let (at_source, delay_source) = self.at_node(source, now);
        let (at_target, delay_target) = self.at_node(target, now);
        Impairment {
            drop_rate: 1.0 - (1.0 - at_source) * (1.0 - at_target),
            extra_delay: delay_source.saturating_add(delay_target),
        }
    }

    fn copies(
        &mut self,
        message: &Message,
        now: VirtualTime,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<Routed, ChoiceError> {
        super::message_faults::apply(self, message, now, oracle)
    }

    fn down_at_delivery(&mut self, target: &str, now: VirtualTime) -> bool {
        self.is_crashed(target, now) || self.is_stopped(target, now)
    }

    fn stopped(&mut self, node: &str, now: VirtualTime) -> bool {
        self.is_stopped(node, now)
    }

    fn inject(&mut self, fault: &ChaosFault, now: VirtualTime) {
        match fault {
            ChaosFault::Partition {
                group_a,
                group_b,
                duration,
            } => {
                let groups = Active::Partition(
                    group_a.iter().cloned().collect(),
                    group_b.iter().cloned().collect(),
                );
                self.schedule(groups, now, duration.to_virtual_time());
            }
            ChaosFault::Drop {
                target,
                rate,
                duration,
            } => {
                let drop = Active::Drop {
                    target: target.clone(),
                    rate: *rate,
                };
                self.schedule(drop, now, duration.to_virtual_time());
            }
            ChaosFault::Latency {
                target,
                delay,
                duration,
            } => {
                let latency = Active::Latency {
                    target: target.clone(),
                    delay: delay.to_virtual_time(),
                };
                self.schedule(latency, now, duration.to_virtual_time());
            }
            ChaosFault::Crash {
                target,
                restart_after,
            } => {
                let until = restart_after.map_or(UNTIL_END_OF_RUN, |d| d.to_virtual_time());
                self.schedule(Active::Crash(target.clone()), now, until);
            }
            ChaosFault::Stop {
                target,
                restart_after,
            } => {
                // The latest action decides when the node comes back.
                self.end_down(target, false, now);
                let until = restart_after.map_or(UNTIL_END_OF_RUN, |d| d.to_virtual_time());
                self.schedule(Active::Stopped(target.clone()), now, until);
            }
            ChaosFault::Start { target } => self.end_down(target, true, now),
            // A stop is an action on the node, not a fault of the network: it outlasts `heal all`.
            ChaosFault::HealAll => self
                .faults
                .retain(|s| matches!(s.fault, Active::Stopped(_))),
            ChaosFault::Message(m) => {
                self.schedule(
                    Active::Message(m.clone()),
                    now,
                    m.duration.to_virtual_time(),
                );
            }
            ChaosFault::Disconnect { target, duration } => {
                self.schedule(
                    Active::Disconnect(target.clone()),
                    now,
                    duration.to_virtual_time(),
                );
            }
            // Device faults are deliveries to mocks, scheduled by the run loop; nothing stays active.
            ChaosFault::Device { .. } => {}
        }
    }
}
