// Copyright (c) 2026 the Sarita project authors

//! `wire check <file.awire> [--json]` (experimental): checks a description of a binary message format and the files
//! it imports, and prints a summary (or the checked model as JSON), or every mistake with a caret under it.
//!
//! Exit codes: 0 valid, 1 the description has mistakes, 2 it cannot be read, or bad usage.
//!
//! `wire decode <file.awire> <type> <hex>` and `wire encode <file.awire> <type> <json> [--message NAME]` (experimental): one message
//! by a description, from bytes to JSON and back. Exit codes: 0 done, 1 the message or value does not follow the
//! description, 2 the description cannot be used, or bad usage.

use std::path::Path;

use sarita_arena_wire::codec::{self, DecodeReason, EncodeReason};
use sarita_arena_wire::model::{BitOrder, Body, Endian, Exchange, Transport};
use sarita_arena_wire::{Failure, Protocol, load};

use crate::args::{Parsed, Spec, UsageError, parse};
use crate::out::{err, out};
use crate::{EXIT_ERROR, EXIT_FAILED, EXIT_PASSED};

const CHECK: Spec = Spec {
    command: "wire check",
    values: &[],
    flags: &["--json"],
};

const DECODE: Spec = Spec {
    command: "wire decode",
    values: &[],
    flags: &[],
};
const ENCODE: Spec = Spec {
    command: "wire encode",
    values: &["--message"],
    flags: &[],
};

const USAGE: &str = "Usage:
  sarita-arena-runner wire check <file.awire> [--json]
  sarita-arena-runner wire decode <file.awire> <type> <hex>
  sarita-arena-runner wire encode <file.awire> <type> <json> [--message NAME]
Checks a description of a binary message format (experimental); --json prints the checked model. 'decode' and 'encode'
turn one message of a type into JSON and back; --message names the message that a 'match' is to hold.";

/// Runs `wire <args>`.
///
/// # Errors
/// An option the subcommand does not take, or not exactly one file.
pub fn run(args: &[String]) -> Result<u8, UsageError> {
    match args.split_first() {
        Some((sub, rest)) if sub == "check" => {
            let parsed = parse(&CHECK, rest)?;
            let file = parsed.single(CHECK.command, "a description (.awire)")?;
            Ok(check(file, &parsed))
        }
        Some((sub, rest)) if sub == "decode" => {
            let parsed = parse(&DECODE, rest)?;
            let [file, ty, digits] = three(&parsed, &DECODE, "the bytes in hexadecimal")?;
            let Some(bytes) = bytes(digits) else {
                let message = format!("not pairs of hexadecimal digits: '{digits}'");
                return Err(UsageError::Arguments(message));
            };
            Ok(decode(file, ty, &bytes))
        }
        Some((sub, rest)) if sub == "encode" => {
            let parsed = parse(&ENCODE, rest)?;
            let [file, ty, text] = three(&parsed, &ENCODE, "the value as JSON")?;
            let value = serde_json::from_str(text)
                .map_err(|error| UsageError::Arguments(format!("not JSON: {error}")))?;
            Ok(encode(file, ty, parsed.value("--message"), &value))
        }
        _ => {
            out(USAGE);
            Ok(EXIT_ERROR)
        }
    }
}

/// The description, the type and the message.
fn three<'a>(parsed: &'a Parsed, spec: &Spec, message: &str) -> Result<[&'a str; 3], UsageError> {
    match parsed.positional.as_slice() {
        [file, ty, last] => Ok([file, ty, last]),
        _ => Err(UsageError::Arguments(format!(
            "'{}' takes a description (.awire), a type and {message}",
            spec.command
        ))),
    }
}

/// Pairs of hexadecimal digits, with or without spaces between them.
fn bytes(text: &str) -> Option<Vec<u8>> {
    let digits: Option<Vec<u32>> = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_digit(16))
        .collect();
    let digits = digits?;
    let (pairs, rest) = digits.as_chunks::<2>();
    let pair = |[high, low]: &[u32; 2]| u8::try_from((high << 4) | low).ok();
    rest.is_empty().then(|| pairs.iter().map(pair).collect())?
}

