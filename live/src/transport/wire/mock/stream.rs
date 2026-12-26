// Copyright (c) 2026 the Sarita project authors

//! A mock over TCP. The mock's task accepts connections and owns the state of each: the bytes that are no message yet
//! and the requests. Two small tasks for each connection only move bytes, one in and one out, so a client that does not
//! read, or never finishes a message, holds up nobody else.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::Duration;

use sarita_arena::run::Message;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{Receiver, Sender, UnboundedReceiver, channel};
use tokio::task::{AbortHandle, JoinSet};

use super::super::Order;
use super::super::origin::{Closed, Origin, connected, disconnected, listening};
use super::pumps::{Event, Outgoing, read, write};
use super::{Host, Requests, answers};

/// The most connections at a time, as of an HTTP listener; further clients wait in the system's backlog.
const CONNECTIONS: usize = 1024;
/// How many reads may wait for the mock's task.
const READS: usize = 64;
/// The most messages that wait for one client to take them.
const WAITING: usize = 1024;
/// How long what was handed over for sending may take to leave when the run has ended.
const FLUSH: Duration = Duration::from_secs(1);

/// One connection.
struct Client {
    origin: Origin,
    peer: SocketAddr,
    /// What was read and is no whole message yet.
    buffer: Vec<u8>,
    requests: Requests,
    /// Dropping it closes the connection once what waits has left.
    out: Sender<Outgoing>,
    reading: AbortHandle,
}

/// The mock.
pub(in super::super) struct Stream {
    host: Host,
    listener: TcpListener,
    /// The open connections by number.
    clients: BTreeMap<u64, Client>,
    /// How many connections there were.
    made: u64,
    /// Every connection's tasks; they end with it.
    tasks: JoinSet<()>,
    events: Receiver<(u64, Event)>,
    tell: Sender<(u64, Event)>,
    /// False while the scenario has the mock disconnected.
    up: bool,
}

/// What happens next.
enum Next {
    Accepted(std::io::Result<(TcpStream, SocketAddr)>),
    Event(u64, Event),
    Order(Option<Order>),
}

impl Stream {
    pub(super) fn new(host: Host, listener: std::net::TcpListener) -> std::io::Result<Stream> {
        listener.set_nonblocking(true)?;
        let listener = TcpListener::from_std(listener)?;
        let at = Origin::accepting(listener.local_addr()?);
        host.voice.tell(listening(&host.voice, at));
        let (tell, events) = channel(READS);
        Ok(Stream {
            host,
            listener,
            clients: BTreeMap::new(),
            made: 0,
            tasks: JoinSet::new(),
            events,
            tell,
            up: true,
        })
    }

    pub(super) async fn carry(&mut self, orders: &mut UnboundedReceiver<Order>) {
        loop {
            // No direction goes first, so that a busy client cannot keep the others or the mock waiting.
            let room = self.clients.len() < CONNECTIONS;
            let next = tokio::select! {
                accepted = self.listener.accept(), if room => Next::Accepted(accepted),
                Some((number, event)) = self.events.recv() => Next::Event(number, event),
                order = orders.recv() => Next::Order(order),
                Some(_) = self.tasks.join_next(), if !self.tasks.is_empty() => continue,
            };
            match next {
                Next::Accepted(Ok((stream, peer))) => self.accepted(stream, peer),
                // Out of file descriptors and the like: try again shortly rather than spin.
                Next::Accepted(Err(_)) => tokio::time::sleep(Duration::from_millis(20)).await,
                Next::Event(number, Event::Read(bytes)) => self.take(number, &bytes),
                Next::Event(number, Event::Ended(error)) => self.ended(number, error),
                Next::Order(Some(order)) => self.order(order),
                Next::Order(None) => return,
            }
        }
    }

    fn accepted(&mut self, stream: TcpStream, peer: SocketAddr) {
        if !self.up {
            return; // which closes it
        }
        let _ = stream.set_nodelay(true);
        self.made = self.made.saturating_add(1);
        let (number, voice) = (self.made, &self.host.voice);
        let origin = Origin::tcp(Some(peer), "", number);
        voice.tell(connected(voice, &origin));
        let (reading, writing) = stream.into_split();
        let (out, queue) = channel(WAITING);
        let reading = self.tasks.spawn(read(reading, number, self.tell.clone()));
        let write = write(writing, queue, voice.clone(), number, self.tell.clone());
        self.tasks.spawn(write);
        let client = Client {
            origin,
            peer,
            buffer: Vec::new(),
            requests: Requests::default(),
            out,
            reading,
        };
        self.clients.insert(number, client);
    }

