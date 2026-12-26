// Copyright (c) 2026 the Sarita project authors

//! Bytes to a value: the members of structs and chains, and what counts, lengths and checksums say of them.

mod extents;
mod optional;
mod stream;
mod values;

pub use self::stream::First;
pub(super) use self::stream::first;

use serde_json::{Map, Value};

use self::stream::Stream;
use super::bits::{Order, get};
use super::error::{DecodeError, DecodeReason, Note};
use super::path::Path;
use super::{DEPTH, Decoded, constant, fixed, holds, is_message, selectors};
use crate::model::{Algorithm, Body, Endian, Field, FieldReference, Member, Protocol, Type};

type Result<T> = std::result::Result<T, DecodeError>;

/// The most structs and arrays without a single bit, beyond one for each bit of the message.
const EMPTY: usize = 1 << 16;

pub(super) fn message(protocol: &Protocol, root: usize, bytes: &[u8]) -> Result<Decoded> {
    let mut decoder = Decoder::new(protocol, bytes);
    let limit = Limit {
        end: bytes.len().saturating_mul(8),
        claim: None,
    };
    let value = decoder.structure(root, limit)?;
    decoder.finish(limit)?;
    let own = protocol
        .types
        .get(root)
        .filter(|_| is_message(protocol, root));
    Ok(Decoded {
        value,
        message: decoder.message.or_else(|| own.map(|t| t.name.clone())),
        notes: decoder.notes,
    })
}

/// The end of the region being read, and the length field that set it.
#[derive(Clone, Copy)]
struct Limit {
    end: usize,
    claim: Option<usize>,
}

/// A count, length or checksum that was read.
struct Claim {
    path: String,
    position: usize,
    stated: u64,
}

struct Decoder<'a> {
    protocol: &'a Protocol,
    bytes: &'a [u8],
    position: usize,
    path: Path<'a>,
    depth: usize,
    /// How many more structs and arrays without a single bit may be read.
    budget: usize,
    claims: Vec<Claim>,
    /// The last array with a count: the claim and where the array ended.
    counted: Option<(usize, usize)>,
    /// The last integer or flag that was read, as it was written.
    raw: i128,
    /// How many arrays are around what is read.
    arrays: usize,
    /// The first message that a `match` outside arrays chose.
    message: Option<String>,
    notes: Vec<Note>,
    /// Set while the end of the message is still to be found.
    stream: Option<Stream>,
}

/// What the members of a struct read so far say about it.
#[derive(Default)]
struct Seen {
    /// Where each member starts and ends.
    places: Vec<(usize, usize)>,
    /// The raw value of each member that is an integer or a flag.
    raws: Vec<Option<i128>>,
    /// An array's member and its claim.
    counts: Vec<(usize, usize)>,
    /// The first and last member of a length, and its claim.
    ranges: Vec<(usize, usize, usize)>,
    /// The claim of a checksum, and the first and last member it covers.
    sums: Vec<(usize, Algorithm, usize, usize)>,
}

impl<'a> Decoder<'a> {
    fn new(protocol: &'a Protocol, bytes: &'a [u8]) -> Self {
        Decoder {
            protocol,
            bytes,
            position: 0,
            path: Path::default(),
            depth: 0,
            budget: bytes.len().saturating_mul(8).saturating_add(EMPTY),
            claims: Vec::new(),
            counted: None,
            raw: 0,
            arrays: 0,
            message: None,
            notes: Vec::new(),
            stream: None,
        }
    }

    /// The whole message has been read.
    fn finish(&self, limit: Limit) -> Result<()> {
        let left = limit.end - self.position;
        if left == 0 {
            return Ok(());
        }
        if !self.position.is_multiple_of(8) {
            return Err(self.fail(self.position, DecodeReason::NotWhole));
        }
        if let Some((claim, end)) = self.counted
            && end == self.position
        {
            let problem = format!("{} bytes follow the last one", left / 8);
            return Err(self.miscounted(claim, problem));
        }
        Err(self.fail(self.position, DecodeReason::Trailing(left / 8)))
    }

    fn structure(&mut self, index: usize, limit: Limit) -> Result<Value> {
        self.enter()?;
        let start = self.position;
        let mut object = Map::new();
        match self.protocol.types.get(index).map(|t| &t.body) {
            Some(Body::Struct { members, .. }) => self.members(members, limit, &mut object)?,
            Some(Body::Chain { parts }) => self.chain(parts, limit, &mut object)?,
            None => {} // the model names only types it has
        }
        self.leave(start)?;
        Ok(Value::Object(object))
    }

