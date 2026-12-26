// Copyright (c) 2026 the Sarita project authors

//! What crosses from the run loop and the transports to the dispatcher (one task of the live runtime), and the
//! run loop's adapter [`RealNode`], which plays a real node (its deliveries leave the run); the faults' side is in
//! `faults.rs`. Sending never blocks the run loop: the command
//! channel is unbounded and its only reader is the dispatcher.

use std::collections::BTreeMap;

use sarita_arena::VirtualTime;
use sarita_arena::run::{Effect, Input, Message, NodeBehaviour, NodeContext};
use sarita_arena::value::Value;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;

#[cfg(feature = "mqtt")]
use crate::mqtt::ReplyRoute;

/// A mock's answer to a request that arrived from outside.
#[derive(Debug, Clone, PartialEq)]
pub struct MockReply {
    /// The status.
    pub status: i64,
    /// Its headers.
    pub headers: BTreeMap<String, String>,
    /// Its body.
    pub body: Value,
}

impl MockReply {
    /// `503 { "error": message }`.
    pub fn unavailable(message: String) -> MockReply {
        MockReply {
            status: 503,
            headers: BTreeMap::new(),
            body: Value::Object([("error".to_owned(), Value::String(message))].into()),
        }
    }
}

/// What a listener does with a request that waits: answer it, or end its connection without an answer.
#[cfg(feature = "http")]
#[derive(Debug)]
pub(crate) enum HttpAnswer {
    /// Answer it.
    Reply(MockReply),
    /// Close the connection at once, without an HTTP answer.
    Close,
}

/// An HTTP request parked in a listener: its listener-wide ticket (to find it when its client gives up) and where
/// its answer goes.
#[cfg(feature = "http")]
#[derive(Debug)]
pub(crate) struct HttpWaiter {
    /// Unique among the run's listeners.
    pub(crate) ticket: u64,
    /// The listener's handler waits on the other end.
    pub(crate) answer: oneshot::Sender<HttpAnswer>,
}

/// A client closed the connection on which its request was waiting.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GaveUp {
    /// The waiting request's ticket ([`HttpWaiter::ticket`], or an adapter's request id).
    pub(crate) ticket: u64,
    /// The adapter it came through (`None`: an HTTP listener of the run).
    pub(crate) adapter: Option<String>,
    /// How long it had waited.
    pub(crate) waited: std::time::Duration,
}

/// Where a mock's answer goes: one variant per transport that receives requests (none in a build without them).
#[derive(Debug)]
pub(crate) enum Reply {
    /// To an HTTP request parked in a listener.
    #[cfg(feature = "http")]
    Http(HttpWaiter),
    /// Published by the MQTT client that received the command (nowhere when it named no reply topic).
    #[cfg(feature = "mqtt")]
    Mqtt(Option<ReplyRoute>),
    /// Sent to the adapter the `Incoming` came from, as a `Reply` with its id.
    #[cfg(feature = "adapter")]
    Adapter(crate::transport::Ticket),
}

impl Reply {
    /// Whether `gave_up` names this reply.
    #[cfg_attr(
        not(any(feature = "http", feature = "adapter")),
        allow(unused_variables)
    )]
    pub(crate) fn is(&self, gave_up: &GaveUp) -> bool {
        #[allow(unreachable_patterns)]
        match self {
            #[cfg(feature = "http")]
            Reply::Http(waiter) => gave_up.adapter.is_none() && waiter.ticket == gave_up.ticket,
            #[cfg(feature = "adapter")]
            Reply::Adapter(ticket) => {
                gave_up.adapter.as_deref() == Some(ticket.adapter.as_str())
                    && ticket.id == gave_up.ticket
            }
            _ => false,
        }
    }
}

#[cfg(feature = "adapter")]
impl Reply {
    /// The adapter's ticket, or the reply itself when another transport answers it.
    pub(crate) fn into_ticket(self) -> Result<crate::transport::Ticket, Reply> {
        #[allow(unreachable_patterns)]
        match self {
            Reply::Adapter(ticket) => Ok(ticket),
            other => Err(other),
        }
    }
}

/// A request from outside to a mock or proxied node.
#[derive(Debug)]
pub(crate) struct Incoming {
    pub(crate) source: String,
    pub(crate) target: String,
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) headers: BTreeMap<String, String>,
    pub(crate) body: Value,
    pub(crate) reply: Reply,
    /// The connection's TLS as `request.tls` shows it (`null`: plain HTTP, or not HTTP).
    pub(crate) tls: Value,
    /// The adapter's time for it (only requests that came through an adapter have one).
    pub(crate) source_time: Option<sarita_arena::run::SourceTime>,
}

