// Copyright (c) 2026 the Sarita project authors

//! One task per session owns the run's protocol end ([`NetEnd`]) as the run's dispatcher owns the built-in
//! transports: requests from outside go to Arena (`Incoming`) in arrival order and are answered when Arena's `Reply`
//! comes back; the run's messages (`Deliver`) go out through the built-in code; real nodes' answers go back to
//! Arena (`Response`) by exchange number; errors and log lines become `Error` and `Log`. When the session ends (or
//! the adapter drops it), every request still waiting is turned away and everything is closed.

use std::collections::{BTreeMap, VecDeque};

use sarita_arena::run::{self, Message};
use sarita_arena_adapter::{AdapterError, Answer, Arena, Delivery, Reply, Request, Responder};
use sarita_arena_live::net::{Arrival, MockReply, NetEnd, NetRequest};
use tokio::sync::{mpsc, oneshot};
use tokio::task::{AbortHandle, JoinSet};

use crate::value::{to_run, to_wire};

/// What the session asks of the task.
pub(crate) enum Control {
    /// A message of the run for the outside.
    Deliver(Box<Delivery>),
    /// `chaos disconnect` of a node, or its end.
    Link(String, bool),
    /// The run is over; answered once everything is closed.
    Finish(oneshot::Sender<()>),
}

/// Serves `net` for the session `arena` until `Finish` (or until the session drops `control`).
pub(crate) async fn run(mut net: NetEnd, arena: Arena, mut control: mpsc::Receiver<Control>) {
    let (replies_tx, mut replies) = mpsc::unbounded_channel();
    let mut waiting = JoinSet::new();
    let mut answers: BTreeMap<u64, VecDeque<Responder>> = BTreeMap::new();
    // Requests sent to Arena and not yet answered, by ticket: their id in the session, and the task waiting.
    let mut asked: BTreeMap<u64, (u64, AbortHandle)> = BTreeMap::new();
    let done = loop {
        tokio::select! {
            command = control.recv() => match command {
                Some(Control::Deliver(delivery)) => deliver(&mut net, &mut answers, *delivery).await,
                Some(Control::Link(node, up)) => net.connected(&node, up).await,
                Some(Control::Finish(done)) => break Some(done),
                None => break None,
            },
            arrival = net.next() => match arrival {
                Arrival::Request(request) => {
                    let ticket = request.ticket;
                    match arena.request(incoming(request)).await {
                        Ok(pending) => {
                            let replies = replies_tx.clone();
                            let id = pending.id();
                            let task = waiting.spawn(async move {
                                let _ = replies.send((ticket, pending.await));
                            });
                            asked.insert(ticket, (id, task));
                        }
                        Err(error) => turn_away(&mut net, ticket, &error),
                    }
                }
                Arrival::Response { exchange, status, headers, body } => {
                    let responder = answers.get_mut(&exchange).and_then(VecDeque::pop_front);
                    if answers.get(&exchange).is_some_and(VecDeque::is_empty) {
                        answers.remove(&exchange);
                    }
                    if let Some(responder) = responder {
                        let status = i32::try_from(status).unwrap_or(599);
                        let answer = Answer { status, headers, body: to_wire(body) };
                        let _ = responder.respond(answer).await;
                    }
                }
                Arrival::Error { source, message } => {
                    let _ = arena.error(&source, message).await;
                }
                Arrival::Log { source, line } => {
                    let _ = arena.log(&source, line).await;
                }
                Arrival::GaveUp { ticket, waited } => {
                    if let Some((id, task)) = asked.remove(&ticket) {
                        let _ = arena.gave_up(id, waited).await;
                        task.abort();
                    }
                }
            },
            Some((ticket, reply)) = replies.recv() => {
                asked.remove(&ticket);
                answer(&mut net, ticket, reply).await;
            }
            Some(_) = waiting.join_next(), if !waiting.is_empty() => {}
        }
    };
    waiting.abort_all();
    // Responders still waiting answer `599` themselves when dropped (the session is ending anyway).
    drop(answers);
    for problem in net.finish().await {
        eprintln!("{problem}");
    }
    if let Some(done) = done {
        let _ = done.send(());
    }
}

/// A request from outside as `Incoming`.
fn incoming(request: NetRequest) -> Request {
    Request {
        node: request.target,
        from: request.source,
        method: request.method,
        path: request.path,
        headers: request.headers,
        body: to_wire(request.body),
    }
}

/// Arena's `Reply` to the request with `ticket`: the mock's answer, or (unanswered) what the run turned it away
/// with.
async fn answer(net: &mut NetEnd, ticket: u64, reply: Result<Reply, AdapterError>) {
    match reply {
        Ok(reply) => {
            let answer = MockReply {
                status: i64::from(reply.status),
                headers: reply.headers,
                body: to_run(reply.body),
            };
            if reply.close {
                net.close(ticket);
            } else if reply.unanswered {
                net.turn_away(ticket, answer);
            } else {
                net.answer(ticket, answer).await;
            }
        }
        Err(error) => turn_away(net, ticket, &error),
    }
}

fn turn_away(net: &mut NetEnd, ticket: u64, error: &AdapterError) {
    let why = match error {
        AdapterError::SessionEnded => "the Arena run has ended".to_owned(),
        other => other.to_string(),
    };
    net.turn_away(ticket, MockReply::unavailable(why));
}

/// A `Deliver` through the built-in code: a request keeps its exchange number (the `Deliver`'s id) for the answer;
/// a message that expects no answer is numbered as the run numbered it (the span of its `traceparent`).
async fn deliver(
    net: &mut NetEnd,
    answers: &mut BTreeMap<u64, VecDeque<Responder>>,
    mut delivery: Delivery,
) {
    let id = delivery.id();
    let payload = to_run(std::mem::take(&mut delivery.body));
    let request = delivery.responder().map(|responder| {
        answers.entry(id).or_default().push_back(responder);
        run::Request {
            method: delivery.method.clone(),
            path: delivery.path.clone(),
            headers: delivery.headers.clone(),
            body: payload.clone(),
            origin: delivery.from.clone(),
            exchange: id,
            tls: sarita_arena::value::Value::Null,
        }
    });
    let exchange = span(&delivery.traceparent);
    let message = Message {
        source: delivery.from,
        target: delivery.node,
        event_type: delivery.kind,
        payload,
        request,
        source_time: None,
        exchange: None,
        notes: Vec::new(),
        origin: None,
        bytes: None,
        frame: None,
    };
    net.deliver(message, exchange).await;
}

/// The span of `00-<trace>-<span>-01`: the run's exchange number.
fn span(traceparent: &str) -> Option<u64> {
    let span = traceparent.split('-').nth(2)?;
    u64::from_str_radix(span, 16).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_span_of_a_traceparent_is_the_exchange_number() {
        let t = "00-000000000000002a9e3779b97f4a7c3f-0000000000000007-01";
        assert_eq!(super::span(t), Some(7));
        assert_eq!(super::span("garbage"), None);
    }
}
