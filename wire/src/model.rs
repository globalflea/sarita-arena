// Copyright (c) 2026 the Sarita project authors

//! The checked model of a description: what a codec and the interface read. Every name in it is resolved and every
//! rule of the language holds. [`Protocol::to_json`] writes it as JSON.

mod types;

pub use types::{Arm, CodeRange, Encoding, Pattern, TextEncoding, Type};

pub use crate::error::Place;
use crate::ratio::Ratio;

/// A protocol: the `protocol` block and every type and encoding of the file and its imports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Protocol {
    /// The protocol's name.
    pub name: String,
    /// Its documentation comment.
    pub documentation: Option<String>,
    /// Where its name is written.
    pub at: Place,
    /// The byte order of fields without one of their own.
    pub endian: Endian,
    /// The order of bit fields within a byte.
    pub bits: BitOrder,
    /// What carries the messages.
    pub transport: Transport,
    /// Who sends what.
    pub exchange: Exchange,
    /// The files read; the first is the description itself. A [`Place`] names a file by its index here.
    pub files: Vec<String>,
    /// The types, in the order written (a file's own before those it imports).
    pub types: Vec<TypeDeclaration>,
    /// The text encodings, in the same order.
    pub encodings: Vec<Encoding>,
}

impl Protocol {
    /// The type called `name`.
    pub fn type_named(&self, name: &str) -> Option<&TypeDeclaration> {
        self.types.iter().find(|t| t.name == name)
    }
}

/// Byte order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endian {
    /// The most significant byte first.
    Big,
    /// The least significant byte first.
    Little,
}

/// The order of bit fields within a byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitOrder {
    /// The first field takes the most significant bits.
    MsbFirst,
    /// The first field takes the least significant bits.
    LsbFirst,
}

/// What carries a protocol's messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// A byte stream: a message's extent comes from the message.
    Tcp,
    /// Datagrams.
    Udp,
}

/// Who sends what. Types are named; [`Protocol::type_named`] finds them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Exchange {
    /// The opening side sends requests, the other side answers.
    RequestResponse {
        /// The type of a request.
        request: String,
        /// The type of an answer.
        response: String,
        /// The field that ties an answer to its request.
        pair_by: Option<String>,
    },
    /// One kind of message, in one direction or both.
    Message {
        /// The type of a message.
        message: String,
        /// Whether a datagram holds one or more messages instead of exactly one.
        repeated: bool,
    },
}

/// A `struct`, `message` or `chain`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeDeclaration {
    /// The type's name.
    pub name: String,
    /// Its documentation comment.
    pub documentation: Option<String>,
    /// Where its name is written.
    pub at: Place,
    /// What it consists of.
    pub body: Body,
    /// Its size in bits, when every value of it has the same size.
    pub size_bits: Option<u64>,
}

/// What a type consists of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// Fields and presence maps, one after the other.
    Struct {
        /// Whether it is a `message`: its name is then the type of a frame.
        message: bool,
        /// The members in order.
        members: Vec<Member>,
    },
    /// An extension chain.
    Chain {
        /// The parts in order, each followed by its continuation bit.
        parts: Vec<Part>,
    },
}

/// A member of a struct.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // nearly every member is a field, so boxing it would save nothing
pub enum Member {
    /// A field.
    Field(Field),
    /// Optional fields behind a bitmap.
    Presence(Presence),
}

/// One part of a chain, without its continuation bit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Where the part starts.
    pub at: Place,
    /// Its fields.
    pub fields: Vec<Field>,
}

/// A presence map and its optional fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Presence {
    /// Where the map starts.
    pub at: Place,
    /// The presence bits of the bitmap; of each of its bytes when `extended`.
    pub bits: u32,
    /// Whether a bit of each bitmap byte says that another follows.
    pub extended: bool,
    /// The optional fields, by ascending slot (from 1).
    pub slots: Vec<Slot>,
}

/// An optional field and its slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    /// The slot, from 1.
    pub slot: u32,
    /// The field.
    pub field: Field,
}

/// A field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// The field's name; `None` for a spare (`_`).
    pub name: Option<String>,
    /// Its documentation comment.
    pub documentation: Option<String>,
    /// Where its name is written.
    pub at: Place,
    /// Its type.
    pub ty: Type,
    /// The value it always has.
    pub constant: Option<Constant>,
    /// Its own byte order.
    pub endian: Option<Endian>,
    /// Decoded value = raw × scale + offset.
    pub scale: Option<Ratio>,
    /// See `scale`.
    pub offset: Option<Ratio>,
    /// The unit of the decoded value.
    pub unit: Option<String>,
    /// Names for values.
    pub enumeration: Vec<EnumerationValue>,
    /// Shown as a string of digits.
    pub digits: Option<Digits>,
    /// Computed when written, checked when read.
    pub derived: Option<Derived>,
    /// Whether it ties an answer to its request.
    pub pairs: bool,
}

/// A constant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Constant {
    /// Of an integer field.
    Integer(i128),
    /// Of a `bool`.
    Flag(bool),
    /// Of a floating-point field.
    Number(Ratio),
    /// Of a text.
    Text(String),
    /// Of `bytes(n)`.
    Bytes(Vec<u8>),
}

/// A named value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumerationValue {
    /// The name.
    pub name: String,
    /// The value.
    pub value: i128,
    /// Its documentation comment.
    pub documentation: Option<String>,
}

/// How a number is shown as digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Digits {
    /// 2, 8 or 16.
    pub base: u32,
    /// How many digits.
    pub count: u32,
}

/// What a derived field is computed from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Derived {
    /// The number of elements of an array.
    Count {
        /// The array.
        of: FieldReference,
    },
    /// A length in bytes.
    Length {
        /// What is measured.
        of: Region,
    },
    /// A checksum.
    Checksum {
        /// The algorithm.
        algorithm: Algorithm,
        /// The bytes it covers.
        of: Region,
    },
}

/// A field of the same struct.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldReference {
    /// The field's name.
    pub name: String,
    /// The index of the struct's member.
    pub member: usize,
}

/// A run of bytes a derived field speaks about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Region {
    /// The enclosing struct, the derived field included.
    Whole,
    /// Everything after the field, to the end of the message.
    Rest,
    /// From the start of one field to the end of another (or of the same).
    Fields {
        /// The first field.
        from: FieldReference,
        /// The last field.
        to: FieldReference,
    },
}

/// A checksum algorithm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Algorithm {
    /// Its name in a description.
    pub name: &'static str,
    /// The width of its result.
    pub bits: u32,
}
