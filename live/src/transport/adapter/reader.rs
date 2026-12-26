// Copyright (c) 2026 the Sarita project authors

//! A session during a run: one task reads the adapter's messages and turns them into the run's work. `Incoming`
//! goes to the dispatcher (which parks its reply ticket), `Event` to the inbox as a message to the mock, `Response`
//! to the inbox as the real node's answer to the `Deliver` it names, `Log`/`Error` to the inbox as `UUT_LOG` and
//! `LIVE_ERROR`. A `Response` for an unknown id is recorded as a `LIVE_ERROR` and ignored. A protocol error (a gap
//! in `seq`, a message out of place, an adapter that floods), a failed link or a session the adapter ends before
//! `Finish` is one `LIVE_ERROR` naming the adapter; from then on its nodes count as disconnected: every request
//! still waiting, and every later one, is answered `599` as an unreachable HTTP node's would be.

use std::collections::{BTreeMap, BTreeSet};

use sarita_arena::run::Inbound as RunInbound;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::{mpsc, oneshot, watch};

use super::awaiting::Waiters;
use super::clock::{AdapterClock, BURST, BURST_EVERY, Estimate, PING_EVERY};
use super::handshake::out_of_place;
use super::messages::{Expect, incoming, unreachable};
use super::proto::{self, from_adapter, from_arena};
use super::value::from_proto;
use super::wire::{Inbound, Outbound, ReadError};
use crate::bridge::Command;

/// How the session ended, for `finish`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ending {
    /// `Bye` arrived.
    Bye,
    /// The adapter ended the session (or it failed) without `Bye`.
    NoBye,
}

/// The reader's share of a session.
pub(crate) struct Reader {
    /// The adapter's name.
    pub(crate) adapter: String,
    /// The session's reading end.
    pub(crate) inbound: Inbound,
    /// For `unanswered` replies to requests that cannot reach the run.
    pub(crate) outbound: Outbound,
    /// The run's inbox.
    pub(crate) inbox: UnboundedSender<RunInbound>,
    /// The dispatcher's commands (requests from outside).
    pub(crate) commands: UnboundedSender<Command>,
    /// Requests sent with `Deliver`, announced before they are sent.
    pub(crate) expected: UnboundedReceiver<Expect>,
    /// The adapter's mock nodes.
    pub(crate) mocks: BTreeSet<String>,
    /// The sender of a request or event whose `from` is empty.
    pub(crate) default_source: String,
    /// Set by the transport before it sends `Finish`.
    pub(crate) finishing: watch::Receiver<bool>,
    /// Why the link failed: its writer found no room, or a send failed (the first reason ends the session).
    pub(crate) failures: mpsc::UnboundedReceiver<String>,
    /// Set with the reason once the session is down.
    pub(crate) down: watch::Sender<Option<String>>,
    /// Told how the session ended, for `finish`.
    pub(crate) ending: Option<oneshot::Sender<Ending>>,
    /// The adapter's clock, from `Ping` and `Pong`.
    pub(crate) clock: AdapterClock,
    /// The estimate so far, for the session start's report.
    pub(crate) estimate: watch::Sender<Estimate>,
    /// `AwaitNode` questions still open.
    pub(crate) waiters: Waiters,
}

impl Reader {
    /// Reads until the session ends.
    pub(crate) async fn run(mut self) {
        // By id; a request the faults duplicated is sent twice with one id and answered twice.
        let mut pending: BTreeMap<u64, Vec<Expect>> = BTreeMap::new();
        let mut next_ping = tokio::time::Instant::now();
        let problem = loop {
            let read = tokio::select! {
                read = self.inbound.next() => read,
                () = tokio::time::sleep_until(next_ping) => {
                    next_ping = self.ping();
                    continue;
                }
                reason = self.failures.recv() => break Some(reason.unwrap_or_else(|| "the session was closed".into())),
            };
            let message = match read {
                Ok(message) => message,
                Err(ReadError::Ended) if *self.finishing.borrow() => break None,
                Err(error) => break Some(error.describe()),
            };
            while let Ok(expect) = self.expected.try_recv() {
                pending.entry(expect.id).or_default().push(expect);
            }
            if let Err(problem) = self.handle(message, &mut pending) {
                break Some(problem);
            }
        };
        if let Some(problem) = problem {
            let text = format!(
                "adapter {}: {problem}; its nodes count as disconnected",
                self.adapter
            );
            let _ = self.inbox.send(RunInbound::Error {
                source: self.adapter.clone(),
                message: text,
            });
            self.down.send_replace(Some(problem));
        } else {
            self.down.send_replace(Some("the session has ended".into()));
        }
        if let Some(ending) = self.ending.take() {
            let _ = ending.send(Ending::NoBye);
        }
        // Requests still waiting, and any announced meanwhile, get the answer of an unreachable node.
        self.expected.close();
        while let Ok(expect) = self.expected.try_recv() {
            pending.entry(expect.id).or_default().push(expect);
        }
        let reason = self.down.borrow().clone().unwrap_or_default();
        self.waiters
            .close(&format!("adapter {} is down: {reason}", self.adapter));
        for expect in pending.into_values().flatten() {
            let _ = self
                .inbox
                .send(unreachable(&expect, &self.adapter, &reason));
        }
    }

