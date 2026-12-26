// Copyright (c) 2026 the Sarita project authors

//! One end of a described protocol, whichever side Arena is on: messages of the run to bytes, decoded messages to the
//! run, and what else the run is told about the node.

use std::sync::Arc;

use sarita_arena::run::{InExchange, Inbound, Message};
use sarita_arena::value::Value;
use sarita_arena_wire::Protocol;
use sarita_arena_wire::codec::{Decoded, decode, encode_as};
use sarita_arena_wire::model::{Exchange, Field};
use serde_json::{Map, Value as Json};
use tokio::sync::mpsc::UnboundedSender;

use super::frames::{Malformed, captured, notes};
use super::framing::Reader;
use super::origin::Origin;
use super::pending::{at, put};
use super::value::{from_json, to_json};

/// What the node is, and so which side Arena is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    /// A unit under test: Arena sends it requests and reads its answers.
    Unit,
    /// A mock: Arena reads requests to it and sends its answers.
    Mock,
}

/// One direction: the type of its messages, and the pairing field in them.
struct Direction {
    ty: String,
    pairing: Option<(Vec<String>, Field)>,
}

impl Direction {
    fn new(protocol: &Protocol, ty: &str) -> Direction {
        let pairing = protocol.pairing(ty).map(|pairing| {
            let path = pairing.path.iter().map(|name| (*name).to_owned());
            (path.collect(), pairing.field.clone())
        });
        Direction {
            ty: ty.to_owned(),
            pairing,
        }
    }

    /// The pairing value of a message.
    fn paired(&self, value: &Json) -> Option<Json> {
        let (path, _) = self.pairing.as_ref()?;
        at(value, path).cloned()
    }
}

/// What a node says and hears in its protocol.
pub(super) struct Voice {
    side: Side,
    node: String,
    protocol: Arc<Protocol>,
    out: Direction,
    back: Direction,
    /// Whether messages are answered.
    answered: bool,
    inbox: UnboundedSender<Inbound>,
    /// Where bytes go that are no message.
    receiver: String,
    /// Whether frames show the bytes of messages (`bytes: capture`).
    capture: bool,
}

impl Voice {
    pub(super) fn new(
        side: Side,
        node: &str,
        protocol: &Arc<Protocol>,
        receiver: &str,
        capture: bool,
        inbox: UnboundedSender<Inbound>,
    ) -> Voice {
        let (out, back, answered) = match (&protocol.exchange, side) {
            (
                Exchange::RequestResponse {
                    request, response, ..
                },
                Side::Unit,
            ) => (request, response, true),
            (
                Exchange::RequestResponse {
                    request, response, ..
                },
                Side::Mock,
            ) => (response, request, true),
            (Exchange::Message { message, .. }, _) => (message, message, false),
        };
        Voice {
            side,
            node: node.to_owned(),
            out: Direction::new(protocol, out),
            back: Direction::new(protocol, back),
            protocol: protocol.clone(),
            answered,
            inbox,
            receiver: receiver.to_owned(),
            capture,
        }
    }

    pub(super) fn side(&self) -> Side {
        self.side
    }

    pub(super) fn node(&self) -> &str {
        &self.node
    }

    pub(super) fn receiver(&self) -> &str {
        &self.receiver
    }

    /// Whether the messages of the protocol are requests and answers.
    pub(super) fn answered(&self) -> bool {
        self.answered
    }

    /// Reads what the other end sends.
    pub(super) fn reader(&self) -> Reader {
        Reader::new(self.protocol.clone(), self.back.ty.clone())
    }

    /// The bytes of a message of the run, and what its pairing field holds. `fill` may give a value for that field
    /// when the message leaves it out.
    pub(super) fn encoded(
        &self,
        message: &Message,
        fill: impl FnOnce(&Field) -> Option<Json>,
    ) -> Result<(Vec<u8>, Option<Json>), String> {
        if message.request.is_some() {
            return Err(format!(
                "a message of protocol '{}' has no path (write the message's type and its payload only)",
                self.protocol.name
            ));
        }
        // Without a payload the run gives the message's type as text.
        let mut value = match &message.payload {
            Value::String(text) if *text == message.event_type => Json::Object(Map::new()),
            Value::Null => Json::Object(Map::new()),
            payload => to_json(payload),
        };
        if self.answered
            && let Some((path, field)) = &self.out.pairing
            && at(&value, path).is_none()
            && let Some(filled) = fill(field)
        {
            put(&mut value, path, filled);
        }
        let ty = &self.out.ty;
        let bytes = encode_as(&self.protocol, ty, &message.event_type, &value)
            .map_err(|error| error.to_string())?;
        // As the other end will read it; a message that is wrong on purpose has the value as given.
        let read = decode(&self.protocol, ty, &bytes).map(|decoded| decoded.value);
        let paired = self.out.paired(read.as_ref().unwrap_or(&value));
        Ok((bytes, paired))
    }

    /// The type of a message that came.
    pub(super) fn kind(&self, decoded: &Decoded) -> String {
        let named = decoded.message.clone();
        named.unwrap_or_else(|| self.back.ty.clone())
    }

    /// The pairing value of a message that came.
    pub(super) fn paired(&self, decoded: &Decoded) -> Option<Json> {
        self.back.paired(&decoded.value)
    }

    /// The path of the pairing field in what comes.
    pub(super) fn pairing_path(&self) -> Option<String> {
        self.back.pairing.as_ref().map(|(path, _)| path.join("."))
    }

    /// Gives the run a message from `source` to `target`, read from exactly `bytes`.
    pub(super) fn deliver(
        &self,
        (source, target): (&str, &str),
        decoded: Decoded,
        bytes: &[u8],
        origin: &Origin,
        exchange: Option<InExchange>,
    ) {
        let event_type = self.kind(&decoded);
        self.tell(Inbound::Message(Message {
            source: source.to_owned(),
            target: target.to_owned(),
            event_type,
            payload: from_json(decoded.value),
            request: None,
            source_time: None,
            exchange,
            notes: notes(decoded.notes),
            origin: Some(origin.value()),
            bytes: self.capture.then(|| captured(bytes)),
            frame: None,
        }));
    }

    /// `bytes` have left for the message whose delivery is frame `frame`.
    pub(super) fn wrote(&self, frame: Option<u64>, bytes: &[u8]) {
        if let (true, Some(frame)) = (self.capture, frame) {
            let bytes = captured(bytes);
            self.tell(Inbound::Written { frame, bytes });
        }
    }

    /// `bytes` of the other end that are no message.
    pub(super) fn malformed(&self, problem: Malformed, bytes: &[u8], origin: &Origin) {
        self.tell(problem.frame(&self.node, &self.receiver, bytes, origin));
    }

    /// Something that happened to the way messages come.
    pub(super) fn tell(&self, frame: Inbound) {
        // Nobody listens any more once the run has ended.
        let _ = self.inbox.send(frame);
    }

    /// Something that fails the run, as an unreachable unit does over HTTP.
    pub(super) fn error(&self, message: String) {
        self.tell(Inbound::Error {
            source: self.node.clone(),
            message,
        });
    }

    /// A remark, which fails nothing.
    pub(super) fn note(&self, line: String) {
        self.tell(Inbound::Note {
            source: self.node.clone(),
            line,
        });
    }
}
