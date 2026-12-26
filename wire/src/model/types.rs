// Copyright (c) 2026 the Sarita project authors

//! The types of fields, and text encodings.

use super::{FieldReference, Place};

/// The type of a field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    /// `uN`.
    Unsigned(u32),
    /// `iN`, two's complement.
    Signed(u32),
    /// One bit.
    Bool,
    /// `f32` or `f64`.
    Float(u32),
    /// `bytes(n)`, or `bytes` to the end of its region.
    Bytes(Option<u64>),
    /// `text(n)` or `text(n, Encoding)`.
    Text {
        /// Characters; bytes for UTF-8.
        length: u64,
        /// The encoding.
        encoding: TextEncoding,
    },
    /// `[T; n]`, or `[T]` with a count, a length, or to the end of its region.
    Array {
        /// The type of an element.
        element: Box<Type>,
        /// The fixed count.
        count: Option<u64>,
    },
    /// A declared type.
    Named {
        /// Its name.
        name: String,
        /// Its index in [`Protocol::types`].
        index: usize,
    },
    /// A choice by the value of earlier fields.
    Match {
        /// The fields that decide.
        on: Vec<FieldReference>,
        /// The arms in order.
        arms: Vec<Arm>,
    },
}

/// The encoding of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextEncoding {
    /// 8 bits a character, 0 to 127.
    Ascii,
    /// UTF-8; the length counts bytes.
    Utf8,
    /// A declared one.
    Declared {
        /// Its name.
        name: String,
        /// Its index in [`Protocol::encodings`].
        index: usize,
    },
}

/// One arm of a choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arm {
    /// Where the arm starts.
    pub at: Place,
    /// One pattern for each deciding field.
    pub patterns: Vec<Pattern>,
    /// The type chosen.
    pub ty: Type,
}

/// What a deciding field's raw value must be. `false` and `true` are 0 and 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern {
    /// Anything (`_`).
    Any,
    /// A value from `from` to `to`, both included.
    Values {
        /// The lowest value.
        from: i128,
        /// The highest value.
        to: i128,
    },
}

/// A text encoding: codes of a fixed width and their characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Encoding {
    /// Its name.
    pub name: String,
    /// Its documentation comment.
    pub documentation: Option<String>,
    /// Where its name is written.
    pub at: Place,
    /// The width of a code: what the largest one needs.
    pub bits: u32,
    /// The codes, as written.
    pub codes: Vec<CodeRange>,
}

/// Codes in a row and their characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeRange {
    /// The first code.
    pub from: u32,
    /// The last code.
    pub to: u32,
    /// The character of the first code; the others follow in Unicode order.
    pub first: char,
}
