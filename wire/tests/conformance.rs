// Copyright (c) 2026 the Sarita project authors

//! The conformance set: every vector of every folder of `tests/conformance`.

#[path = "common/vectors.rs"]
mod vectors;

use sarita_arena_wire::Protocol;
use sarita_arena_wire::codec::{decode, encode, encode_as};
use vectors::{Vector, conformance, decode_kind, encode_kind};

fn written(protocol: &Protocol, vector: &Vector) -> Result<Vec<u8>, (String, &'static str)> {
    let (ty, value) = (vector.need("type"), vector.value());
    let bytes = match vector.get("as") {
        Some(message) => encode_as(protocol, ty, message, &value),
        None => encode(protocol, ty, &value),
    };
    bytes.map_err(|e| (e.path.clone(), encode_kind(&e.reason)))
}

/// What is wrong with a vector that must succeed.
fn succeeds(protocol: &Protocol, vector: &Vector) -> Vec<String> {
    let (way, bytes) = (vector.need("way"), vector.bytes());
    let mut wrong = Vec::new();
    if way != "decode" {
        let found = written(protocol, vector);
        if found.as_ref() != Ok(&bytes) {
            wrong.push(format!("encodes to {found:02x?}, not {bytes:02x?}"));
        }
    }
    if way == "encode" {
        return wrong;
    }
    match decode(protocol, vector.need("type"), &bytes) {
        Err(error) => wrong.push(format!("does not decode: {error}")),
        Ok(decoded) => {
            if decoded.value != vector.value() {
                wrong.push(format!("decodes to {}", decoded.value));
            }
            if let Some(message) = vector.get("message")
                && decoded.message.as_deref() != Some(message)
            {
                wrong.push(format!("is the message {:?}", decoded.message));
            }
            let notes: Vec<String> = decoded.notes.iter().map(ToString::to_string).collect();
            if notes != vector.all("note") {
                wrong.push(format!("has the notes {notes:?}"));
            }
        }
    }
    wrong
}

/// What is wrong with a vector that must fail.
fn fails(protocol: &Protocol, vector: &Vector) -> Vec<String> {
    let mut wrong = Vec::new();
    let mut expect = |key: &str, found: &str| {
        if vector.need(key) != found {
            wrong.push(format!("fails with the {key} {found:?}"));
        }
    };
    if vector.need("way") == "encode" {
        match written(protocol, vector) {
            Ok(bytes) => wrong.push(format!("encodes to {bytes:02x?}")),
            Err((path, reason)) => {
                expect("path", &path);
                expect("reason", reason);
            }
        }
        return wrong;
    }
    match decode(protocol, vector.need("type"), &vector.bytes()) {
        Ok(decoded) => wrong.push(format!("decodes to {}", decoded.value)),
        Err(error) => {
            expect("path", &error.path);
            expect("at", &format!("{}.{}", error.byte, error.bit));
            expect("reason", decode_kind(&error.reason));
        }
    }
    wrong
}

#[test]
fn every_vector_holds() {
    let mut wrong = Vec::new();
    let (mut good, mut bad) = (0, 0);
    for (protocol, vectors) in conformance() {
        for vector in &vectors {
            let found = if vector.get("vector").is_some() {
                good += 1;
                succeeds(&protocol, vector)
            } else {
                bad += 1;
                fails(&protocol, vector)
            };
            wrong.extend(found.iter().map(|w| format!("{}: {w}", vector.place)));
        }
    }
    println!("{good} vectors that succeed, {bad} that fail");
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    assert!(good > 60 && bad > 30, "only {good} and {bad} vectors");
}
