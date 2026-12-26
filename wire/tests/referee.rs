// Copyright (c) 2026 the Sarita project authors

//! An independent decoder: messages that this codec wrote by the request and answer pack are given to Wireshark's `tshark`,
//! and its fields are compared with the values they were written from. Without `tshark` the test says so and ends.

use std::path::Path;
use std::process::Command;

use sarita_arena_wire::codec::encode_as;
use sarita_arena_wire::load;
use serde_json::{Value, json};

const FIELDS: [&str; 11] = [
    "mbtcp.trans_id",
    "mbtcp.prot_id",
    "mbtcp.len",
    "mbtcp.unit_id",
    "modbus.func_code",
    "modbus.reference_num",
    "modbus.word_cnt",
    "modbus.byte_cnt",
    "modbus.regnum16",
    "modbus.regval_uint16",
    "modbus.exception_code",
];

/// A capture file (the classic format) of TCP segments between two hosts, each with one message.
fn capture(messages: &[(bool, Vec<u8>)]) -> Vec<u8> {
    let mut file = Vec::new();
    for word in [0xa1b2_c3d4u32, 0x0004_0002, 0, 0, 65535, 1] {
        file.extend(word.to_le_bytes()); // version 2.4, Ethernet
    }
    let mut sent = [1u32, 1];
    for (at, (answer, message)) in messages.iter().enumerate() {
        let own = usize::from(*answer);
        let mut frame = vec![2, 0, 0, 0, 0, 1, 2, 0, 0, 0, 0, 2, 8, 0];
        let length = (40 + message.len()) as u16;
        frame.extend([0x45, 0]);
        frame.extend(length.to_be_bytes());
        frame.extend([0, 1, 0, 0, 64, 6, 0, 0]);
        let (client, server) = ([10, 0, 0, 1], [10, 0, 0, 2]);
        let ports = [40000u16.to_be_bytes(), 502u16.to_be_bytes()];
        let (from, to) = if *answer {
            (server, client)
        } else {
            (client, server)
        };
        frame.extend([from, to].concat());
        frame.extend([ports[own], ports[1 - own]].concat());
        frame.extend(sent[own].to_be_bytes());
        frame.extend(sent[1 - own].to_be_bytes());
        frame.extend([0x50, 0x18, 0xff, 0xff, 0, 0, 0, 0]);
        frame.extend(message);
        sent[own] += message.len() as u32;
        for word in [at as u32, 0, frame.len() as u32, frame.len() as u32] {
            file.extend(word.to_le_bytes());
        }
        file.extend(frame);
    }
    file
}

#[test]
fn wireshark_reads_the_same_fields() {
    let version = Command::new("tshark").arg("--version").output();
    if !version.is_ok_and(|v| v.status.success()) {
        println!("skipped: `tshark` (Wireshark's command-line decoder) is not on the PATH");
        return;
    }
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../Protocols/modbus-tcp/protocol.awire");
    let pack = load(&pack).unwrap_or_else(|e| panic!("{e}"));
    // Each value and what the other decoder must show, in the order of FIELDS; `-` for what is not there.
    type Case = (&'static str, u16, u8, u8, Value, [&'static str; 6]);
    let cases: [Case; 6] = [
        (
            "ReadHoldingRequest",
            1,
            17,
            3,
            json!({"address": 107, "quantity": 3}),
            ["107", "3", "-", "-", "-", "-"],
        ),
        (
            "ReadHoldingResponse",
            1,
            17,
            3,
            json!({"values": [555, 0, 65535]}),
            ["-", "-", "6", "107,108,109", "555,0,65535", "-"],
        ),
        (
            "WriteSingle",
            0xfffe,
            255,
            6,
            json!({"address": 4660, "value": 43981}),
            ["4660", "-", "-", "4660", "43981", "-"],
        ),
        (
            "WriteSingle",
            0xfffe,
            255,
            6,
            json!({"address": 4660, "value": 43981}),
            ["4660", "-", "-", "4660", "43981", "-"],
        ),
        (
            "ReadHoldingRequest",
            9,
            1,
            3,
            json!({"address": 65535, "quantity": 1}),
            ["65535", "1", "-", "-", "-", "-"],
        ),
        (
            "Refusal",
            9,
            1,
            0x83,
            json!({"code": "illegal_address"}),
            ["-", "-", "-", "-", "-", "2"],
        ),
    ];
    let mut messages = Vec::new();
    let mut expected = Vec::new();
    for (at, (message, transaction, unit, function, body, rest)) in cases.iter().enumerate() {
        let answer = at % 2 == 1;
        let ty = if answer { "Response" } else { "Request" };
        let value = json!({"header": {"transaction": transaction, "unit": unit}, "function": function, "body": body});
        let bytes = encode_as(&pack, ty, message, &value).unwrap_or_else(|e| panic!("{e}"));
        // Of a refusal it shows the function without the top bit, which says that it is a refusal.
        let mut row = vec![
            transaction.to_string(),
            "0".into(),
            (bytes.len() - 6).to_string(),
        ];
        row.extend([unit.to_string(), (function & 0x7f).to_string()]);
        row.extend(rest.iter().map(|text| (*text).to_owned()));
        expected.push(row);
        messages.push((answer, bytes));
    }
    let file = std::env::temp_dir().join(format!("wire-referee-{}.pcap", std::process::id()));
    std::fs::write(&file, capture(&messages)).expect("a temporary file");
    let mut command = Command::new("tshark");
    command
        .args(["-n", "-T", "fields", "-E", "separator=;", "-r"])
        .arg(&file);
    FIELDS.iter().for_each(|field| {
        command.args(["-e", field]);
    });
    let output = command.output();
    std::fs::remove_file(&file).expect("the temporary file");
    let output = output.expect("tshark");
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let shown = |field: &str| {
        let dash = if field.is_empty() { "-" } else { field };
        dash.to_owned()
    };
    let found: Vec<Vec<String>> = text
        .lines()
        .map(|line| line.split(';').map(shown).collect())
        .collect();
    println!("{text}");
    assert_eq!(found, expected, "{FIELDS:?}");
}
