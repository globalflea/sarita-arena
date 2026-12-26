// Copyright (c) 2026 the Sarita project authors

//! Why bytes could not be decoded or a value could not be encoded.

use std::fmt;

use thiserror::Error;

/// A message that does not follow its description.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{}byte {byte}, bit {bit}: {reason}", at(.path))]
pub struct DecodeError {
    /// The field, as `items[2].x`; empty for the message itself.
    pub path: String,
    /// The byte where the field starts, from 0.
    pub byte: usize,
    /// The bit within that byte, from 0, counted in the order the fields are written.
    pub bit: usize,
    /// What is wrong.
    pub reason: DecodeReason,
}

/// What is wrong with a message.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum DecodeReason {
    /// The description has no such type.
    #[error("the description has no type `{0}`")]
    NoSuchType(String),
    /// The bytes end inside the field.
    #[error("ran out of bytes: {needed} bits needed, {left} left")]
    RanOut {
        /// The bits the field needs.
        needed: usize,
        /// The bits left.
        left: usize,
    },
    /// A constant has another value.
    #[error("constant mismatch: expected {expected}, found {found}")]
    Constant {
        /// The value of the description, as JSON.
        expected: String,
        /// The value of the message, as JSON.
        found: String,
    },
    /// A `@length_of` field does not agree with what it measures.
    #[error("length mismatch: it says {stated} bytes, but {problem}")]
    Length {
        /// The value of the field.
        stated: u64,
        /// What it disagrees with.
        problem: String,
    },
    /// A `@count_of` field does not agree with what it counts.
    #[error("count mismatch: it says {stated} elements, but {problem}")]
    Count {
        /// The value of the field.
        stated: u64,
        /// What it disagrees with.
        problem: String,
    },
    /// A `@checksum` field does not agree with the bytes it covers.
    #[error("checksum mismatch: it says {stated}, but the {algorithm} of the bytes is {computed}")]
    Checksum {
        /// The algorithm's name.
        algorithm: &'static str,
        /// The value of the field, in hexadecimal.
        stated: String,
        /// What the bytes give, in hexadecimal.
        computed: String,
    },
    /// No arm of a `match` has the value of the fields that decide.
    #[error("no matching arm: {0}")]
    NoArm(String),
    /// A value that the type does not have.
    #[error("value out of range: {0}")]
    OutOfRange(String),
    /// Bytes after the end of the message.
    #[error("{0} trailing bytes after the end")]
    Trailing(usize),
    /// The type ends, or bytes start and end, inside a byte.
    #[error("not a whole number of bytes")]
    NotWhole,
    /// Structures or arrays nested too deeply, or too many without a single bit.
    #[error("too large: {0}")]
    TooLarge(&'static str),
}

/// Something in a message that is no mistake, but is lost when its value is encoded again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// The field, as in [`DecodeError::path`].
    pub path: String,
    /// The byte where it starts, from 0.
    pub byte: usize,
    /// The bit within that byte, from 0.
    pub bit: usize,
    /// What there is to know.
    pub text: String,
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Note {
            byte, bit, text, ..
        } = self;
        write!(f, "{}byte {byte}, bit {bit}: {text}", at(&self.path))
    }
}

/// A value that its description cannot write.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{}{reason}", at(.path))]
pub struct EncodeError {
    /// The field, as in [`DecodeError::path`].
    pub path: String,
    /// What is wrong.
    pub reason: EncodeReason,
}

/// What is wrong with a value.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum EncodeReason {
    /// The description has no such type.
    #[error("the description has no type `{0}`")]
    NoSuchType(String),
    /// No `match` has an arm of the message that was named.
    #[error("{}", super::messages::text(.name, .ty, .holds))]
    NoSuchMessage {
        /// The name.
        name: String,
        /// The type that was to hold it.
        ty: String,
        /// The messages that the type can hold, in the order written.
        holds: Vec<String>,
    },
    /// The field decides a `match`, is not given, and cannot be told from a message's name.
    #[error("missing: {0}")]
    Selector(&'static str),
    /// No arm of a `match` has the value of the fields that decide.
    #[error("no matching arm: {0}")]
    NoArm(String),
    /// The field is not given.
    #[error("missing")]
    Missing,
    /// The type has no such field.
    #[error("the description has no such field")]
    NoSuchField,
    /// Another kind of value is needed.
    #[error("wrong kind: expected {expected}, found {found}")]
    WrongKind {
        /// What is needed.
        expected: &'static str,
        /// What is given.
        found: &'static str,
    },
    /// The number does not fit the field.
    #[error("{value} does not fit {ty}")]
    DoesNotFit {
        /// The number.
        value: String,
        /// The type, as `u8`.
        ty: String,
    },
    /// The number of a scaled field needs a raw value that does not fit.
    #[error("{0}")]
    ScaledDoesNotFit(Box<Misfit>),
    /// Not the digits of a `@digits` field.
    #[error("expected {count} digits in base {base}")]
    Digits {
        /// How many.
        count: u32,
        /// 2, 8 or 16.
        base: u32,
    },
    /// Not a name of the enumeration.
    #[error("unknown enumeration name {0:?}")]
    UnknownName(String),
    /// Not as many characters, bytes or elements as the type has.
    #[error("wrong size: expected {expected}, found {found}")]
    WrongSize {
        /// How many the type has.
        expected: u64,
        /// How many are given.
        found: u64,
    },
    /// A given constant with another value.
    #[error("constant mismatch: it is always {0}")]
    Constant(String),
    /// Text or hexadecimal digits that cannot be written.
    #[error("{0}")]
    Malformed(&'static str),
    /// The type does not end at the end of a byte.
    #[error("not a whole number of bytes")]
    NotWhole,
    /// Structures or arrays nested too deeply.
    #[error("too large: {0}")]
    TooLarge(&'static str),
}

/// A number that a scaled field (`@scale`, `@offset`) cannot hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misfit {
    /// The number, as given.
    pub value: String,
    /// The raw value it needs; `None` when that is too large to compute.
    pub raw: Option<i128>,
    /// `scale 1/10`, `offset 5` or both.
    pub scaling: String,
    /// The type of the raw value, as `i16`.
    pub ty: String,
    /// The least number the field can hold: exact, as a fraction when its decimals never end.
    pub lowest: String,
    /// The greatest one.
    pub highest: String,
}

impl fmt::Display for Misfit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Misfit {
            value, scaling, ty, ..
        } = self;
        match self.raw {
            Some(raw) => write!(
                f,
                "{value} needs the raw value {raw} ({scaling}), which does not fit {ty}"
            )?,
            None => write!(f, "{value} is far too large for {ty} ({scaling})")?,
        }
        write!(f, "; the field holds {} to {}", self.lowest, self.highest)
    }
}

fn at(path: &str) -> String {
    if path.is_empty() {
        String::new()
    } else {
        format!("`{path}`: ")
    }
}
