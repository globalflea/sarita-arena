// Copyright (c) 2026 the Sarita project authors

//! A session served over in-memory streams: the order of the session start, `seq` and `at_us`, `Pong`, one answer
//! per request (also when the adapter drops it), fault windows with `held_us`, replies matched to requests, and
//! `Finish` → `Bye`.

use std::time::Duration;

use sarita_arena_adapter::proto::{self, FromAdapter, FromArena, from_adapter, from_arena};
use sarita_arena_adapter::{
    About, Adapter, Answer, Arena, Delivery, Failure, Node, Ready, Request, Value, session,
};
use tokio::sync::{mpsc, watch};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::ReceiverStream;

/// Answers `/ok` with 200, drops every other request; sends one request to its mock when told to.
struct Probe(Option<Arena>);

impl Adapter for Probe {
    async fn configure(&mut self, nodes: Vec<Node>, arena: Arena) -> Result<Vec<Ready>, Failure> {
        if nodes.iter().any(|n| n.flag("broken")) {
            return Err(Failure::new("Plc", "cannot reach it"));
        }
        self.0 = Some(arena);
        Ok(nodes
            .iter()
            .map(|n| Ready::new(&n.name).address("x://1"))
            .collect())
    }

    async fn deliver(&mut self, mut delivery: Delivery) {
        if delivery.kind == "Ask" {
            if let Some(arena) = self.0.clone() {
                let request = Request {
                    node: "Dev".into(),
                    method: "GET".into(),
                    ..Request::default()
                };
                tokio::spawn(async move {
                    if let Ok(pending) = arena.request(request).await
                        && let Ok(reply) = pending.await
                    {
                        let _ = arena
                            .log("", format!("reply {} {}", reply.id, reply.status))
                            .await;
                    }
                });
            }
            return;
        }
        if let Some(responder) = delivery.responder()
            && delivery.path == "/ok"
        {
            let _ = responder.respond(Answer::ok(delivery.body)).await;
        }
    }
}

struct Session {
    to: mpsc::Sender<Result<FromArena, tonic::Status>>,
    from: sarita_arena_adapter::SessionStream,
    _stop: watch::Sender<bool>,
}

impl Session {
    fn start(token: Option<&str>) -> Session {
        let (to, inbound) = mpsc::channel(16);
        let (stop_tx, stop) = watch::channel(false);
        let about = About {
            name: "probe".into(),
            version: "1".into(),
            token: token.map(str::to_owned),
        };
        let from = session(Probe(None), about, ReceiverStream::new(inbound), stop);
        Session {
            to,
            from,
            _stop: stop_tx,
        }
    }

    async fn send(&self, message: from_arena::Message) {
        self.to
            .send(Ok(FromArena {
                message: Some(message),
            }))
            .await
            .unwrap();
    }

