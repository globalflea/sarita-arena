// Copyright (c) 2026 the Sarita project authors

//! The protocol end of a live run as a library, for a program that serves it away from the run (the net adapter,
//! `adapters/net-adapter`): the same HTTP listeners, HTTP client and MQTT clients the built-in transports use,
//! driven by whoever owns a [`NetEnd`] instead of the run's dispatcher. Nothing here knows the run loop: requests
//! from outside come out of [`NetEnd::next`] with a ticket and are answered with [`NetEnd::answer`] (or
//! [`NetEnd::turn_away`]); messages for the outside go in with [`NetEnd::deliver`], and real nodes' answers come out
//! of [`NetEnd::next`] by exchange number.
//!
//! What is sent and received, and how, is exactly what the built-in transports do, because it is their code: the
//! listeners, bodies, headers, `traceparent`, MQTT topics, payloads, Last Will and queue limits. Feature `http` and
//! `mqtt` (the end has what the build has).

use std::collections::BTreeMap;
use std::net::TcpListener as StdListener;

use sarita_arena::run::{Inbound, Message};
use sarita_arena::value::Value;
use tokio::sync::mpsc::{self, UnboundedReceiver};

use self::arrival::arrival;
pub use crate::bridge::MockReply;
use crate::bridge::{Command, Incoming, Reply};
use crate::transport::{Outlet, Transport};
use crate::{LIVE_EXCHANGE_BASE, LiveError};

mod arrival;
mod config;
#[cfg(feature = "http")]
mod probe;

pub use self::config::{duration, endpoint, listen_address, mqtt_binding};
#[cfg(feature = "http")]
pub use self::probe::{RESET_LIMIT, reset, reset_with, wait_until_ready, wait_until_ready_with};
pub use crate::env::{
    ClientTls, ListenerSpec, ListenerTls, LivePlan, MqttBinding, UutSpec, expand_topic,
};

/// Something that came from outside.
#[derive(Debug, Clone, PartialEq)]
pub enum Arrival {
    /// A request to a mock: answer it with [`NetEnd::answer`] or [`NetEnd::turn_away`] and its ticket.
    Request(NetRequest),
    /// A real node's answer to a request delivered with exchange number `exchange`.
    Response {
        /// The request's exchange number (the `Deliver`'s id).
        exchange: u64,
        /// The status (599: no answer at all).
        status: i64,
        /// Its headers (names in lower case).
        headers: BTreeMap<String, String>,
        /// Its body.
        body: Value,
    },
    /// A problem the built-in transport reports as a `LIVE_ERROR` from `source`.
    Error {
        /// The node it concerns.
        source: String,
        /// What went wrong.
        message: String,
    },
    /// The client of the request with `ticket` closed its connection while the request waited for its answer, after
    /// `waited` (the run's `CLIENT_GAVE_UP`). The ticket is no longer valid.
    GaveUp {
        /// The request's ticket.
        ticket: u64,
        /// How long it had waited.
        waited: std::time::Duration,
    },
    /// A line the built-in transport reports as a `UUT_LOG` from `source`.
    Log {
        /// The node it concerns.
        source: String,
        /// The line.
        line: String,
    },
}

/// A request from outside to a mock, as the built-in listener or MQTT client received it.
#[derive(Debug, Clone, PartialEq)]
pub struct NetRequest {
    /// Its ticket, for the answer.
    pub ticket: u64,
    /// The sender (`X-Arena-Source`, the MQTT `source` property, or empty: the run's default sender).
    pub source: String,
    /// The mock instance.
    pub target: String,
    /// The method.
    pub method: String,
    /// The path with any query string.
    pub path: String,
    /// The headers (names in lower case).
    pub headers: BTreeMap<String, String>,
    /// The body.
    pub body: Value,
}

/// The HTTP and MQTT share of one run, served for someone other than the run's dispatcher.
pub struct NetEnd {
    transports: Vec<Box<dyn Transport>>,
    out: Outlet,
    inbox: UnboundedReceiver<Inbound>,
    commands: UnboundedReceiver<Command>,
    parked: BTreeMap<u64, Reply>,
    next_ticket: u64,
    receiving: bool,
}

impl NetEnd {
    /// Binds and serves `plan`'s HTTP listeners (sockets already bound, in order), builds the client for its real
    /// nodes, and connects its MQTT clients, as a run does. `seed` gives the run's trace context. Must be called
    /// inside a Tokio runtime. On an error, what was started is stopped. Also returns the lines a run prints about
    /// them (`• Mock listener: …`, `• MQTT mock: …`).
    pub async fn start(
        plan: &LivePlan,
        sockets: Vec<StdListener>,
        seed: u64,
    ) -> Result<(NetEnd, Vec<String>), LiveError> {
        let mut said = Vec::new();
        let mut say = |line: &str| said.push(line.trim().to_owned());
        let (inbox_tx, inbox) = mpsc::unbounded_channel();
        let (commands_tx, commands) = mpsc::unbounded_channel();
        let mut transports: Vec<Box<dyn Transport>> = Vec::new();
        #[cfg(feature = "http")]
        transports.push(Box::new(
            crate::transport::HttpTransport::start(plan, sockets, &commands_tx, seed, &mut say)
                .await?,
        ));
        #[cfg(not(feature = "http"))]
        let _ = (sockets, seed);
        #[cfg(feature = "mqtt")]
        if !plan.mqtt.is_empty() {
            let mqtt =
                crate::transport::MqttTransport::connect(plan, &commands_tx, &inbox_tx, &mut say)
                    .await;
            match mqtt {
                Ok(mqtt) => transports.push(Box::new(mqtt)),
                Err(error) => {
                    for transport in &mut transports {
                        transport.close().await;
                    }
                    return Err(error);
                }
            }
        }
        #[cfg(not(feature = "mqtt"))]
        let _ = &mut say;
        let end = NetEnd {
            transports,
            out: Outlet::new(inbox_tx, LIVE_EXCHANGE_BASE),
            inbox,
            commands,
            parked: BTreeMap::new(),
            next_ticket: 0,
            receiving: true,
        };
        Ok((end, said))
    }

