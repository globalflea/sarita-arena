// Copyright (c) 2026 the Sarita project authors

//! Helpers: descriptions with the place of the expected mistake marked by `§`.
#![allow(dead_code)] // each test file uses some of them

use sarita_arena_wire::codec::{First, decode, decode_first};
use sarita_arena_wire::model::{Body, Field, Member};
use sarita_arena_wire::{Protocol, parse};

/// A protocol block for one-way messages `M` over UDP, on one line.
pub const UDP: &str =
    "protocol \"p\" { endian: big; bits: msb_first; transport: udp; message: M; }\n";
/// The same over TCP.
pub const TCP: &str =
    "protocol \"p\" { endian: big; bits: msb_first; transport: tcp; message: M; }\n";

/// Takes `bytes`, one valid message, off a stream: every shorter start asks for more, but never for more than there will
/// be, and what follows the message is left alone.
pub fn streams(protocol: &Protocol, ty: &str, bytes: &[u8]) -> Result<(), String> {
    for there in 0..bytes.len() {
        match decode_first(protocol, ty, &bytes[..there]) {
            Ok(First::Partial { needed }) if there < needed && needed <= bytes.len() => {}
            other => {
                return Err(format!(
                    "the first {there} of {} bytes: {other:?}",
                    bytes.len()
                ));
            }
        }
    }
    let whole = decode(protocol, ty, bytes).map_err(|e| e.to_string())?;
    for after in [&[][..], &[0], &[0xff; 9]] {
        let stream = [bytes, after].concat();
        match decode_first(protocol, ty, &stream) {
            Ok(First::Message { decoded, size }) if size == bytes.len() && decoded == whole => {}
            other => return Err(format!("with {} bytes after it: {other:?}", after.len())),
        }
    }
    Ok(())
}

/// The text without its marks, and the line and column of each mark.
pub fn marked(text: &str) -> (String, Vec<(usize, usize)>) {
    let (mut plain, mut places) = (String::new(), Vec::new());
    let (mut line, mut column) = (1, 1);
    for c in text.chars() {
        if c == '§' {
            places.push((line, column));
            continue;
        }
        plain.push(c);
        (line, column) = if c == '\n' {
            (line + 1, 1)
        } else {
            (line, column + 1)
        };
    }
    (plain, places)
}

/// Asserts that the description has exactly one mistake for each mark, there, with these messages.
pub fn fails_with(text: &str, messages: &[&str]) {
    let (plain, places) = marked(text);
    let failure = parse("t.awire", &plain).expect_err(&plain);
    let found: Vec<(usize, usize)> = failure
        .errors()
        .iter()
        .map(|e| (e.line, e.column))
        .collect();
    assert_eq!(found, places, "in:\n{plain}\nfound:\n{failure}");
    assert_eq!(messages.len(), places.len(), "a message for each mark");
    for (error, message) in failure.errors().iter().zip(messages) {
        let whole = error.to_string();
        assert!(whole.contains(message), "'{message}' not in '{whole}'");
    }
}

/// [`fails_with`] for one mistake in the declarations after the block [`UDP`].
pub fn fails(declarations: &str, message: &str) {
    fails_with(&format!("{UDP}{declarations}"), &[message]);
}

/// The model of the declarations after the block [`UDP`]; they must be valid.
pub fn valid(declarations: &str) -> Protocol {
    let text = format!("{UDP}{declarations}");
    parse("t.awire", &text).unwrap_or_else(|failure| panic!("in:\n{text}\nfound:\n{failure}"))
}

/// The field `name` of the type `ty`, also in a presence map or a chain.
pub fn field(protocol: &Protocol, ty: &str, name: &str) -> Field {
    let declared = protocol.type_named(ty).expect("the type");
    let mut fields = Vec::new();
    match &declared.body {
        Body::Chain { parts } => fields.extend(parts.iter().flat_map(|p| p.fields.clone())),
        Body::Struct { members, .. } => {
            for member in members {
                match member {
                    Member::Field(field) => fields.push(field.clone()),
                    Member::Presence(p) => fields.extend(p.slots.iter().map(|s| s.field.clone())),
                }
            }
        }
    }
    let found = fields.into_iter().find(|f| f.name.as_deref() == Some(name));
    found.expect("the field")
}
