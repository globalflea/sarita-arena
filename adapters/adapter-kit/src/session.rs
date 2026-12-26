// Copyright (c) 2026 the Sarita project authors

//! One session, the adapter's side: the order of the session start (`Hello` → `Welcome`/`Refuse`, `Configure` →
//! `Ready`/`Failed`), the run's messages turned into [`Adapter`] calls, `Pong` for every `Ping`, and `Finish` →
//! `Bye`. [`session`] serves one over any stream of Arena's messages; the [`Server`](crate::Server) calls it for
//! every gRPC `Session` call.

use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio_stream::{Stream, StreamExt};
use tonic::Status;

use crate::adapter::{Adapter, Failure, Node};
use crate::arena::Arena;
use crate::delivery::Delivery;
use crate::outbox::{Outbox, SessionStream};
use crate::proto::{self, FromArena, from_adapter, from_arena};
use crate::value::Value;

/// The minor version of v1 this crate speaks.
pub const PROTOCOL_MINOR: u32 = 0;

/// What a session says about the adapter, and the token it checks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    /// The adapter's name, for Arena's messages (`opcua-adapter`).
    pub name: String,
    /// Its version.
    pub version: String,
    /// The token `Hello` must carry (a remote adapter's shared secret); `None`: any.
    pub token: Option<String>,
}

