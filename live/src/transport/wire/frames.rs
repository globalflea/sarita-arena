// Copyright (c) 2026 the Sarita project authors

//! The frame of bytes that do not follow the description: `MALFORMED`, with where and why, and the bytes; the notes
//! and the bytes beside a message that follows it.

use std::fmt::Write;

use sarita_arena::run::{Inbound, Message};
use sarita_arena::value::{Object, Value};
use sarita_arena_wire::codec::{DecodeError, Note};

use super::origin::Origin;

/// The most bytes shown in a frame `MALFORMED`.
const SHOWN: usize = 256;
/// The most bytes shown beside a message.
const CAPTURED: usize = 4096;
/// The most notes shown beside a message.
const NOTES: usize = 32;

/// Why and where bytes are no message.
pub(super) struct Malformed {
    /// The field; empty for the message itself.
    pub(super) path: String,
    /// The byte where it starts, from the start of the message.
    pub(super) byte: usize,
    /// The bit within that byte.
    pub(super) bit: usize,
    /// What is wrong.
    pub(super) reason: String,
}

impl From<DecodeError> for Malformed {
    fn from(error: DecodeError) -> Malformed {
        Malformed {
            path: error.path,
            byte: error.byte,
            bit: error.bit,
            reason: error.reason.to_string(),
        }
    }
}

impl Malformed {
    /// What is wrong with a message itself, noticed at `byte`.
    pub(super) fn whole(byte: usize, reason: String) -> Malformed {
        Malformed {
            path: String::new(),
            byte,
            bit: 0,
            reason,
        }
    }

    /// The frame from `node`, delivered to `target`: `{ field, byte, bit, reason, bytes, length }`, `bytes` the first
    /// [`SHOWN`] of the `length` bytes there were, from the start of the message; and where they came from.
    pub(super) fn frame(self, node: &str, target: &str, bytes: &[u8], origin: &Origin) -> Inbound {
        let payload = Object::from([
            ("field".to_owned(), Value::String(self.path)),
            ("byte".to_owned(), whole(self.byte)),
            ("bit".to_owned(), whole(self.bit)),
            ("reason".to_owned(), Value::String(self.reason)),
            ("bytes".to_owned(), Value::String(hexadecimal(bytes, SHOWN))),
            ("length".to_owned(), whole(bytes.len())),
        ]);
        Inbound::Event(Message {
            source: node.to_owned(),
            target: target.to_owned(),
            event_type: "MALFORMED".to_owned(),
            payload: Value::Object(payload),
            request: None,
            source_time: None,
            exchange: None,
            notes: Vec::new(),
            origin: Some(origin.value()),
            bytes: None,
            frame: None,
        })
    }
}

/// The notes of the decoder as a frame shows them: `{ field, byte, bit, text }` each, the first [`NOTES`] of them; then how
/// many more there were.
pub(super) fn notes(notes: Vec<Note>) -> Vec<Value> {
    let more = notes.len().saturating_sub(NOTES);
    let first = notes.into_iter().take(NOTES).map(|note| {
        Value::Object(Object::from([
            ("field".to_owned(), Value::String(note.path)),
            ("byte".to_owned(), whole(note.byte)),
            ("bit".to_owned(), whole(note.bit)),
            ("text".to_owned(), Value::String(note.text)),
        ]))
    });
    let mut shown: Vec<Value> = first.collect();
    if more > 0 {
        let text = Value::String(format!("{more} more"));
        shown.push(Value::Object(Object::from([("text".to_owned(), text)])));
    }
    shown
}

/// The bytes of one message as its frame shows them: `{ hex, length }`, `hex` the first [`CAPTURED`] of the `length`
/// bytes.
pub(super) fn captured(bytes: &[u8]) -> Value {
    Value::Object(Object::from([
        (
            "hex".to_owned(),
            Value::String(hexadecimal(bytes, CAPTURED)),
        ),
        ("length".to_owned(), whole(bytes.len())),
    ]))
}

fn whole(number: usize) -> Value {
    Value::Integer(i64::try_from(number).unwrap_or(i64::MAX))
}

fn hexadecimal(bytes: &[u8], most: usize) -> String {
    let mut text = String::new();
    for byte in bytes.iter().take(most) {
        let _ = write!(text, "{byte:02x}");
    }
    text
}