    fn members(
        &mut self,
        members: &'a [Member],
        limit: Limit,
        object: &mut Map<String, Value>,
    ) -> Result<()> {
        let start = self.position;
        let mut seen = Seen::default();
        let mut bounds: Vec<(usize, Limit)> = Vec::new(); // the last member and where it ends
        let mut whole = limit;
        for (at, member) in members.iter().enumerate() {
            for &(_, last, claim) in seen.ranges.iter().filter(|r| r.0 == at) {
                let bound = self.bound(claim, self.position, around(whole, &bounds, last))?;
                self.arrived(bound.end)?;
                bounds.push((last, bound));
            }
            let mut limit = innermost(whole, &bounds);
            let from = self.position;
            seen.raws.push(None);
            match member {
                Member::Presence(presence) => {
                    limit.end = self.before(members, at, &bounds, limit);
                    self.presence(presence, limit, object)?;
                }
                Member::Field(field) => {
                    self.path.field(field.name.as_deref());
                    if let Some(derived) = &field.derived {
                        let claim = self.claim(field, limit)?;
                        self.derived(derived, claim, start, &mut whole, &mut seen)?;
                        // A range that begins with this length, or before it, has begun already.
                        if let Some(&(first, last, measured)) = seen.ranges.last()
                            && measured == claim
                            && first <= at
                        {
                            let begin = seen.places.get(first).map_or(from, |p| p.0);
                            let bound = self.bound(claim, begin, around(whole, &bounds, last))?;
                            self.arrived(bound.end)?;
                            bounds.push((last, bound));
                        }
                    } else {
                        limit.end = self.before(members, at, &bounds, limit);
                        let count = seen.counts.iter().find(|c| c.0 == at).map(|c| c.1);
                        self.field(field, count, &seen.raws, limit, object)?;
                    }
                    self.path.leave();
                    if let Some(raw) = seen.raws.last_mut() {
                        *raw = Some(self.raw);
                    }
                }
            }
            seen.places.push((from, self.position));
            while let Some(done) = bounds.iter().position(|b| b.0 == at) {
                let (_, bound) = bounds.remove(done);
                self.reached(bound)?;
            }
        }
        if whole.claim != limit.claim {
            self.reached(whole)?;
        }
        self.checksums(&seen)
    }

    /// The end of what a member may take: that of its region less the fields of fixed size after it; of several
    /// regions around it, the nearest such end.
    fn before(
        &self,
        members: &[Member],
        at: usize,
        bounds: &[(usize, Limit)],
        limit: Limit,
    ) -> usize {
        let open = members
            .get(at)
            .is_some_and(|m| fixed(self.protocol, m).is_none());
        if !open {
            return limit.end;
        }
        let less = |end: usize, last: usize| {
            let after = members.iter().take(last).skip(at + 1);
            // Something without a fixed size comes after what ends by itself only.
            let after = after
                .map(|m| fixed(self.protocol, m))
                .sum::<Option<usize>>();
            end.saturating_sub(after.unwrap_or(0))
        };
        let ends = bounds.iter().map(|(last, bound)| less(bound.end, last + 1));
        let end = ends.min().unwrap_or_else(|| less(limit.end, members.len()));
        // The whole struct may end before a region that began earlier says.
        end.min(limit.end).max(self.position)
    }

    /// A field that is not computed: its value goes into the object unless it is a constant or a spare.
    fn field(
        &mut self,
        field: &'a Field,
        count: Option<usize>,
        raws: &[Option<i128>],
        limit: Limit,
        object: &mut Map<String, Value>,
    ) -> Result<()> {
        let position = self.position;
        let ty = self.chosen(&field.ty, raws)?;
        let value = self.ty(ty, field, count, limit)?;
        if let Some(expected) = &field.constant {
            self.constant(field, position, &constant(expected), &value)?;
        } else if let Some(name) = &field.name {
            object.insert(name.clone(), value);
        } else if !blank(&value) {
            let text = format!("a spare is not zero: {value}");
            self.note(position, text);
        }
        Ok(())
    }

