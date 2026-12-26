// Copyright (c) 2026 the Sarita project authors

//! A description file as written: names not yet looked up, annotations not yet understood. Only numbers are
//! evaluated already.

use crate::error::Place;
use crate::ratio::Ratio;

/// One file.
#[derive(Debug, Default)]
pub(crate) struct File {
    pub(crate) imports: Vec<Import>,
    pub(crate) protocols: Vec<ProtocolBlock>,
    pub(crate) declarations: Vec<Declaration>,
}

#[derive(Debug, Clone)]
pub(crate) struct Import {
    pub(crate) path: String,
    pub(crate) place: Place,
}

/// A name as written; `quoted` when it was in backticks, which makes it a name and never a keyword.
#[derive(Debug, Clone)]
pub(crate) struct Name {
    pub(crate) text: String,
    pub(crate) quoted: bool,
    pub(crate) place: Place,
}

impl Name {
    /// Whether this is `word` written bare, where a word can mean something.
    pub(crate) fn is(&self, word: &str) -> bool {
        !self.quoted && self.text == word
    }
}

#[derive(Debug)]
pub(crate) struct ProtocolBlock {
    pub(crate) name: String,
    pub(crate) place: Place,
    pub(crate) documentation: Option<String>,
    pub(crate) settings: Vec<Setting>,
    /// A part of it could not be parsed, so what is missing says nothing.
    pub(crate) broken: bool,
}

#[derive(Debug)]
pub(crate) struct Setting {
    /// The setting's name (`pair by` as one).
    pub(crate) key: Name,
    pub(crate) value: Name,
    /// Written as `[value]`.
    pub(crate) list: bool,
}

#[derive(Debug)]
pub(crate) struct Declaration {
    pub(crate) name: Name,
    pub(crate) documentation: Option<String>,
    pub(crate) body: Body,
    /// A part of it could not be parsed, so what is missing says nothing.
    pub(crate) broken: bool,
}

#[derive(Debug)]
pub(crate) enum Body {
    Struct { message: bool, members: Vec<Member> },
    Chain(Vec<Part>),
    Encoding(Vec<Codes>),
}

#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // nearly every member is a field, so boxing it would save nothing
pub(crate) enum Member {
    Field(Field),
    Presence(Presence),
}

#[derive(Debug)]
pub(crate) struct Part {
    pub(crate) place: Place,
    pub(crate) fields: Vec<Field>,
}

#[derive(Debug)]
pub(crate) struct Presence {
    pub(crate) place: Place,
    /// `bits: 7`, `bytes: 2`, `extended`.
    pub(crate) parameters: Vec<(Name, Option<Number>)>,
    pub(crate) slots: Vec<(Number, Field)>,
}

#[derive(Debug)]
pub(crate) struct Field {
    pub(crate) name: Name,
    pub(crate) documentation: Option<String>,
    pub(crate) ty: Type,
    pub(crate) enumeration: Option<Enumeration>,
    pub(crate) constant: Option<Constant>,
    pub(crate) annotations: Vec<Annotation>,
}

#[derive(Debug)]
pub(crate) struct Enumeration {
    pub(crate) place: Place,
    pub(crate) values: Vec<(Name, Number, Option<String>)>,
}

#[derive(Debug)]
pub(crate) struct Constant {
    pub(crate) place: Place,
    pub(crate) value: Literal,
}

#[derive(Debug)]
pub(crate) enum Literal {
    Number(Ratio),
    Flag(bool),
    Text(String),
}

/// An evaluated number and where its expression starts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Number {
    pub(crate) value: Ratio,
    pub(crate) place: Place,
}

#[derive(Debug)]
pub(crate) struct Type {
    pub(crate) place: Place,
    pub(crate) kind: TypeKind,
}

#[derive(Debug)]
pub(crate) enum TypeKind {
    /// A primitive type without arguments, or a declared one.
    Named(Name),
    Bytes(Option<Number>),
    Text(Number, Option<Name>),
    Array(Box<Type>, Option<Number>),
    Match(Match),
}

#[derive(Debug)]
pub(crate) struct Match {
    pub(crate) selectors: Vec<Name>,
    pub(crate) arms: Vec<Arm>,
}

#[derive(Debug)]
pub(crate) struct Arm {
    pub(crate) place: Place,
    pub(crate) patterns: Vec<Pattern>,
    pub(crate) ty: Type,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Pattern {
    Any,
    Flag(bool, Place),
    Values(Number, Number),
}

#[derive(Debug)]
pub(crate) struct Annotation {
    pub(crate) name: Name,
    pub(crate) arguments: Vec<Argument>,
}

#[derive(Debug)]
pub(crate) struct Argument {
    pub(crate) label: Option<Name>,
    pub(crate) place: Place,
    pub(crate) value: Value,
}

#[derive(Debug)]
pub(crate) enum Value {
    Number(Ratio),
    Word(Name),
    Range(Name, Name),
    Text(String),
}

/// `1..=26 => 'A'..='Z'` in an encoding.
#[derive(Debug)]
pub(crate) struct Codes {
    pub(crate) from: Number,
    pub(crate) to: Number,
    pub(crate) characters: (char, char),
    pub(crate) characters_place: Place,
}