/// A fault window a `chaos` action started, or `heal all` ended, for transports that apply faults themselves (only
/// adapters read it).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(not(feature = "adapter"), allow(dead_code))]
pub(crate) enum FaultWindow {
    /// A message fault on the traffic to (`to`) or from `nodes`, for `duration`.
    Message {
        /// The nodes it covers (a template's instances resolved).
        nodes: std::collections::BTreeSet<String>,
        /// Traffic to the nodes (true) or from them.
        to: bool,
        /// What it does.
        kind: sarita_arena::lang::ast::MessageFaultKind,
        /// How long it lasts.
        duration: VirtualTime,
    },
    /// `heal all`: every fault ends.
    Heal,
}

/// The answer to [`Command::Await`] (only adapters answer anything but `NotAsked`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(feature = "adapter"), allow(dead_code))]
pub(crate) enum Awaited {
    /// The node's transport confirmed it reachable.
    Reachable,
    /// The node's transport reported it cannot reach it, and why.
    Failed(String),
    /// The node was reachable, but its reset (sent once it was) failed, and why.
    ResetFailed(String),
    /// The node's transport cannot be asked (it said why itself, where that matters).
    NotAsked,
}

/// Work for the dispatcher.
#[derive(Debug)]
pub(crate) enum Command {
    /// A message reached a real node in the run: send it (a request, an event, or a mock's `RESPONSE` to a request
    /// that came from outside).
    Deliver(Message),
    /// `chaos disconnect` took a node's transport down or brought it back.
    Connected(String, bool),
    /// A request arrived from outside (a listener, an MQTT client).
    #[cfg_attr(
        not(any(feature = "http", feature = "mqtt", feature = "adapter")),
        allow(dead_code)
    )]
    Incoming(Incoming),
    /// A `chaos` action started a fault window (or `heal all` ended them all).
    Fault(FaultWindow),
    /// Arena started the real node's process: ask the transport that reaches it to confirm it is reachable.
    Await(String, oneshot::Sender<Awaited>),
    /// The request with this exchange number, which a real node sent to a mock, will get no answer on purpose
    /// (`NoAnswer`, or the answer was lost to a fault): at the end of the run its connection is closed, not answered.
    Held(u64),
    /// A client gave up waiting (its connection closed).
    #[cfg_attr(not(any(feature = "http", feature = "adapter")), allow(dead_code))]
    GaveUp(GaveUp),
    /// Every real node is up and reset; the run begins.
    Begin,
    /// Something a transport noticed outside any message, for the run (a `LIVE_ERROR`, a note).
    #[cfg_attr(not(feature = "http"), allow(dead_code))]
    Report(sarita_arena::run::Inbound),
}

/// The run loop's handle on the dispatcher.
#[derive(Debug, Clone)]
pub(crate) struct Bridge {
    pub(crate) commands: UnboundedSender<Command>,
}

impl Bridge {
    /// Sends `command` to the dispatcher.
    pub(crate) fn send(&self, command: Command) {
        // After the end of the run there is no one to send to; the message is then dropped, as in Swift.
        let _ = self.commands.send(command);
    }
}

/// A real node (UUT or proxied system): what is delivered to it leaves the run through the dispatcher.
#[derive(Debug)]
pub(crate) struct RealNode {
    pub(crate) name: String,
    pub(crate) bridge: Bridge,
    /// Whether it answers plain messages with plain messages (a described protocol of requests and answers).
    pub(crate) answers: bool,
}

impl NodeBehaviour for RealNode {
    fn kind(&self) -> &'static str {
        "real"
    }

    fn answers_messages(&self) -> bool {
        self.answers
    }

    fn on_message(&mut self, input: Input<'_>, _at: &NodeContext<'_>) -> Vec<Effect> {
        let message = match input {
            // A real node makes no requests of the run's, so no answer is ever its own.
            Input::Response { .. } => return Vec::new(),
            Input::Request(request) => Message {
                source: request.origin.clone(),
                target: self.name.clone(),
                event_type: request.method.clone(),
                payload: request.body.clone(),
                request: Some(request.clone()),
                source_time: None,
                exchange: None,
                notes: Vec::new(),
                origin: None,
                bytes: None,
                frame: None,
            },
            Input::Event {
                event_type,
                source,
                payload,
            } => Message {
                source: source.to_owned(),
                target: self.name.clone(),
                event_type: event_type.to_owned(),
                payload: payload.clone(),
                request: None,
                source_time: None,
                exchange: None,
                notes: Vec::new(),
                origin: None,
                bytes: None,
                frame: None,
            },
        };
        self.bridge.send(Command::Deliver(message));
        Vec::new()
    }

    fn on_delivery(&mut self, message: &Message, _at: &NodeContext<'_>) -> Vec<Effect> {
        // The whole message: its payload is what the faults left of it, as Swift sends it.
        self.bridge.send(Command::Deliver(message.clone()));
        Vec::new()
    }

    fn on_unanswered(&mut self, exchange: u64) {
        self.bridge.send(Command::Held(exchange));
    }
}
