// Copyright (c) 2026 the Sarita project authors

//! Helpers for the tests of mocks with a described protocol: a run that serves the mock `Panel` on a port that the
//! system picks, and clients that speak with it through the `wire` crate.

#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::thread::JoinHandle;
use std::time::Duration;

use sarita_arena::run::RunOutcome;
use sarita_arena_live::{LiveRuntime, LiveSettings, ReservedPorts, run_live};
use sarita_arena_wire::codec::{First, decode_first, encode_as};
use sarita_arena_wire::{Protocol, load};
use serde_json::{Value as Json, json};

use crate::common::{environment, failures, millis, plan, temp_dir, workspace, write};
use crate::described::trace;

/// The rules of a panel of registers: register n holds 10 × n, and there are none from 100 on.
pub const PANEL: &str = r#"
rule Read "a register there is" salience 10 {
    when event.type == "ReadHoldingRequest" && event.data.body.address < 100
    then
        Send(event.source, "ReadHoldingResponse",
             { "header": { "unit": event.data.header.unit }, "body": { "values": [event.data.body.address * 10] } });
        Complete();
}
rule Refuse "a register there is not" salience 10 {
    when event.type == "ReadHoldingRequest" && event.data.body.address >= 100
    then
        Send(event.source, "Refusal",
             { "header": { "unit": event.data.header.unit }, "function": event.data.function + 128,
               "body": { "code": "illegal_address" } });
        Complete();
}
"#;

/// A folder with the pack `flow`: one message `M`, sent by either side.
pub fn flow(label: &str, transport: &str) -> std::path::PathBuf {
    let dir = temp_dir(label);
    let text = format!(
        "protocol \"flow\" {{ endian: big; bits: msb_first; transport: {transport}; message: M; }}\n\
         message M {{ kind: u8 = 1, x: u8 }}\n"
    );
    write(&dir, "Protocols/flow/protocol.awire", &text);
    dir
}

/// A run of at most `max` ms with `mock Panel { protocol: "<protocol>"; listen: "<port 0>"; source: Client; <settings> }`,
/// which follows `grl`; `clients` is run on a thread of its own with the port, once the mock is served. The run must
/// have no failures.
pub fn serve(
    dir: &Path,
    protocol: &str,
    settings: &str,
    (grl, rules): (&str, &str),
    max: u64,
    clients: impl FnOnce(u16) + Send + 'static,
) -> RunOutcome {
    write(dir, "panel.grl", grl);
    let scenario = format!(
        "scenario \"S\" {{ topology {{ node Client: \"connects to the mock\"; node Tester: \"plays in the run\"; \
         mock Panel: \"panel.grl\"; }}\n{rules}\n}}"
    );
    let plan = plan(dir, &scenario);
    let env = format!(
        "environment \"e\" {{ mock Panel {{ protocol: \"{protocol}\"; listen: \"127.0.0.1:0\"; source: Client; \
         {settings} }} }}"
    );
    let mut env = environment(dir, &env);
    env.protocols = vec![workspace().join("Protocols")];
    let (mut clients, mut running): (_, Option<JoinHandle<()>>) = (Some(clients), None);
    let mut say = |line: &str| {
        if line.contains("• Mock listener:")
            && let Some(clients) = clients.take()
        {
            let port = line.split(" (").next().and_then(|l| l.rsplit(':').next());
            let port = port.and_then(|p| p.parse().ok()).unwrap();
            running = Some(std::thread::spawn(move || clients(port)));
        }
    };
    let settings = LiveSettings {
        seed: 42,
        max_duration: millis(max),
    };
    let runtime = LiveRuntime::new().unwrap();
    let reserved = ReservedPorts::default();
    let outcome = run_live(&runtime, &plan, &env, settings, None, &reserved, &mut say).unwrap();
    running
        .expect("the mock is served")
        .join()
        .unwrap_or_else(|_| panic!("a client failed\n{}", trace(&outcome)));
    assert_eq!(failures(&outcome), [""; 0], "{}", trace(&outcome));
    outcome
}

/// The description of the pack `modbus-tcp`.
pub fn registers() -> Protocol {
    load(&workspace().join("Protocols/modbus-tcp/protocol.awire")).unwrap()
}

/// The bytes of a request to read one register.
pub fn request(transaction: u16, address: u16) -> Vec<u8> {
    let value = json!({ "header": { "transaction": transaction, "unit": 5 },
                        "body": { "address": address, "quantity": 1 } });
    encode_as(&registers(), "Request", "ReadHoldingRequest", &value).unwrap()
}

/// A connection to a mock, which waits at most 20 s for anything.
pub struct Client {
    pub stream: TcpStream,
    buffer: Vec<u8>,
}

impl Client {
    pub fn new(port: u16) -> Client {
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let limit = Some(Duration::from_secs(20));
        stream.set_read_timeout(limit).unwrap();
        stream.set_nodelay(true).unwrap();
        Client {
            stream,
            buffer: Vec::new(),
        }
    }

    pub fn send(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).unwrap();
    }

    /// The next message, of type `ty`: its name and its value.
    pub fn next(&mut self, protocol: &Protocol, ty: &str) -> (String, Json) {
        loop {
            match decode_first(protocol, ty, &self.buffer).unwrap() {
                First::Message { decoded, size } => {
                    self.buffer.drain(..size);
                    return (decoded.message.unwrap_or_default(), decoded.value);
                }
                First::Partial { .. } => {
                    let mut chunk = [0; 1024];
                    let count = self.stream.read(&mut chunk).unwrap();
                    assert!(count > 0, "the mock closed the connection");
                    self.buffer.extend(&chunk[..count]);
                }
            }
        }
    }

    /// The transaction, the name and the body of the next answer about registers.
    pub fn answer(&mut self) -> (u64, String, Json) {
        let (name, value) = self.next(&registers(), "Response");
        assert_eq!(value["header"]["unit"], 5);
        let transaction = value["header"]["transaction"].as_u64().unwrap();
        (transaction, name, value["body"].clone())
    }

    /// Waits until the mock has closed the connection, with nothing more sent.
    pub fn closed(mut self) {
        assert!(matches!(self.stream.read(&mut [0; 16]), Ok(0) | Err(_)));
    }
}
