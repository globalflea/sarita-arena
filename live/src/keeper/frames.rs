// Copyright (c) 2026 the Sarita project authors

//! The frames a kept process reports (`UUT_STOPPED`, `UUT_READY`, `UUT_EXITED`), notes and errors, as inbox items.

use std::time::Duration;

use sarita_arena::VirtualTime;
use sarita_arena::run::{Inbound, Message, PROCESS_TARGET};
use sarita_arena::value::{Object, Value};

use crate::process::Ended;

/// `00:00:01.250`.
pub(crate) fn clock(duration: Duration) -> String {
    let micros = u64::try_from(duration.as_micros()).unwrap_or(u64::MAX);
    VirtualTime::from_ticks(micros.saturating_mul(1_000)).clock_string()
}

fn millis(duration: Duration) -> Value {
    Value::Integer(i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
}

fn optional(value: Option<i32>) -> Value {
    value.map_or(Value::Null, |v| Value::Integer(i64::from(v)))
}

/// A process frame of `node`.
pub(super) fn process(node: &str, event_type: &str, payload: Object) -> Inbound {
    Inbound::Process(Message {
        source: node.to_owned(),
        target: PROCESS_TARGET.to_owned(),
        event_type: event_type.to_owned(),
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

/// `{ pid, exitCode, exitSignal }` of an ended process (all `null` when unknown).
fn ending(pid: Option<i32>, ended: Option<Ended>) -> Object {
    Object::from([
        ("pid".to_owned(), optional(pid)),
        ("exitCode".to_owned(), optional(ended.and_then(|e| e.code))),
        (
            "exitSignal".to_owned(),
            ended
                .and_then(Ended::signal_name)
                .map_or(Value::Null, Value::String),
        ),
    ])
}

/// `UUT_STOPPED`: `{ action, pid, sent, exitCode, exitSignal, took, tookMs }` (a stop by command: `command` instead of
/// `pid` and `sent`).
pub(super) fn stopped(
    node: &str,
    action: &str,
    pid: Option<i32>,
    sent: Option<&str>,
    ended: Option<Ended>,
    took: Duration,
) -> Inbound {
    let mut payload = ending(pid, ended);
    payload.insert("action".into(), Value::from(action));
    match sent {
        Some(sent) => {
            let sent = if sent.is_empty() {
                Value::Null
            } else {
                Value::from(sent)
            };
            payload.insert("sent".into(), sent);
        }
        None => {
            payload.remove("pid");
            payload.insert("command".into(), Value::from("stop"));
        }
    }
    payload.insert("took".into(), Value::String(clock(took)));
    payload.insert("tookMs".into(), millis(took));
    process(node, "UUT_STOPPED", payload)
}

/// `UUT_READY`: `{ pid, took, tookMs }` (`pid` only for a process Arena started).
pub(super) fn ready(node: &str, pid: Option<i32>, took: Duration) -> Inbound {
    let mut payload = Object::from([
        ("took".to_owned(), Value::String(clock(took))),
        ("tookMs".to_owned(), millis(took)),
    ]);
    if pid.is_some() {
        payload.insert("pid".into(), optional(pid));
    }
    process(node, "UUT_READY", payload)
}

/// `UUT_EXITED`: `{ pid, exitCode, exitSignal, ran, ranMs }`.
pub(super) fn exited(node: &str, pid: Option<i32>, ended: Option<Ended>, ran: Duration) -> Inbound {
    let mut payload = ending(pid, ended);
    payload.insert("ran".into(), Value::String(clock(ran)));
    payload.insert("ranMs".into(), millis(ran));
    process(node, "UUT_EXITED", payload)
}

/// A remark (frame `LOG` from the node).
pub(super) fn note(node: &str, line: String) -> Inbound {
    Inbound::Note {
        source: node.to_owned(),
        line,
    }
}

/// An error of the node (frame `LIVE_ERROR`, a runtime failure).
pub(super) fn error(node: &str, message: String) -> Inbound {
    Inbound::Error {
        source: node.to_owned(),
        message,
    }
}

/// How a process ended, in words: `exit status 3`, `signal SIGSEGV`.
pub(super) fn how(ended: Option<Ended>) -> String {
    match ended {
        Some(Ended {
            signal: Some(_), ..
        }) => ended
            .and_then(Ended::signal_name)
            .map_or_else(|| "a signal".to_owned(), |s| format!("signal {s}")),
        Some(ended) => format!("exit status {}", ended.status()),
        None => "an unknown status".to_owned(),
    }
}
