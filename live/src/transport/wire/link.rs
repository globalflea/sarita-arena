// Copyright (c) 2026 the Sarita project authors

//! One unit under test over TCP: its connection, made at the first message (at the start of the run when the unit may
//! send without being asked) and again at the next message after a close, and both directions of it.

mod receive;

use std::time::Duration;

use sarita_arena::run::Message;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot;

use super::framing::Reader;
use super::origin::{Closed, Origin, connected, disconnected};
use super::talk::Talk;
use super::{CONNECT, Next, Order, WRITE};

/// The room made for each read.
const READ: usize = 16 * 1024;

/// A connection, and the unit's end of it.
struct Connection {
    stream: TcpStream,
    origin: Origin,
}

/// The link to one unit.
pub(super) struct Link {
    talk: Talk,
    reader: Reader,
    /// `tcp://host:port`.
    url: String,
    connection: Option<Connection>,
    /// How many connections there were.
    made: u64,
    /// What was read and is no whole message yet.
    buffer: Vec<u8>,
}

impl Link {
    pub(super) fn new(talk: Talk, url: &str) -> Link {
        Link {
            reader: talk.reader(),
            talk,
            url: url.to_owned(),
            connection: None,
            made: 0,
            buffer: Vec::new(),
        }
    }

    /// Carries out `orders` until `stopped`; then says what was left of an unfinished message, if anything.
    pub(super) async fn run(
        mut self,
        mut orders: UnboundedReceiver<Order>,
        stopped: oneshot::Receiver<()>,
    ) -> Option<String> {
        tokio::select! {
            biased;
            _ = stopped => {}
            () = self.carry(&mut orders) => {}
        }
        let left = self.buffer.len();
        (left > 0).then(|| {
            format!(
                "the run ended before a message from {} was complete ({left} bytes of it had come)",
                self.talk.node()
            )
        })
    }

    async fn carry(&mut self, orders: &mut UnboundedReceiver<Order>) {
        loop {
            match self.next(orders).await {
                Next::Order(Order::Begin) => self.begin().await,
                // For mocks.
                Next::Order(Order::Connected(_)) => {}
                Next::Order(Order::Send(message)) => self.send(*message).await,
                Next::Read(Ok(count)) if count > 0 => self.take(),
                Next::Read(read) => self.ended(read.err()),
                Next::End => return,
            }
        }
    }

    /// What the unit sent comes first: a connection that it closed is noticed before the next message is sent on it.
    async fn next(&mut self, orders: &mut UnboundedReceiver<Order>) -> Next<usize> {
        let Some(Connection { stream, .. }) = &mut self.connection else {
            return Next::order(orders.recv().await);
        };
        self.buffer.reserve(READ);
        tokio::select! {
            biased;
            read = stream.read_buf(&mut self.buffer) => Next::Read(read),
            order = orders.recv() => Next::order(order),
        }
    }

    /// The run begins: a unit that sends without being asked is heard from now on.
    async fn begin(&mut self) {
        if !self.talk.unsolicited() || self.connection.is_some() {
            return;
        }
        if let Err(problem) = self.connect().await {
            let text = format!("cannot hear {}: {problem}", self.talk.node());
            self.talk.error(text);
        }
    }

    /// Sends one message of the run; when that fails, the run is told.
    async fn send(&mut self, message: Message) {
        let kind = message.event_type.clone();
        if let Err(problem) = self.try_send(message).await {
            let node = self.talk.node();
            let text = format!("could not send {kind} to {node}: {problem}");
            self.talk.error(text);
        }
    }

    async fn try_send(&mut self, message: Message) -> Result<(), String> {
        let frame = message.frame;
        let (bytes, asked) = self.talk.prepare(message)?;
        if self.connection.is_none() {
            self.connect().await?;
        }
        self.talk.asked(asked);
        let writing = async {
            match &mut self.connection {
                Some(connection) => connection.stream.write_all(&bytes).await,
                None => Err(std::io::ErrorKind::NotConnected.into()),
            }
        };
        let problem = match tokio::time::timeout(WRITE, writing).await {
            Ok(Ok(())) => {
                self.talk.wrote(frame, &bytes);
                return Ok(());
            }
            Ok(Err(error)) => error.to_string(),
            Err(_) => not_taken(),
        };
        self.talk.unsent();
        self.disconnect(Closed::Failed(problem.clone()));
        Err(problem)
    }

    /// Makes the next connection.
    async fn connect(&mut self) -> Result<(), String> {
        let address = self.url.strip_prefix("tcp://").unwrap_or(&self.url);
        let problem = match tokio::time::timeout(CONNECT, TcpStream::connect(address)).await {
            Ok(Ok(stream)) => {
                let _ = stream.set_nodelay(true);
                self.made = self.made.saturating_add(1);
                let origin = Origin::tcp(stream.peer_addr().ok(), address, self.made);
                self.talk.tell(connected(&self.talk, &origin));
                self.connection = Some(Connection { stream, origin });
                return Ok(());
            }
            Ok(Err(error)) => error.to_string(),
            Err(_) => no_answer(CONNECT),
        };
        Err(format!("connecting to {}: {problem}", self.url))
    }

    /// Leaves the connection; the next message makes a new one. Requests in flight get no answer any more.
    fn disconnect(&mut self, closed: Closed) {
        self.buffer = Vec::new();
        let unanswered = self.talk.forget();
        if let Some(Connection { origin, .. }) = self.connection.take() {
            let frame = disconnected(&self.talk, &origin, closed, unanswered);
            self.talk.tell(frame);
        }
    }
}

/// A message that could not be written in time.
pub(super) fn not_taken() -> String {
    format!("not taken within {} s", WRITE.as_secs())
}

/// Nothing came back within `limit`.
pub(super) fn no_answer(limit: Duration) -> String {
    format!("no answer within {} s", limit.as_secs())
}
