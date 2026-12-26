// Copyright (c) 2026 the Sarita project authors

//! A mock over UDP: one socket, on which every client's datagrams come and from which everything leaves.

use std::net::SocketAddr;

use sarita_arena::run::Message;
use tokio::net::UdpSocket;
use tokio::sync::mpsc::UnboundedReceiver;

use super::super::Order;
use super::super::datagrams::{LARGEST, hand_over, look_up, refused};
use super::super::origin::{Origin, listening};
use super::{Host, Requests, answers};

/// The mock.
pub(in super::super) struct Socket {
    host: Host,
    socket: UdpSocket,
    /// `udp://host:port`, where goes what answers nobody.
    url: Option<String>,
    /// The address in `url`, once it was looked up.
    found: Option<SocketAddr>,
    /// Where the last datagram came from.
    last: Option<SocketAddr>,
    requests: Requests,
    /// Whether receiving failed for good.
    deaf: bool,
    /// False while the scenario has the mock disconnected.
    up: bool,
}

impl Socket {
    pub(super) fn new(
        host: Host,
        socket: std::net::UdpSocket,
        url: Option<String>,
    ) -> std::io::Result<Socket> {
        socket.set_nonblocking(true)?;
        let socket = UdpSocket::from_std(socket)?;
        let at = Origin::udp(socket.local_addr()?);
        host.voice.tell(listening(&host.voice, at));
        Ok(Socket {
            host,
            socket,
            url,
            found: None,
            last: None,
            requests: Requests::default(),
            deaf: false,
            up: true,
        })
    }

    pub(super) async fn carry(&mut self, orders: &mut UnboundedReceiver<Order>) {
        let mut buffer = vec![0; LARGEST];
        loop {
            // Neither direction goes first.
            tokio::select! {
                read = self.socket.recv_from(&mut buffer), if !self.deaf => match read {
                    Ok((count, from)) => {
                        self.take(buffer.get(..count).unwrap_or_default(), from);
                    }
                    // About a datagram sent before.
                    Err(error) if refused(&error) => {}
                    Err(error) => {
                        self.deaf = true;
                        self.host.voice.error(format!("cannot receive any more: {error}"));
                    }
                },
                order = orders.recv() => match order {
                    Some(order) => self.order(order).await,
                    None => return,
                },
            }
        }
    }

    fn take(&mut self, bytes: &[u8], peer: SocketAddr) {
        if !self.up {
            return;
        }
        self.last = Some(peer);
        let origin = Origin::udp(peer);
        let (host, requests) = (&self.host, &mut self.requests);
        let problem = host.reader.datagram(bytes, |decoded, own| {
            host.received(decoded, own, (&origin, peer), requests);
        });
        if let Some((problem, rest)) = problem {
            host.voice.malformed(problem, rest, &origin);
        }
    }

    pub(super) async fn order(&mut self, order: Order) {
        match order {
            // Units are heard already.
            Order::Begin => {}
            Order::Connected(up) => self.up = up,
            Order::Send(message) => self.send(&message).await,
        }
    }

    async fn send(&mut self, message: &Message) {
        if !self.up {
            return self.host.unsent(message, "the mock is disconnected");
        }
        let (peer, bytes) = if let Some(exchange) = answers(message) {
            let Some(request) = self.requests.get_mut(exchange) else {
                let why = "its request is too long ago";
                return self.host.unsent(message, why);
            };
            request.answered = true;
            let bytes = self.host.encoded(message, Some(request));
            (request.peer, bytes)
        } else {
            let peer = match self.peer().await {
                Ok(Some(peer)) => peer,
                Ok(None) => {
                    let why = "no datagram has come yet, and the mock has no `url`";
                    return self.host.unsent(message, why);
                }
                Err(problem) => return self.failed(message, &problem),
            };
            (peer, self.host.encoded(message, None))
        };
        let Some(bytes) = bytes else {
            return;
        };
        let mut sent = hand_over(&self.socket, &bytes, peer).await;
        if sent.as_ref().is_err_and(refused) {
            // That was the datagram before; this one has not been sent.
            sent = hand_over(&self.socket, &bytes, peer).await;
        }
        match sent {
            Ok(()) => self.host.voice.wrote(message.frame, &bytes),
            Err(error) => self.failed(message, &format!("sending to {peer}: {error}")),
        }
    }

    fn failed(&self, message: &Message, problem: &str) {
        let kind = &message.event_type;
        let text = format!("could not send {kind}: {problem}");
        self.host.voice.error(text);
    }

    /// Where a message goes that answers nobody.
    async fn peer(&mut self) -> Result<Option<SocketAddr>, String> {
        let Some(url) = &self.url else {
            return Ok(self.last);
        };
        if self.found.is_none() {
            let own = self.socket.local_addr().ok();
            self.found = Some(look_up(url, own).await?);
        }
        Ok(self.found)
    }
}
