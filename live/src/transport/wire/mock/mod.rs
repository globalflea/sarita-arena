// Copyright (c) 2026 the Sarita project authors

//! A mock that units under test reach in a described protocol: Arena is the server, over TCP ([`Stream`]) or UDP
//! ([`Socket`]). One task owns the mock's socket and everything known of its clients. A message that comes is given to
//! the mock as a plain message of the run. When it is a request, it has an exchange number, and what the mock sends back
//! while it handles it has the same one: that is how an answer finds the connection (or address) of its request.

mod pumps;
mod socket;
mod stream;

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use sarita_arena::run::{InExchange, Inbound, Message, PROCESS_TARGET};
use sarita_arena_wire::codec::Decoded;
use serde_json::Value as Json;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;

use self::socket::Socket;
use self::stream::Stream;
use super::Order;
use super::framing::Reader;
use super::origin::Origin;
use super::voice::{Side, Voice};
use crate::LiveError;
use crate::env::DescribedMock;
use crate::sockets::Bound;

/// The most requests remembered for each connection (over UDP: each mock), the oldest forgotten for a new one.
const REMEMBERED: usize = 4096;

/// A mock with its socket.
pub(super) enum Mock {
    Stream(Stream),
    Socket(Socket),
}

impl Mock {
    /// `numbers` gives the exchange numbers of the run's described mocks. Must be called inside the live runtime.
    pub(super) fn new(
        mock: &DescribedMock,
        bound: Bound,
        inbox: &UnboundedSender<Inbound>,
        numbers: &Arc<AtomicU64>,
    ) -> Result<Mock, LiveError> {
        let voice = Voice::new(
            Side::Mock,
            &mock.name,
            mock.described.protocol(),
            PROCESS_TARGET,
            mock.capture_bytes,
            inbox.clone(),
        );
        let host = Host {
            reader: voice.reader(),
            voice: Arc::new(voice),
            client: mock.source.clone(),
            numbers: numbers.clone(),
        };
        let started = match bound {
            Bound::Tcp(listener) => Stream::new(host, listener).map(Mock::Stream),
            Bound::Udp(socket) => Socket::new(host, socket, mock.url.clone()).map(Mock::Socket),
        };
        started.map_err(|error| LiveError::Listen(mock.base_url(), error.to_string()))
    }

    /// Carries out `orders` until `stopped`, and then those already given. Gives the mock back, whose socket stays open,
    /// and what was left of unfinished messages.
    pub(super) async fn run(
        mut self,
        mut orders: UnboundedReceiver<Order>,
        stopped: oneshot::Receiver<()>,
    ) -> (Mock, Vec<String>) {
        let carrying = async {
            match &mut self {
                Mock::Stream(stream) => stream.carry(&mut orders).await,
                Mock::Socket(socket) => socket.carry(&mut orders).await,
            }
        };
        tokio::select! {
            biased;
            _ = stopped => {}
            () = carrying => {}
        }
        while let Ok(order) = orders.try_recv() {
            match &mut self {
                Mock::Stream(stream) => stream.order(order),
                Mock::Socket(socket) => socket.order(order).await,
            }
        }
        let left = match &self {
            Mock::Stream(stream) => stream.left(),
            Mock::Socket(_) => Vec::new(),
        };
        (self, left)
    }

    /// Closes everything, once what was handed over for sending has left or a short time has passed.
    pub(super) async fn close(self) {
        if let Mock::Stream(stream) = self {
            stream.close().await;
        }
    }
}

/// What both kinds have in common.
struct Host {
    /// Shared with the tasks that write.
    voice: Arc<Voice>,
    reader: Reader,
    /// The node that the mock's clients are taken for.
    client: String,
    numbers: Arc<AtomicU64>,
}

impl Host {
    /// Gives a message of a client at `peer`, read from exactly `bytes`, to the mock; a request is remembered.
    fn received(
        &self,
        decoded: Decoded,
        bytes: &[u8],
        (origin, peer): (&Origin, SocketAddr),
        requests: &mut Requests,
    ) {
        let voice = &self.voice;
        let exchange = voice.answered().then(|| {
            let number = self.numbers.fetch_add(1, Ordering::Relaxed);
            requests.push(Request {
                exchange: number,
                value: voice.paired(&decoded),
                peer,
                answered: false,
            });
            InExchange::Asks(number)
        });
        let way = (self.client.as_str(), voice.node());
        voice.deliver(way, decoded, bytes, origin, exchange);
    }

    /// The bytes of a message of the mock. The answer to `request` gets its pairing value when the rule left it out. A
    /// message that cannot be written fails the run.
    fn encoded(&self, message: &Message, request: Option<&Request>) -> Option<Vec<u8>> {
        let paired = request.and_then(|r| r.value.clone());
        match self.voice.encoded(message, |_| paired) {
            Ok((bytes, _)) => Some(bytes),
            Err(problem) => {
                let kind = &message.event_type;
                self.voice
                    .error(format!("could not send {kind}: {problem}"));
                None
            }
        }
    }

    /// A message of the mock that goes nowhere, and why.
    fn unsent(&self, message: &Message, why: &str) {
        let kind = &message.event_type;
        self.voice.note(format!("{kind} is not sent: {why}"));
    }
}

/// The exchange that `message` answers in, if any.
fn answers(message: &Message) -> Option<u64> {
    match message.exchange {
        Some(InExchange::Answers(number)) => Some(number),
        _ => None,
    }
}

/// A request that a client sent.
struct Request {
    exchange: u64,
    /// What its pairing field holds; `None` without one.
    value: Option<Json>,
    peer: SocketAddr,
    answered: bool,
}

/// The last requests, oldest first. An answered one stays: a mock may send several answers.
#[derive(Default)]
struct Requests(VecDeque<Request>);

impl Requests {
    fn push(&mut self, request: Request) {
        if self.0.len() >= REMEMBERED {
            self.0.pop_front();
        }
        self.0.push_back(request);
    }

    fn get_mut(&mut self, exchange: u64) -> Option<&mut Request> {
        // The numbers of one mock's requests rise.
        let at = self.0.binary_search_by_key(&exchange, |r| r.exchange);
        self.0.get_mut(at.ok()?)
    }

    fn unanswered(&self) -> usize {
        self.0.iter().filter(|r| !r.answered).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_requests_remembered_are_bounded_and_found_by_their_number() {
        let mut requests = Requests::default();
        for number in 0..=REMEMBERED as u64 {
            requests.push(Request {
                exchange: 10 + 2 * number,
                value: Some(Json::from(number)),
                peer: "127.0.0.1:9".parse().unwrap(),
                answered: false,
            });
        }
        assert!(requests.get_mut(10).is_none(), "the oldest is forgotten");
        assert!(requests.get_mut(13).is_none());
        let found = requests.get_mut(12).unwrap();
        assert_eq!(found.value, Some(Json::from(1)));
        found.answered = true;
        assert_eq!(requests.unanswered(), REMEMBERED - 1);
    }
}