    /// The type itself, or that of the arm which the fields before it choose.
    fn chosen(&mut self, ty: &'a Type, raws: &[Option<i128>]) -> Result<&'a Type> {
        let Type::Match { on, arms } = ty else {
            return Ok(ty);
        };
        let raw = |f: &FieldReference| raws.get(f.member).copied().flatten().unwrap_or(0);
        let values: Vec<i128> = on.iter().map(raw).collect();
        let Some(arm) = arms.iter().find(|a| holds(a, &values)) else {
            let reason = DecodeReason::NoArm(selectors(on, &values));
            return Err(self.fail(self.position, reason));
        };
        if self.message.is_none()
            && self.arrays == 0
            && let Type::Named { index, name } = &arm.ty
            && is_message(self.protocol, *index)
        {
            self.message = Some(name.clone());
        }
        Ok(&arm.ty)
    }

    /// Something to know about the message that is no mistake.
    fn note(&mut self, position: usize, text: String) {
        self.notes.push(Note {
            path: self.path.text(),
            byte: position / 8,
            bit: position % 8,
            text,
        });
    }

    fn order(&self, endian: Option<Endian>) -> Order {
        Order {
            bits: self.protocol.bits,
            endian: endian.unwrap_or(self.protocol.endian),
        }
    }

    fn number(&mut self, width: u32, endian: Option<Endian>, limit: Limit) -> Result<u64> {
        let position = self.advance(width as usize, limit)?;
        Ok(get(self.bytes, self.order(endian), position, width))
    }

    fn octets(&mut self, length: usize, limit: Limit) -> Result<Vec<u8>> {
        let start = self.advance(length.saturating_mul(8), limit)?;
        let order = self.order(None);
        let octet = |index| get(self.bytes, order, start + index * 8, 8) as u8;
        Ok((0..length).map(octet).collect())
    }

    /// Moves past `bits` bits; gives where they start.
    fn advance(&mut self, bits: usize, limit: Limit) -> Result<usize> {
        let position = self.position;
        let left = limit.end - position;
        if bits <= left {
            self.arrived(position.saturating_add(bits))?;
            self.position += bits;
            return Ok(position);
        }
        Err(match limit.claim {
            Some(claim) => {
                let problem = format!("`{}` does not fit in them", self.path.text());
                self.mismeasured(claim, problem)
            }
            None => self.fail(position, DecodeReason::RanOut { needed: bits, left }),
        })
    }

    fn enter(&mut self) -> Result<()> {
        self.depth += 1;
        if self.depth > DEPTH {
            let reason = DecodeReason::TooLarge("structs and arrays are nested too deeply");
            return Err(self.fail(self.position, reason));
        }
        Ok(())
    }

    /// Ends a struct or array that began at `start`. Those without a bit are counted: a few bytes could otherwise ask
    /// for any number of them.
    fn leave(&mut self, start: usize) -> Result<()> {
        self.depth -= 1;
        if self.position == start {
            let Some(budget) = self.budget.checked_sub(1) else {
                let reason = DecodeReason::TooLarge("too many values without a single bit");
                return Err(self.fail(start, reason));
            };
            self.budget = budget;
        }
        Ok(())
    }

    fn fail(&self, position: usize, reason: DecodeReason) -> DecodeError {
        error(self.path.text(), position, reason)
    }

    fn mismeasured(&self, claim: usize, problem: String) -> DecodeError {
        self.disagrees(claim, |stated| DecodeReason::Length { stated, problem })
    }

    fn miscounted(&self, claim: usize, problem: String) -> DecodeError {
        self.disagrees(claim, |stated| DecodeReason::Count { stated, problem })
    }

    /// An error at the count or length field itself.
    fn disagrees(&self, claim: usize, reason: impl FnOnce(u64) -> DecodeReason) -> DecodeError {
        match self.claims.get(claim) {
            Some(claim) => error(claim.path.clone(), claim.position, reason(claim.stated)),
            None => self.fail(self.position, reason(0)),
        }
    }
}

fn error(path: String, position: usize, reason: DecodeReason) -> DecodeError {
    DecodeError {
        path,
        byte: position / 8,
        bit: position % 8,
        reason,
    }
}

/// The nearest end; among equal ones the innermost.
fn innermost(whole: Limit, bounds: &[(usize, Limit)]) -> Limit {
    around(whole, bounds, 0)
}

/// The nearest end that a region up to the member `last` must keep to: regions that end before that member do not hold it.
fn around(whole: Limit, bounds: &[(usize, Limit)], last: usize) -> Limit {
    let holding = bounds.iter().filter(|b| b.0 >= last);
    let nearer = |a: Limit, b: &(usize, Limit)| if b.1.end <= a.end { b.1 } else { a };
    holding.fold(whole, nearer)
}

/// Whether the value of a spare is zero.
fn blank(value: &Value) -> bool {
    match value {
        Value::Bool(set) => !set,
        Value::String(digits) => digits.bytes().all(|b| b == b'0'),
        other => other.as_u64() == Some(0),
    }
}

/// A number of bits in bytes, as text.
fn measure(bits: usize) -> String {
    match bits % 8 {
        0 => format!("{} bytes", bits / 8),
        rest => format!("{} bytes and {rest} bits", bits / 8),
    }
}
