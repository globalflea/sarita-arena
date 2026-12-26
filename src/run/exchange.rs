// Copyright (c) 2026 the Sarita project authors

//! Exchanges: a message and its answer, by the run's exchange number.
//!
//! A request-style message (`emit … path …`) carries its number in its [`Request`](super::Request), and its answer is a
//! `RESPONSE` whose payload repeats it. A node may instead answer plain messages with plain messages
//! ([`NodeBehaviour::answers_messages`](super::NodeBehaviour::answers_messages)): both then carry the number beside
//! the payload ([`InExchange`]), so each keeps the type and the payload it has in its own protocol.

use super::Message;
use super::engine::Engine;
use super::state::Exchange;
use crate::lang::ast::Emit;
use crate::value::{Object, Value};

/// A plain message's part in an exchange.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InExchange {
    /// It asks: an answer may follow.
    Asks(u64),
    /// It answers the message that asked with this number.
    Answers(u64),
}

impl InExchange {
    /// The exchange number.
    pub fn number(self) -> u64 {
        match self {
            InExchange::Asks(number) | InExchange::Answers(number) => number,
        }
    }
}

/// The part in an exchange of what a node sends to `target` while it handles `input`: it answers when `input` asked and
/// came from there. Only a node outside asks a mock in this way (a live run's described protocols).
pub(super) fn answering(input: &Message, target: &str) -> Option<InExchange> {
    match input.exchange {
        Some(InExchange::Asks(number)) if input.source == target => {
            Some(InExchange::Answers(number))
        }
        _ => None,
    }
}

impl Engine<'_, '_> {
    /// Takes the next exchange number for `emit`, and remembers the emit's `as` name with it.
    pub(super) fn open_exchange(&mut self, emit: &Emit) -> u64 {
        self.st.next_exchange = self.st.next_exchange.saturating_add(1);
        let number = self.st.next_exchange;
        if let Some(name) = &emit.exchange {
            let record = Exchange {
                id: number,
                sent_at: self.st.now,
                response: None,
            };
            self.st.exchanges.insert(name.clone(), record);
            self.st.exchange_names.insert(number, name.clone());
        }
        number
    }

    /// The part of an emit without a path in an exchange: it asks when its target answers messages.
    pub(super) fn asks(&mut self, emit: &Emit) -> Option<InExchange> {
        let behaviour = self.ext.behaviours.get(&emit.target)?;
        if emit.path.is_some() || !behaviour.answers_messages() {
            return None;
        }
        Some(InExchange::Asks(self.open_exchange(emit)))
    }

    /// Records `message` as the answer of a named exchange, when it is the first one; gives the name.
    pub(super) fn record_answer(&mut self, message: &Message) -> Option<String> {
        let (number, plain) = match message.exchange {
            Some(InExchange::Answers(number)) => (number, true),
            _ if message.event_type == "RESPONSE" => {
                let number = message.payload.get("exchange")?.as_integer()?;
                (u64::try_from(number).ok()?, false)
            }
            _ => return None,
        };
        let name = self.st.exchange_names.get(&number)?.clone();
        let now = self.st.now;
        let exchange = self.st.exchanges.get_mut(&name)?;
        if exchange.id != number || exchange.response.is_some() {
            return None;
        }
        let response = if plain {
            Value::Object(Object::from([
                ("type".to_owned(), Value::from(message.event_type.as_str())),
                ("body".to_owned(), message.payload.clone()),
            ]))
        } else {
            message.payload.clone()
        };
        exchange.response = Some((response, now));
        Some(name)
    }
}