    async fn next(&mut self) -> FromAdapter {
        tokio::time::timeout(Duration::from_secs(2), self.from.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
    }
}

fn hello(token: &str) -> from_arena::Message {
    from_arena::Message::Hello(proto::Hello {
        token: token.into(),
        ..proto::Hello::default()
    })
}

fn configure(config: Value) -> from_arena::Message {
    let node = |name: &str, role: proto::Role| proto::Node {
        name: name.into(),
        role: role as i32,
        config: Some(config.clone().into()),
        awaited: false,
    };
    from_arena::Message::Configure(proto::Configure {
        nodes: vec![
            node("Plc", proto::Role::Real),
            node("Dev", proto::Role::Mock),
        ],
        tolerance_us: 0,
    })
}

fn deliver(id: u64, kind: &str, path: &str) -> from_arena::Message {
    from_arena::Message::Deliver(proto::Deliver {
        id,
        node: "Plc".into(),
        r#type: kind.into(),
        path: path.into(),
        ..proto::Deliver::default()
    })
}

#[tokio::test]
async fn a_session_runs_in_order_and_every_request_gets_one_answer() {
    let mut s = Session::start(Some("t"));
    s.send(hello("t")).await;
    let welcome = s.next().await;
    assert_eq!(welcome.seq, 1);
    let Some(from_adapter::Message::Welcome(w)) = welcome.message else {
        panic!("{welcome:?}")
    };
    assert_eq!((w.name.as_str(), w.capabilities.len()), ("probe", 3));
    s.send(configure(Value::object([("a", Value::Int(1))])))
        .await;
    let ready = s.next().await;
    assert!(
        matches!(&ready.message, Some(from_adapter::Message::Ready(r)) if r.nodes.len() == 2 && r.nodes[0].addresses == ["x://1"])
    );
    s.send(from_arena::Message::Ping(proto::Ping { id: 7 }))
        .await;
    let pong = s.next().await;
    assert!(matches!(
        pong.message,
        Some(from_adapter::Message::Pong(proto::Pong { id: 7 }))
    ));
    assert_eq!(pong.seq, 3);
    assert!(pong.at_us >= ready.at_us);
    s.send(deliver(5, "POST", "/ok")).await;
    let ok = s.next().await;
    assert!(
        matches!(ok.message, Some(from_adapter::Message::Response(r)) if r.id == 5 && r.status == 200)
    );
    s.send(deliver(6, "POST", "/dropped")).await;
    let dropped = s.next().await;
    assert!(
        matches!(dropped.message, Some(from_adapter::Message::Response(r)) if r.id == 6 && r.status == 599)
    );
    // A stall window on Plc's outbound traffic holds its next answer.
    let params = Value::object([("delayUs", Value::Int(150_000))]);
    let fault = proto::Fault {
        id: 1,
        node: "Plc".into(),
        direction: proto::Direction::Outbound as i32,
        kind: "stall".into(),
        params: Some(params.into()),
        for_us: 5_000_000,
    };
    s.send(from_arena::Message::Fault(fault)).await;
    let log = s.next().await;
    assert!(
        matches!(&log.message, Some(from_adapter::Message::Log(l)) if l.line == "fault stall Plc DIRECTION_OUTBOUND delay 150000 us for 5000000 us")
    );
    s.send(deliver(8, "POST", "/ok")).await;
    let held = s.next().await;
    assert_eq!(held.held_us, 150_000);
    assert!(held.at_us >= log.at_us + 150_000, "{held:?} {log:?}");
    // A request to the mock: the reply reaches the waiting request.
    s.send(deliver(0, "Ask", "")).await;
    let incoming = s.next().await;
    let Some(from_adapter::Message::Incoming(incoming)) = incoming.message else {
        panic!()
    };
    s.send(from_arena::Message::Reply(proto::Reply {
        id: incoming.id,
        status: 201,
        ..proto::Reply::default()
    }))
    .await;
    let line = s.next().await;
    assert!(matches!(line.message, Some(from_adapter::Message::Log(l)) if l.line == "reply 1 201"));
    s.send(from_arena::Message::Reset(proto::Reset {
        id: 3,
        node: "Plc".into(),
    }))
    .await;
    let failed = s.next().await;
    assert!(
        matches!(failed.message, Some(from_adapter::Message::Failed(f)) if f.id == 3 && f.reason == "this adapter does not support Reset")
    );
    s.send(from_arena::Message::Finish(proto::Finish {})).await;
    let bye = s.next().await;
    assert!(matches!(bye.message, Some(from_adapter::Message::Bye(_))));
    assert_eq!(bye.seq, 11, "no gaps");
    assert!(
        tokio::time::timeout(Duration::from_secs(1), s.from.next())
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_wrong_token_is_refused_and_a_failed_configure_names_the_node() {
    let mut s = Session::start(Some("right"));
    s.send(hello("wrong")).await;
    let refused = s.next().await;
    assert!(
        matches!(refused.message, Some(from_adapter::Message::Refuse(r)) if r.reason == "wrong token")
    );
    assert!(s.from.next().await.is_none());
    let mut s = Session::start(None);
    s.send(hello("anything")).await;
    s.next().await;
    s.send(configure(Value::object([("broken", Value::Bool(true))])))
        .await;
    let failed = s.next().await;
    assert!(
        matches!(failed.message, Some(from_adapter::Message::Failed(f)) if f.id == 0 && f.node == "Plc")
    );
    assert!(s.from.next().await.is_none());
}

#[tokio::test]
async fn stopping_the_server_ends_the_session() {
    let (to, inbound) = mpsc::channel(4);
    let (stop_tx, stop) = watch::channel(false);
    let mut from = session(
        Probe(None),
        About::default(),
        ReceiverStream::new(inbound),
        stop,
    );
    to.send(Ok(FromArena {
        message: Some(hello("")),
    }))
    .await
    .unwrap();
    assert!(from.next().await.is_some());
    stop_tx.send(true).unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(1), from.next())
        .await
        .unwrap();
    assert!(ended.is_none());
}