fn decode(file: &str, ty: &str, bytes: &[u8]) -> u8 {
    let protocol = match load(Path::new(file)) {
        Ok(protocol) => protocol,
        Err(failure) => {
            refused(file, &failure);
            return EXIT_ERROR;
        }
    };
    match codec::decode(&protocol, ty, bytes) {
        Ok(decoded) => {
            out(&serde_json::to_string_pretty(&decoded.value).unwrap_or_default());
            if let Some(message) = decoded.message.filter(|m| m != ty) {
                err(&format!("message: {message}"));
            }
            for note in &decoded.notes {
                err(&format!("note: {note}"));
            }
            EXIT_PASSED
        }
        Err(error) => {
            let reason = &error.reason;
            err(&match reason {
                DecodeReason::NoSuchType(_) => format!("❌ {reason}"),
                _ => format!("❌ {error}"),
            });
            match reason {
                DecodeReason::NoSuchType(_) => EXIT_ERROR,
                _ => EXIT_FAILED,
            }
        }
    }
}

fn encode(file: &str, ty: &str, message: Option<&str>, value: &serde_json::Value) -> u8 {
    let protocol = match load(Path::new(file)) {
        Ok(protocol) => protocol,
        Err(failure) => {
            refused(file, &failure);
            return EXIT_ERROR;
        }
    };
    let encoded = match message {
        Some(message) => codec::encode_as(&protocol, ty, message, value),
        None => codec::encode(&protocol, ty, value),
    };
    match encoded {
        Ok(bytes) => {
            let digits: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
            out(&digits.concat());
            EXIT_PASSED
        }
        Err(error) => {
            err(&format!("❌ {error}"));
            match error.reason {
                EncodeReason::NoSuchType(_) | EncodeReason::NoSuchMessage { .. } => EXIT_ERROR,
                _ => EXIT_FAILED,
            }
        }
    }
}

fn check(file: &str, parsed: &Parsed) -> u8 {
    match load(Path::new(file)) {
        Ok(protocol) if parsed.flag("--json") => {
            out(&serde_json::to_string_pretty(&protocol.to_json()).unwrap_or_default());
            EXIT_PASSED
        }
        Ok(protocol) => {
            out(&summary(file, &protocol));
            EXIT_PASSED
        }
        Err(failure) => refused(file, &failure),
    }
}

/// Shows why a description cannot be used; gives the exit code of `wire check`.
fn refused(file: &str, failure: &Failure) -> u8 {
    err(&failure.report(file));
    match failure {
        Failure::Unreadable { .. } => EXIT_ERROR,
        Failure::Invalid { .. } => EXIT_FAILED,
    }
}

fn summary(file: &str, protocol: &Protocol) -> String {
    let transport = match protocol.transport {
        Transport::Tcp => "tcp",
        Transport::Udp => "udp",
    };
    let endian = match protocol.endian {
        Endian::Big => "big-endian",
        Endian::Little => "little-endian",
    };
    let bits = match protocol.bits {
        BitOrder::MsbFirst => "most significant bit first",
        BitOrder::LsbFirst => "least significant bit first",
    };
    let exchange = match &protocol.exchange {
        Exchange::RequestResponse {
            request,
            response,
            pair_by,
        } => {
            let paired = pair_by
                .as_ref()
                .map(|field| format!(", paired by '{field}'"))
                .unwrap_or_default();
            format!("request {request}, response {response}{paired}")
        }
        Exchange::Message { message, repeated } => {
            let several = if *repeated {
                " (one or more in a datagram)"
            } else {
                ""
            };
            format!("one way, {message}{several}")
        }
    };
    let messages: Vec<&str> = protocol
        .types
        .iter()
        .filter(|t| matches!(t.body, Body::Struct { message: true, .. }))
        .map(|t| t.name.as_str())
        .collect();
    let messages = if messages.is_empty() {
        "none".to_owned()
    } else {
        messages.join(", ")
    };
    format!(
        "✅ '{file}' is valid\n   protocol:  {}\n   transport: {transport}, {endian}, {bits}\n   exchange:  {exchange}\n   messages:  {messages}\n   types:     {}, text encodings: {}, files: {}",
        protocol.name,
        protocol.types.len(),
        protocol.encodings.len(),
        protocol.files.len(),
    )
}
