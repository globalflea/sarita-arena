// Copyright (c) 2026 the Sarita project authors

//! A unit under test that sends datagrams of the described protocol `report-stream` and hears nothing. Its messages are
//! written with the pack's description (compiled in); a datagram can be garbage, or have bytes after its messages.

use std::net::UdpSocket;
use std::time::Duration;

use sarita_arena_wire::codec::encode;
use sarita_arena_wire::parse;
use serde_json::{Value, json};

const DESCRIPTION: &str = include_str!("../../../Protocols/report-stream/protocol.awire");

/// What a garbage datagram holds: a category, a length of 44 478 and one byte more.
pub const GARBAGE: [u8; 4] = [0xde, 0xad, 0xbe, 0xef];
/// What comes after the messages of a datagram with trailing bytes: the start of a message.
pub const TRAILING: [u8; 2] = [0x07, 0x00];

/// What to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reports {
    /// How many datagrams.
    pub count: u8,
    /// How many messages in each.
    pub messages: u8,
    /// The datagram, from 1, that is garbage.
    pub garbage: Option<u8>,
    /// The datagram, from 1, that has bytes after its messages.
    pub trailing: Option<u8>,
}

impl Reports {
    /// `count` datagrams of one message.
    pub fn new(count: u8) -> Reports {
        Reports {
            count,
            messages: 1,
            garbage: None,
            trailing: None,
        }
    }
}

/// The value of message `message` of datagram `datagram`, both from 1: its category is the number of the datagram. The
/// first record has every member; the second has only `source`, whose `unit` is the number of the message.
pub fn block(datagram: u8, message: u8) -> Value {
    json!({
        "category": datagram,
        "records": [
            {
                "source": { "area": 1, "unit": message },
                "position": { "lat": 45.0, "lon": -90.0 },
                "status": { "kind": "active", "simulated": false, "confidence": 9 },
                "points": { "items": [{ "x": 1.5, "y": -2.25 }] },
                "quality": { "accuracy": 3 },
                "code": { "value": "1234" },
                "name": { "text": "UNIT 001" },
                "extra": { "data": "beef" },
            },
            { "source": { "area": 2, "unit": message } },
        ],
    })
}

/// The datagrams of `reports`.
///
/// # Errors
/// The description that is compiled in cannot be used, or cannot write [`block`].
pub fn datagrams(reports: &Reports) -> Result<Vec<Vec<u8>>, String> {
    let protocol = parse("report-stream", DESCRIPTION).map_err(|e| e.to_string())?;
    let mut datagrams = Vec::new();
    for datagram in 1..=reports.count {
        if reports.garbage == Some(datagram) {
            datagrams.push(GARBAGE.to_vec());
            continue;
        }
        let mut bytes = Vec::new();
        for message in 1..=reports.messages {
            let value = block(datagram, message);
            bytes.extend(encode(&protocol, "Block", &value).map_err(|e| e.to_string())?);
        }
        if reports.trailing == Some(datagram) {
            bytes.extend(TRAILING);
        }
        datagrams.push(bytes);
    }
    Ok(datagrams)
}

/// Sends the datagrams of `reports` to `to` (`host:port`), with `pause` after each.
///
/// # Errors
/// As [`datagrams`]; no socket, or one that cannot send.
pub fn send(to: &str, reports: &Reports, pause: Duration) -> Result<(), String> {
    let datagrams = datagrams(reports)?;
    let socket = UdpSocket::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    for bytes in datagrams {
        socket.send_to(&bytes, to).map_err(|e| e.to_string())?;
        std::thread::sleep(pause);
    }
    Ok(())
}
