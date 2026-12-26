// Copyright (c) 2026 the Sarita project authors

//! What the built-in transports hand the run's inbox, as an [`Arrival`] for whoever owns a [`NetEnd`](super::NetEnd):
//! a real node's `RESPONSE` by its exchange number, an error, a log line.

use std::collections::BTreeMap;

use sarita_arena::run::Inbound;
use sarita_arena::value::Value;

use super::Arrival;

/// What the run's inbox would have been given, as an arrival.
pub(super) fn arrival(inbound: Inbound) -> Option<Arrival> {
    match inbound {
        Inbound::Response(message) => {
            let Value::Object(mut fields) = message.payload else {
                return None;
            };
            let exchange = fields.get("exchange")?.as_integer()?;
            let mut headers = BTreeMap::new();
            if let Some(Value::Object(given)) = fields.remove("headers") {
                for (name, value) in given {
                    let text = value
                        .as_str()
                        .map_or_else(|| value.canonical_json(), str::to_owned);
                    headers.insert(name, text);
                }
            }
            Some(Arrival::Response {
                exchange: u64::from_ne_bytes(exchange.to_ne_bytes()),
                status: fields
                    .get("status")
                    .and_then(Value::as_integer)
                    .unwrap_or(599),
                headers,
                body: fields.remove("body").unwrap_or(Value::Null),
            })
        }
        Inbound::Error { source, message } => Some(Arrival::Error { source, message }),
        Inbound::Log { source, line } => Some(Arrival::Log { source, line }),
        Inbound::Stamped(_, inner) => arrival(*inner),
        // Not used by the net end yet.
        Inbound::Message(_)
        | Inbound::Event(_)
        | Inbound::Note { .. }
        | Inbound::Process(_)
        | Inbound::Written { .. }
        | Inbound::ActionDone(_) => None,
    }
}
