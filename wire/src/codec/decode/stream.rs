// Copyright (c) 2026 the Sarita project authors

//! The first message of a stream: where it ends, from the bytes that are there so far. The decoder reads the message with
//! no end set. It stops when a length says where the whole message ends, when it has read the last field, or when it
//! needs a byte that has not come yet; the message itself is then decoded as any other.

use super::super::Decoded;
use super::{DecodeError, DecodeReason, Decoder, Limit, Result, message};
use crate::model::Protocol;

/// The end of a message that nothing has set yet: a whole number of bytes, more than can be there.
const OPEN: usize = usize::MAX & !7;

/// What the start of a stream holds.
#[derive(Debug, Clone, PartialEq)]
pub enum First {
    /// A whole message.
    Message {
        /// The message.
        decoded: Decoded,
        /// How many bytes it takes.
        size: usize,
    },
    /// The start of a message.
    Partial {
        /// The message has at least so many bytes; more than are there.
        needed: usize,
    },
}

/// What reading without a set end has found out: positions in bits.
#[derive(Debug, Clone, Copy)]
enum Found {
    End(usize),
    Needs(usize),
}

/// A message that is read without knowing its end.
pub(super) struct Stream {
    /// How many bits are there.
    there: usize,
    found: Option<Found>,
}

pub(in super::super) fn first(protocol: &Protocol, root: usize, bytes: &[u8]) -> Result<First> {
    let mut decoder = Decoder::new(protocol, bytes);
    decoder.stream = Some(Stream {
        there: bytes.len().saturating_mul(8),
        found: None,
    });
    let limit = Limit {
        end: OPEN,
        claim: None,
    };
    let read = decoder.structure(root, limit);
    let end = match (decoder.stream.and_then(|s| s.found), read) {
        (Some(Found::Needs(end)), _) => {
            let needed = end.div_ceil(8).max(bytes.len().saturating_add(1));
            return Ok(First::Partial { needed });
        }
        (Some(Found::End(end)), _) => end,
        (None, Ok(_)) => decoder.position,
        (None, Err(error)) => return Err(error),
    };
    let size = end.div_ceil(8);
    match bytes.get(..size) {
        Some(whole) => {
            message(protocol, root, whole).map(|decoded| First::Message { decoded, size })
        }
        None => Ok(First::Partial { needed: size }),
    }
}

impl Decoder<'_> {
    /// Stops when the bits up to `end` are not all there yet.
    pub(super) fn arrived(&mut self, end: usize) -> Result<()> {
        match &self.stream {
            Some(stream) if end > stream.there => Err(self.stop(Found::Needs(end))),
            _ => Ok(()),
        }
    }

    /// Stops when the end of the whole message was still to be found: it is `end`.
    pub(super) fn ends_at(&mut self, end: usize) -> Result<()> {
        match &self.stream {
            Some(_) => Err(self.stop(Found::End(end))),
            None => Ok(()),
        }
    }

    /// The end of the message, as far as it is known.
    pub(super) fn message_end(&self) -> usize {
        match &self.stream {
            Some(_) => OPEN,
            None => self.bytes.len().saturating_mul(8),
        }
    }

    /// Ends the reading; the error only unwinds it, `found` is the result.
    fn stop(&mut self, found: Found) -> DecodeError {
        if let Some(stream) = &mut self.stream {
            stream.found = Some(found);
        }
        self.fail(
            self.position,
            DecodeReason::TooLarge("the message has not ended"),
        )
    }
}