    /// Takes every whole message off what client `number` has sent.
    fn take(&mut self, number: u64, bytes: &[u8]) {
        let Some(client) = self.clients.get_mut(&number) else {
            return; // Arena closed the connection
        };
        client.buffer.extend_from_slice(bytes);
        let (host, requests) = (&self.host, &mut client.requests);
        let from = (&client.origin, client.peer);
        let problem = host.reader.stream(&mut client.buffer, |decoded, own| {
            host.received(decoded, own, from, requests);
        });
        if let Some(problem) = problem {
            host.voice
                .malformed(problem, &client.buffer, &client.origin);
            self.disconnect(number, Closed::ByArena);
        }
    }

    fn ended(&mut self, number: u64, error: Option<String>) {
        let Some(client) = self.clients.get(&number) else {
            return;
        };
        if let Some(problem) = self.host.reader.cut(&client.buffer) {
            let voice = &self.host.voice;
            voice.malformed(problem, &client.buffer, &client.origin);
        }
        self.disconnect(number, error.map_or(Closed::ByUnit, Closed::Failed));
    }

    fn disconnect(&mut self, number: u64, closed: Closed) {
        if let Some(client) = self.clients.remove(&number) {
            client.reading.abort();
            let (voice, unanswered) = (&self.host.voice, client.requests.unanswered());
            voice.tell(disconnected(voice, &client.origin, closed, unanswered));
        }
    }

    pub(super) fn order(&mut self, order: Order) {
        match order {
            // Units are heard already.
            Order::Begin => {}
            Order::Connected(up) => {
                self.up = up;
                if !up {
                    let open: Vec<u64> = self.clients.keys().copied().collect();
                    for number in open {
                        self.disconnect(number, Closed::ByArena);
                    }
                }
            }
            Order::Send(message) => match answers(&message) {
                Some(exchange) => self.answer(&message, exchange),
                None => self.send_to_all(&message),
            },
        }
    }

    /// Sends the answer to a request on the connection it came on.
    fn answer(&mut self, message: &Message, exchange: u64) {
        let mut clients = self.clients.iter_mut();
        let found = clients
            .find_map(|(number, client)| Some((*number, client.requests.get_mut(exchange)?)));
        let Some((number, request)) = found else {
            let why = "the connection of its request is closed";
            return self.host.unsent(message, why);
        };
        let Some(bytes) = self.host.encoded(message, Some(request)) else {
            return;
        };
        request.answered = true;
        self.write(number, bytes, message.frame);
    }

    fn send_to_all(&mut self, message: &Message) {
        let open: Vec<u64> = self.clients.keys().copied().collect();
        if open.is_empty() {
            return self.host.unsent(message, "no unit is connected");
        }
        let Some(bytes) = self.host.encoded(message, None) else {
            return;
        };
        for number in open {
            self.write(number, bytes.clone(), message.frame);
        }
    }

    fn write(&mut self, number: u64, bytes: Vec<u8>, frame: Option<u64>) {
        let Some(client) = self.clients.get(&number) else {
            return;
        };
        // When its task has ended, the reason is among the events.
        if let Err(error) = client.out.try_send(Outgoing { bytes, frame })
            && matches!(error, tokio::sync::mpsc::error::TrySendError::Full(_))
        {
            let text = format!("{WAITING} messages wait to be taken");
            self.disconnect(number, Closed::Failed(text));
        }
    }

    /// What was left of unfinished messages.
    pub(super) fn left(&self) -> Vec<String> {
        let unfinished = self.clients.iter().filter(|(_, c)| !c.buffer.is_empty());
        let texts = unfinished.map(|(number, client)| {
            format!(
                "the run ended before a message to {} on connection {number} was complete ({} bytes of it had come)",
                self.host.voice.node(),
                client.buffer.len()
            )
        });
        texts.collect()
    }

    pub(super) async fn close(mut self) {
        drop(self.listener);
        for (_, client) in std::mem::take(&mut self.clients) {
            client.reading.abort();
        }
        let left = async { while self.tasks.join_next().await.is_some() {} };
        // What has not left by then is dropped with its task.
        let _ = tokio::time::timeout(FLUSH, left).await;
    }
}
