// Copyright (c) 2026 the Sarita project authors

//! Protocol adapters as a transport (feature `adapter`): one gRPC session
//! per adapter and run, over a Unix domain socket to a program Arena started, or TCP with TLS to one already running.
//! [`start`](link::start) opens it (`connect.rs`, `handshake.rs`); then an [`AdapterTransport`] owned by the
//! dispatcher queues what Arena sends (`Deliver`, `Reply`, `Link`, `Fault`, `AwaitNode`, `Finish`) without waiting,
//! the link's writer task writes it (`writer.rs`), and a reader task reads (`reader.rs`; it also sends the `Ping`s of
//! the clock estimate, `clock.rs`). Fault windows: `faults.rs`; `AwaitNode`: `awaiting.rs`. `adapter check` (an adapter checked
//! without a run): `check.rs` and the `check_*.rs` files beside it.

mod awaiting;
pub(crate) mod check;
mod check_idle;
pub(crate) mod check_report;
mod check_session;
mod check_steps;
mod clock;
mod connect;
mod faults;
mod handshake;
mod link;
#[cfg(unix)]
mod local_socket;
mod local_tcp;
mod log;
mod messages;
pub(crate) mod proto;
mod reader;
mod value;
mod wire;
mod writer;

use std::collections::BTreeSet;
use std::time::Duration;

use sarita_arena::run::{Inbound, Message};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use self::connect::LocalAdapter;
use self::messages::Expect;
use self::proto::{Capability, from_arena};
use self::reader::Ending;
use self::wire::Outbound;
use super::{BoxFuture, Outlet, Transport};
use crate::body::TraceContext;
use crate::bridge::{MockReply, Reply};

pub(crate) use self::link::{LinkContext, start};
pub(crate) use self::log::AdapterLog;
pub use self::log::AdapterLogFile;
pub(crate) use self::messages::Ticket;

/// How long `finish` waits for `Bye`.
const BYE_LIMIT: Duration = Duration::from_secs(5);

/// One adapter's share of a run.
pub(crate) struct AdapterTransport {
    name: String,
    mocks: BTreeSet<String>,
    reals: BTreeSet<String>,
    binary: bool,
    disconnect: bool,
    told_no_disconnect: bool,
    /// The adapter declared `CAPABILITY_CLOSE`.
    close: bool,
    told_no_close: bool,
    outbound: Option<Outbound>,
    expected: mpsc::UnboundedSender<Expect>,
    down: watch::Receiver<Option<String>>,
    finishing: watch::Sender<bool>,
    /// Set once a send failed: nothing more is sent, the session is going down.
    failed: bool,
    asking: awaiting::Asking,
    faults: faults::Faults,
    ending: Option<oneshot::Receiver<Ending>>,
    reader: Option<JoinHandle<()>>,
    local: Option<LocalAdapter>,
    trace: TraceContext,
    inbox: mpsc::UnboundedSender<Inbound>,
}

impl AdapterTransport {
    fn serves(&self, node: &str) -> bool {
        self.mocks.contains(node) || self.reals.contains(node)
    }

    /// Why the session is down, if it is.
    fn down(&self) -> Option<String> {
        self.down.borrow().clone()
    }

    /// Queues `message` on the link (never waits: the link's writer task does). A send that fails is reported
    /// once (the reader then answers what waits and ends the session); nothing more is sent after it.
    fn send(&mut self, message: from_arena::Message) {
        let Some(outbound) = self.outbound.as_ref().filter(|_| !self.failed) else {
            return;
        };
        if let Err(reason) = outbound.send(message) {
            outbound.fail(reason);
            self.failed = true;
        }
    }
}

impl Transport for AdapterTransport {
    fn hosts(&self, node: &str) -> bool {
        self.mocks.contains(node)
    }

    fn reaches(&self, node: &str) -> bool {
        self.reals.contains(node)
    }

    fn answers(&self, reply: &Reply) -> bool {
        matches!(reply, Reply::Adapter(ticket) if ticket.adapter == self.name)
    }

