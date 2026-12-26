// Copyright (c) 2026 the Sarita project authors

//! A value to bytes: the members of structs and chains, and the counts, lengths and checksums of them.

mod choices;
mod values;

use serde_json::{Map, Value};

use self::choices::Choices;
use super::bits::{Order, octets, put, reach};
use super::checksum::checksum;
use super::error::{EncodeError, EncodeReason};
use super::path::Path;
use super::{DEPTH, constant, is_given, messages, size};
use crate::model::{
    Algorithm, Body, Derived, Endian, Field, Member, Part, Presence, Protocol, Region, Slot, Type,
};

type Result<T> = std::result::Result<T, EncodeError>;

pub(super) fn message<'a>(
    protocol: &'a Protocol,
    root: usize,
    message: Option<&'a str>,
    value: &Value,
) -> Result<Vec<u8>> {
    let mut encoder = Encoder::new(protocol, 0);
    encoder.message = message;
    encoder.structure(root, value)?;
    if let Some(name) = message
        && !encoder.used
        && protocol.types.get(root).is_none_or(|t| t.name != name)
    {
        return Err(encoder.fail(messages::none(protocol, root, name)));
    }
    if !encoder.position.is_multiple_of(8) {
        return Err(encoder.fail(EncodeReason::NotWhole));
    }
    let end = encoder.position;
    for length in std::mem::take(&mut encoder.rests) {
        let after = length.position + length.width as usize;
        encoder.length(&length, after, end)?;
    }
    encoder.checksums();
    Ok(encoder.bytes)
}

/// The bytes of one field's value that starts at bit `offset`.
pub(super) fn field_at(
    protocol: &Protocol,
    field: &Field,
    value: &Value,
    offset: usize,
) -> Result<Vec<u8>> {
    let mut encoder = Encoder::new(protocol, offset);
    encoder.ty(&field.ty, field, value)?;
    Ok(encoder.bytes)
}

/// A length (or checksum) field that is written once what it measures has been.
struct Length {
    path: String,
    position: usize,
    width: u32,
    endian: Option<Endian>,
}

/// A checksum that is written once everything else has been.
struct Sum {
    place: Length,
    algorithm: Algorithm,
    from: usize,
    to: usize,
}

struct Encoder<'a> {
    protocol: &'a Protocol,
    bytes: Vec<u8>,
    position: usize,
    path: Path<'a>,
    depth: usize,
    /// The lengths of everything up to the end of the message.
    rests: Vec<Length>,
    sums: Vec<Sum>,
    /// The message that the caller named, and whether an arm was chosen by it.
    message: Option<&'a str>,
    used: bool,
    /// How many arrays are around what is written.
    arrays: usize,
}

impl<'a> Encoder<'a> {
    fn new(protocol: &'a Protocol, position: usize) -> Self {
        Encoder {
            protocol,
            bytes: Vec::new(),
            position,
            path: Path::default(),
            depth: 0,
            rests: Vec::new(),
            sums: Vec::new(),
            message: None,
            used: false,
            arrays: 0,
        }
    }

    fn structure(&mut self, index: usize, value: &Value) -> Result<()> {
        self.enter()?;
        let Value::Object(object) = value else {
            return Err(self.wrong("an object", value));
        };
        match self.protocol.types.get(index).map(|t| &t.body) {
            Some(Body::Struct { members, .. }) => self.members(members, object)?,
            Some(Body::Chain { parts }) => self.chain(parts, object)?,
            None => {} // the model names only types it has
        }
        self.depth -= 1;
        Ok(())
    }

