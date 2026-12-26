// Copyright (c) 2026 the Sarita project authors

//! The handle an adapter uses to send what comes from outside into the run: [`Event`]s, [`Request`]s (whose
//! [`Reply`] it awaits) and log lines. Fault windows are applied to everything it sends.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::sync::oneshot;

use crate::error::AdapterError;
use crate::faults::FaultWindows;
use crate::outbox::Outbox;
use crate::proto::{self, Direction, from_adapter};
use crate::value::{Value, body};

/// The most requests that may wait for Arena's reply at once.
const PENDING: usize = 65_536;

/// A message from outside to a `MOCK` node that expects no answer.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Event {
    /// The mock it is for.
    pub node: String,
    /// The sender as the scenario names it (empty: the environment's first uut).
    pub from: String,
    /// The message type the scenario matches on.
    pub kind: String,
    /// The payload.
    pub body: Value,
}

/// A request from outside to a `MOCK` node; the run answers it with a [`Reply`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Request {
    /// The mock it is for.
    pub node: String,
    /// The sender as the scenario names it (empty: the environment's first uut).
    pub from: String,
    /// The method (`POST`).
    pub method: String,
    /// The path, with any query string.
    pub path: String,
    /// Header-like metadata.
    pub headers: BTreeMap<String, String>,
    /// The payload.
    pub body: Value,
}

/// The run's answer to a [`Request`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reply {
    /// The request's id in the session (for log lines).
    pub id: u64,
    /// The status.
    pub status: i32,
    /// Header-like metadata.
    pub headers: BTreeMap<String, String>,
    /// The payload.
    pub body: Value,
    /// The run could not answer (the mock is disconnected, or the run has ended): do what the protocol does for "no
    /// answer" (`status` is then 503).
    pub unanswered: bool,
    /// End the request without any answer (an HTTP adapter closes the client's connection; only sent to an adapter
    /// that declared `CLOSE`): a mock's `CloseConnection()`, or a request left open on purpose when the run ends.
    pub close: bool,
}

#[derive(Default)]
struct State {
    pending: BTreeMap<u64, oneshot::Sender<Reply>>,
    /// When each pending request's `Incoming` leaves (after a fault's hold): a `GaveUp` for it never overtakes it.
    leaves: BTreeMap<u64, std::time::Instant>,
    windows: FaultWindows,
    down: BTreeSet<String>,
}

struct Shared {
    outbox: Outbox,
    next_id: AtomicU64,
    state: Mutex<State>,
}

/// A session's way into the run; clones share it and can move into tasks. Every method fails with
/// [`AdapterError::SessionEnded`] once the session is over.
#[derive(Clone)]
pub struct Arena(Arc<Shared>);

impl std::fmt::Debug for Arena {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Arena")
    }
}

