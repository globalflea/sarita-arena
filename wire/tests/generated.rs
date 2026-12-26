// Copyright (c) 2026 the Sarita project authors

//! Generated descriptions with generated values: the codec against a second writer (this file and `common/naive.rs`) that
//! works on lists of bits and shares nothing with it. Always the same cases: the seeds are fixed. A failure prints the
//! description, the value and the bytes, ready to become a vector of `tests/conformance`. `WIRE_GENERATED=100000` in the
//! environment tries that many descriptions instead.

mod common;
#[path = "common/naive.rs"]
mod naive;
#[path = "common/vectors.rs"]
mod vectors;

use std::collections::HashMap;
use std::fmt::Write;

use naive::{ORDERS, checksum, legal, number, pack};
use sarita_arena_wire::codec::{decode, encode};
use sarita_arena_wire::{Protocol, parse};
use serde_json::{Map, Value, json};
use vectors::{Outcome, holds};

const SUMS: [(&str, u32); 7] = [
    ("crc16_modbus", 16),
    ("crc16_ccitt_false", 16),
    ("crc16_xmodem", 16),
    ("crc32", 32),
    ("crc32c", 32),
    ("sum8", 8),
    ("xor8", 8),
];
/// Numerator and denominator of a scale and of an offset.
const SCALES: [(i128, i128, i128, i128); 5] = [
    (1, 128, 0, 1),
    (1, 10, -40, 1),
    (-3, 1, 7, 1),
    (-5, 2, 1, 2),
    (7, 3, 0, 1),
];

struct Random(u64);

