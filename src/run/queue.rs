// Copyright (c) 2026 the Sarita project authors

//! Work scheduled for a later instant, in (due time, insertion order).

use std::collections::BTreeMap;

use super::Message;
use super::state::{ActionCtx, ActionPath};
use crate::VirtualTime;
use crate::lang::ast::Action;

/// Work due at a virtual instant.
#[derive(Debug, Clone)]
pub(super) enum Work<'p> {
    /// The actions of an `after` block; `base` is that block's path.
    Actions {
        actions: &'p [Action],
        ctx: ActionCtx,
        base: ActionPath,
    },
    /// A message arrives.
    Delivery(Message),
    /// A node's outgoing message: recorded, then routed.
    Output(Message),
    /// A node's timer; ignored unless `generation` is still the timer's armed one.
    Timer {
        node: String,
        name: String,
        generation: u64,
    },
    /// The `within` window of an expectation ends.
    WatcherDeadline(u64),
    /// The `at` / `every` scenario rule at this position is due.
    Trigger(usize),
    /// A disconnect of this node ends (frame `RECONNECTED`).
    Reconnect(String),
    /// A node the scenario stopped comes back in a virtual run (frame `UUT_READY`, delivered to `Arena`), unless a
    /// later `chaos crash|stop|start` of the node came first (`generation`).
    Process { message: Message, generation: u64 },
}

impl Work<'_> {
    /// Whether this work may change places with other work due at the same time when ties are explored:
    /// everything the scenario or its system does, but not the end of an expectation window, so a message due
    /// exactly at a deadline keeps its order relative to it (Swift `PendingWork.isReorderable`; Swift's telemetry
    /// `record` work, the other exception, only exists for in-process system adapters).
    pub(super) fn is_reorderable(&self) -> bool {
        match self {
            Work::WatcherDeadline(_) => false,
            Work::Actions { .. }
            | Work::Delivery(_)
            | Work::Output(_)
            | Work::Timer { .. }
            | Work::Trigger(_)
            | Work::Reconnect(_)
            | Work::Process { .. } => true,
        }
    }
}

/// Pending work keyed by (due time, insertion order): first in, first out among equal times.
#[derive(Debug, Default)]
pub(super) struct Queue<'p> {
    items: BTreeMap<(VirtualTime, u64), Work<'p>>,
    next_order: u64,
}

impl<'p> Queue<'p> {
    pub(super) fn schedule(&mut self, due: VirtualTime, work: Work<'p>) {
        self.items.insert((due, self.next_order), work);
        self.next_order = self.next_order.saturating_add(1);
    }

    /// Removes and returns the earliest work due at or before `now`, first in, first out among equal times. With
    /// ties explored, `Engine::next_work` (`ties.rs`) may take another of the tied items instead.
    pub(super) fn pop_due(&mut self, now: VirtualTime) -> Option<Work<'p>> {
        let (&key, _) = self.items.first_key_value()?;
        if key.0 > now {
            return None;
        }
        self.items.remove(&key)
    }

    /// The key of the earliest work if it is due at or before `now`, and whether that work is reorderable.
    pub(super) fn head_due(&self, now: VirtualTime) -> Option<(VirtualTime, bool)> {
        let (&(due, _), work) = self.items.first_key_value()?;
        (due <= now).then_some((due, work.is_reorderable()))
    }

    /// The run of reorderable work at the head of the items due at `due`, in first-in-first-out order, up to the
    /// first item that is not reorderable.
    pub(super) fn reorderable_run(&self, due: VirtualTime) -> Vec<((VirtualTime, u64), &Work<'p>)> {
        self.items
            .range((due, 0)..=(due, u64::MAX))
            .take_while(|(_, work)| work.is_reorderable())
            .map(|(key, work)| (*key, work))
            .collect()
    }

    /// Removes the work with this key.
    pub(super) fn remove(&mut self, key: (VirtualTime, u64)) -> Option<Work<'p>> {
        self.items.remove(&key)
    }

    pub(super) fn has_due(&self, now: VirtualTime) -> bool {
        self.next_due().is_some_and(|due| due <= now)
    }

    pub(super) fn next_due(&self) -> Option<VirtualTime> {
        self.items.first_key_value().map(|((due, _), _)| *due)
    }

    pub(super) fn len(&self) -> usize {
        self.items.len()
    }
}
