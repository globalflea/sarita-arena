// Copyright (c) 2026 the Sarita project authors

//! The dispatcher: one task of the live runtime that owns everything a live run shares between the run loop and
//! the outside, so none of it needs a lock: the run's [`Transport`]s, the requests from outside parked until their
//! mock answers (by exchange number), and which nodes `chaos disconnect` has taken down. It sends what the run
//! delivers to real nodes and hosted mocks' events through the transport that carries them, and each mock answer
//! back through the transport its request came in by.
//!
//! Order is what makes this lock-free: a request from outside reaches the dispatcher first, which parks its reply
//! and only then forwards the request to the run loop; the mock's answer can only come back after that, on the same
//! command channel. Work that may overlap (requests to real nodes) runs on tasks of the dispatcher's own set, which
//! ends with it. When the run ends, every request still waiting is turned away (`503` over HTTP), except one left
//! without an answer on purpose (`NoAnswer`, or an answer lost to a fault), whose connection is closed; later ones
//! are refused at once. A client that stops waiting is told to the run as a `CLIENT_GAVE_UP` message.

use std::collections::{BTreeMap, BTreeSet};

use sarita_arena::run::{Inbound, Message};
use sarita_arena::value::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;

use crate::LIVE_EXCHANGE_BASE;
use crate::bridge::{Command, Incoming, MockReply, Reply};
use crate::transport::{Outlet, Transport};
use crate::waiting::{Line, Waiting, gave_up_event};

/// The run's transports, handed back when the dispatcher stops (the session closes them after the UUTs stopped).
pub(crate) type Transports = Vec<Box<dyn Transport>>;

/// The dispatcher of one run.
pub(crate) struct Dispatcher {
    transports: Transports,
    out: Outlet,
    parked: Waiting,
    disconnected: BTreeSet<String>,
}

impl Dispatcher {
    /// A dispatcher for one run over `transports`.
    pub(crate) fn new(inbox: UnboundedSender<Inbound>, transports: Transports) -> Dispatcher {
        Dispatcher {
            transports,
            out: Outlet::new(inbox, LIVE_EXCHANGE_BASE),
            parked: Waiting::default(),
            disconnected: BTreeSet::new(),
        }
    }

    /// Serves commands until `stop` fires, then turns away what still waits, ends its tasks and finishes every
    /// transport. Returns the problems of finishing, and the transports for closing.
    pub(crate) async fn run(
        mut self,
        mut commands: UnboundedReceiver<Command>,
        mut stop: oneshot::Receiver<()>,
    ) -> (Vec<String>, Transports) {
        loop {
            tokio::select! {
                biased;
                _ = &mut stop => break,
                command = commands.recv() => match command {
                    Some(command) => self.handle(command).await,
                    None => break,
                },
                Some(_) = self.out.tasks.join_next(), if !self.out.tasks.is_empty() => {}
            }
        }
        // No hanging client: every request still waiting is answered, and later ones are refused (the receiver
        // is gone).
        commands.close();
        for (reply, held) in self.parked.drain() {
            if held {
                self.close_request(reply);
            } else {
                self.turn_away(reply, "the Arena run has ended".into());
            }
        }
        while let Ok(Command::Incoming(incoming)) = commands.try_recv() {
            self.turn_away(incoming.reply, "the Arena run has ended".into());
        }
        self.out.tasks.shutdown().await;
        let mut problems = Vec::new();
        for transport in &mut self.transports {
            problems.extend(transport.finish().await);
        }
        (problems, self.transports)
    }

    async fn handle(&mut self, command: Command) {
        match command {
            Command::Deliver(message) => self.deliver(message).await,
            Command::Connected(node, connected) => {
                if connected {
                    self.disconnected.remove(&node);
                } else {
                    self.disconnected.insert(node.clone());
                }
                for transport in &mut self.transports {
                    transport.connected(&node, connected).await;
                }
            }
            Command::Incoming(incoming) => self.incoming(incoming),
            Command::Fault(window) => {
                for transport in &mut self.transports {
                    transport.fault(&window);
                }
            }
            Command::Begin => {
                for transport in &mut self.transports {
                    transport.begin();
                }
            }
            Command::Held(exchange) => self.parked.hold(exchange),
            Command::GaveUp(gave_up) => {
                if let Some((exchange, line)) = self.parked.gave_up(&gave_up) {
                    let _ = self
                        .out
                        .inbox
                        .send(gave_up_event(exchange, line, gave_up.waited));
                }
            }
            Command::Report(inbound) => {
                let _ = self.out.inbox.send(inbound);
            }
            Command::Await(node, answer) => {
                match self.transports.iter_mut().find(|t| t.reaches(&node)) {
                    Some(transport) => transport.await_node(&node, answer),
                    None => {
                        let _ = answer.send(crate::bridge::Awaited::NotAsked);
                    }
                }
            }
        }
    }

