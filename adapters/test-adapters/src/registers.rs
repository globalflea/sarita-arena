// Copyright (c) 2026 the Sarita project authors

//! A unit under test that speaks a described protocol over TCP: 100 registers, read and written with the pack
//! `modbus-tcp` (its description is compiled in, and does all the reading and writing of bytes). Reading one of the
//! addresses in [`misbehave`] makes it do something wrong once, so a scenario says what it wants to see. [`ask`] is a client
//! of such a unit.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sarita_arena_wire::codec::{First, decode_first, encode_as};
use sarita_arena_wire::{Protocol, parse};
use serde_json::{Value, json};

/// The addresses that make the unit misbehave when they are read.
pub mod misbehave {
    /// Answers with bytes that are no message.
    pub const GARBAGE: u64 = 9001;
    /// Sends the start of an answer, then closes the connection.
    pub const CUT: u64 = 9002;
    /// Answers with one register after as many milliseconds as registers were asked for.
    pub const LATE: u64 = 9003;
    /// Answers with a transaction that nobody asked with (1000 more).
    pub const MISPAIRED: u64 = 9004;
    /// Answers only after the next request has been answered.
    pub const HELD: u64 = 9005;
    /// Sends the answer in two parts, 50 ms apart.
    pub const SPLIT: u64 = 9006;
    /// Closes the connection without an answer.
    pub const CLOSE: u64 = 9007;
}

const DESCRIPTION: &str = include_str!("../../../Protocols/modbus-tcp/protocol.awire");
const REGISTERS: usize = 100;

type Registers = Arc<Mutex<[u16; REGISTERS]>>;

/// Serves connections on `listener` for as long as the process lives. Register n holds 10 × n at first.
///
/// # Errors
/// The description that is compiled in cannot be used.
pub fn serve(listener: &TcpListener) -> Result<(), String> {
    let protocol = Arc::new(parse("modbus-tcp", DESCRIPTION).map_err(|e| e.to_string())?);
    let start: [u16; REGISTERS] =
        std::array::from_fn(|n| u16::try_from(n).unwrap_or(0).saturating_mul(10));
    let registers = Arc::new(Mutex::new(start));
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let (protocol, registers) = (protocol.clone(), registers.clone());
        std::thread::spawn(move || {
            // The end of a connection, however it comes, is all right.
            let _ = converse(stream, &protocol, &registers);
        });
    }
    Ok(())
}

fn converse(
    mut stream: TcpStream,
    protocol: &Protocol,
    registers: &Registers,
) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    let mut buffer = Vec::new();
    let mut held: Option<Vec<u8>> = None;
    loop {
        let request = match decode_first(protocol, "Request", &buffer) {
            Ok(First::Message { decoded, size }) => {
                buffer.drain(..size);
                decoded.value
            }
            Ok(First::Partial { .. }) => {
                let mut chunk = [0; 1024];
                let count = stream.read(&mut chunk)?;
                if count == 0 {
                    return Ok(());
                }
                buffer.extend(chunk.iter().take(count));
                continue;
            }
            Err(_) => return Ok(()), // it closes the connection, as such units do
        };
        let address = request["body"]["address"].as_u64().unwrap_or(0);
        let reads = request["function"] == 3;
        let answer = |address| answer(protocol, registers, &request, address);
        match address {
            misbehave::GARBAGE if reads => stream.write_all(&[0xde, 0xad, 0xbe, 0xef])?,
            misbehave::CUT if reads => {
                let bytes = answer(0);
                stream.write_all(bytes.get(..9).unwrap_or(&bytes))?;
                return Ok(());
            }
            misbehave::LATE if reads => {
                let wait = request["body"]["quantity"].as_u64().unwrap_or(0);
                std::thread::sleep(Duration::from_millis(wait));
                let mut one = request.clone();
                one["body"]["quantity"] = json!(1);
                stream.write_all(&self::answer(protocol, registers, &one, 0))?;
            }
            misbehave::MISPAIRED if reads => {
                let mut other = request.clone();
                let transaction = request["header"]["transaction"].as_u64().unwrap_or(0);
                other["header"]["transaction"] = json!((transaction + 1000) % 65_536);
                stream.write_all(&self::answer(protocol, registers, &other, 0))?;
            }
            misbehave::HELD if reads => {
                held = Some(answer(0));
                continue;
            }
            misbehave::SPLIT if reads => {
                let bytes = answer(0);
                let (first, second) = bytes.split_at(bytes.len().min(5));
                stream.write_all(first)?;
                std::thread::sleep(Duration::from_millis(50));
                stream.write_all(second)?;
            }
            misbehave::CLOSE if reads => return Ok(()),
            address => stream.write_all(&answer(address))?,
        }
        if let Some(bytes) = held.take() {
            stream.write_all(&bytes)?;
        }
    }
}

