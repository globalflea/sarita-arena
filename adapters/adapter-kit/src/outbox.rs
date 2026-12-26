// Copyright (c) 2026 the Sarita project authors

//! Where a session's messages to Arena go, in order. Each message gets the next `seq` (1, 2, 3, … without gaps) and
//! the session's `at_us` when it is written to the stream, so neither can be wrong. Held messages (a fault window's
//! stall) wait in their own queue, leave in the order they were held, and carry `held_us`. Both queues are bounded.

use std::pin::Pin;
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tokio_stream::{Stream, StreamExt};
use tonic::Status;

use crate::error::AdapterError;
use crate::proto::{FromAdapter, from_adapter};

/// How many messages may wait to be written to Arena.
const QUEUE: usize = 256;
/// How many held messages may wait for their release.
const HOLD_QUEUE: usize = 16_384;

/// The stream of one session's messages to Arena (what the gRPC `Session` call answers with).
pub type SessionStream = Pin<Box<dyn Stream<Item = Result<FromAdapter, Status>> + Send>>;

enum Out {
    Message(from_adapter::Message, u64),
    End,
}

type Held = (tokio::time::Instant, from_adapter::Message, u64);

/// The queue of one session; clones share it.
#[derive(Clone)]
pub(crate) struct Outbox {
    queue: mpsc::Sender<Out>,
    holds: mpsc::Sender<Held>,
}

impl Outbox {
    /// A queue and the stream that writes it.
    pub(crate) fn new() -> (Outbox, SessionStream) {
        let (queue, received) = mpsc::channel(QUEUE);
        let (holds, mut held) = mpsc::channel::<Held>(HOLD_QUEUE);
        let release = queue.clone();
        tokio::spawn(async move {
            while let Some((at, message, held_us)) = held.recv().await {
                tokio::time::sleep_until(at).await;
                if release.send(Out::Message(message, held_us)).await.is_err() {
                    break;
                }
            }
        });
        let started = Instant::now();
        let mut seq = 0u64;
        let stream = ReceiverStream::new(received)
            .take_while(|out| !matches!(out, Out::End))
            .filter_map(move |out| match out {
                Out::Message(message, held_us) => {
                    seq = seq.saturating_add(1);
                    let at_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
                    Some(Ok(FromAdapter {
                        seq,
                        at_us,
                        held_us,
                        message: Some(message),
                    }))
                }
                Out::End => None,
            });
        (Outbox { queue, holds }, Box::pin(stream))
    }

    /// Queues `message`, waiting for room (cancellation safe: either it is queued or not).
    pub(crate) async fn send(&self, message: from_adapter::Message) -> Result<(), AdapterError> {
        self.queue
            .send(Out::Message(message, 0))
            .await
            .map_err(|_| AdapterError::SessionEnded)
    }

    /// Sends `message` now, or holds it for `delay` first (a fault window), with `held_us` set.
    pub(crate) async fn send_after(
        &self,
        message: from_adapter::Message,
        delay: Option<Duration>,
    ) -> Result<(), AdapterError> {
        let Some(delay) = delay else {
            return self.send(message).await;
        };
        let held_us = u64::try_from(delay.as_micros()).unwrap_or(u64::MAX);
        let now = tokio::time::Instant::now();
        let at = now.checked_add(delay).unwrap_or(now);
        self.holds
            .try_send((at, message, held_us))
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => AdapterError::Overloaded("held messages"),
                mpsc::error::TrySendError::Closed(_) => AdapterError::SessionEnded,
            })
    }

    /// Queues `message` without waiting (from `Drop`): at once when there is room, else from a task.
    pub(crate) fn send_detached(&self, message: from_adapter::Message) {
        if let Err(mpsc::error::TrySendError::Full(out)) =
            self.queue.try_send(Out::Message(message, 0))
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let queue = self.queue.clone();
            runtime.spawn(async move {
                let _ = queue.send(out).await;
            });
        }
    }

    /// Ends the stream after what is queued.
    pub(crate) async fn end(&self) {
        let _ = self.queue.send(Out::End).await;
    }
}
