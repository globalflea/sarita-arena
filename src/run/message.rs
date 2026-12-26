// Copyright (c) 2026 the Sarita project authors

//! What travels through the run: messages, the requests some of them are, and the time their source gave them.

use std::collections::BTreeMap;

use crate::VirtualTime;
use crate::value::Value;

/// A request-style message (`emit … path "/x"`): the method is the message type.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    /// The method (`GET`, `POST`, …).
    pub method: String,
    /// The path, with any query string.
    pub path: String,
    /// The headers.
    pub headers: BTreeMap<String, String>,
    /// The body (`null` when the emit had no payload).
    pub body: Value,
    /// The requesting node; the response goes back to it.
    pub origin: String,
    /// The exchange number, carried by the response.
    pub exchange: u64,
    /// The connection it came on, when it came from outside over HTTPS (a mock's `request.tls`): `{
    /// "clientCertificate": { "present": bool, "fingerprint": text or null } }`; `null` otherwise.
    pub tls: Value,
}

/// A message on its way through the mesh.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// The sender.
    pub source: String,
    /// The receiver.
    pub target: String,
    /// The message type (a request's method).
    pub event_type: String,
    /// The payload.
    pub payload: Value,
    /// Set for request-style messages.
    pub request: Option<Request>,
    /// The time its source stamped on it (a live run's adapters), recorded on its `DELIVERED` frame; `None` for most.
    pub source_time: Option<SourceTime>,
    /// The exchange a message without a `request` asks or answers in ([`InExchange`](super::InExchange)); `None` for most.
    pub exchange: Option<super::InExchange>,
    /// What was lost when its bytes were read (a live run's described protocols): `notes` of its `DELIVERED` frame.
    pub notes: Vec<Value>,
    /// Where it came from (a live run's described protocols): `origin` of its frames; `None` for every other message.
    pub origin: Option<Value>,
    /// The bytes it was read from (a live run's described protocols with `bytes: capture`): `bytes` of its `DELIVERED`
    /// frame; `None` for every other message.
    pub bytes: Option<Value>,
    /// The number of its `DELIVERED` frame, for the node that it is delivered to; `None` until then.
    pub frame: Option<u64>,
}

/// The source's own time of something that arrived from outside the run, on the run's clock: when the source
/// received it, and how long the source held it before passing it on (a fault applied at the source). Frames
/// record `at` beside their own timestamp; checks use the frame's timestamp only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SourceTime {
    /// When the source received it.
    pub at: VirtualTime,
    /// How long the source held it (zero when it passed it on at once).
    pub held: VirtualTime,
}
