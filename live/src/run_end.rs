// Copyright (c) 2026 the Sarita project authors

//! After a live run: what arrived while it was being stopped, and the processes that ended by themselves.

use std::collections::BTreeSet;

use sarita_arena::run::{Inbound, RunOutcome, TimeSource};
use sarita_arena::trace::Frame;

use crate::clock::WallClock;

/// Says once per node that its process ended by itself during the run (frame `UUT_EXITED`).
pub(crate) fn say_exits(outcome: &RunOutcome, say: &mut dyn FnMut(&str)) {
    let mut told = BTreeSet::new();
    for frame in outcome
        .frames
        .iter()
        .filter(|f| f.event_type == "UUT_EXITED")
    {
        if told.insert(frame.source_node.clone()) {
            say(&format!(
                "   ⚠️ UUT exited:      {} ended by itself at {}: {}",
                frame.source_node,
                frame.timestamp.clock_string(),
                frame.payload
            ));
        }
    }
}

/// What arrived after the run's last look at its inbox, while it was being stopped: log lines (the
/// output of the services under test as they stop, adapters' `Log`) become `UUT_LOG` frames at the end time, after
/// the run's own frames; they take no part in its checks. Bytes that left for a message of the run are added to its
/// frame. Anything else (an error, an event, an answer) is no
/// longer part of the run and is dropped.
pub(crate) fn record_after_the_end(outcome: &mut RunOutcome, clock: &mut WallClock) {
    let end = outcome.report.end_time;
    for _ in 0..64 {
        let items = clock.drain_inbox();
        if items.is_empty() {
            break;
        }
        for item in items {
            let (mut stamp, mut item) = (None, item);
            while let Inbound::Stamped(time, inner) = item {
                stamp = stamp.or(Some(time.at));
                item = *inner;
            }
            if let Inbound::Written { frame, bytes } = &item {
                let mut frames = outcome.frames.iter_mut();
                if let Some(found) = frames.find(|f| f.sequence_id == *frame) {
                    found.add_bytes(bytes);
                }
            }
            if let Inbound::Log { source, line } = item {
                let sequence = outcome
                    .frames
                    .last()
                    .map_or(1, |f| f.sequence_id.saturating_add(1));
                let frame = Frame::new(sequence, end, source, "UUT_LOG", line);
                outcome.frames.push(frame.with_source_time(stamp));
            }
        }
    }
}