    /// Sends the next `Ping` (none once the session is finishing) and says when the one after is due.
    fn ping(&mut self) -> tokio::time::Instant {
        let now = tokio::time::Instant::now();
        if !*self.finishing.borrow() {
            let id = self.clock.ping(now.into_std());
            // A full queue is the writer's to report; a lost `Ping` only means one sample less.
            let _ = self
                .outbound
                .send(from_arena::Message::Ping(proto::Ping { id }));
        }
        now + if self.clock.sent() < BURST {
            BURST_EVERY
        } else {
            PING_EVERY
        }
    }

    fn handle(
        &mut self,
        envelope: proto::FromAdapter,
        pending: &mut BTreeMap<u64, Vec<Expect>>,
    ) -> Result<(), String> {
        use from_adapter::Message as M;
        let Some(message) = envelope.message else {
            return Err("sent an empty message".into());
        };
        let stamp = self.clock.source_time(envelope.at_us, envelope.held_us);
        let stamped = |item: RunInbound| match stamp {
            Some(time) => RunInbound::Stamped(time, Box::new(item)),
            None => item,
        };
        let token = self.outbound.token().clone();
        let source = |node: &str, adapter: &str| match node {
            "" => adapter.to_owned(),
            node => node.to_owned(),
        };
        match message {
            M::Incoming(request) => {
                if !self.mocks.contains(&request.node) {
                    let text = format!(
                        "an Incoming for {}, which is not one of its mocks",
                        request.node
                    );
                    self.error(text);
                    let reply = unanswered(request.id, "not a mock of this adapter");
                    return self.outbound.send(reply);
                }
                let incoming = incoming(request, &self.adapter, &self.default_source, stamp);
                if let Err(refused) = self.commands.send(Command::Incoming(incoming))
                    && let Command::Incoming(incoming) = refused.0
                    && let Ok(ticket) = incoming.reply.into_ticket()
                {
                    return self
                        .outbound
                        .send(unanswered(ticket.id, "the Arena run has ended"));
                }
            }
            M::GaveUp(gave_up) => {
                let gave_up = crate::bridge::GaveUp {
                    ticket: gave_up.id,
                    adapter: Some(self.adapter.clone()),
                    waited: std::time::Duration::from_micros(gave_up.waited_us),
                };
                let _ = self.commands.send(Command::GaveUp(gave_up));
            }
            M::Event(event) => {
                let from = match event.from.as_str() {
                    "" => self.default_source.clone(),
                    from => from.to_owned(),
                };
                let message = sarita_arena::run::Message {
                    source: from,
                    target: event.node,
                    event_type: event.r#type,
                    payload: event.body.map(from_proto).unwrap_or_default(),
                    request: None,
                    source_time: stamp,
                    exchange: None,
                    notes: Vec::new(),
                    origin: None,
                    bytes: None,
                    frame: None,
                };
                let _ = self.inbox.send(RunInbound::Message(message));
            }
            M::Response(response) => match super::messages::take(pending, response.id) {
                Some(expect) => {
                    let _ = self.inbox.send(stamped(expect.answered(response)));
                }
                None => self.error(format!(
                    "a Response for an unknown id {} (ignored)",
                    response.id
                )),
            },
            M::Log(log) => {
                let line = token.redact(&log.line);
                let _ = self.inbox.send(stamped(RunInbound::Log {
                    source: source(&log.node, &self.adapter),
                    line,
                }));
            }
            M::Error(error) => {
                let message = token.redact(&error.message);
                let _ = self.inbox.send(stamped(RunInbound::Error {
                    source: source(&error.node, &self.adapter),
                    message,
                }));
            }
            M::Bye(_) if *self.finishing.borrow() => {
                if let Some(ending) = self.ending.take() {
                    let _ = ending.send(super::reader::Ending::Bye);
                }
            }
            M::Pong(pong) => {
                self.clock
                    .pong(pong.id, envelope.at_us, std::time::Instant::now());
                self.estimate.send_replace(self.clock.estimate());
            }
            // The adapter's own clock estimate: answered at once (a full queue is the writer's to report).
            M::Ping(ping) => {
                let _ = self
                    .outbound
                    .send(from_arena::Message::Pong(proto::Pong { id: ping.id }));
            }
            M::Reachable(reachable) => match self.waiters.reachable(reachable.id) {
                Some(Some(reset)) => {
                    let _ = self.outbound.send(reset);
                }
                Some(None) => {}
                None => self.error(format!(
                    "a Reachable for an unknown id {} (ignored)",
                    reachable.id
                )),
            },
            M::Failed(failed) => {
                let reason = token.redact(&failed.reason);
                if !self.waiters.failed(failed.id, reason) {
                    return Err(out_of_place(&M::Failed(failed), "a message of the run"));
                }
            }
            M::ResetDone(done) => {
                if !self.waiters.reset_done(done.id) {
                    self.error(format!(
                        "a ResetDone for an unknown id {} (ignored)",
                        done.id
                    ));
                }
            }
            other => return Err(out_of_place(&other, "a message of the run")),
        }
        Ok(())
    }

    fn error(&self, text: String) {
        let message = format!(
            "adapter {}: {}",
            self.adapter,
            self.outbound.token().redact(&text)
        );
        let _ = self.inbox.send(RunInbound::Error {
            source: self.adapter.clone(),
            message,
        });
    }
}

/// The `Reply` for a request the run cannot answer.
pub(crate) fn unanswered(id: u64, why: &str) -> from_arena::Message {
    let reply = crate::bridge::MockReply::unavailable(why.to_owned());
    super::messages::reply(id, reply, true, false)
}