    /// Answers `reply` with `503 { "error": text }` where its transport can, otherwise drops it unanswered.
    fn turn_away(&mut self, reply: Reply, text: String) -> Option<Reply> {
        let transport = self.transports.iter_mut().find(|t| t.answers(&reply))?;
        transport.turn_away(reply, MockReply::unavailable(text))
    }

    /// Ends `reply` without an answer where its transport can; otherwise it gets none.
    fn close_request(&mut self, reply: Reply) {
        if let Some(transport) = self.transports.iter_mut().find(|t| t.answers(&reply)) {
            let _ = transport.close_request(reply);
        }
    }

    /// A request from outside: turned away at once when its mock is disconnected (HTTP: `503`), otherwise parked
    /// and handed to the run.
    fn incoming(&mut self, incoming: Incoming) {
        let Incoming {
            source,
            target,
            method,
            path,
            headers,
            body,
            reply,
            tls,
            source_time,
        } = incoming;
        let reply = if self.disconnected.contains(&target) {
            match self.turn_away(reply, format!("{target} is disconnected")) {
                Some(reply) => reply,
                None => return,
            }
        } else {
            reply
        };
        let exchange = self.out.next_exchange();
        let line = Line {
            source: source.clone(),
            target: target.clone(),
            method: method.clone(),
            path: path.clone(),
        };
        self.parked.park(exchange, reply, line);
        let request = sarita_arena::run::Request {
            method: method.clone(),
            path,
            headers,
            body: body.clone(),
            origin: source.clone(),
            exchange,
            tls,
        };
        let message = Message {
            source,
            target,
            event_type: method,
            payload: body,
            request: Some(request),
            source_time,
            exchange: None,
            notes: Vec::new(),
            origin: None,
            bytes: None,
            frame: None,
        };
        if self.out.inbox.send(Inbound::Message(message)).is_err()
            && let Some(reply) = self.parked.take(exchange)
        {
            self.turn_away(reply, "the Arena run has ended".into());
        }
    }

    /// A message the run delivered: a mock's answer to a parked request goes back the way the request came; a
    /// hosted mock's event leaves through its transport; anything else goes to the real node it targets.
    async fn deliver(&mut self, message: Message) {
        if message.event_type == "RESPONSE"
            && let Some(exchange) = message.payload.get("exchange").and_then(Value::as_integer)
            && self
                .parked
                .is_gone(u64::from_ne_bytes(exchange.to_ne_bytes()))
        {
            // Its client gave up: there is no one to answer.
            return;
        }
        if message.event_type == "RESPONSE"
            && let Some(reply) = self.parked_reply(&message.payload)
        {
            if message.payload.get("closed") == Some(&Value::Boolean(true)) {
                self.close_request(reply);
                return;
            }
            let answer = mock_reply(&message.payload);
            if let Some(transport) = self.transports.iter_mut().find(|t| t.answers(&reply)) {
                transport.reply(reply, answer, &mut self.out).await;
            }
            return;
        }
        let transports = &mut self.transports;
        let hosted = match message.request {
            None => transports.iter().position(|t| t.hosts(&message.source)),
            Some(_) => None,
        };
        let carrier = hosted.or_else(|| transports.iter().position(|t| t.reaches(&message.target)));
        match carrier.and_then(|index| transports.get_mut(index)) {
            Some(transport) => transport.deliver(message, &mut self.out).await,
            None => {
                let text = format!("no URL for real node {}", message.target);
                self.out.error(message.target, text);
            }
        }
    }

    /// The parked reply a `RESPONSE` answers, taken out of the waiting list.
    fn parked_reply(&mut self, payload: &Value) -> Option<Reply> {
        let Value::Object(response) = payload else {
            return None;
        };
        let exchange = response.get("exchange")?.as_integer()?;
        self.parked.take(u64::try_from(exchange).ok()?)
    }
}

/// A `RESPONSE` payload as a reply: status (500 when missing), headers as text, body.
fn mock_reply(payload: &Value) -> MockReply {
    let Value::Object(response) = payload else {
        return MockReply::unavailable("malformed response".into());
    };
    let mut headers = BTreeMap::new();
    if let Some(Value::Object(fields)) = response.get("headers") {
        for (name, value) in fields {
            let text = value
                .as_str()
                .map_or_else(|| value.canonical_json(), str::to_owned);
            headers.insert(name.clone(), text);
        }
    }
    MockReply {
        status: response
            .get("status")
            .and_then(Value::as_integer)
            .unwrap_or(500),
        headers,
        body: response.get("body").cloned().unwrap_or(Value::Null),
    }
}
