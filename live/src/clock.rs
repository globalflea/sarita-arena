// Copyright (c) 2026 the Sarita project authors

//! The run loop's end of the bridge: wall-clock time and the inbox (Swift `RealTimeSource` and
//! `LiveBridge.drainInbox`).
//!
//! The run loop stays synchronous and single-owner on its own thread. Time 0 is the first reading (the start of
//! the run loop), so setup before it does not make `at 0ms` rules late. What arrived before time 0 waits in the inbox
//! for the run loop's first drain, which comes after the scenario's own work at time 0 (`run/engine.rs`).
//! `advance_to` blocks the run loop's thread until the target time or until something arrives in the inbox,
//! whichever comes first; it waits on the inbox
//! channel through the live runtime's handle (the run loop never runs on a runtime thread). Everything that
//! arrives from outside (requests to mocks, answers of real nodes, output lines, errors) comes through this one
//! channel, so frames follow arrival order.

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use sarita_arena::VirtualTime;
use sarita_arena::run::{Inbound, TimeSource};
use tokio::runtime::Handle;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::mpsc::error::TryRecvError;

/// At most this many items are taken from the inbox per drain; the rest wait for the next one.
const DRAIN_LIMIT: usize = 4_096;

/// The instant of a run's time 0, set by the run loop's first reading of its clock. Shared with the adapter links,
/// which turn an adapter's own time into the run's (`transport/adapter/clock.rs`).
pub(crate) type RunEpoch = Arc<OnceLock<Instant>>;

/// Wall-clock time plus the inbox of one live run.
#[derive(Debug)]
pub struct WallClock {
    anchor: RunEpoch,
    inbox: UnboundedReceiver<Inbound>,
    /// Taken from the channel while waiting, handed out by the next drain.
    arrived: Vec<Inbound>,
    closed: bool,
    handle: Handle,
}

impl WallClock {
    /// A clock reading `inbox`, waiting through `handle`, whose time 0 becomes `epoch` at its first reading.
    pub(crate) fn new(
        inbox: UnboundedReceiver<Inbound>,
        handle: Handle,
        epoch: RunEpoch,
    ) -> WallClock {
        WallClock {
            anchor: epoch,
            inbox,
            arrived: Vec::new(),
            closed: false,
            handle,
        }
    }

    fn elapsed(&self) -> Duration {
        // The anchor first: the first reading is exactly 0, never negative (Swift read `now` before the anchor).
        let anchor = *self.anchor.get_or_init(Instant::now);
        Instant::now().saturating_duration_since(anchor)
    }
}

/// Whole microseconds, as scenario times and traces count them.
pub(crate) fn virtual_time(elapsed: Duration) -> VirtualTime {
    let micros = u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX);
    VirtualTime::from_ticks(micros.saturating_mul(1_000))
}

impl TimeSource for WallClock {
    fn now(&self) -> VirtualTime {
        virtual_time(self.elapsed())
    }

    fn advance_to(&mut self, target: VirtualTime) -> VirtualTime {
        let now = self.now();
        if !self.arrived.is_empty() || target <= now {
            return now;
        }
        let wait = Duration::from_nanos(target.ticks().saturating_sub(now.ticks()));
        if self.closed {
            // Nothing can arrive any more: only time passes.
            std::thread::sleep(wait);
            return self.now();
        }
        let inbox = &mut self.inbox;
        let received = self
            .handle
            .block_on(async { tokio::time::timeout(wait, inbox.recv()).await });
        match received {
            Ok(Some(item)) => self.arrived.push(item),
            Ok(None) => self.closed = true,
            Err(_) => {}
        }
        self.now()
    }

    fn drain_inbox(&mut self) -> Vec<Inbound> {
        let mut items = std::mem::take(&mut self.arrived);
        while items.len() < DRAIN_LIMIT {
            match self.inbox.try_recv() {
                Ok(item) => items.push(item),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.closed = true;
                    break;
                }
            }
        }
        items
    }

    fn needs_ticks(&self) -> bool {
        true
    }
}
