// Copyright (c) 2026 the Sarita project authors

//! The misbehaving adapter: the echo adapter, broken in one way chosen by `--mode`.
//! Every mode is something a real adapter might do; Arena must never hang or panic.
//!
//! The session is the adapter library's ([`session`](sarita_arena_adapter::session)) around [`Misbehaving`],
//! which breaks the order of things (refuses, fails, stops reading, exits); what the library would never send (a
//! repeated `seq`, an unknown id, no `Pong`) is done to its stream on the way out ([`Service`], `service.rs`), and
//! garbage bytes by the codec (`codec.rs`).

mod service;

pub use service::Service;

use std::time::Duration;

use sarita_arena_adapter::proto::{self, FromAdapter, Hello, from_adapter};
use sarita_arena_adapter::{
    Adapter, Arena, Capabilities, Delivery, Event, Failure, Node, Ready, Value, Waiting,
};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::codec::GARBAGE;
use crate::echo::{Echo, EchoSettings};

/// The ways to misbehave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Never creates its socket.
    NoSocket,
    /// Listens, but never answers `Hello`.
    Silent,
    /// Refuses the session.
    Refuse,
    /// Answers `Configure` with `Failed`.
    FailConfigure,
    /// Exits (status 3) 300 ms into the run.
    Die,
    /// Stops reading Arena's messages at the first delivery of the run.
    StopReading,
    /// Sends events as fast as it can.
    Flood,
    /// Repeats a `seq`.
    BadSeq,
    /// Answers a request that was never sent.
    UnknownId,
    /// Sends bytes that are not protobuf.
    Garbage,
    /// Exits at `Finish` without `Bye`.
    NoBye,
    /// Ignores SIGTERM (handled in the program's `main`), otherwise behaves.
    IgnoreTerm,
    /// Never answers `Ping`, otherwise behaves.
    NoPong,
    /// Freezes 300 ms into the run (stops its own process with SIGSTOP): only gRPC keep-alive can tell.
    Freeze,
}

impl Mode {
    /// Every mode with its name on the command line.
    pub const ALL: [(&'static str, Mode); 14] = [
        ("no-socket", Mode::NoSocket),
        ("silent", Mode::Silent),
        ("refuse", Mode::Refuse),
        ("fail-configure", Mode::FailConfigure),
        ("die", Mode::Die),
        ("stop-reading", Mode::StopReading),
        ("flood", Mode::Flood),
        ("bad-seq", Mode::BadSeq),
        ("unknown-id", Mode::UnknownId),
        ("garbage", Mode::Garbage),
        ("no-bye", Mode::NoBye),
        ("ignore-term", Mode::IgnoreTerm),
        ("no-pong", Mode::NoPong),
        ("freeze", Mode::Freeze),
    ];

    /// The mode named `name`.
    pub fn parse(name: &str) -> Option<Mode> {
        Mode::ALL.iter().find(|(n, _)| *n == name).map(|(_, m)| *m)
    }
}

/// A message to put into the stream on the way out: renumbered like the others, or exactly as it is.
#[derive(Debug)]
pub enum Injected {
    /// Gets the next `seq`.
    Message(from_adapter::Message),
    /// Sent as it is, `seq` and all.
    Raw(FromAdapter),
}

/// One session of the misbehaving adapter: the echo adapter with one thing broken.
pub struct Misbehaving {
    mode: Mode,
    echo: Echo,
    inject: mpsc::Sender<Injected>,
    task: Option<JoinHandle<()>>,
}

impl Misbehaving {
    /// A session in `mode`; `inject` puts messages into its stream.
    pub fn new(mode: Mode, inject: mpsc::Sender<Injected>) -> Misbehaving {
        Misbehaving {
            mode,
            echo: Echo::new(EchoSettings::default()),
            inject,
            task: None,
        }
    }
}

impl Adapter for Misbehaving {
    fn capabilities(&self) -> Capabilities {
        self.echo.capabilities()
    }

    fn hello(&mut self, hello: &Hello) -> Result<(), String> {
        match self.mode {
            Mode::Refuse => Err("not today".into()),
            _ => self.echo.hello(hello),
        }
    }

    async fn configure(&mut self, nodes: Vec<Node>, arena: Arena) -> Result<Vec<Ready>, Failure> {
        let first = nodes.first().map(|n| n.name.clone()).unwrap_or_default();
        if self.mode == Mode::FailConfigure {
            return Err(Failure::new(first, "the device does not answer"));
        }
        let ready = self.echo.configure(nodes, arena.clone()).await?;
        let (mode, inject) = (self.mode, self.inject.clone());
        self.task = Some(tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            misbehave(mode, &first, &arena, &inject).await;
        }));
        Ok(ready)
    }

    async fn deliver(&mut self, delivery: Delivery) {
        if self.mode == Mode::StopReading {
            std::future::pending::<()>().await;
        }
        self.echo.deliver(delivery).await;
    }

    async fn link(&mut self, node: &str, up: bool) {
        self.echo.link(node, up).await;
    }

    async fn reset(&mut self, node: &str) -> Result<(), Failure> {
        self.echo.reset(node).await
    }

    fn await_node(&mut self, node: &str) -> Waiting {
        self.echo.await_node(node)
    }

    async fn finish(&mut self) {
        if self.mode == Mode::NoBye {
            std::process::exit(0);
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.echo.finish().await;
    }
}

/// What the mode does 300 ms into the run.
async fn misbehave(mode: Mode, first: &str, arena: &Arena, inject: &mpsc::Sender<Injected>) {
    let log = |line: &str| {
        from_adapter::Message::Log(proto::Log {
            node: String::new(),
            line: line.into(),
        })
    };
    match mode {
        Mode::Die => std::process::exit(3),
        Mode::Freeze => {
            let pid = std::process::id().to_string();
            let _ = std::process::Command::new("kill")
                .args(["-STOP", &pid])
                .status();
        }
        Mode::Flood => {
            for n in 0.. {
                let event = Event {
                    node: first.to_owned(),
                    kind: "Flood".into(),
                    body: Value::object([("n", Value::Int(n))]),
                    ..Event::default()
                };
                if arena.event(event).await.is_err() {
                    break;
                }
            }
        }
        Mode::BadSeq => {
            let raw = FromAdapter {
                seq: 1,
                at_us: 0,
                held_us: 0,
                message: Some(log("a repeated seq")),
            };
            let _ = inject.send(Injected::Raw(raw)).await;
        }
        Mode::UnknownId => {
            let response = proto::Response {
                id: 987_654,
                status: 200,
                ..proto::Response::default()
            };
            let _ = inject
                .send(Injected::Message(from_adapter::Message::Response(response)))
                .await;
        }
        Mode::Garbage => {
            let _ = arena.log("", GARBAGE).await;
        }
        _ => {}
    }
}
