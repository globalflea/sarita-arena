// Copyright (c) 2026 the Sarita project authors

//! Bytes to values and back, by a checked description ([`decode`], [`encode`]).
//!
//! The value is JSON: structs are objects, arrays are arrays, `bytes` are
//! lower-case hexadecimal digits, named values are their names; constants, spares and derived fields are left out.
//! JSON has no infinities and no NaN: these are the strings `"Infinity"`, `"-Infinity"` and `"NaN"`, and a NaN with
//! other bits than the usual ones is `"NaN:"` and its bits in hexadecimal, so that it encodes back to the same bytes.
//!
//! A `match` is under its own field's name, with the value of the chosen arm. Scaled integers are the scaled numbers,
//! `@digits` are strings of digits. A chain is one object with the fields of the parts that were there, so that these
//! fields also say how many parts there are to write.
//!
//! Counts, lengths and checksums are computed when the value does not give them and written as given when it does, so that a
//! test can send a wrong one; decoding checks them.

mod bits;
mod checksum;
mod decode;
mod encode;
mod error;
mod messages;
mod numbers;
mod path;

use serde_json::Value;

pub use decode::First;
pub use error::{DecodeError, DecodeReason, EncodeError, EncodeReason, Misfit, Note};

use crate::model::{
    Arm, Body, Constant, Field, FieldReference, Member, Pattern, Protocol, TextEncoding, Type,
};

/// The most structs and arrays within each other.
const DEPTH: usize = 64;

const NAN_32: u32 = 0x7fc0_0000;
const NAN_64: u64 = 0x7ff8_0000_0000_0000;

/// A decoded message.
#[derive(Debug, Clone, PartialEq)]
pub struct Decoded {
    /// The value.
    pub value: Value,
    /// The type of message: the one that the first `match` (outside arrays) with a `message` for its arm chose, or
    /// else the decoded type itself when it is a `message`.
    pub message: Option<String>,
    /// What is no mistake, but does not encode back to the same bytes: spares that are not zero, and the like.
    pub notes: Vec<Note>,
}

/// Decodes `bytes`, all of them, as one value of the type `ty`.
///
/// # Errors
/// The first field that does not follow the description.
pub fn decode(protocol: &Protocol, ty: &str, bytes: &[u8]) -> Result<Decoded, DecodeError> {
    let Some(root) = protocol.types.iter().position(|t| t.name == ty) else {
        return Err(no_such_type(ty));
    };
    decode::message(protocol, root, bytes)
}

fn no_such_type(ty: &str) -> DecodeError {
    DecodeError {
        path: String::new(),
        byte: 0,
        bit: 0,
        reason: DecodeReason::NoSuchType(ty.to_owned()),
    }
}

/// Decodes the message of the type `ty` that `bytes`, the start of a stream, begins with: as much as is needed of them, or
/// how many it needs when they are too few. The end is found as `transport: tcp` promises: from the fields before the
/// first one whose size nothing says. An error is found as soon as the bytes that hold it are there.
///
/// # Errors
/// The first field that does not follow the description.
pub fn decode_first(protocol: &Protocol, ty: &str, bytes: &[u8]) -> Result<First, DecodeError> {
    let Some(root) = protocol.types.iter().position(|t| t.name == ty) else {
        return Err(no_such_type(ty));
    };
    decode::first(protocol, root, bytes)
}

/// Encodes `value` as one value of the type `ty`; the fields that decide a `match` must be given.
///
/// # Errors
/// The first field that cannot be written.
pub fn encode(protocol: &Protocol, ty: &str, value: &Value) -> Result<Vec<u8>, EncodeError> {
    encode_with(protocol, ty, None, value)
}

/// As [`encode`], for the message called `message`: a `match` with an arm of that type takes this arm, and the
/// deciding fields that are not given get the values of the arm. Those that are given are written as they are.
///
/// # Errors
/// As [`encode`]; also when nothing in `ty` can be that message.
pub fn encode_as(
    protocol: &Protocol,
    ty: &str,
    message: &str,
    value: &Value,
) -> Result<Vec<u8>, EncodeError> {
    encode_with(protocol, ty, Some(message), value)
}

fn encode_with(
    protocol: &Protocol,
    ty: &str,
    message: Option<&str>,
    value: &Value,
) -> Result<Vec<u8>, EncodeError> {
    let Some(root) = protocol.types.iter().position(|t| t.name == ty) else {
        return Err(EncodeError {
            path: String::new(),
            reason: EncodeReason::NoSuchType(ty.to_owned()),
        });
    };
    if let Some(name) = message
        && protocol.type_named(name).is_none()
    {
        return Err(EncodeError {
            path: String::new(),
            reason: messages::none(protocol, root, name),
        });
    }
    encode::message(protocol, root, message, value)
}