impl Arena {
    pub(crate) fn new(outbox: Outbox) -> Arena {
        Arena(Arc::new(Shared {
            outbox,
            next_id: AtomicU64::new(0),
            state: Mutex::new(State::default()),
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn outbox(&self) -> &Outbox {
        &self.0.outbox
    }

    /// Sends an event to a mock (`Event`), held first if a fault window covers it.
    pub async fn event(&self, event: Event) -> Result<(), AdapterError> {
        let delay = self.held(&event.node, &event.from);
        let message = from_adapter::Message::Event(proto::Event {
            node: event.node,
            from: event.from,
            r#type: event.kind,
            body: Some(event.body.into()),
        });
        self.0.outbox.send_after(message, delay).await
    }

    /// Sends a request to a mock (`Incoming`) and gives back the pending [`Reply`]: await it, or drop it if the
    /// answer does not matter. Requests leave in the order of the calls.
    pub async fn request(&self, request: Request) -> Result<PendingReply, AdapterError> {
        let id = self
            .0
            .next_id
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1);
        let (answer, reply) = oneshot::channel();
        {
            let mut state = self.state();
            if state.pending.len() >= PENDING {
                return Err(AdapterError::Overloaded("requests"));
            }
            state.pending.insert(id, answer);
        }
        let pending = PendingReply {
            reply,
            id,
            arena: self.clone(),
        };
        let delay = self.held(&request.node, &request.from);
        let leaves = std::time::Instant::now() + delay.unwrap_or_default();
        self.state().leaves.insert(id, leaves);
        let message = from_adapter::Message::Incoming(proto::Incoming {
            id,
            node: request.node,
            from: request.from,
            method: request.method,
            path: request.path,
            headers: request.headers,
            body: Some(request.body.into()),
        });
        self.0.outbox.send_after(message, delay).await?;
        Ok(pending)
    }

    /// The client of request `id` (a [`PendingReply::id`]) stopped waiting after `waited` (an HTTP client closed its
    /// connection): Arena records `CLIENT_GAVE_UP` and no reply comes for it any more. Needs `CLOSE`.
    pub async fn gave_up(&self, id: u64, waited: Duration) -> Result<(), AdapterError> {
        let leaves = {
            let mut state = self.state();
            state.pending.remove(&id);
            state.leaves.remove(&id)
        };
        let delay = leaves
            .map(|at| at.saturating_duration_since(std::time::Instant::now()))
            .filter(|d| !d.is_zero());
        let waited_us = u64::try_from(waited.as_micros()).unwrap_or(u64::MAX);
        let message = from_adapter::Message::GaveUp(proto::GaveUp { id, waited_us });
        self.0.outbox.send_after(message, delay).await
    }

    /// A line of the adapter's log about `node` (empty: about the adapter); it becomes a `UUT_LOG` frame.
    pub async fn log(&self, node: &str, line: impl Into<String>) -> Result<(), AdapterError> {
        let log = proto::Log {
            node: node.to_owned(),
            line: line.into(),
        };
        self.0.outbox.send(from_adapter::Message::Log(log)).await
    }

    /// Something went wrong outside (`node` empty: in the adapter); it becomes a `LIVE_ERROR` frame and the run
    /// fails.
    pub async fn error(&self, node: &str, message: impl Into<String>) -> Result<(), AdapterError> {
        let error = proto::Error {
            node: node.to_owned(),
            message: message.into(),
        };
        self.0
            .outbox
            .send(from_adapter::Message::Error(error))
            .await
    }

    /// Whether `node`'s connection is up (`chaos disconnect` takes it down with `Link`; capability `DISCONNECT`).
    pub fn is_up(&self, node: &str) -> bool {
        !self.state().down.contains(node)
    }

    /// How long to hold what `node` sends in `direction` now, if a fault window covers it (for an adapter that
    /// sends through its own path; [`Arena::event`], [`Arena::request`] and [`Responder`](crate::Responder) apply
    /// the windows themselves).
    pub fn hold_for(&self, node: &str, direction: Direction) -> Option<Duration> {
        self.state().windows.delay(node, direction)
    }

    /// The hold for a message to the mock `node` (inbound) from `from` (outbound from it).
    fn held(&self, node: &str, from: &str) -> Option<Duration> {
        let state = self.state();
        let inbound = state.windows.delay(node, Direction::Inbound);
        let outbound = state.windows.delay(from, Direction::Outbound);
        inbound.max(outbound)
    }

    pub(crate) fn set_up(&self, node: &str, up: bool) {
        let mut state = self.state();
        if up {
            state.down.remove(node);
        } else {
            state.down.insert(node.to_owned());
        }
    }

    pub(crate) fn apply_fault(&self, fault: &proto::Fault) -> String {
        self.state().windows.apply(fault)
    }

    /// Hands Arena's `Reply` to the request waiting for it (an unknown id is ignored).
    pub(crate) fn reply(&self, reply: proto::Reply) {
        let mut state = self.state();
        state.leaves.remove(&reply.id);
        if let Some(waiting) = state.pending.remove(&reply.id) {
            let _ = waiting.send(Reply {
                id: reply.id,
                status: reply.status,
                headers: reply.headers,
                body: body(reply.body),
                unanswered: reply.unanswered,
                close: reply.close,
            });
        }
    }

    /// The session is over: every request still waiting fails.
    pub(crate) fn close(&self) {
        let mut state = self.state();
        state.pending.clear();
        state.leaves.clear();
    }
}

/// A request's reply to come (from [`Arena::request`]); dropping it forgets the request's reply.
#[derive(Debug)]
pub struct PendingReply {
    reply: oneshot::Receiver<Reply>,
    id: u64,
    arena: Arena,
}

impl PendingReply {
    /// The request's id in the session.
    pub fn id(&self) -> u64 {
        self.id
    }
}

impl Future for PendingReply {
    type Output = Result<Reply, AdapterError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.reply)
            .poll(cx)
            .map(|answer| answer.map_err(|_| AdapterError::SessionEnded))
    }
}

impl Drop for PendingReply {
    fn drop(&mut self) {
        let mut state = self.arena.state();
        state.pending.remove(&self.id);
        state.leaves.remove(&self.id);
    }
}
