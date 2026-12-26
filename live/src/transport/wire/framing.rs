// Copyright (c) 2026 the Sarita project authors

//! Bytes to messages: a stream, whose messages may come in pieces or several at once, and datagrams, each of which
//! stands for itself.

use std::sync::Arc;

use sarita_arena_wire::Protocol;
use sarita_arena_wire::codec::{Decoded, First, decode, decode_first};
use sarita_arena_wire::model::Exchange;

use super::frames::Malformed;

/// The largest message taken off a stream, and so the most bytes that are kept (and one read more).
const LARGEST: usize = 1024 * 1024;

/// Reads the messages of one type.
#[derive(Clone)]
pub(super) struct Reader {
    protocol: Arc<Protocol>,
    ty: String,
    /// Whether a datagram holds one or more messages, and not exactly one.
    several: bool,
}

impl Reader {
    pub(super) fn new(protocol: Arc<Protocol>, ty: String) -> Reader {
        let several = matches!(protocol.exchange, Exchange::Message { repeated: true, .. });
        Reader {
            protocol,
            ty,
            several,
        }
    }

    /// Takes every whole message off the start of `buffer`, each with exactly its own bytes. After a problem, `buffer`
    /// starts with the bytes that are no message.
    pub(super) fn stream(
        &self,
        buffer: &mut Vec<u8>,
        mut each: impl FnMut(Decoded, &[u8]),
    ) -> Option<Malformed> {
        let mut start = 0_usize;
        let problem = loop {
            let rest = buffer.get(start..).unwrap_or_default();
            if rest.is_empty() {
                break None;
            }
            match decode_first(&self.protocol, &self.ty, rest) {
                Ok(First::Message { size, .. } | First::Partial { needed: size })
                    if size > LARGEST =>
                {
                    let reason =
                        format!("too large: a message of more than {LARGEST} bytes is not taken");
                    break Some(Malformed::whole(0, reason));
                }
                Ok(First::Message { decoded, size }) => {
                    each(decoded, rest.get(..size).unwrap_or(rest));
                    start = start.saturating_add(size.max(1));
                }
                Ok(First::Partial { .. }) => break None,
                Err(error) => break Some(error.into()),
            }
        };
        buffer.drain(..start.min(buffer.len()));
        problem
    }

    /// What is wrong with a stream that ended after `bytes`, which are no whole message; `None` without any.
    pub(super) fn cut(&self, bytes: &[u8]) -> Option<Malformed> {
        if bytes.is_empty() {
            return None;
        }
        let cut = "the connection ended in the middle of a message";
        Some(match decode(&self.protocol, &self.ty, bytes) {
            Err(error) => {
                let mut problem = Malformed::from(error);
                problem.reason = format!("{cut}: {}", problem.reason);
                problem
            }
            Ok(_) => Malformed::whole(bytes.len(), cut.to_owned()),
        })
    }

    /// Takes one datagram apart. A problem comes with the bytes from where the message that failed starts.
    pub(super) fn datagram<'b>(
        &self,
        bytes: &'b [u8],
        mut each: impl FnMut(Decoded, &[u8]),
    ) -> Option<(Malformed, &'b [u8])> {
        if !self.several {
            let error = match decode(&self.protocol, &self.ty, bytes) {
                Ok(decoded) => {
                    each(decoded, bytes);
                    return None;
                }
                Err(error) => error,
            };
            // The message may have ended before the datagram did.
            return Some(match decode_first(&self.protocol, &self.ty, bytes) {
                Ok(First::Message { decoded, size }) if size < bytes.len() => {
                    let (own, rest) = bytes.split_at(size);
                    each(decoded, own);
                    let reason = format!("{} trailing bytes after the message", rest.len());
                    (Malformed::whole(0, reason), rest)
                }
                _ => (error.into(), bytes),
            });
        }
        let (mut start, mut taken) = (0_usize, 0_usize);
        loop {
            let rest = bytes.get(start..).unwrap_or_default();
            let mut problem = match decode_first(&self.protocol, &self.ty, rest) {
                Ok(First::Message { decoded, size }) => {
                    each(decoded, rest.get(..size).unwrap_or(rest));
                    start = start.saturating_add(size.max(1));
                    taken = taken.saturating_add(1);
                    if start >= bytes.len() {
                        return None;
                    }
                    continue;
                }
                Ok(First::Partial { .. }) => {
                    let ended = "the datagram ended in the middle of a message";
                    match decode(&self.protocol, &self.ty, rest) {
                        Err(error) => error.into(),
                        Ok(_) => Malformed::whole(rest.len(), ended.to_owned()),
                    }
                }
                Err(error) => Malformed::from(error),
            };
            if taken > 0 {
                let before = if taken == 1 { "message" } else { "messages" };
                problem.reason = format!("after {taken} {before}: {}", problem.reason);
            }
            return Some((problem, rest));
        }
    }
}