/// The value that `field` shows for the raw value `raw` of an integer or a flag: scaled, as digits, by its name, or as it
/// is; what [`encode`] takes for it.
pub fn shown(field: &Field, raw: i128) -> Value {
    if field.ty == Type::Bool {
        return Value::from(raw != 0);
    }
    if let (Some(digits), Ok(raw)) = (field.digits, u64::try_from(raw)) {
        return Value::from(numbers::digits(digits, raw));
    }
    if let Some(scaling) = numbers::scaling(field) {
        return numbers::scaled(scaling, raw);
    }
    let name = field.enumeration.iter().find(|e| e.value == raw);
    name.map_or_else(|| integer(raw), |e| Value::from(e.name.as_str()))
}

/// The names of the messages that a value of the type `ty` can be, as [`encode_as`] takes them: the arms outside arrays that
/// are a `message`, and `ty` itself when it is one. In the order written.
pub fn messages_in<'a>(protocol: &'a Protocol, ty: &str) -> Vec<&'a str> {
    let root = protocol.types.iter().position(|t| t.name == ty);
    let held = root
        .map(|root| messages::held(protocol, root))
        .unwrap_or_default();
    let named = held.iter().filter(|index| is_message(protocol, **index));
    named
        .filter_map(|index| protocol.types.get(*index).map(|t| t.name.as_str()))
        .collect()
}

/// The size in bits of a value of the type `ty`, when every value has the same.
pub fn size_bits(protocol: &Protocol, ty: &Type) -> Option<u64> {
    fixed_type(protocol, ty)
}

/// The size in bits of a member whose values all have the same.
fn fixed(protocol: &Protocol, member: &Member) -> Option<usize> {
    let bits = match member {
        Member::Field(field) => fixed_type(protocol, &field.ty)?,
        // Slots of no size are flags: the map is all there is.
        Member::Presence(p)
            if !p.extended
                && p.slots
                    .iter()
                    .all(|s| fixed_type(protocol, &s.field.ty) == Some(0)) =>
        {
            p.bits.into()
        }
        Member::Presence(_) => return None,
    };
    usize::try_from(bits).ok()
}

fn fixed_type(protocol: &Protocol, ty: &Type) -> Option<u64> {
    match ty {
        Type::Unsigned(bits) | Type::Signed(bits) | Type::Float(bits) => Some((*bits).into()),
        Type::Bool => Some(1),
        Type::Bytes(length) => length.map(|length| length.saturating_mul(8)),
        Type::Text { length, encoding } => {
            let bits = match encoding {
                TextEncoding::Declared { index, .. } => protocol.encodings.get(*index)?.bits,
                _ => 8,
            };
            Some(length.saturating_mul(bits.into()))
        }
        Type::Array { element, count } => {
            Some(fixed_type(protocol, element)?.saturating_mul((*count)?))
        }
        Type::Named { index, .. } => protocol.types.get(*index)?.size_bits,
        Type::Match { arms, .. } => {
            let mut sizes = arms.iter().map(|arm| fixed_type(protocol, &arm.ty));
            let first = sizes.next()??;
            sizes.all(|size| size == Some(first)).then_some(first)
        }
    }
}

/// Whether an arm is the one for these raw values.
fn holds(arm: &Arm, values: &[i128]) -> bool {
    arm.patterns
        .iter()
        .zip(values)
        .all(|(pattern, value)| match pattern {
            Pattern::Any => true,
            Pattern::Values { from, to } => (from..=to).contains(&value),
        })
}

/// The deciding fields and their raw values, as errors show them.
fn selectors(on: &[FieldReference], values: &[i128]) -> String {
    let each = on.iter().zip(values);
    let each: Vec<String> = each.map(|(f, v)| format!("`{}` is {v}", f.name)).collect();
    each.join(", ")
}

fn is_message(protocol: &Protocol, index: usize) -> bool {
    let body = protocol.types.get(index).map(|t| &t.body);
    matches!(body, Some(Body::Struct { message: true, .. }))
}

/// Whether a field is part of the decoded value.
fn is_given(field: &Field) -> bool {
    field.name.is_some() && field.constant.is_none() && field.derived.is_none()
}

fn size(value: u64) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// A constant as the value that a field without it would have.
pub fn constant(constant: &Constant) -> Value {
    match constant {
        Constant::Integer(value) => integer(*value),
        Constant::Flag(value) => Value::from(*value),
        Constant::Number(ratio) => Value::from(ratio.nearest()),
        Constant::Text(text) => Value::from(text.as_str()),
        Constant::Bytes(bytes) => Value::from(hexadecimal(bytes)),
    }
}

/// An integer of at most 64 bits as JSON.
fn integer(value: i128) -> Value {
    match (u64::try_from(value), i64::try_from(value)) {
        (Ok(value), _) => Value::from(value),
        (_, Ok(value)) => Value::from(value),
        _ => Value::from(value.to_string()), // more than 64 bits: no field has them
    }
}

fn hexadecimal(bytes: &[u8]) -> String {
    let digit = |d: u8| char::from(if d < 10 { b'0' + d } else { b'a' + d - 10 });
    let pairs = bytes.iter().flat_map(|b| [digit(b >> 4), digit(b & 15)]);
    pairs.collect()
}
