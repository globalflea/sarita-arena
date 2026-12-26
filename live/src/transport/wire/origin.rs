// Copyright (c) 2026 the Sarita project authors

//! Where bytes came from, and what happened to the way they came: the member `origin` of the frames of what a unit sent,
//! and the frames of connections and listening sockets: `UUT_CONNECTED`, `UUT_DISCONNECTED` and `UUT_LISTEN` from a unit
//! under test, `MOCK_CONNECTED`, `MOCK_DISCONNECTED` and `MOCK_LISTEN` from a mock that units connect to.

use std::net::SocketAddr;

use sarita_arena::run::{Inbound, Message, PROCESS_TARGET};
use sarita_arena::value::{Object, Value};

use super::voice::{Side, Voice};

/// One end of the traffic: `{ address, port, transport }`, and for a connection its number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Origin {
    address: String,
    port: u16,
    transport: &'static str,
    /// The connections of the node are counted from 1 in a run.
    connection: Option<u64>,
}

impl Origin {
    /// The unit's end of connection `number`; `asked` is the `host:port` that was connected to, for a connection that is
    /// gone already (the system then does not tell its address).
    pub(super) fn tcp(peer: Option<SocketAddr>, asked: &str, number: u64) -> Origin {
        let (address, port) = peer.map_or_else(
            || {
                let (host, port) = asked.rsplit_once(':').unwrap_or((asked, ""));
                let host = host.trim_start_matches('[').trim_end_matches(']');
                (host.to_owned(), port.parse().unwrap_or_default())
            },
            |peer| (peer.ip().to_string(), peer.port()),
        );
        Origin {
            address,
            port,
            transport: "tcp",
            connection: Some(number),
        }
    }

    /// Where connections are accepted.
    pub(super) fn accepting(at: SocketAddr) -> Origin {
        Origin {
            transport: "tcp",
            ..Origin::udp(at)
        }
    }

    /// The sender of a datagram, or a socket for datagrams.
    pub(super) fn udp(at: SocketAddr) -> Origin {
        Origin {
            address: at.ip().to_string(),
            port: at.port(),
            transport: "udp",
            connection: None,
        }
    }

    /// As frames show it.
    pub(super) fn value(&self) -> Value {
        let mut fields = Object::from([
            ("address".to_owned(), Value::String(self.address.clone())),
            ("port".to_owned(), Value::Integer(i64::from(self.port))),
            ("transport".to_owned(), Value::from(self.transport)),
        ]);
        if let Some(number) = self.connection {
            let number = i64::try_from(number).unwrap_or(i64::MAX);
            fields.insert("connection".into(), Value::Integer(number));
        }
        Value::Object(fields)
    }
}

/// Who closed a connection.
#[derive(Debug)]
pub(super) enum Closed {
    ByUnit,
    /// After bytes that are no message, or because the scenario took the mock down.
    ByArena,
    /// It failed.
    Failed(String),
}

/// `UUT_CONNECTED` or `MOCK_CONNECTED`: `{ origin }`.
pub(super) fn connected(voice: &Voice, origin: &Origin) -> Inbound {
    let payload = Object::from([("origin".to_owned(), origin.value())]);
    let kind = match voice.side() {
        Side::Unit => "UUT_CONNECTED",
        Side::Mock => "MOCK_CONNECTED",
    };
    event(voice.node(), kind, payload)
}

/// `UUT_DISCONNECTED` or `MOCK_DISCONNECTED`: `{ origin, closedBy, unanswered }`, `closedBy` one of `unit`, `arena` and `error`, the last with
/// its text as `error`.
pub(super) fn disconnected(
    voice: &Voice,
    origin: &Origin,
    closed: Closed,
    unanswered: usize,
) -> Inbound {
    let (by, error) = match closed {
        Closed::ByUnit => ("unit", None),
        Closed::ByArena => ("arena", None),
        Closed::Failed(error) => ("error", Some(error)),
    };
    let unanswered = i64::try_from(unanswered).unwrap_or(i64::MAX);
    let mut payload = Object::from([
        ("origin".to_owned(), origin.value()),
        ("closedBy".to_owned(), Value::from(by)),
        ("unanswered".to_owned(), Value::Integer(unanswered)),
    ]);
    if let Some(error) = error {
        payload.insert("error".into(), Value::String(error));
    }
    let kind = match voice.side() {
        Side::Unit => "UUT_DISCONNECTED",
        Side::Mock => "MOCK_DISCONNECTED",
    };
    event(voice.node(), kind, payload)
}

/// `UUT_LISTEN` or `MOCK_LISTEN`: `{ listen }`, where Arena hears units from now on.
pub(super) fn listening(voice: &Voice, at: Origin) -> Inbound {
    let payload = Object::from([("listen".to_owned(), at.value())]);
    let kind = match voice.side() {
        Side::Unit => "UUT_LISTEN",
        Side::Mock => "MOCK_LISTEN",
    };
    event(voice.node(), kind, payload)
}

/// A frame from `node`, delivered to `Arena` as those of its process are.
fn event(node: &str, kind: &str, payload: Object) -> Inbound {
    Inbound::Event(Message {
        source: node.to_owned(),
        target: PROCESS_TARGET.to_owned(),
        event_type: kind.to_owned(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_origin_is_the_peers_address_or_else_the_one_asked_for() {
        let peer = "[::1]:502".parse().ok();
        let shown = |origin: Origin| origin.value().canonical_json();
        let expected = r#"{"address":"::1","connection":2,"port":502,"transport":"tcp"}"#;
        assert_eq!(shown(Origin::tcp(peer, "unit.local:502", 2)), expected);
        assert_eq!(shown(Origin::tcp(None, "[::1]:502", 2)), expected);
        assert_eq!(
            shown(Origin::udp("127.0.0.1:9".parse().unwrap())),
            r#"{"address":"127.0.0.1","port":9,"transport":"udp"}"#
        );
    }
}
