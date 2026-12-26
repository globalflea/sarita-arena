// Copyright (c) 2026 the Sarita project authors

//! The requests from outside that wait for their mock's answer, by exchange number: where the answer goes, whether
//! the run left the request without an answer on purpose (`NoAnswer`, or an answer lost to a fault: its connection
//! is closed at the end of the run instead of being answered `503`), and its request line, for the
//! `CLIENT_GAVE_UP` message when its client stops waiting. Owned by the dispatcher (or the net end), never shared.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use sarita_arena::VirtualTime;
use sarita_arena::run::{Inbound, Message};
use sarita_arena::value::{Object, Value};

use crate::bridge::{GaveUp, Reply};

/// Who asked whom for what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    /// The client node (the request's source).
    pub(crate) source: String,
    /// The mock.
    pub(crate) target: String,
    /// The method.
    pub(crate) method: String,
    /// The path, with any query string.
    pub(crate) path: String,
}

#[derive(Debug)]
struct Parked {
    reply: Reply,
    held: bool,
    line: Line,
}

/// The waiting requests.
#[derive(Debug, Default)]
pub(crate) struct Waiting {
    parked: BTreeMap<u64, Parked>,
    /// Requests whose client gave up: their answer, when it comes, goes nowhere.
    gone: BTreeSet<u64>,
}

impl Waiting {
    /// Parks `reply` under `exchange`.
    pub(crate) fn park(&mut self, exchange: u64, reply: Reply, line: Line) {
        let parked = Parked {
            reply,
            held: false,
            line,
        };
        self.parked.insert(exchange, parked);
    }

    /// The reply waiting under `exchange`, taken out.
    pub(crate) fn take(&mut self, exchange: u64) -> Option<Reply> {
        self.parked.remove(&exchange).map(|p| p.reply)
    }

    /// The request under `exchange` will get no answer on purpose.
    pub(crate) fn hold(&mut self, exchange: u64) {
        if let Some(parked) = self.parked.get_mut(&exchange) {
            parked.held = true;
        }
    }

    /// The client of the request `gave_up` names stopped waiting: the request is taken out; its exchange and
    /// line (`None` when it was answered already).
    pub(crate) fn gave_up(&mut self, gave_up: &GaveUp) -> Option<(u64, Line)> {
        let exchange = self
            .parked
            .iter()
            .find(|(_, p)| p.reply.is(gave_up))
            .map(|(exchange, _)| *exchange)?;
        self.gone.insert(exchange);
        self.parked.remove(&exchange).map(|p| (exchange, p.line))
    }

    /// Whether `exchange` is a request whose client gave up (its answer is then dropped).
    pub(crate) fn is_gone(&self, exchange: u64) -> bool {
        self.gone.contains(&exchange)
    }

    /// Every waiting request, taken out: its reply and whether it was held on purpose.
    pub(crate) fn drain(&mut self) -> Vec<(Reply, bool)> {
        std::mem::take(&mut self.parked)
            .into_values()
            .map(|p| (p.reply, p.held))
            .collect()
    }
}

/// The message that tells the mock (and the trace) that the client of request `exchange` stopped waiting after
/// `waited`: `CLIENT_GAVE_UP` from the client to the mock, payload `{ mock, method, path, exchange, waited
/// ("00:00:02.004"), waitedMs (an integer, for `where` checks) }`.
pub(crate) fn gave_up_event(exchange: u64, line: Line, waited: Duration) -> Inbound {
    let micros = u64::try_from(waited.as_micros()).unwrap_or(u64::MAX);
    let as_time = VirtualTime::from_ticks(micros.saturating_mul(1_000));
    let millis = i64::try_from(waited.as_millis()).unwrap_or(i64::MAX);
    let payload = Object::from([
        ("mock".to_owned(), Value::String(line.target.clone())),
        ("method".to_owned(), Value::String(line.method)),
        ("path".to_owned(), Value::String(line.path)),
        (
            "exchange".to_owned(),
            Value::Integer(i64::from_ne_bytes(exchange.to_ne_bytes())),
        ),
        ("waited".to_owned(), Value::String(as_time.clock_string())),
        ("waitedMs".to_owned(), Value::Integer(millis)),
    ]);
    Inbound::Event(Message {
        source: line.source,
        target: line.target,
        event_type: sarita_arena::mock::CLIENT_GAVE_UP.to_owned(),
        payload: Value::Object(payload),
        request: None,
        source_time: None,
        exchange: None,
        notes: Vec::new(),
        origin: None,
        bytes: None,
        frame: None,
    })
}
