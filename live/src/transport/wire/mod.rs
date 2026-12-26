// Copyright (c) 2026 the Sarita project authors

//! Described protocols as a transport. With a unit under
//! test, Arena is the client over TCP ([`Link`]) and has a socket for each unit over UDP ([`Datagrams`]); for a mock it is
//! the server ([`Mock`]). Each unit and each mock has one task that owns its connections or socket, the bytes that are no
//! message yet and the requests in flight, so nothing is shared. What the run sends to the unit goes to its task over a channel, in order and never awaited; what
//! the unit sends becomes a message of the run named by its type.

mod datagrams;
mod frames;
mod framing;
mod link;
mod mock;
mod origin;
mod pending;
mod talk;
mod value;
mod voice;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use sarita_arena::run::{Inbound, Message, PROCESS_TARGET};
use tokio::net::UdpSocket;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use self::datagrams::Datagrams;
use self::link::Link;
use self::mock::Mock;
use self::talk::Talk;
use super::{BoxFuture, Outlet, Transport};
use crate::bridge::{MockReply, Reply};
use crate::env::LivePlan;
use crate::sockets::Bound;
use crate::{LIVE_EXCHANGE_BASE, LiveError};

/// How long a unit's task may take to end once it is told to.
const STOP: Duration = Duration::from_secs(2);
/// The time limits of making a connection (or looking an address up) and of writing one message, as those of a request
/// over HTTP.
const CONNECT: Duration = Duration::from_secs(10);
const WRITE: Duration = Duration::from_secs(30);

/// What the run wants of a unit's task.
enum Order {
    /// The run begins.
    Begin,
    /// Send this.
    Send(Box<Message>),
    /// `chaos disconnect` took the mock down (false), or it ended.
    Connected(bool),
}

/// Where the exchange numbers of requests to mocks start: above those of the dispatcher, which counts from
/// [`LIVE_EXCHANGE_BASE`].
const EXCHANGES: u64 = 2 * LIVE_EXCHANGE_BASE + 1;

/// What a unit's task does next; `T` tells what was read.
enum Next<T> {
    Order(Order),
    Read(std::io::Result<T>),
    /// The run wants nothing more.
    End,
}

impl<T> Next<T> {
    fn order(order: Option<Order>) -> Next<T> {
        order.map_or(Next::End, Next::Order)
    }
}

/// The run's end of the task of a unit or a mock. Dropping it ends the task, which gives `T` at its end.
struct Handle<T> {
    orders: UnboundedSender<Order>,
    stop: oneshot::Sender<()>,
    task: JoinHandle<T>,
}

impl<T> Handle<T> {
    /// Ends the task; `None` when it does not end in time.
    async fn end(mut self) -> Option<T> {
        let _ = self.stop.send(());
        match tokio::time::timeout(STOP, &mut self.task).await {
            Ok(ended) => ended.ok(),
            Err(_) => {
                self.task.abort();
                None
            }
        }
    }
}

/// The units and mocks of described protocols of one run.
pub(crate) struct WireTransport {
    /// The units; at the end there may be something to say.
    links: BTreeMap<String, Handle<Option<String>>>,
    /// The mocks; at the end each gives itself back.
    mocks: BTreeMap<String, Handle<(Mock, Vec<String>)>>,
    /// The mocks whose tasks have ended: their sockets stay open until the units have stopped.
    ended: Vec<Mock>,
}