impl Random {
    fn word(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let value = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D);
        value ^ (value >> 31)
    }
    fn below(&mut self, most: usize) -> usize {
        (self.word() % most as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    /// A raw value, often an extreme one.
    fn raw(&mut self, width: u32) -> u64 {
        let all = u64::MAX >> (64 - width);
        match self.below(6) {
            0 => 0,
            1 => all,
            2 => 1 << (width - 1),
            _ => self.word() & all,
        }
    }
}

#[derive(Clone)]
enum Ty {
    Int(u32, bool),
    Bool,
    Float(u32),
    Bytes(usize),
    Ascii(usize),
    /// Characters of six bits.
    Six(usize),
    Utf8(usize),
    Array(Box<Ty>, usize),
    /// A struct or chain, by its index.
    Named(usize),
}

enum Show {
    Plain,
    /// Values with the names `v0`, `v1`, …
    Names(Vec<i128>),
    Scale((i128, i128, i128, i128)),
    Digits(&'static str, u32),
}

enum Over {
    Itself,
    Rest,
    Range(String, String),
}

enum Kind {
    Value(Ty, Show),
    Constant(u32, i128),
    Spare(Ty),
    Count(u32, String),
    Length(u32, Over),
    Sum(usize, String, String),
    /// `[T]`, whose count or end something else gives.
    Items(Ty),
    /// `bytes`.
    Open,
    Map(&'static str, Vec<(usize, String, Ty)>),
    Choice(String, Vec<(u64, u64, Ty)>, Option<Ty>),
}

struct Member {
    name: String,
    kind: Kind,
    endian: Option<&'static str>,
}

enum Declared {
    Struct(Vec<Member>),
    Chain(Vec<Vec<(String, u32)>>),
}

struct Maker {
    random: Random,
    endian: &'static str,
    bits: &'static str,
    names: usize,
    types: Vec<Declared>,
}

impl Maker {
    fn name(&mut self) -> String {
        self.names += 1;
        format!("f{}", self.names)
    }

    fn member(&mut self, kind: Kind) -> Member {
        let width = match &kind {
            Kind::Value(Ty::Int(width, _) | Ty::Float(width), _)
            | Kind::Constant(width, _)
            | Kind::Count(width, _)
            | Kind::Length(width, _) => *width,
            Kind::Sum(which, ..) => SUMS[*which].1,
            _ => 0,
        };
        let own = width >= 16 && width.is_multiple_of(8) && self.random.chance(40);
        Member {
            name: self.name(),
            kind,
            endian: own.then(|| ["big", "little"][self.random.below(2)]),
        }
    }

    fn integer(&mut self, width: u32) -> Kind {
        let signed = self.random.chance(50);
        let lowest = if signed { -(1i128 << (width - 1)) } else { 0 };
        let show = match self.random.below(8) {
            0 => {
                let count = self.random.below(3).min((1usize << width.min(4)) - 1) + 1;
                Show::Names((0..count as i128).map(|n| lowest + n).collect())
            }
            1 if width <= 32 => Show::Scale(SCALES[self.random.below(SCALES.len())]),
            2 if !signed && width.is_multiple_of(4) => Show::Digits("hex", 4),
            3 if !signed && width.is_multiple_of(3) => Show::Digits("octal", 3),
            4 if !signed => Show::Digits("binary", 1),
            5 => {
                let raw = self.random.raw(width);
                return Kind::Constant(width, i128::from(raw)); // unsigned
            }
            _ => Show::Plain,
        };
        Kind::Value(Ty::Int(width, signed), show)
    }

    /// Fields of a few bits, together whole bytes.
    fn run(&mut self, members: &mut Vec<Member>) {
        let most = if self.random.chance(20) { 12 } else { 3 };
        let mut left = 8 * (1 + self.random.below(most)) as u32;
        while left > 0 {
            let mut width = 1 + self.random.below(left.min(64) as usize) as u32;
            if !legal(self.endian, self.bits, width) {
                width = width / 8 * 8;
            }
            left -= width;
            let kind = match self.random.below(10) {
                0 => Kind::Spare(Ty::Int(width, false)),
                1 if width == 1 => Kind::Value(Ty::Bool, Show::Plain),
                _ => self.integer(width),
            };
            let member = self.member(kind);
            members.push(member);
        }
    }

    /// A type that is whole bytes, at least one, and has its own end.
    fn whole(&mut self, depth: usize) -> Ty {
        match self.random.below(if depth == 0 { 9 } else { 14 }) {
            0..=1 => Ty::Int(
                8 * (1 + self.random.below(8)) as u32,
                self.random.chance(50),
            ),
            2 => Ty::Float([32, 64][self.random.below(2)]),
            3 => Ty::Bytes(1 + self.random.below(4)),
            4 => Ty::Ascii(1 + self.random.below(4)),
            5 => Ty::Six(4 * (1 + self.random.below(2))),
            6 => Ty::Utf8(1 + self.random.below(5)),
            7 => {
                let (width, count) = [(4, 2), (1, 8), (2, 4), (7, 8)][self.random.below(4)];
                Ty::Array(Box::new(Ty::Int(width, self.random.chance(50))), count)
            }
            8 => {
                let inner = Ty::Int(8 * (1 + self.random.below(3)) as u32, false);
                Ty::Array(Box::new(inner), 1 + self.random.below(3))
            }
            9 => Ty::Array(Box::new(self.whole(depth - 1)), 1 + self.random.below(3)),
            10 => {
                let parts = 1 + self.random.below(3);
                let part = |maker: &mut Maker| {
                    let first = 1 + maker.random.below(7) as u32;
                    let mut fields = vec![(maker.name(), first)];
                    if first < 7 {
                        fields.push((maker.name(), 7 - first));
                    }
                    if maker.random.chance(30) {
                        fields.push((maker.name(), 8));
                    }
                    fields
                };
                let parts = (0..parts).map(|_| part(self)).collect();
                self.types.push(Declared::Chain(parts));
                Ty::Named(self.types.len() - 1)
            }
            _ => Ty::Named(self.structure(depth - 1, false, false)),
        }
    }

    fn structure(&mut self, depth: usize, may_be_open: bool, root: bool) -> usize {
        let mut members = Vec::new();
        // Shifts everything that follows, up to a field that completes the byte.
        let shift = if self.random.chance(35) {
            1 + self.random.below(7) as u32
        } else {
            0
        };
        if shift > 0 {
            let first = self.integer(shift);
            let first = self.member(first);
            members.push(first);
        }
        for _ in 0..=self.random.below(4) {
            self.piece(depth, &mut members);
        }
        let itself = self.random.chance(25);
        if (may_be_open || itself) && self.random.chance(60) {
            self.open(depth, &mut members);
            if self.random.chance(50) {
                self.run(&mut members);
            }
        }
        if shift > 0 {
            let last = self.integer(8 - shift);
            let last = self.member(last);
            members.push(last);
        }
        if itself {
            self.length(&mut members, Over::Itself);
        }
        for _ in 0..self.random.below(3) {
            self.range(&mut members);
        }
        if root && self.random.chance(30) {
            self.length(&mut members, Over::Rest);
        }
        for _ in 0..self.random.below(3) {
            self.sum(&mut members);
        }
        self.types.push(Declared::Struct(members));
        self.types.len() - 1
    }

    fn open(&mut self, depth: usize, members: &mut Vec<Member>) {
        let kind = if self.random.chance(50) {
            Kind::Open
        } else {
            Kind::Items(self.whole(depth))
        };
        let open = self.member(kind);
        members.push(open);
    }

    fn piece(&mut self, depth: usize, members: &mut Vec<Member>) {
        match self.random.below(9) {
            0..=1 => self.run(members),
            2 => {
                let member = Kind::Spare(Ty::Bytes(1 + self.random.below(3)));
                let member = self.member(member);
                members.push(member);
            }
            3 => {
                let items = Kind::Items(self.whole(depth));
                let items = self.member(items);
                let width = [3, 8, 16][self.random.below(3)];
                let count = self.member(Kind::Count(width, items.name.clone()));
                members.push(count);
                if width == 3 {
                    let rest = self.integer(5);
                    let rest = self.member(rest);
                    members.push(rest);
                }
                members.push(items);
            }
            4 => {
                // A length and what it bounds: one open field, or that with fields around it.
                let at = members.len();
                let around = self.random.chance(60);
                if around {
                    self.run(members);
                }
                self.open(depth, members);
                if around {
                    self.run(members);
                }
                let named = |m: &&Member| !matches!(m.kind, Kind::Spare(_));
                let open = members[at..]
                    .iter()
                    .position(|m| matches!(m.kind, Kind::Open | Kind::Items(_)));
                let open = at + open.expect("the open field");
                let (mut from, mut to) = (open, open);
                if around && members[at..].iter().all(|m| named(&m)) {
                    (from, to) = (at, members.len() - 1);
                }
                let over = Over::Range(members[from].name.clone(), members[to].name.clone());
                let width = [16, 24, 32][self.random.below(3)];
                let length = self.member(Kind::Length(width, over));
                members.insert(at, length);
            }
            5 => {
                let (form, most) = [("bits: 8", 8), ("bytes: 2", 16), ("bits: 7, extended", 21)]
                    [self.random.below(3)];
                let mut slots = Vec::new();
                for slot in 1..=most {
                    if self.random.chance(20) || (slot == most && slots.is_empty()) {
                        slots.push((slot, self.name(), self.whole(depth)));
                    }
                }
                let map = self.member(Kind::Map(form, slots));
                members.push(map);
            }
            6 => {
                let selector = self.member(Kind::Value(Ty::Int(8, false), Show::Plain));
                let mut arms = Vec::new();
                let mut from = self.random.below(20) as u64;
                for _ in 0..=self.random.below(3) {
                    let to = from + self.random.below(3) as u64 * 10;
                    arms.push((from, to, self.whole(depth)));
                    from = to + 1 + self.random.below(20) as u64;
                }
                let other = if self.random.chance(50) {
                    Some(self.whole(depth))
                } else {
                    None
                };
                let choice = self.member(Kind::Choice(selector.name.clone(), arms, other));
                members.push(selector);
                if self.random.chance(30) {
                    self.run(members);
                }
                members.push(choice);
            }
            _ => {
                let ty = self.whole(depth);
                let member = self.member(Kind::Value(ty, Show::Plain));
                members.push(member);
            }
        }
    }

    /// How far into a byte each member starts (all but the fields of a few bits are whole bytes).
    fn starts(members: &[Member]) -> Vec<u32> {
        let mut at = 0;
        let mut starts = vec![0];
        for member in members {
            at += match &member.kind {
                Kind::Value(Ty::Int(width, _), _)
                | Kind::Constant(width, _)
                | Kind::Spare(Ty::Int(width, _))
                | Kind::Count(width, _) => *width,
                Kind::Value(Ty::Bool, _) => 1,
                _ => 0,
            };
            starts.push(at % 8);
        }
        starts
    }

    /// Where a length may stand: not after a field that is open until something ends it.
    fn before_open(members: &[Member]) -> usize {
        let open = |m: &Member| matches!(m.kind, Kind::Open | Kind::Items(_));
        members.iter().position(open).unwrap_or(members.len())
    }

    fn length(&mut self, members: &mut Vec<Member>, over: Over) {
        let starts = Self::starts(members);
        let at = self.random.below(Self::before_open(members) + 1);
        if matches!(over, Over::Rest) && starts[at] != 0 {
            return;
        }
        let width = [16, 32][self.random.below(2)];
        let length = self.member(Kind::Length(width, over));
        members.insert(at, length);
    }

    /// Two named members, with whole bytes from the first to the last.
    fn whole_range(&mut self, members: &[Member]) -> Option<(usize, usize)> {
        let starts = Self::starts(members);
        let from = self.random.below(members.len());
        let to = from + self.random.below(members.len() - from);
        let named = |at: usize| !matches!(members[at].kind, Kind::Spare(_) | Kind::Map(..));
        (named(from) && named(to) && starts[from] == starts[to + 1]).then_some((from, to))
    }

    /// One more length, over any members up to a later one; it may lie across others and cover itself.
    fn range(&mut self, members: &mut Vec<Member>) {
        let Some((from, to)) = self.whole_range(members) else {
            return;
        };
        let at = self.random.below(Self::before_open(members).min(to) + 1);
        let (first, last) = (members[from].name.clone(), members[to].name.clone());
        let twice = members.iter().any(
            |m| matches!(&m.kind, Kind::Length(_, Over::Range(a, b)) if *a == first && *b == last),
        );
        if twice {
            return;
        }
        let width = [16, 32][self.random.below(2)];
        let mut length = self.member(Kind::Length(width, Over::Range(first, last)));
        if self.random.chance(20)
            && at < to
            && Self::starts(members)[at] == Self::starts(members)[to + 1]
            && let Kind::Length(_, Over::Range(first, _)) = &mut length.kind
        {
            first.clone_from(&length.name); // from itself on
        }
        members.insert(at, length);
    }

    fn sum(&mut self, members: &mut Vec<Member>) {
        let Some((from, to)) = self.whole_range(members) else {
            return;
        };
        let at = if self.random.chance(50) {
            self.random.below(from + 1)
        } else {
            to + 1 + self.random.below(members.len() - to)
        };
        let place = |name: &String| {
            members
                .iter()
                .position(|m| m.name == *name)
                .expect("a member")
        };
        let covered = members
            .iter()
            .any(|m| matches!(&m.kind, Kind::Sum(_, a, b) if place(a) < at && at <= place(b)));
        let covers = members[from..=to]
            .iter()
            .any(|m| matches!(m.kind, Kind::Sum(..)));
        if covered && covers {
            return; // could go in a circle
        }
        let (first, last) = (members[from].name.clone(), members[to].name.clone());
        let which = self.random.below(SUMS.len());
        let sum = self.member(Kind::Sum(which, first, last));
        members.insert(at, sum);
    }

    fn shown(ty: &Ty) -> String {
        match ty {
            Ty::Int(width, signed) => format!("{}{width}", if *signed { 'i' } else { 'u' }),
            Ty::Bool => "bool".into(),
            Ty::Float(width) => format!("f{width}"),
            Ty::Bytes(count) => format!("bytes({count})"),
            Ty::Ascii(count) => format!("text({count})"),
            Ty::Six(count) => format!("text({count}, Six)"),
            Ty::Utf8(count) => format!("text({count}, utf8)"),
            Ty::Array(element, count) => format!("[{}; {count}]", Self::shown(element)),
            Ty::Named(index) => format!("T{index}"),
        }
    }

    fn description(&self) -> String {
        let mut text = format!(
            "protocol \"generated\" {{ endian: {}; bits: {}; transport: udp; message: T{}; }}\n\
             encoding Six {{ 1..=26 => 'A'..='Z', 32 => ' ', 48..=57 => '0'..='9' }}\n",
            self.endian,
            self.bits,
            self.types.len() - 1
        );
        for (index, declared) in self.types.iter().enumerate() {
            match declared {
                Declared::Chain(parts) => {
                    let _ = write!(text, "chain T{index} {{ ");
                    for part in parts {
                        let fields: Vec<String> =
                            part.iter().map(|(n, w)| format!("{n}: u{w}")).collect();
                        let _ = write!(text, "part {{ {} }} ", fields.join(", "));
                    }
                }
                Declared::Struct(members) => {
                    let _ = writeln!(text, "struct T{index} {{");
                    for member in members {
                        let _ = writeln!(text, "    {},", Self::line(member));
                    }
                }
            }
            text.push_str("}\n");
        }
        text
    }

    fn line(member: &Member) -> String {
        let name = &member.name;
        let own = member
            .endian
            .map_or(String::new(), |e| format!(" @endian({e})"));
        match &member.kind {
            Kind::Value(ty, show) => {
                let show = match show {
                    Show::Plain => String::new(),
                    Show::Names(values) => {
                        let names = values
                            .iter()
                            .enumerate()
                            .map(|(n, v)| format!("v{n} = {v}"));
                        format!(" enum {{ {} }}", names.collect::<Vec<_>>().join(", "))
                    }
                    Show::Scale((a, b, c, d)) => format!(" @scale({a} / {b}) @offset({c} / {d})"),
                    Show::Digits(base, bits) => {
                        let Ty::Int(width, _) = ty else {
                            unreachable!()
                        };
                        format!(" @digits({base}, {})", width / bits)
                    }
                };
                format!("{name}: {}{show}{own}", Self::shown(ty))
            }
            Kind::Constant(width, value) => format!("{name}: u{width} = {value}{own}"),
            Kind::Spare(ty) => format!("_: {}", Self::shown(ty)),
            Kind::Count(width, of) => format!("{name}: u{width} @count_of({of}){own}"),
            Kind::Length(width, over) => {
                let over = match over {
                    Over::Itself => "self".into(),
                    Over::Rest => "rest".into(),
                    Over::Range(from, to) if from == to => from.clone(),
                    Over::Range(from, to) => format!("{from}..{to}"),
                };
                format!("{name}: u{width} @length_of({over}){own}")
            }
            Kind::Sum(which, from, to) => {
                let (algorithm, width) = SUMS[*which];
                format!("{name}: u{width} @checksum({algorithm}, of: {from}..{to}){own}")
            }
            Kind::Items(ty) => format!("{name}: [{}]", Self::shown(ty)),
            Kind::Open => format!("{name}: bytes"),
            Kind::Map(form, slots) => {
                let slots = slots
                    .iter()
                    .map(|(n, name, ty)| format!("{n} => {name}: {}", Self::shown(ty)));
                format!(
                    "presence({form}) {{ {} }}",
                    slots.collect::<Vec<_>>().join(", ")
                )
            }
            Kind::Choice(on, arms, other) => {
                let mut all: Vec<String> = arms
                    .iter()
                    .map(|(from, to, ty)| format!("{from}..={to} => {}", Self::shown(ty)))
                    .collect();
                all.extend(other.iter().map(|ty| format!("_ => {}", Self::shown(ty))));
                format!("{name}: match {on} {{ {} }}", all.join(", "))
            }
        }
    }
}

/// Makes values of a description, and writes them bit by bit.
struct Writer<'a> {
    random: Random,
    endian: &'a str,
    bits: &'a str,
    types: &'a [Declared],
}

type Written = (Value, Vec<bool>);

impl Writer<'_> {
    fn number(&self, value: u64, width: u32, own: Option<&str>) -> Vec<bool> {
        number(value, width, own.unwrap_or(self.endian), self.bits)
    }

    fn octets(&self, bytes: &[u8]) -> Vec<bool> {
        let each = bytes.iter().map(|b| self.number((*b).into(), 8, None));
        each.collect::<Vec<_>>().concat()
    }

    fn integer(&mut self, raw: u64, width: u32, signed: bool, show: &Show) -> Value {
        let mut value = i128::from(raw);
        if signed && raw >> (width - 1) == 1 {
            value -= 1 << width;
        }
        match show {
            Show::Names(values) if values.contains(&value) => {
                json!(format!(
                    "v{}",
                    values.iter().position(|v| *v == value).unwrap()
                ))
            }
            Show::Digits(base, bits) => {
                let count = (width / bits) as usize;
                json!(match *base {
                    "hex" => format!("{raw:0count$x}"),
                    "octal" => format!("{raw:0count$o}"),
                    _ => format!("{raw:0count$b}"),
                })
            }
            Show::Scale((a, 1, c, 1)) => json!((value * a + c) as i64),
            // Both numbers are held exactly, so this is rounded once.
            Show::Scale((a, b, c, d)) => json!((value * a * d + c * b) as f64 / (b * d) as f64),
            _ if value < 0 => json!(value as i64),
            _ => json!(value as u64),
        }
    }

    fn ty(&mut self, ty: &Ty, own: Option<&str>) -> Option<Written> {
        Some(match ty {
            Ty::Int(width, signed) => {
                let raw = self.random.raw(*width);
                let value = self.integer(raw, *width, *signed, &Show::Plain);
                (value, self.number(raw, *width, own))
            }
            Ty::Bool => {
                let set = self.random.chance(50);
                (json!(set), vec![set])
            }
            Ty::Float(32) => {
                let value = f32::from_bits(self.random.word() as u32);
                let value = if value.is_finite() { value } else { -1.5 };
                (
                    json!(f64::from(value)),
                    self.number(value.to_bits().into(), 32, own),
                )
            }
            Ty::Float(_) => {
                let value = f64::from_bits(self.random.word());
                let value = if value.is_finite() { value } else { -1.5 };
                (json!(value), self.number(value.to_bits(), 64, own))
            }
            Ty::Bytes(count) => {
                let bytes: Vec<u8> = (0..*count).map(|_| self.random.word() as u8).collect();
                let digits: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                (json!(digits), self.octets(&bytes))
            }
            Ty::Ascii(count) => {
                let bytes: Vec<u8> = (0..*count).map(|_| self.random.below(128) as u8).collect();
                (json!(String::from_utf8_lossy(&bytes)), self.octets(&bytes))
            }
            Ty::Six(count) => {
                let (mut text, mut bits) = (String::new(), Vec::new());
                for _ in 0..*count {
                    let (code, c) = [
                        (1, 'A'),
                        (26, 'Z'),
                        (13, 'M'),
                        (32, ' '),
                        (48, '0'),
                        (57, '9'),
                    ][self.random.below(6)];
                    text.push(c);
                    bits.extend(self.number(code, 6, None));
                }
                (json!(text), bits)
            }
            Ty::Utf8(count) => {
                let mut text = String::new();
                while text.len() < *count {
                    let fits = ["a", "é", "€", "𝄞", "\0"];
                    let piece = fits[self.random.below(5)];
                    if text.len() + piece.len() <= *count {
                        text.push_str(piece);
                    }
                }
                let bits = self.octets(text.as_bytes());
                (json!(text), bits)
            }
            Ty::Array(element, count) => self.array(element, *count, own)?,
            Ty::Named(index) => self.declared(*index)?,
        })
    }

    fn array(&mut self, element: &Ty, count: usize, own: Option<&str>) -> Option<Written> {
        let (mut values, mut bits) = (Vec::new(), Vec::new());
        for _ in 0..count {
            let (value, more) = self.ty(element, own)?;
            values.push(value);
            bits.extend(more);
        }
        Some((Value::Array(values), bits))
    }

    /// `None` when a count or length came out too large for its field.
    fn declared(&mut self, index: usize) -> Option<Written> {
        let types = self.types;
        let members = match &types[index] {
            Declared::Struct(members) => members,
            Declared::Chain(parts) => {
                let there = 1 + self.random.below(parts.len());
                let (mut object, mut bits) = (Map::new(), Vec::new());
                for (at, part) in parts[..there].iter().enumerate() {
                    for (name, width) in part {
                        let raw = self.random.raw(*width);
                        object.insert(name.clone(), json!(raw));
                        bits.extend(self.number(raw, *width, None));
                    }
                    bits.push(at + 1 < there);
                }
                return Some((Value::Object(object), bits));
            }
        };
        let mut object = Map::new();
        let mut chosen: HashMap<&str, (u64, &Ty)> = HashMap::new();
        for member in members {
            if let Kind::Choice(on, arms, other) = &member.kind {
                let pick = self.random.below(arms.len() + usize::from(other.is_some()));
                let choice = match arms.get(pick) {
                    Some((from, to, ty)) => (from + self.random.word() % (to - from + 1), ty),
                    None => {
                        let taken =
                            |n: u64| arms.iter().any(|(from, to, _)| (*from..=*to).contains(&n));
                        let free: Vec<u64> = (0..256).filter(|n| !taken(*n)).collect();
                        (free[self.random.below(free.len())], other.as_ref()?)
                    }
                };
                chosen.insert(on, choice);
            }
        }
        let mut written: Vec<Vec<bool>> = Vec::new();
        for member in members {
            let own = member.endian;
            let part = match &member.kind {
                Kind::Value(Ty::Int(width, signed), show) => {
                    let mut raw = self.random.raw(*width);
                    if let Show::Names(values) = show
                        && self.random.chance(50)
                    {
                        raw = values[self.random.below(values.len())] as u64
                            & (u64::MAX >> (64 - width));
                    }
                    if let Some((selected, _)) = chosen.get(member.name.as_str()) {
                        raw = *selected;
                    }
                    let value = self.integer(raw, *width, *signed, show);
                    Some((value, self.number(raw, *width, own)))
                }
                Kind::Value(ty, _) => Some(self.ty(ty, own)?),
                Kind::Items(ty) => {
                    let count = self.random.below(4);
                    Some(self.array(ty, count, own)?)
                }
                Kind::Open => {
                    let count = self.random.below(5);
                    Some(self.ty(&Ty::Bytes(count), own)?)
                }
                Kind::Choice(on, ..) => {
                    let ty = chosen[on.as_str()].1;
                    Some(self.ty(ty, own)?)
                }
                Kind::Map(form, slots) => {
                    written.push(self.map(form, slots, &mut object)?);
                    continue;
                }
                Kind::Constant(width, value) => {
                    written.push(self.number(*value as u64, *width, own));
                    continue;
                }
                Kind::Spare(Ty::Bytes(count)) => {
                    written.push(vec![false; count * 8]);
                    continue;
                }
                Kind::Spare(Ty::Int(width, _)) | Kind::Count(width, _) | Kind::Length(width, _) => {
                    written.push(vec![false; *width as usize]);
                    continue;
                }
                Kind::Spare(_) => unreachable!("other spares are not made"),
                Kind::Sum(which, ..) => {
                    written.push(vec![false; SUMS[*which].1 as usize]);
                    continue;
                }
            };
            let (value, bits) = part?;
            object.insert(member.name.clone(), value);
            written.push(bits);
        }
        self.derive(members, &object, &mut written)?;
        Some((Value::Object(object), written.concat()))
    }

    fn map(
        &mut self,
        form: &str,
        slots: &[(usize, String, Ty)],
        object: &mut Map<String, Value>,
    ) -> Option<Vec<bool>> {
        let mut set = Vec::new();
        let mut fields = Vec::new();
        for (slot, name, ty) in slots {
            if self.random.chance(50) {
                let (value, bits) = self.ty(ty, None)?;
                object.insert(name.clone(), value);
                fields.extend(bits);
                set.push(*slot);
            }
        }
        let mut bits: Vec<bool> = Vec::new();
        match form {
            "bits: 8" => bits.extend((1..=8).map(|n| set.contains(&n))),
            "bytes: 2" => bits.extend((1..=16).map(|n| set.contains(&n))),
            _ => {
                let last = set.last().copied().unwrap_or(1);
                for first in (1..=last).step_by(7) {
                    bits.extend((first..first + 7).map(|n| set.contains(&n)));
                    bits.push(first + 7 <= last);
                }
            }
        }
        bits.extend(fields);
        Some(bits)
    }

    /// Fills in counts, then lengths, then checksums.
    fn derive(
        &self,
        members: &[Member],
        object: &Map<String, Value>,
        written: &mut [Vec<bool>],
    ) -> Option<()> {
        let place = |name: &str| {
            members
                .iter()
                .position(|m| m.name == name)
                .expect("a member")
        };
        let sizes: Vec<usize> = written.iter().map(Vec::len).collect();
        let mut sums = Vec::new();
        for (at, member) in members.iter().enumerate() {
            let (value, width) = match &member.kind {
                Kind::Count(width, of) => (object[of].as_array()?.len(), *width),
                Kind::Length(width, over) => {
                    let covered = match over {
                        Over::Itself => &sizes[..],
                        Over::Rest => &sizes[at + 1..],
                        Over::Range(from, to) => &sizes[place(from)..=place(to)],
                    };
                    let bits: usize = covered.iter().sum();
                    assert_eq!(bits % 8, 0, "the generator measures whole bytes");
                    (bits / 8, *width)
                }
                Kind::Sum(which, from, to) => {
                    sums.push((at, SUMS[*which], place(from)..=place(to)));
                    continue;
                }
                _ => continue,
            };
            let value = value as u64;
            if value >> width != 0 {
                return None;
            }
            written[at] = self.number(value, width, member.endian);
        }
        while !sums.is_empty() {
            let waits = |covered: &std::ops::RangeInclusive<usize>| {
                sums.iter().any(|s| covered.contains(&s.0))
            };
            let next = sums
                .iter()
                .position(|(.., covered)| !waits(covered))
                .expect("no circle");
            let (at, (name, width), covered) = sums.remove(next);
            let bytes = pack(&written[covered].concat(), self.bits);
            written[at] = self.number(checksum(name, &bytes), width, members[at].endian);
        }
        Some(())
    }
}

/// What is wrong with one value of a description.
fn check(protocol: &Protocol, root: &str, value: &Value, bytes: &[u8]) -> Result<(), String> {
    match encode(protocol, root, value) {
        Ok(found) if found == bytes => {}
        other => return Err(format!("encodes to {other:02x?}")),
    }
    let decoded = decode(protocol, root, bytes).map_err(|e| format!("does not decode: {e}"))?;
    if decoded.value != *value || !decoded.notes.is_empty() {
        return Err(format!("decodes to {} {:?}", decoded.value, decoded.notes));
    }
    match holds(protocol, root, bytes)? {
        Outcome::Exact => Ok(()),
        other => Err(format!("{other:?}")),
    }
}

#[test]
fn generated_descriptions_and_values() {
    let (mut described, mut compared, mut changed, mut streamed) = (0, 0, 0, 0);
    let mut kinds: HashMap<&str, usize> = HashMap::new();
    let most = std::env::var("WIRE_GENERATED")
        .ok()
        .and_then(|n| n.parse().ok());
    for seed in 1..=most.unwrap_or(4000u64).max(4000) {
        let (endian, bits) = ORDERS[(seed % 4) as usize];
        let mut maker = Maker {
            random: Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15)),
            endian,
            bits,
            names: 0,
            types: Vec::new(),
        };
        let root = maker.structure(2, true, true);
        let text = maker.description();
        let protocol = parse("generated.awire", &text)
            .unwrap_or_else(|e| panic!("seed {seed}: refused:\n{text}\n{e}"));
        described += 1;
        for word in [
            "@length_of(self",
            "@length_of(rest",
            "..f",
            "@count_of",
            "@checksum",
            "presence",
            "match",
            "chain",
            "extended",
        ] {
            *kinds.entry(word).or_default() += usize::from(text.contains(word));
        }
        let root = format!("T{root}");
        // Those whose end can be found are also taken off a stream.
        let tcp = parse(
            "generated.awire",
            &text.replace("transport: udp", "transport: tcp"),
        )
        .ok();
        let mut writer = Writer {
            random: Random(seed ^ 0x5EED),
            endian,
            bits,
            types: &maker.types,
        };
        for _ in 0..4 {
            let Some((value, message)) = writer.declared(maker.types.len() - 1) else {
                continue;
            };
            let bytes = pack(&message, bits);
            let failed = |what: String| {
                panic!(
                    "seed {seed}: {what}\n{text}\ntype: {root}\nbytes: {bytes:02x?}\nvalue: {value}"
                )
            };
            check(&protocol, &root, &value, &bytes).unwrap_or_else(failed);
            compared += 1;
            if let Some(tcp) = &tcp {
                common::streams(tcp, &root, &bytes).unwrap_or_else(failed);
                streamed += 1;
            }
            for _ in 0..12 {
                let mut other = bytes.clone();
                if writer.random.chance(25) {
                    other.truncate(writer.random.below(bytes.len()));
                } else {
                    let bit = writer.random.below(bytes.len() * 8);
                    other[bit / 8] ^= 1 << (bit % 8);
                }
                holds(&protocol, &root, &other).unwrap_or_else(|e| {
                    failed(format!("changed: {e}"));
                    Outcome::Refused
                });
                changed += 1;
            }
        }
    }
    println!(
        "{described} descriptions, {compared} values, {changed} changed messages, {streamed} off a stream; {kinds:?}"
    );
    assert!(streamed > 3000, "{streamed}");
    assert!(compared > 15_000);
    assert!(kinds.values().all(|count| *count > 200), "{kinds:?}");
}