/// Serves one session of `adapter` over `inbound` (Arena's messages) and returns the adapter's messages. The
/// session ends at `Finish`, when `inbound` ends, or when `stop` turns true (the adapter is shutting down).
///
/// ```
/// use sarita_arena_adapter::proto::{from_adapter, from_arena, FromArena, Hello};
/// use sarita_arena_adapter::{session, About, Adapter, Arena, Delivery, Failure, Node, Ready};
/// use tokio_stream::StreamExt;
///
/// struct Quiet;
/// impl Adapter for Quiet {
///     async fn configure(&mut self, nodes: Vec<Node>, _: Arena) -> Result<Vec<Ready>, Failure> {
///         Ok(nodes.iter().map(|n| Ready::new(&n.name)).collect())
///     }
///     async fn deliver(&mut self, _: Delivery) {}
/// }
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() {
/// let hello = FromArena { message: Some(from_arena::Message::Hello(Hello::default())) };
/// let inbound = tokio_stream::iter([Ok(hello)]);
/// let (_stop, stop) = tokio::sync::watch::channel(false);
/// let about = About { name: "quiet".into(), version: "1".into(), token: None };
/// let mut out = session(Quiet, about, inbound, stop);
/// let first = out.next().await.and_then(Result::ok);
/// assert!(matches!(first.and_then(|m| m.message), Some(from_adapter::Message::Welcome(_))));
/// # }
/// ```
pub fn session<A, S>(
    adapter: A,
    about: About,
    inbound: S,
    stop: watch::Receiver<bool>,
) -> SessionStream
where
    A: Adapter,
    S: Stream<Item = Result<FromArena, Status>> + Send + Unpin + 'static,
{
    let (outbox, stream) = Outbox::new();
    tokio::spawn(drive(adapter, about, inbound, outbox, stop));
    stream
}

async fn drive<A, S>(
    mut adapter: A,
    about: About,
    mut inbound: S,
    outbox: Outbox,
    mut stop: watch::Receiver<bool>,
) where
    A: Adapter,
    S: Stream<Item = Result<FromArena, Status>> + Send + Unpin + 'static,
{
    use from_adapter::Message as M;
    let arena = Arena::new(outbox.clone());
    if start(
        &mut adapter,
        &about,
        &mut inbound,
        &outbox,
        &arena,
        &mut stop,
    )
    .await
    {
        let mut waiting = JoinSet::new();
        while let Some(message) = next(&mut inbound, &mut stop).await {
            let answer = match message {
                from_arena::Message::Ping(ping) => Some(M::Pong(proto::Pong { id: ping.id })),
                from_arena::Message::Reply(reply) => {
                    arena.reply(reply);
                    None
                }
                from_arena::Message::Deliver(deliver) => {
                    adapter.deliver(Delivery::new(deliver, &arena)).await;
                    None
                }
                from_arena::Message::Link(link) => {
                    arena.set_up(&link.node, link.up);
                    adapter.link(&link.node, link.up).await;
                    None
                }
                from_arena::Message::Fault(fault) => {
                    let line = arena.apply_fault(&fault);
                    Some(M::Log(proto::Log {
                        node: String::new(),
                        line,
                    }))
                }
                from_arena::Message::Reset(reset) => Some(match adapter.reset(&reset.node).await {
                    Ok(()) => M::ResetDone(proto::ResetDone { id: reset.id }),
                    Err(failure) => failed(reset.id, failure),
                }),
                from_arena::Message::AwaitNode(ask) => {
                    let reachable = adapter.await_node(&ask.node);
                    let outbox = outbox.clone();
                    waiting.spawn(async move {
                        let answer = match reachable.await {
                            Ok(()) => M::Reachable(proto::Reachable { id: ask.id }),
                            Err(failure) => failed(ask.id, failure),
                        };
                        let _ = outbox.send(answer).await;
                    });
                    None
                }
                from_arena::Message::Finish(_) => {
                    waiting.abort_all();
                    adapter.finish().await;
                    arena.close();
                    let _ = outbox.send(M::Bye(proto::Bye {})).await;
                    outbox.end().await;
                    return;
                }
                // Arena's answers to the adapter's own pings, and messages out of place: nothing to do.
                from_arena::Message::Pong(_)
                | from_arena::Message::Hello(_)
                | from_arena::Message::Configure(_) => None,
            };
            if let Some(answer) = answer
                && outbox.send(answer).await.is_err()
            {
                break;
            }
        }
        waiting.abort_all();
        adapter.finish().await;
    }
    arena.close();
    outbox.end().await;
}

/// `Hello` and `Configure`; true when the session reached `Ready`.
async fn start<A, S>(
    adapter: &mut A,
    about: &About,
    inbound: &mut S,
    outbox: &Outbox,
    arena: &Arena,
    stop: &mut watch::Receiver<bool>,
) -> bool
where
    A: Adapter,
    S: Stream<Item = Result<FromArena, Status>> + Unpin,
{
    use from_adapter::Message as M;
    let Some(from_arena::Message::Hello(hello)) = next(inbound, stop).await else {
        return false;
    };
    let refused = match &about.token {
        Some(token) if *token != hello.token => Err("wrong token".to_owned()),
        _ => adapter.hello(&hello),
    };
    if let Err(reason) = refused {
        let _ = outbox.send(M::Refuse(proto::Refuse { reason })).await;
        return false;
    }
    let welcome = proto::Welcome {
        name: about.name.clone(),
        version: about.version.clone(),
        capabilities: adapter.capabilities().to_wire(),
        protocol_minor: PROTOCOL_MINOR,
    };
    if outbox.send(M::Welcome(welcome)).await.is_err() {
        return false;
    }
    let Some(from_arena::Message::Configure(configure)) = next(inbound, stop).await else {
        return false;
    };
    let nodes = configure.nodes.into_iter().map(node).collect();
    match adapter.configure(nodes, arena.clone()).await {
        Ok(ready) => {
            let nodes = ready
                .into_iter()
                .map(|r| proto::NodeReady {
                    name: r.node,
                    addresses: r.addresses,
                })
                .collect();
            outbox.send(M::Ready(proto::Ready { nodes })).await.is_ok()
        }
        Err(failure) => {
            let _ = outbox.send(failed(0, failure)).await;
            adapter.finish().await;
            false
        }
    }
}

fn node(node: proto::Node) -> Node {
    let config = match node.config.map(Value::from) {
        Some(Value::Object(fields)) => fields,
        _ => Default::default(),
    };
    Node {
        name: node.name,
        role: proto::Role::try_from(node.role).unwrap_or(proto::Role::Unspecified),
        config,
        awaited: node.awaited,
    }
}

fn failed(id: u64, failure: Failure) -> from_adapter::Message {
    from_adapter::Message::Failed(proto::Failed {
        id,
        node: failure.node,
        reason: failure.reason,
    })
}

/// The next message of the session; `None` when Arena ended it (or it failed) or the adapter is stopping.
async fn next<S>(inbound: &mut S, stop: &mut watch::Receiver<bool>) -> Option<from_arena::Message>
where
    S: Stream<Item = Result<FromArena, Status>> + Unpin,
{
    loop {
        if *stop.borrow() {
            return None;
        }
        tokio::select! {
            read = inbound.next() => match read {
                Some(Ok(FromArena { message: Some(message) })) => return Some(message),
                Some(Ok(FromArena { message: None })) => {}
                Some(Err(_)) | None => return None,
            },
            changed = stop.changed() => {
                if changed.is_err() {
                    // The server is gone without saying stop: keep serving until Arena ends the session.
                    return inbound_only(inbound).await;
                }
            }
        }
    }
}

async fn inbound_only<S>(inbound: &mut S) -> Option<from_arena::Message>
where
    S: Stream<Item = Result<FromArena, Status>> + Unpin,
{
    loop {
        match inbound.next().await {
            Some(Ok(FromArena {
                message: Some(message),
            })) => return Some(message),
            Some(Ok(FromArena { message: None })) => {}
            Some(Err(_)) | None => return None,
        }
    }
}