    /// The next thing from outside (cancellation safe; waits as long as nothing arrives).
    pub async fn next(&mut self) -> Arrival {
        loop {
            tokio::select! {
                command = self.commands.recv(), if self.receiving => match command {
                    Some(Command::Incoming(incoming)) => return self.park(incoming),
                    Some(Command::Report(inbound)) => {
                        if let Some(arrival) = arrival(inbound) {
                            return arrival;
                        }
                    }
                    Some(Command::GaveUp(gave_up)) => {
                        let ticket = self.parked.iter().find(|(_, r)| r.is(&gave_up)).map(|(t, _)| *t);
                        if let Some(ticket) = ticket {
                            self.parked.remove(&ticket);
                            return Arrival::GaveUp { ticket, waited: gave_up.waited };
                        }
                    }
                    Some(_) => {}
                    // No listener or MQTT client is left to send requests (or there never was one).
                    None => self.receiving = false,
                },
                inbound = self.inbox.recv() => {
                    if let Some(arrival) = inbound.and_then(arrival) {
                        return arrival;
                    }
                }
                Some(_) = self.out.tasks.join_next(), if !self.out.tasks.is_empty() => {}
            }
        }
    }

    fn park(&mut self, incoming: Incoming) -> Arrival {
        self.next_ticket = self.next_ticket.saturating_add(1);
        self.parked.insert(self.next_ticket, incoming.reply);
        Arrival::Request(NetRequest {
            ticket: self.next_ticket,
            source: incoming.source,
            target: incoming.target,
            method: incoming.method,
            path: incoming.path,
            headers: incoming.headers,
            body: incoming.body,
        })
    }

    /// Sends a message of the run to the outside, as the dispatcher does: a mock's own message through the
    /// transport that hosts it, anything else to the real node it targets. A request's `exchange` numbers its
    /// answer; `exchange` of a message that expects no answer is the run's exchange number for it (its
    /// `traceparent` span), or `None`.
    pub async fn deliver(&mut self, message: Message, exchange: Option<u64>) {
        if message.request.is_none()
            && let Some(exchange) = exchange
        {
            self.out.set_next_exchange(exchange);
        }
        let hosted = match message.request {
            None => self
                .transports
                .iter()
                .position(|t| t.hosts(&message.source)),
            Some(_) => None,
        };
        let carrier = hosted.or_else(|| {
            self.transports
                .iter()
                .position(|t| t.reaches(&message.target))
        });
        match carrier.and_then(|index| self.transports.get_mut(index)) {
            Some(transport) => transport.deliver(message, &mut self.out).await,
            None => {
                let text = format!("no URL for real node {}", message.target);
                self.out.error(message.target, text);
            }
        }
    }

    /// The mock's answer to the request with `ticket` (an unknown ticket is ignored).
    pub async fn answer(&mut self, ticket: u64, answer: MockReply) {
        let Some(reply) = self.parked.remove(&ticket) else {
            return;
        };
        if let Some(transport) = self.transports.iter_mut().find(|t| t.answers(&reply)) {
            transport.reply(reply, answer, &mut self.out).await;
        }
    }

    /// The run could not answer the request with `ticket`: answered with `answer` where the protocol can say so
    /// (HTTP), otherwise not at all (MQTT).
    pub fn turn_away(&mut self, ticket: u64, answer: MockReply) {
        if let Some(reply) = self.parked.remove(&ticket)
            && let Some(transport) = self.transports.iter_mut().find(|t| t.answers(&reply))
        {
            let _ = transport.turn_away(reply, answer);
        }
    }

    /// Ends the request with `ticket` without an answer: its connection is closed (HTTP); an MQTT request gets no
    /// reply at all.
    pub fn close(&mut self, ticket: u64) {
        if let Some(reply) = self.parked.remove(&ticket)
            && let Some(transport) = self.transports.iter_mut().find(|t| t.answers(&reply))
        {
            let _ = transport.close_request(reply);
        }
    }

    /// `chaos disconnect` took `node` down (`up` false) or brought it back.
    pub async fn connected(&mut self, node: &str, up: bool) {
        for transport in &mut self.transports {
            transport.connected(node, up).await;
        }
    }

    /// The end of the run: every request still waiting is turned away (`503`, "the Arena run has ended"), work in
    /// flight ends, the MQTT clients disconnect cleanly and the listeners close. Returns problems to report.
    pub async fn finish(&mut self) -> Vec<String> {
        self.commands.close();
        let ended = || MockReply::unavailable("the Arena run has ended".into());
        for ticket in self.parked.keys().copied().collect::<Vec<_>>() {
            self.turn_away(ticket, ended());
        }
        while let Ok(command) = self.commands.try_recv() {
            if let Command::Incoming(incoming) = command {
                let ticket = self.park(incoming);
                if let Arrival::Request(request) = ticket {
                    self.turn_away(request.ticket, ended());
                }
            }
        }
        self.out.tasks.shutdown().await;
        let mut problems = Vec::new();
        for transport in &mut self.transports {
            problems.extend(transport.finish().await);
        }
        for transport in &mut self.transports {
            transport.close().await;
        }
        problems
    }
}