    fn deliver<'a>(&'a mut self, message: Message, out: &'a mut Outlet) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let traceparent = self.trace.traceparent(match &message.request {
                Some(request) => request.exchange,
                None => out.next_exchange(),
            });
            let (deliver, expect) = messages::deliver(message, traceparent, self.binary);
            if let Some(reason) = self.down() {
                match expect {
                    Some(expect) => {
                        let _ = out
                            .inbox
                            .send(messages::unreachable(&expect, &self.name, &reason));
                    }
                    None => out.error(
                        self.name.clone(),
                        format!("adapter {} is down: {reason}", self.name),
                    ),
                }
                return;
            }
            if let Some(expect) = expect
                && let Err(refused) = self.expected.send(expect)
            {
                let reason = self
                    .down()
                    .unwrap_or_else(|| "the session has ended".into());
                let _ = out
                    .inbox
                    .send(messages::unreachable(&refused.0, &self.name, &reason));
                return;
            }
            self.send(deliver);
        })
    }

    fn reply<'a>(
        &'a mut self,
        reply: Reply,
        answer: MockReply,
        _: &'a mut Outlet,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Ok(ticket) = reply.into_ticket() {
                let message = messages::reply(ticket.id, answer, false, self.binary);
                self.send(message);
            }
        })
    }

    fn turn_away(&mut self, reply: Reply, mut answer: MockReply) -> Option<Reply> {
        let ticket = match reply.into_ticket() {
            Ok(ticket) => ticket,
            Err(other) => return Some(other),
        };
        answer.status = 503;
        let message = messages::reply(ticket.id, answer, true, self.binary);
        self.send(message);
        None
    }

    fn close_request(&mut self, reply: Reply) -> Option<Reply> {
        let ticket = match reply.into_ticket() {
            Ok(ticket) => ticket,
            Err(other) => return Some(other),
        };
        if self.close {
            self.send(messages::close(ticket.id));
            return None;
        }
        if !self.told_no_close {
            self.told_no_close = true;
            let line = format!(
                "adapter {} did not declare CLOSE: a request a mock leaves without an answer is answered unanswered (503) instead",
                self.name
            );
            let _ = self.inbox.send(Inbound::Log {
                source: self.name.clone(),
                line,
            });
        }
        let why = "the adapter cannot end a request without an answer (it did not declare CLOSE)";
        let answer = MockReply::unavailable(why.into());
        self.send(messages::reply(ticket.id, answer, true, self.binary));
        None
    }

    fn fault(&mut self, window: &crate::bridge::FaultWindow) {
        self.apply(window);
    }

    fn await_node(&mut self, node: &str, answer: oneshot::Sender<crate::bridge::Awaited>) {
        self.ask(node, answer);
    }

    fn connected<'a>(&'a mut self, node: &'a str, up: bool) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if !self.serves(node) || self.down().is_some() {
                return;
            }
            if self.disconnect {
                let link = proto::Link {
                    node: node.to_owned(),
                    up,
                };
                self.send(from_arena::Message::Link(link));
            } else if !self.told_no_disconnect {
                self.told_no_disconnect = true;
                let line = format!(
                    "adapter {} did not declare DISCONNECT: chaos disconnect of its nodes is applied at the coordinator only",
                    self.name
                );
                let _ = self.inbox.send(Inbound::Log {
                    source: self.name.clone(),
                    line,
                });
            }
        })
    }

    fn finish(&mut self) -> BoxFuture<'_, Vec<String>> {
        Box::pin(async move {
            if self.down().is_some() {
                return Vec::new();
            }
            self.finishing.send_replace(true);
            self.send(from_arena::Message::Finish(proto::Finish {}));
            let Some(ending) = self.ending.take() else {
                return Vec::new();
            };
            match tokio::time::timeout(BYE_LIMIT, ending).await {
                Ok(Ok(Ending::Bye)) => Vec::new(),
                Ok(_) => vec![format!(
                    "adapter {} ended the session without Bye",
                    self.name
                )],
                Err(_) => vec![format!(
                    "adapter {} did not say Bye within {} s",
                    self.name,
                    BYE_LIMIT.as_secs()
                )],
            }
        })
    }

    fn close(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            // Closing the request stream ends the call; the reader is not needed any more.
            self.outbound = None;
            if let Some(reader) = self.reader.take() {
                reader.abort();
            }
            if let Some(local) = self.local.take() {
                local.stop().await;
            }
        })
    }
}

impl Drop for AdapterTransport {
    fn drop(&mut self) {
        if let Some(reader) = self.reader.take() {
            reader.abort();
        }
        // A local adapter not stopped by `close` (an error path) is killed with its group when its process drops.
    }
}

/// The run as `Hello` names it (the id is unique among the runs of this process: pid and wall-clock time).
pub(crate) fn adapter_run(run: &crate::session::RunInfo) -> proto::Run {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    proto::Run {
        id: format!("{}-{nanos:x}", std::process::id()),
        scenario: run.scenario.clone(),
        seed: run.seed,
    }
}

/// Whether `capabilities` has `capability`.
fn has(capabilities: &BTreeSet<i32>, capability: Capability) -> bool {
    capabilities.contains(&(capability as i32))
}