    fn members(&mut self, members: &'a [Member], object: &Map<String, Value>) -> Result<()> {
        let start = self.position;
        self.names(members.iter().flat_map(fields), object)?;
        let choices = self.choices(members, object)?;
        let mut places = Vec::with_capacity(members.len()); // where each member starts and ends
        let mut lengths = Vec::new();
        let mut sums = Vec::new();
        for (at, member) in members.iter().enumerate() {
            let from = self.position;
            match member {
                Member::Presence(presence) => self.presence(presence, object)?,
                Member::Field(field) => {
                    self.path.field(field.name.as_deref());
                    let given = field.name.as_ref().and_then(|name| object.get(name));
                    match (&field.derived, given) {
                        (Some(Derived::Count { of }), None) => {
                            // Without an array, the array's own error follows.
                            let count = Value::from(count(object, &of.name));
                            self.ty(&field.ty, field, &count)?;
                        }
                        (Some(Derived::Length { of }), None) => {
                            let length = self.later(field);
                            match of {
                                Region::Rest => self.rests.push(length),
                                _ => lengths.push((length, of)),
                            }
                        }
                        (Some(Derived::Checksum { algorithm, of }), None) => {
                            sums.push((self.later(field), *algorithm, of));
                        }
                        (_, None) if choices.derived.contains_key(&at) => {
                            let raw = choices.derived.get(&at).copied().unwrap_or(0);
                            let bits = raw as u64; // the low bits of the two's complement
                            self.put(width(&field.ty), field.endian, bits);
                        }
                        (_, given) => self.field(field, given, &choices)?,
                    }
                    self.path.leave();
                }
            }
            places.push((from, self.position));
        }
        let end = self.position;
        let region = |of: &Region| match of {
            Region::Fields { from, to } => (
                places.get(from.member).map_or(start, |p| p.0),
                places.get(to.member).map_or(start, |p| p.1),
            ),
            _ => (start, end),
        };
        for (length, of) in lengths {
            let (from, to) = region(of);
            self.length(&length, from, to)?;
        }
        let sums = sums.into_iter().map(|(place, algorithm, of)| {
            let (from, to) = region(of);
            Sum {
                place,
                algorithm,
                from,
                to,
            }
        });
        self.in_order(sums.collect());
        Ok(())
    }

