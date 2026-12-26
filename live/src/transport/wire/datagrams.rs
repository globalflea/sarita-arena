// Copyright (c) 2026 the Sarita project authors

//! One unit under test over UDP. With `listen` its socket is bound before anything of the run starts, and what the run
//! sends leaves from there; without, a socket connected to `url` is made at the first message. Each datagram stands for
//! itself: one that does not decode says nothing about the next.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use sarita_arena::run::Message;
use tokio::net::{UdpSocket, lookup_host};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot;

use super::framing::Reader;
use super::link::{no_answer, not_taken};
use super::origin::{Origin, listening};
use super::talk::Talk;
use super::{CONNECT, Next, Order, WRITE};

/// More than any datagram holds, so that none is cut short.
pub(super) const LARGEST: usize = 64 * 1024;

/// The datagrams to and from one unit.
pub(super) struct Datagrams {
    talk: Talk,
    reader: Reader,
    /// `udp://host:port`, where messages go; `None` for a unit that is only heard.
    url: Option<String>,
    /// The address in `url`, once it was looked up.
    peer: Option<SocketAddr>,
    socket: Option<UdpSocket>,
    /// Whether receiving failed for good.
    deaf: bool,
}

impl Datagrams {
    /// `socket` is the one bound to `listen`.
    pub(super) fn new(talk: Talk, url: Option<String>, socket: Option<UdpSocket>) -> Datagrams {
        let bound = socket.as_ref().and_then(|s| s.local_addr().ok());
        if let Some(at) = bound {
            talk.tell(listening(&talk, Origin::udp(at)));
        }
        Datagrams {
            reader: talk.reader(),
            talk,
            url,
            peer: None,
            socket,
            deaf: false,
        }
    }

    /// Carries out `orders` until `stopped`.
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
        None
    }

    async fn carry(&mut self, orders: &mut UnboundedReceiver<Order>) {
        let mut buffer = vec![0; LARGEST];
        loop {
            match self.next(&mut buffer, orders).await {
                // What is to be heard is heard already.
                Next::Order(Order::Begin | Order::Connected(_)) => {}
                Next::Order(Order::Send(message)) => self.send(*message).await,
                Next::Read(Ok((count, from))) => {
                    let bytes = buffer.get(..count).unwrap_or_default();
                    self.take(bytes, &Origin::udp(from));
                }
                Next::Read(Err(error)) if refused(&error) => self.nobody_there(),
                Next::Read(Err(error)) => {
                    self.deaf = true;
                    let node = self.talk.node();
                    let text = format!("cannot hear {node} any more: {error}");
                    self.talk.error(text);
                }
                Next::End => return,
            }
        }
    }

    /// Neither direction goes first, so that a unit which never pauses can still be sent to.
    async fn next(
        &self,
        buffer: &mut [u8],
        orders: &mut UnboundedReceiver<Order>,
    ) -> Next<(usize, SocketAddr)> {
        let Some(socket) = self.socket.as_ref().filter(|_| !self.deaf) else {
            return Next::order(orders.recv().await);
        };
        tokio::select! {
            read = socket.recv_from(buffer) => Next::Read(read),
            order = orders.recv() => Next::order(order),
        }
    }

    /// Takes one datagram apart.
    fn take(&mut self, bytes: &[u8], origin: &Origin) {
        let talk = &mut self.talk;
        let problem = self.reader.datagram(bytes, |decoded, own| {
            talk.received(decoded, own, origin);
        });
        if let Some((problem, rest)) = problem {
            self.talk.malformed(problem, rest, origin);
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
        let peer = self.peer().await?;
        self.talk.asked(asked);
        let mut sent = self.hand_over(&bytes, peer).await;
        if sent.as_ref().is_err_and(refused) {
            // That was the datagram before; this one has not been sent.
            self.nobody_there();
            sent = self.hand_over(&bytes, peer).await;
        }
        if let Err(error) = sent {
            self.talk.unsent();
            return Err(error.to_string());
        }
        self.talk.wrote(frame, &bytes);
        Ok(())
    }

    async fn hand_over(&self, bytes: &[u8], peer: SocketAddr) -> std::io::Result<()> {
        match &self.socket {
            Some(socket) => hand_over(socket, bytes, peer).await,
            None => Err(ErrorKind::NotConnected.into()),
        }
    }

    /// Where to send, with a socket for it.
    async fn peer(&mut self) -> Result<SocketAddr, String> {
        if let Some(peer) = self.peer {
            return Ok(peer);
        }
        let Some(url) = &self.url else {
            return Err("it has no `url` to send to, only `listen`".to_owned());
        };
        let own = self.socket.as_ref().and_then(|s| s.local_addr().ok());
        let peer = look_up(url, own).await?;
        if self.socket.is_none() {
            let socket = connected(peer).await;
            let socket = socket.map_err(|error| format!("sending to {url}: {error}"))?;
            self.socket = Some(socket);
        }
        self.peer = Some(peer);
        Ok(peer)
    }

    /// The system said that nothing receives at `url`; it does not always.
    fn nobody_there(&self) {
        let url = self.url.as_deref().unwrap_or_default();
        self.talk.note(format!("nothing receives at {url}"));
    }
}

/// Sends one datagram to `peer`, the only one of a socket that is connected.
pub(super) async fn hand_over(
    socket: &UdpSocket,
    bytes: &[u8],
    peer: SocketAddr,
) -> std::io::Result<()> {
    let sending = async {
        if socket.peer_addr().is_ok() {
            socket.send(bytes).await
        } else {
            socket.send_to(bytes, peer).await
        }
    };
    match tokio::time::timeout(WRITE, sending).await {
        Ok(sent) => sent.map(|_| ()),
        Err(_) => Err(std::io::Error::new(ErrorKind::TimedOut, not_taken())),
    }
}

/// The address in `url` (`udp://host:port`), of the kind of `own` when there is a socket already.
pub(super) async fn look_up(url: &str, own: Option<SocketAddr>) -> Result<SocketAddr, String> {
    let failed = |problem: String| format!("sending to {url}: {problem}");
    let address = url.strip_prefix("udp://").unwrap_or(url);
    let mut found = match tokio::time::timeout(CONNECT, lookup_host(address)).await {
        Ok(found) => found.map_err(|error| failed(error.to_string()))?,
        Err(_) => return Err(failed(no_answer(CONNECT))),
    };
    found
        .find(|peer| own.is_none_or(|own| own.is_ipv4() == peer.is_ipv4()))
        .ok_or_else(|| failed("no address of the kind of `listen`".to_owned()))
}

/// A socket on a port that the system picks, which exchanges datagrams with `peer` only.
async fn connected(peer: SocketAddr) -> std::io::Result<UdpSocket> {
    let own: SocketAddr = match (peer.ip().is_loopback(), peer.is_ipv4()) {
        (true, _) => (peer.ip(), 0).into(),
        (false, true) => (Ipv4Addr::UNSPECIFIED, 0).into(),
        (false, false) => (Ipv6Addr::UNSPECIFIED, 0).into(),
    };
    let socket = UdpSocket::bind(own).await?;
    socket.connect(peer).await?;
    Ok(socket)
}

/// Whether an error tells of an earlier datagram that nothing received.
pub(super) fn refused(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset
    )
}
