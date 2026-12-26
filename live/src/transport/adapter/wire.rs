// Copyright (c) 2026 the Sarita project authors

//! The two ends of a session as Arena holds them: [`Outbound`] queues messages for the adapter without ever
//! waiting (the link's own writer task, `writer.rs`, moves them into the gRPC call; a link whose writer finds no room
//! for [`SEND_LIMIT`] has stopped reading) and [`Inbound`] reads the adapter's messages, checking `seq` (1, 2, 3, …
//! without gaps or repeats) and the rate (the adapter's `maxRate` a second). Both write to the adapter log.

use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::Instant;
use tonic::Streaming;

use super::log::AdapterLog;
use super::proto::{FromAdapter, FromArena, from_adapter, from_arena};
use crate::env::Secret;

/// The largest message in either direction (gRPC's limit, set on both sides).
pub(crate) const MAX_MESSAGE: usize = 16 * 1024 * 1024;
/// How many messages may wait in the gRPC call's own queue (the writer task fills it).
pub(crate) const OUT_QUEUE: usize = 256;
/// How many messages for the adapter may wait in the link's queue, before the writer task takes them. Room for
/// [`SEND_LIMIT`] of heavy traffic, so a link that stops reading is normally declared so by its writer, after that
/// limit; a full queue declares it at once.
pub(crate) const LINK_QUEUE: usize = 16_384;
/// How long the writer may wait for room in the gRPC call's queue before the link counts as not reading.
pub(crate) const SEND_LIMIT: Duration = Duration::from_secs(5);

/// The writing end: clones share the link's queue (the transport, and the reader for its `Ping`s and `unanswered`
/// replies). Sending never waits.
#[derive(Debug, Clone)]
pub(crate) struct Outbound {
    adapter: String,
    queue: mpsc::Sender<FromArena>,
    failures: mpsc::UnboundedSender<String>,
    log: Option<AdapterLog>,
    token: Secret,
}

impl Outbound {
    /// A link queue for `adapter` with its writer task (on the current runtime); the stream the gRPC call reads,
    /// and where the reasons the link failed arrive (the writer's, or a sender's).
    pub(crate) fn new(
        adapter: &str,
        log: Option<AdapterLog>,
        token: Secret,
    ) -> (
        Outbound,
        mpsc::Receiver<FromArena>,
        mpsc::UnboundedReceiver<String>,
    ) {
        let (queue, link) = mpsc::channel(LINK_QUEUE);
        let (call, stream) = mpsc::channel(OUT_QUEUE);
        let (failures, failed) = mpsc::unbounded_channel();
        tokio::spawn(super::writer::write(link, call, failures.clone()));
        let outbound = Outbound {
            adapter: adapter.to_owned(),
            queue,
            failures,
            log,
            token,
        };
        (outbound, stream, failed)
    }

    /// Queues `message` for the writer task, or fails at once when the link's queue is full or closed.
    pub(crate) fn send(&self, message: from_arena::Message) -> Result<(), String> {
        if let Some(log) = &self.log {
            log.sent(&self.adapter, &message, &self.token);
        }
        let envelope = FromArena {
            message: Some(message),
        };
        self.queue.try_send(envelope).map_err(|error| match error {
            mpsc::error::TrySendError::Full(_) => {
                format!("the adapter stopped reading (its queue of {LINK_QUEUE} messages is full)")
            }
            mpsc::error::TrySendError::Closed(_) => "the session is closed".to_owned(),
        })
    }

    /// Reports that the link failed (the reader ends the session with the first reason it gets).
    pub(crate) fn fail(&self, reason: String) {
        let _ = self.failures.send(reason);
    }

    /// Notes something about the session in the adapter log.
    pub(crate) fn note(&self, text: &str) {
        if let Some(log) = &self.log {
            log.note(&self.adapter, text, &self.token);
        }
    }

    /// The token, for redacting text that came from the adapter.
    pub(crate) fn token(&self) -> &Secret {
        &self.token
    }
}

/// Why reading stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReadError {
    /// The adapter ended the call.
    Ended,
    /// The call failed (the connection broke, keep-alive failed, a message that is not protobuf, too large).
    Failed(String),
    /// A gap or repeat in `seq`, or more than the adapter's `maxRate` in a second.
    Protocol(String),
}

impl ReadError {
    /// The problem as a sentence part.
    pub(crate) fn describe(&self) -> String {
        match self {
            ReadError::Ended => "the adapter ended the session".into(),
            ReadError::Failed(text) => format!("the link failed: {text}"),
            ReadError::Protocol(text) => text.clone(),
        }
    }
}

/// The reading end.
pub(crate) struct Inbound {
    adapter: String,
    stream: Streaming<FromAdapter>,
    seq: u64,
    log: Option<AdapterLog>,
    token: Secret,
    /// The start of the current one-second window, and the messages read in it.
    window: (Instant, u32),
    /// The most messages the adapter may send in one second before it counts as flooding (what it sends goes to
    /// the run's unbounded inbox, so it is bounded here). `Pong`s are not counted: they answer Arena's `Ping`s.
    max_rate: u32,
}

impl Inbound {
    /// Reads `stream`, the session of `adapter`, which may send `max_rate` messages a second.
    pub(crate) fn new(
        outbound: &Outbound,
        stream: Streaming<FromAdapter>,
        max_rate: u32,
    ) -> Inbound {
        Inbound {
            adapter: outbound.adapter.clone(),
            stream,
            seq: 0,
            log: outbound.log.clone(),
            token: outbound.token.clone(),
            window: (Instant::now(), 0),
            max_rate,
        }
    }

    /// The next message (cancellation safe: tonic's `Streaming::message` is).
    pub(crate) async fn next(&mut self) -> Result<FromAdapter, ReadError> {
        let message = match self.stream.message().await {
            Ok(Some(message)) => message,
            Ok(None) => return Err(self.noted(ReadError::Ended)),
            Err(status) => {
                let text = format!("{} ({:?})", status.message(), status.code());
                return Err(self.noted(ReadError::Failed(self.token.redact(&text))));
            }
        };
        if let Some(log) = &self.log {
            log.received(&self.adapter, &message, &self.token);
        }
        let expected = self.seq.saturating_add(1);
        if message.seq != expected {
            let text = format!(
                "message out of order: seq {} where {expected} was due",
                message.seq
            );
            return Err(self.noted(ReadError::Protocol(text)));
        }
        if self.window.0.elapsed() >= Duration::from_secs(1) {
            self.window = (Instant::now(), 0);
        }
        if !matches!(message.message, Some(from_adapter::Message::Pong(_))) {
            self.window.1 = self.window.1.saturating_add(1);
        }
        if self.window.1 > self.max_rate {
            let text = format!(
                "flooding: more than {} messages in one second",
                self.max_rate
            );
            return Err(self.noted(ReadError::Protocol(text)));
        }
        self.seq = expected;
        Ok(message)
    }

    fn noted(&self, error: ReadError) -> ReadError {
        if let Some(log) = &self.log {
            log.note(&self.adapter, &error.describe(), &self.token);
        }
        error
    }
}
