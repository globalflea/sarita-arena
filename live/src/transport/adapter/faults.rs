// Copyright (c) 2026 the Sarita project authors

//! Fault windows at the adapter (`Fault` in the schema). The run loop decides and records
//! every fault; what an adapter that declared `FAULTS` gets is a `stall` window on the traffic it sends to Arena (to
//! a `MOCK` node from outside: `DIRECTION_INBOUND`; from a `REAL` node: `DIRECTION_OUTBOUND`), which it applies at its
//! edge, reporting each hold in `held_us`. Arena maps that back to the time the message reached the adapter, so it
//! needs the adapter's clock: an adapter that did not answer `Ping` is sent no windows. Everything else (faults on
//! traffic Arena sends, per-message random faults) stays at the coordinator. An adapter whose nodes a fault covers
//! but that will not apply it is named once: the run says that faults on its traffic are applied at the coordinator
//! only.

use std::collections::BTreeSet;

use sarita_arena::lang::ast::MessageFaultKind;
use sarita_arena::run::Inbound;
use sarita_arena::value::Value;
use tokio::sync::watch;

use super::AdapterTransport;
use super::clock::Estimate;
use super::proto::{self, Direction, from_arena};
use super::value::to_proto;
use crate::bridge::FaultWindow;

/// What the transport knows about applying faults at its adapter.
#[derive(Debug)]
pub(crate) struct Faults {
    /// The adapter declared `FAULTS`.
    capable: bool,
    /// Its clock estimate (windows need it).
    clock: watch::Receiver<Estimate>,
    told: bool,
    next_id: u64,
    /// Nodes with a window sent (for `heal`).
    open: BTreeSet<String>,
}

impl Faults {
    /// For an adapter that declared `FAULTS` (`capable`) or not, whose clock estimate is `clock`.
    pub(crate) fn new(capable: bool, clock: watch::Receiver<Estimate>) -> Faults {
        Faults {
            capable,
            clock,
            told: false,
            next_id: 0,
            open: BTreeSet::new(),
        }
    }
}

impl AdapterTransport {
    /// Passes `window` on as `Fault` messages where the adapter applies it; says once when it will not.
    pub(super) fn apply(&mut self, window: &FaultWindow) {
        if self.down().is_some() {
            return;
        }
        match window {
            FaultWindow::Heal => {
                for node in std::mem::take(&mut self.faults.open) {
                    self.send_fault(node, Direction::Unspecified, "heal", Value::Null, 0);
                }
            }
            FaultWindow::Message {
                nodes,
                to,
                kind,
                duration,
            } => {
                let mine: Vec<String> = nodes.iter().filter(|n| self.serves(n)).cloned().collect();
                if mine.is_empty() {
                    return;
                }
                let clock_known = self.faults.clock.borrow().round_trip.is_some();
                if !(self.faults.capable && clock_known) {
                    self.tell_coordinator_only(clock_known);
                    return;
                }
                let MessageFaultKind::Stall { delay } = kind else {
                    return;
                };
                let params = Value::Object(
                    [(
                        "delayUs".to_owned(),
                        Value::Integer(i64::try_from(delay.as_micros()).unwrap_or(i64::MAX)),
                    )]
                    .into(),
                );
                for node in mine {
                    let direction = match (*to, self.mocks.contains(&node)) {
                        (true, true) => Direction::Inbound,
                        (false, false) => Direction::Outbound,
                        // Traffic Arena sends: the run loop holds it before it leaves.
                        _ => continue,
                    };
                    self.faults.open.insert(node.clone());
                    let kind = "stall";
                    let for_us = duration.as_micros();
                    self.send_fault(node, direction, kind, params.clone(), for_us);
                }
            }
        }
    }

    fn send_fault(
        &mut self,
        node: String,
        direction: Direction,
        kind: &str,
        params: Value,
        for_us: u64,
    ) {
        self.faults.next_id = self.faults.next_id.saturating_add(1);
        let fault = proto::Fault {
            id: self.faults.next_id,
            node,
            direction: direction as i32,
            kind: kind.to_owned(),
            params: Some(to_proto(&params, false)),
            for_us,
        };
        self.send(from_arena::Message::Fault(fault));
    }

    fn tell_coordinator_only(&mut self, clock_known: bool) {
        if self.faults.told {
            return;
        }
        self.faults.told = true;
        let line = if self.faults.capable && !clock_known {
            format!(
                "adapter {} declared FAULTS but did not answer Ping: faults on its traffic are applied at the coordinator only",
                self.name
            )
        } else {
            format!(
                "adapter {} did not declare FAULTS: faults on its traffic are applied at the coordinator only",
                self.name
            )
        };
        let _ = self.inbox.send(Inbound::Log {
            source: self.name.clone(),
            line,
        });
    }
}
