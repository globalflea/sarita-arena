// Copyright (c) 2026 the Sarita project authors

//! `adapter check`'s side of a session after its start: reading the adapter's messages up to a limit, with `Log` and
//! `Error` passed to the check's log, an adapter's own `Ping` answered and `Pong`s timed.

use std::time::Duration;

use sarita_arena::run::Inbound as RunInbound;
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::Instant;

use super::clock::AdapterClock;
use super::proto::{self, Capability, from_adapter, from_arena};
use super::wire::{Inbound, Outbound};

/// The session after its start.
pub(super) struct Session {
    inbound: Inbound,
    outbound: Outbound,
    inbox: UnboundedSender<RunInbound>,
    adapter: String,
    pub(super) clock: AdapterClock,
    next_id: u64,
}

/// What reading found.
pub(super) enum Read {
    /// The awaited message.
    Message(from_adapter::Message),
    /// The limit passed.
    Late,
    /// The session ended or broke (why).
    Broken(String),
    /// A `Pong` was recorded (only when asked for).
    Pong,
}

impl Session {
    pub(super) fn new(
        inbound: Inbound,
        outbound: Outbound,
        inbox: UnboundedSender<RunInbound>,
        adapter: String,
    ) -> Session {
        Session {
            inbound,
            outbound,
            inbox,
            adapter,
            clock: AdapterClock::new(crate::clock::RunEpoch::default()),
            next_id: 0,
        }
    }

    pub(super) fn send(&self, message: from_arena::Message) -> Result<(), String> {
        self.outbound.send(message)
    }

    /// The next message other than `Log`, `Error`, `Ping` and `Pong` (those are handled here; with `pongs`, a `Pong`
    /// is reported too), up to `deadline`.
    pub(super) async fn read(&mut self, deadline: Instant, pongs: bool) -> Read {
        loop {
            let read = match tokio::time::timeout_at(deadline, self.inbound.next()).await {
                Ok(read) => read,
                Err(_) => return Read::Late,
            };
            let envelope = match read {
                Ok(envelope) => envelope,
                Err(error) => return Read::Broken(error.describe()),
            };
            let at_us = envelope.at_us;
            let source = |node: &str| {
                if node.is_empty() {
                    self.adapter.clone()
                } else {
                    node.to_owned()
                }
            };
            match envelope.message {
                None => return Read::Broken("sent an empty message".into()),
                Some(from_adapter::Message::Log(log)) => {
                    let _ = self.inbox.send(RunInbound::Log {
                        source: source(&log.node),
                        line: log.line,
                    });
                }
                Some(from_adapter::Message::Error(error)) => {
                    let _ = self.inbox.send(RunInbound::Error {
                        source: source(&error.node),
                        message: error.message,
                    });
                }
                Some(from_adapter::Message::Ping(ping)) => {
                    let _ = self.send(from_arena::Message::Pong(proto::Pong { id: ping.id }));
                }
                Some(from_adapter::Message::Pong(pong)) => {
                    self.clock.pong(pong.id, at_us, std::time::Instant::now());
                    if pongs {
                        return Read::Pong;
                    }
                }
                Some(other) => return Read::Message(other),
            }
        }
    }

    pub(super) fn id(&mut self) -> u64 {
        self.next_id = self.next_id.saturating_add(1);
        self.next_id
    }
}

/// The capability names, `REQUESTS EVENTS …` (or `none`).
pub(super) fn capability_names(capabilities: &[i32]) -> String {
    let names: Vec<&str> = capabilities
        .iter()
        .map(|c| {
            Capability::try_from(*c).map_or("UNKNOWN", |c| {
                c.as_str_name().trim_start_matches("CAPABILITY_")
            })
        })
        .collect();
    if names.is_empty() {
        "none".into()
    } else {
        names.join(" ")
    }
}

/// `5 s`, `500 ms`.
pub(super) fn seconds(limit: Duration) -> String {
    if limit.subsec_millis() == 0 {
        format!("{} s", limit.as_secs())
    } else {
        format!("{} ms", limit.as_millis())
    }
}