/// Reads `count` registers from `address` on, as a client of the unit at `at` (`host:port`): the type and the value of the
/// answer. The request is written in two parts.
///
/// # Errors
/// The unit cannot be reached, or what it sends within 5 s is no answer to this request.
pub fn ask(at: &str, address: u16, count: u16) -> Result<Value, String> {
    let protocol = parse("modbus-tcp", DESCRIPTION).map_err(|e| e.to_string())?;
    let transaction = 4711;
    let request = json!({
        "header": { "transaction": transaction, "unit": 1 },
        "body": { "address": address, "quantity": count },
    });
    let bytes = encode_as(&protocol, "Request", "ReadHoldingRequest", &request);
    let bytes = bytes.map_err(|e| e.to_string())?;
    let mut stream = TcpStream::connect(at).map_err(|e| format!("connecting to {at}: {e}"))?;
    let limit = Some(Duration::from_secs(5));
    let failed = |error: std::io::Error| format!("asking {at}: {error}");
    stream.set_read_timeout(limit).map_err(failed)?;
    stream.set_nodelay(true).map_err(failed)?;
    for part in bytes.chunks(8) {
        stream.write_all(part).map_err(failed)?;
    }
    let mut buffer = Vec::new();
    loop {
        match decode_first(&protocol, "Response", &buffer) {
            Ok(First::Message { decoded, .. }) => {
                if decoded.value["header"]["transaction"] != transaction {
                    return Err(format!("not the answer: {}", decoded.value));
                }
                return Ok(json!({ "type": decoded.message, "value": decoded.value }));
            }
            Ok(First::Partial { .. }) => {}
            Err(error) => return Err(format!("no message: {error}")),
        }
        let mut chunk = [0; 1024];
        match stream.read(&mut chunk).map_err(failed)? {
            0 => return Err(format!("{at} closed the connection")),
            count => buffer.extend(chunk.iter().take(count)),
        }
    }
}

/// The answer to `request`, which reads or writes at `address`.
fn answer(protocol: &Protocol, registers: &Registers, request: &Value, address: u64) -> Vec<u8> {
    let mut registers = registers.lock().unwrap_or_else(|e| e.into_inner());
    let body = &request["body"];
    let function = request["function"].as_u64().unwrap_or(0);
    let from = usize::try_from(address).unwrap_or(REGISTERS);
    let answered = match function {
        3 => {
            let count = body["quantity"].as_u64().unwrap_or(0).min(125);
            let to = from.saturating_add(usize::try_from(count).unwrap_or(0));
            let values = registers.get(from..to);
            values.map(|values| ("ReadHoldingResponse", json!({ "values": values })))
        }
        6 => {
            let value = body["value"].as_u64().and_then(|v| u16::try_from(v).ok());
            registers.get_mut(from).zip(value).map(|(register, value)| {
                *register = value;
                ("WriteSingle", body.clone())
            })
        }
        _ => None,
    };
    let mut message = json!({ "header": request["header"] });
    let name = match answered {
        Some((name, body)) => {
            message["body"] = body;
            name
        }
        None => {
            let known = matches!(function, 3 | 6);
            let code = if known {
                "illegal_address"
            } else {
                "illegal_function"
            };
            message["function"] = json!(function | 0x80);
            message["body"] = json!({ "code": code });
            "Refusal"
        }
    };
    encode_as(protocol, "Response", name, &message).unwrap_or_default()
}
