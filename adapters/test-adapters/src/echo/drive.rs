// Copyright (c) 2026 the Sarita project authors

//! What the echo adapter's nodes do: a mock's timer (events and requests from its config), and a real node's answer
//! to a delivery (the echo, a forwarded copy, a log line).

use std::collections::BTreeMap;
use std::time::Duration;

use sarita_arena_adapter::proto::Role;
use sarita_arena_adapter::{Answer, Arena, Delivery, Event, Node, Request, Value};
use tokio::task::JoinHandle;

use super::Echo;

/// A mock's plan from its config: `events`, `requests`, `every`, `from`, `eventType`, `method`, `path`.
pub(super) struct Ticks {
    node: String,
    every: Duration,
    from: String,
    events: i64,
    requests: i64,
    event_type: String,
    method: String,
    path: String,
    /// `giveUpAfter` (ms): a request not answered within it is given up.
    give_up: Option<Duration>,
}

impl Ticks {
    pub(super) fn from_config(node: &Node) -> Ticks {
        let text = |key: &str, default: &str| node.text(key).unwrap_or(default).to_owned();
        let every = u64::try_from(node.int("every").unwrap_or(100)).unwrap_or(100);
        Ticks {
            node: node.name.clone(),
            every: Duration::from_millis(every),
            from: text("from", ""),
            events: node.int("events").unwrap_or(0),
            requests: node.int("requests").unwrap_or(0),
            event_type: text("eventType", "Tick"),
            method: text("method", "POST"),
            path: text("path", "/echo"),
            give_up: node
                .int("giveUpAfter")
                .and_then(|ms| u64::try_from(ms).ok())
                .map(Duration::from_millis),
        }
    }

    /// Sends the plan's events and requests, one tick every `every`; a request's reply is logged.
    pub(super) fn start(self, arena: Arena) -> JoinHandle<()> {
        tokio::spawn(async move {
            for i in 1..=self.events.max(self.requests) {
                tokio::time::sleep(self.every).await;
                if !arena.is_up(&self.node) {
                    continue;
                }
                let body = Value::object([("n", Value::Int(i))]);
                if i <= self.events {
                    let event = Event {
                        node: self.node.clone(),
                        from: self.from.clone(),
                        kind: self.event_type.clone(),
                        body: body.clone(),
                    };
                    if arena.event(event).await.is_err() {
                        return;
                    }
                }
                if i <= self.requests {
                    let request = Request {
                        node: self.node.clone(),
                        from: self.from.clone(),
                        method: self.method.clone(),
                        path: self.path.clone(),
                        headers: BTreeMap::new(),
                        body,
                    };
                    if send(&arena, request, self.give_up).await.is_err() {
                        return;
                    }
                }
            }
        })
    }
}

/// Sends `request` and logs its reply when it comes (`reply 2 201: {…}`, `… closed` for a `close`); with
/// `give_up`, a request not answered within it is given up (`GaveUp`, logged `gave up on 2`).
async fn send(
    arena: &Arena,
    request: Request,
    give_up: Option<Duration>,
) -> Result<(), sarita_arena_adapter::AdapterError> {
    let pending = arena.request(request).await?;
    let arena = arena.clone();
    tokio::spawn(async move {
        let id = pending.id();
        let reply = match give_up {
            None => pending.await,
            Some(limit) => match tokio::time::timeout(limit, pending).await {
                Ok(reply) => reply,
                Err(_) => {
                    let _ = arena.gave_up(id, limit).await;
                    let _ = arena.log("", format!("gave up on {id}")).await;
                    return;
                }
            },
        };
        if let Ok(reply) = reply {
            let unanswered = if reply.close {
                " closed"
            } else if reply.unanswered {
                " unanswered"
            } else {
                ""
            };
            let line = format!(
                "reply {} {}{unanswered}: {}",
                reply.id, reply.status, reply.body
            );
            let _ = arena.log("", line).await;
        }
    });
    Ok(())
}

impl Echo {
    pub(super) async fn echo(&mut self, mut delivery: Delivery) {
        if let Value::Bytes(bytes) = &delivery.body {
            let line = format!("binary body of {} bytes for {}", bytes.len(), delivery.node);
            self.log("", line).await;
        }
        let Some(node) = self
            .nodes
            .get(&delivery.node)
            .filter(|n| n.role == Role::Real)
            .cloned()
        else {
            let line = format!(
                "{} sends {} to {}: {}",
                delivery.from, delivery.kind, delivery.node, delivery.body
            );
            self.log("", line).await;
            return;
        };
        if let (Some(target), Some(arena)) = (node.text("forwardTo"), self.arena()) {
            let forwarded = if node.text("forwardAs") == Some("request") {
                let request = Request {
                    node: target.to_owned(),
                    from: node.name.clone(),
                    method: "POST".into(),
                    path: "/forwarded".into(),
                    headers: BTreeMap::new(),
                    body: delivery.body.clone(),
                };
                send(&arena, request, None).await
            } else {
                let event = Event {
                    node: target.to_owned(),
                    from: node.name.clone(),
                    kind: "Forwarded".into(),
                    body: delivery.body.clone(),
                };
                arena.event(event).await
            };
            if forwarded.is_err() {
                return;
            }
        }
        let Some(responder) = delivery.responder() else {
            let line = format!(
                "event {} from {} to {}: {}",
                delivery.kind, delivery.from, delivery.node, delivery.body
            );
            self.log("", line).await;
            return;
        };
        let status = node
            .int("status")
            .and_then(|s| i32::try_from(s).ok())
            .unwrap_or(200);
        let delay = Duration::from_millis(
            node.int("delayMs")
                .and_then(|d| u64::try_from(d).ok())
                .unwrap_or(0),
        );
        let text = |s: &str| Value::from(s);
        let headers = delivery
            .headers
            .iter()
            .map(|(k, v)| (k.clone(), text(v)))
            .collect::<BTreeMap<_, _>>();
        let body = Value::object([
            ("method", text(&delivery.method)),
            ("path", text(&delivery.path)),
            ("headers", Value::Object(headers)),
            ("body", std::mem::take(&mut delivery.body)),
            ("from", text(&delivery.from)),
            ("node", text(&delivery.node)),
            ("type", text(&delivery.kind)),
        ]);
        let answer = delivery
            .headers
            .into_iter()
            .fold(Answer::new(status, body), |answer, (k, v)| {
                answer.header(k, v)
            })
            .header("x-echo", delivery.node);
        if delay.is_zero() {
            let _ = responder.respond(answer).await;
        } else {
            self.timers.push(tokio::spawn(async move {
                tokio::time::sleep(delay).await;
                let _ = responder.respond(answer).await;
            }));
        }
    }
}