    /// Checks that every name given is a field's.
    fn names<'f>(
        &self,
        fields: impl Iterator<Item = &'f Field>,
        object: &Map<String, Value>,
    ) -> Result<()> {
        let known: Vec<&String> = fields.filter_map(|f| f.name.as_ref()).collect();
        match object.keys().find(|name| !known.contains(name)) {
            None => Ok(()),
            Some(name) => Err(EncodeError {
                path: self.path.text_with(name),
                reason: EncodeReason::NoSuchField,
            }),
        }
    }

    /// A presence map, as short as it can be, and the optional fields that are given.
    fn presence(&mut self, presence: &'a Presence, object: &Map<String, Value>) -> Result<()> {
        let given = |s: &&Slot| {
            s.field
                .name
                .as_ref()
                .is_some_and(|n| object.contains_key(n))
        };
        let present: Vec<&Slot> = presence.slots.iter().filter(given).collect();
        let last = present.last().map_or(0, |s| s.slot);
        let groups = if presence.extended {
            last.div_ceil(presence.bits).max(1)
        } else {
            1
        };
        for group in 0..groups {
            for bit in 1..=presence.bits {
                let slot = group * presence.bits + bit;
                let set = present.iter().any(|s| s.slot == slot);
                self.put(1, None, set.into());
            }
            if presence.extended {
                self.put(1, None, (group + 1 < groups).into());
            }
        }
        for slot in present {
            let given = slot.field.name.as_ref().and_then(|name| object.get(name));
            self.path.field(slot.field.name.as_deref());
            self.field(&slot.field, given, &Choices::default())?;
            self.path.leave();
        }
        Ok(())
    }

    /// The parts of a chain, up to the last one of which a field is given; the first is always there.
    fn chain(&mut self, parts: &'a [Part], object: &Map<String, Value>) -> Result<()> {
        self.names(parts.iter().flat_map(|p| &p.fields), object)?;
        let given =
            |f: &Field| is_given(f) && f.name.as_ref().is_some_and(|n| object.contains_key(n));
        let last = parts.iter().rposition(|p| p.fields.iter().any(given));
        let last = last.unwrap_or(0);
        for (at, part) in parts.iter().enumerate().take(last + 1) {
            for field in &part.fields {
                let given = field.name.as_ref().and_then(|name| object.get(name));
                self.path.field(field.name.as_deref());
                self.field(field, given, &Choices::default())?;
                self.path.leave();
            }
            self.put(1, None, (at < last).into());
        }
        Ok(())
    }

    /// A field that is not computed: a constant, a spare or a given value.
    fn field(
        &mut self,
        field: &'a Field,
        given: Option<&Value>,
        choices: &Choices<'a>,
    ) -> Result<()> {
        if let Some(value) = &field.constant {
            let value = constant(value);
            if let Some(given) = given {
                let offset = self.position % 8;
                let bytes = |value| field_at(self.protocol, field, value, offset);
                if bytes(given).ok() != bytes(&value).ok() {
                    return Err(self.fail(EncodeReason::Constant(value.to_string())));
                }
            }
            return self.ty(&field.ty, field, &value);
        }
        if field.name.is_none() {
            self.position += match field.ty {
                Type::Unsigned(width) => width as usize,
                Type::Bytes(length) => size(length.unwrap_or(0)).saturating_mul(8),
                _ => 1, // the model has no other spares than these and `bool`
            };
            reach(&mut self.bytes, self.position);
            return Ok(());
        }
        let given = given.ok_or_else(|| self.fail(EncodeReason::Missing))?;
        let name = field.name.as_deref().unwrap_or_default();
        let ty = choices.arms.get(name).copied().unwrap_or(&field.ty);
        self.ty(ty, field, given)
    }

    /// Leaves room for a length.
    fn later(&mut self, field: &Field) -> Length {
        let width = width(&field.ty);
        let length = Length {
            path: self.path.text(),
            position: self.position,
            width,
            endian: field.endian,
        };
        self.put(width, field.endian, 0);
        length
    }

    /// Writes the length of what lies between two positions into the room left for it.
    fn length(&mut self, length: &Length, from: usize, to: usize) -> Result<()> {
        let bits = to.saturating_sub(from);
        if !bits.is_multiple_of(8) {
            return Err(EncodeError {
                path: length.path.clone(),
                reason: EncodeReason::NotWhole,
            });
        }
        let value = (bits / 8) as u64;
        if length.width < 64 && value >> length.width != 0 {
            return Err(EncodeError {
                path: length.path.clone(),
                reason: EncodeReason::DoesNotFit {
                    value: value.to_string(),
                    ty: format!("u{}", length.width),
                },
            });
        }
        let order = self.order(length.endian);
        put(&mut self.bytes, order, length.position, length.width, value);
        Ok(())
    }

    /// Puts the checksums of one struct in line: one that covers another after that other. Those of the structs inside
    /// are in the line already.
    fn in_order(&mut self, mut left: Vec<Sum>) {
        while !left.is_empty() {
            let covers = |a: &Sum| {
                let mut places = left.iter().map(|b| b.place.position);
                places.any(|p| (a.from..a.to).contains(&p))
            };
            // The model has none that cover each other, so there is always one.
            let next = left.iter().position(|sum| !covers(sum)).unwrap_or(0);
            self.sums.push(left.remove(next));
        }
    }

    /// Writes the checksums.
    fn checksums(&mut self) {
        for sum in std::mem::take(&mut self.sums) {
            let covered = octets(&self.bytes, self.order(None), sum.from, sum.to);
            let value = checksum(sum.algorithm, &covered).unwrap_or(0);
            let order = self.order(sum.place.endian);
            put(
                &mut self.bytes,
                order,
                sum.place.position,
                sum.place.width,
                value,
            );
        }
    }

    fn order(&self, endian: Option<Endian>) -> Order {
        Order {
            bits: self.protocol.bits,
            endian: endian.unwrap_or(self.protocol.endian),
        }
    }

    fn put(&mut self, width: u32, endian: Option<Endian>, value: u64) {
        let order = self.order(endian);
        put(&mut self.bytes, order, self.position, width, value);
        self.position += width as usize;
    }

    fn enter(&mut self) -> Result<()> {
        self.depth += 1;
        if self.depth > DEPTH {
            let reason = EncodeReason::TooLarge("structs and arrays are nested too deeply");
            return Err(self.fail(reason));
        }
        Ok(())
    }

    fn fail(&self, reason: EncodeReason) -> EncodeError {
        EncodeError {
            path: self.path.text(),
            reason,
        }
    }

    fn wrong(&self, expected: &'static str, found: &Value) -> EncodeError {
        let found = match found {
            Value::Null => "null",
            Value::Bool(_) => "true or false",
            Value::Number(_) => "a number",
            Value::String(_) => "a string",
            Value::Array(_) => "an array",
            Value::Object(_) => "an object",
        };
        self.fail(EncodeReason::WrongKind { expected, found })
    }
}

/// The fields of a member: itself, or the optional ones.
fn fields(member: &Member) -> Box<dyn Iterator<Item = &Field> + '_> {
    match member {
        Member::Field(field) => Box::new(std::iter::once(field)),
        Member::Presence(presence) => Box::new(presence.slots.iter().map(|s| &s.field)),
    }
}

/// How many elements an array of the object has.
fn count(object: &Map<String, Value>, name: &str) -> usize {
    let array = object.get(name).and_then(Value::as_array);
    array.map_or(0, Vec::len)
}

/// The width of a derived or deciding field, which is an integer or a flag.
fn width(ty: &Type) -> u32 {
    match ty {
        Type::Unsigned(width) | Type::Signed(width) => *width,
        _ => 1,
    }
}
