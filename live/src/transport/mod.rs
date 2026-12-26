// Copyright (c) 2026 the Sarita project authors

//! The protocols of a live run behind one interface. A [`Transport`] is one protocol's share of a run: what it
//! listens on or is connected to, how it sends a message of the run to the outside, and how it answers a request
//! that came in through it. The dispatcher owns the run's transports and is their only caller, so none of them needs
//! a lock; what arrives from outside reaches the dispatcher as a [`Command::Incoming`](crate::bridge::Command), and
//! what goes to the run loop goes through the [`Outlet`]'s inbox, as before.
//!
//! The implementations are HTTP (mock and proxy listeners, requests to real nodes) behind the Cargo feature `http`,
//! MQTT (mock clients on a broker) behind `mqtt`, protocol adapters (gRPC links to separate programs) behind
//! `adapter`, and described protocols over TCP and UDP (units under test and mocks) behind `wire`. A build without `http` gets
//! [`Unbuilt`] in HTTP's place, so a message to a real node reports why it cannot be sent instead of vanishing.
//!
//! The trait is object safe (the run's set of transports is chosen at run time, from the environment): its async
//! methods return boxed futures, written out by hand rather than with a macro crate.

#[cfg(feature = "adapter")]
mod adapter;
#[cfg(feature = "http")]
mod http;
#[cfg(feature = "mqtt")]
mod mqtt;
#[cfg(not(feature = "http"))]
mod unbuilt;
#[cfg(feature = "wire")]
mod wire;

use std::future::Future;
use std::pin::Pin;

use sarita_arena::run::{Inbound, Message};
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinSet;

use crate::bridge::{Awaited, FaultWindow, MockReply, Reply};

#[cfg(feature = "adapter")]
pub use self::adapter::AdapterLogFile;
#[cfg(feature = "adapter")]
pub use self::adapter::check::check_adapter;
#[cfg(feature = "adapter")]
pub use self::adapter::check_report::{CheckOutcome, CheckReport, CheckSettings, CheckStep};
#[cfg(feature = "adapter")]
pub(crate) use self::adapter::{AdapterLog, LinkContext, Ticket, adapter_run, start as start_link};
#[cfg(feature = "http")]
pub(crate) use self::http::HttpTransport;
#[cfg(feature = "mqtt")]
pub(crate) use self::mqtt::MqttTransport;
#[cfg(not(feature = "http"))]
pub(crate) use self::unbuilt::Unbuilt;
#[cfg(feature = "wire")]
pub(crate) use self::wire::WireTransport;

/// A boxed future that may move between the runtime's threads.
pub(crate) type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What the dispatcher lends a transport while it works: the run's inbox, the dispatcher's task set (requests in
/// flight end with the dispatcher) and the run's exchange counter (shared with requests from outside, so span ids
/// never repeat within a run).
pub(crate) struct Outlet {
    /// Answers of real nodes (`RESPONSE`) and problems (`LIVE_ERROR`) for the run loop.
    pub(crate) inbox: UnboundedSender<Inbound>,
    /// Work that runs beside the dispatcher; shut down when it stops.
    pub(crate) tasks: JoinSet<()>,
    next_exchange: u64,
}

impl Outlet {
    /// An outlet whose exchange numbers start above `base`.
    pub(crate) fn new(inbox: UnboundedSender<Inbound>, base: u64) -> Outlet {
        Outlet {
            inbox,
            tasks: JoinSet::new(),
            next_exchange: base,
        }
    }

    /// Makes `exchange` the next exchange number (the net adapter numbers a message as the run did).
    #[cfg_attr(not(any(feature = "http", feature = "mqtt")), allow(dead_code))]
    pub(crate) fn set_next_exchange(&mut self, exchange: u64) {
        self.next_exchange = exchange.saturating_sub(1);
    }

    /// The next exchange number of the run.
    pub(crate) fn next_exchange(&mut self) -> u64 {
        self.next_exchange = self.next_exchange.saturating_add(1);
        self.next_exchange
    }

    /// Reports a problem as a `LIVE_ERROR` from `source` (dropped once the run has ended, as every late item).
    pub(crate) fn error(&self, source: String, message: String) {
        let _ = self.inbox.send(Inbound::Error { source, message });
    }
}

/// One protocol's share of a live run. Built (listening, connected) before the run starts; then owned and called
/// only by the dispatcher; [`finish`](Transport::finish) ends its exchanges, and [`close`](Transport::close), after
/// the UUTs have stopped, releases what it listens on.
pub(crate) trait Transport: Send {
    /// Whether the mock `node`'s own messages (its `Send`s) leave through this transport.
    fn hosts(&self, node: &str) -> bool;

    /// Whether this transport carries messages to the real node `node`.
    fn reaches(&self, node: &str) -> bool;

    /// Whether `reply` belongs to a request that came in through this transport.
    fn answers(&self, reply: &Reply) -> bool;

    /// Sends a message of the run to the outside: to a real node it [`reaches`](Transport::reaches), or a hosted
    /// mock's event. A real node's answer goes to the inbox as a `RESPONSE`, a problem as a `LIVE_ERROR`. Work that
    /// must keep the run's order is done before the future completes; work that may overlap goes to the outlet's
    /// task set.
    fn deliver<'a>(&'a mut self, message: Message, out: &'a mut Outlet) -> BoxFuture<'a, ()>;

    /// The mock's answer to a request that came in through this transport.
    fn reply<'a>(
        &'a mut self,
        reply: Reply,
        answer: MockReply,
        out: &'a mut Outlet,
    ) -> BoxFuture<'a, ()>;

    /// A request that cannot be served (its mock is disconnected, or the run has ended): answered at once with
    /// `answer` where the protocol has a way to say so (HTTP); otherwise given back unanswered (MQTT).
    fn turn_away(&mut self, reply: Reply, answer: MockReply) -> Option<Reply>;

    /// Ends a request that came in through this transport without an answer (`CloseConnection`, or a request left
    /// open on purpose when the run ends): HTTP closes its connection; an adapter is sent a `Reply` with `close`.
    /// A transport with no connection to close gives the reply back (it then gets no answer at all).
    fn close_request(&mut self, reply: Reply) -> Option<Reply> {
        Some(reply)
    }

    /// Arena started the real node `node`'s process (a node this transport [`reaches`](Transport::reaches)):
    /// `answer` when it is reachable. A transport with no way to tell answers [`Awaited::NotAsked`] at once.
    fn await_node(&mut self, node: &str, answer: tokio::sync::oneshot::Sender<Awaited>) {
        let _ = node;
        let _ = answer.send(Awaited::NotAsked);
    }

    /// A `chaos` action started a fault window (or `heal all` ended them): a transport that applies faults itself
    /// at its edge passes it on; the others do nothing (the run loop applies every fault).
    fn fault(&mut self, window: &FaultWindow) {
        let _ = window;
    }

    /// Every real node is up and reset, and the run begins; before any message of the run. A transport that has to
    /// connect to a node to hear it does so now.
    fn begin(&mut self) {}

    /// `chaos disconnect` took the node's transport down (`up` false) or brought it back.
    fn connected<'a>(&'a mut self, node: &'a str, up: bool) -> BoxFuture<'a, ()>;

    /// End of the run's exchanges: disconnect cleanly. Returns problems to report.
    fn finish(&mut self) -> BoxFuture<'_, Vec<String>>;

    /// Releases what the transport listens on (after the UUTs have stopped, so they never see it vanish first).
    fn close(&mut self) -> BoxFuture<'_, ()>;
}