impl WireTransport {
    /// The tasks of the units and mocks of `plan` that a description carries; `sockets` are bound for those mocks, in
    /// order. Every `listen` is bound when this returns, and mocks are served; Arena has connected to nothing yet. Must
    /// be called inside the live runtime.
    ///
    /// # Errors
    /// An address of a `listen` that cannot be bound.
    pub(crate) async fn start<F: FnMut(&str) + ?Sized>(
        plan: &LivePlan,
        sockets: Vec<Bound>,
        inbox: &UnboundedSender<Inbound>,
        say: &mut F,
    ) -> Result<WireTransport, LiveError> {
        let mut mocks = BTreeMap::new();
        let numbers = Arc::new(AtomicU64::new(EXCHANGES));
        for (spec, socket) in plan.described_mocks.iter().zip(sockets) {
            let mock = Mock::new(spec, socket, inbox, &numbers)?;
            let (orders, received) = unbounded_channel();
            let (stop, stopped) = oneshot::channel();
            let task = tokio::spawn(mock.run(received, stopped));
            mocks.insert(spec.name.clone(), Handle { orders, stop, task });
            let (url, name) = (spec.base_url(), &spec.name);
            say(&format!("   • Mock listener:   {url} ({name})"));
        }
        let mut links = BTreeMap::new();
        for uut in &plan.uuts {
            let Some(described) = &uut.described else {
                continue;
            };
            let receiver = uut.receiver.as_deref().unwrap_or(PROCESS_TARGET);
            let talk = Talk::new(
                &uut.name,
                described.protocol(),
                receiver,
                uut.capture_bytes,
                inbox.clone(),
            );
            let (orders, received) = unbounded_channel();
            let (stop, stopped) = oneshot::channel();
            let task = if described.over_tcp() {
                tokio::spawn(Link::new(talk, &uut.url).run(received, stopped))
            } else {
                let socket = match &uut.listen {
                    Some(listen) => Some(bind(listen).await?),
                    None => None,
                };
                let url = Some(uut.url.clone()).filter(|url| !url.is_empty());
                tokio::spawn(Datagrams::new(talk, url, socket).run(received, stopped))
            };
            let handle = Handle { orders, stop, task };
            links.insert(uut.name.clone(), handle);
        }
        Ok(WireTransport {
            links,
            mocks,
            ended: Vec::new(),
        })
    }
}

async fn bind(listen: &str) -> Result<UdpSocket, LiveError> {
    let address = listen.strip_prefix("udp://").unwrap_or(listen);
    let bound = UdpSocket::bind(address).await;
    bound.map_err(|error| LiveError::Listen(listen.to_owned(), error.to_string()))
}

impl Transport for WireTransport {
    fn hosts(&self, node: &str) -> bool {
        self.mocks.contains_key(node)
    }

    fn reaches(&self, node: &str) -> bool {
        self.links.contains_key(node)
    }

    fn answers(&self, _reply: &Reply) -> bool {
        false
    }

    fn deliver<'a>(&'a mut self, message: Message, out: &'a mut Outlet) -> BoxFuture<'a, ()> {
        let target = message.target.clone();
        // What a mock sends leaves on its own socket, whatever unit it is for.
        let hosted = self.mocks.get(&message.source);
        let hosted = hosted.filter(|_| message.request.is_none());
        let orders = match hosted {
            Some(mock) => Some(&mock.orders),
            None => self.links.get(&target).map(|link| &link.orders),
        };
        let sent = orders.is_some_and(|orders| orders.send(Order::Send(Box::new(message))).is_ok());
        if !sent {
            let text = format!("no connection for real node {target}");
            out.error(target, text);
        }
        Box::pin(async {})
    }

    fn reply<'a>(&'a mut self, _: Reply, _: MockReply, _: &'a mut Outlet) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn turn_away(&mut self, reply: Reply, _answer: MockReply) -> Option<Reply> {
        Some(reply)
    }

    fn begin(&mut self) {
        for link in self.links.values() {
            let _ = link.orders.send(Order::Begin);
        }
    }

    fn connected<'a>(&'a mut self, node: &'a str, up: bool) -> BoxFuture<'a, ()> {
        if let Some(mock) = self.mocks.get(node) {
            let _ = mock.orders.send(Order::Connected(up));
        }
        Box::pin(async {})
    }

    fn finish(&mut self) -> BoxFuture<'_, Vec<String>> {
        let links = std::mem::take(&mut self.links);
        let mocks = std::mem::take(&mut self.mocks);
        Box::pin(async move {
            let late = |node: &str| format!("the connection to {node} did not end in time");
            let mut problems = Vec::new();
            for (node, link) in links {
                match link.end().await {
                    Some(said) => problems.extend(said),
                    None => problems.push(late(&node)),
                }
            }
            for (node, mock) in mocks {
                match mock.end().await {
                    Some((mock, said)) => {
                        self.ended.push(mock);
                        problems.extend(said);
                    }
                    None => problems.push(late(&node)),
                }
            }
            problems
        })
    }

    fn close(&mut self) -> BoxFuture<'_, ()> {
        let ended = std::mem::take(&mut self.ended);
        Box::pin(async move {
            for mock in ended {
                mock.close().await;
            }
        })
    }
}
