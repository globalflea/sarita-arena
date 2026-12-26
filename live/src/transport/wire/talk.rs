// Copyright (c) 2026 the Sarita project authors

//! The conversation with one unit under test, whatever carries it: its [`Voice`], and the requests in flight.

use std::ops::Deref;
use std::sync::Arc;

use sarita_arena::run::{InExchange, Inbound, Message};
use sarita_arena_wire::Protocol;
use sarita_arena_wire::codec::Decoded;
use tokio::sync::mpsc::UnboundedSender;

use super::origin::Origin;
use super::pending::{Asked, Pending};
use super::voice::{Side, Voice};

/// The conversation with one unit.
pub(super) struct Talk {
    voice: Voice,
    pending: Pending,
}

impl Deref for Talk {
    type Target = Voice;

    fn deref(&self) -> &Voice {
        &self.voice
    }
}

impl Talk {
    /// `receiver` gets what answers nobody, and bytes that are no message.
    pub(super) fn new(
        node: &str,
        protocol: &Arc<Protocol>,
        receiver: &str,
        capture: bool,
        inbox: UnboundedSender<Inbound>,
    ) -> Talk {
        Talk {
            voice: Voice::new(Side::Unit, node, protocol, receiver, capture, inbox),
            pending: Pending::default(),
        }
    }

    /// Whether the unit may send without being asked.
    pub(super) fn unsolicited(&self) -> bool {
        !self.voice.answered()
    }

    /// The bytes of a message of the run, and the request that then waits for its answer ([`asked`](Self::asked)).
    pub(super) fn prepare(&mut self, message: Message) -> Result<(Vec<u8>, Asked), String> {
        let Talk { voice, pending } = self;
        let (bytes, value) = voice.encoded(&message, |field| Some(pending.next(field)))?;
        let asked = Asked {
            value,
            exchange: message.exchange.map(InExchange::number),
            origin: message.source,
        };
        Ok((bytes, asked))
    }

    /// A request is about to be sent; does nothing in a protocol without answers.
    pub(super) fn asked(&mut self, asked: Asked) {
        if self.voice.answered() {
            self.pending.push(asked);
        }
    }

    /// The request of the last [`asked`](Self::asked) could not be sent.
    pub(super) fn unsent(&mut self) {
        if self.voice.answered() {
            self.pending.unsent();
        }
    }

    /// Forgets the requests in flight; how many there were.
    pub(super) fn forget(&mut self) -> usize {
        self.pending.clear()
    }

    /// A message of the unit, read from exactly `bytes`: to whoever asked for it, or else to the receiver.
    pub(super) fn received(&mut self, decoded: Decoded, bytes: &[u8], origin: &Origin) {
        let Talk { voice, pending } = self;
        let mut asked = None;
        if voice.answered() {
            let paired = voice.paired(&decoded);
            asked = pending.answered(paired.as_ref());
            if asked.is_none() {
                let value = paired.map_or(String::new(), |value| {
                    format!(" with {} {value}", voice.pairing_path().unwrap_or_default())
                });
                let kind = voice.kind(&decoded);
                voice.note(format!("{kind}{value} answers no request that is waiting"));
            }
        }
        let exchange = asked.as_ref().and_then(|a| a.exchange);
        let target = asked.as_ref().map_or(voice.receiver(), |a| &a.origin);
        voice.deliver(
            (voice.node(), target),
            decoded,
            bytes,
            origin,
            exchange.map(InExchange::Answers),
        );
    }
}
