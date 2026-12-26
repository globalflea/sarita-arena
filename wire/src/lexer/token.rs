// Copyright (c) 2026 the Sarita project authors

//! Tokens.

use crate::error::Place;

/// One token, with the documentation comment directly before it.
#[derive(Debug, Clone)]
pub(crate) struct Token {
    pub(crate) kind: TokenKind,
    pub(crate) place: Place,
    pub(crate) documentation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TokenKind {
    /// A bare word, or a name in backticks.
    Name {
        text: String,
        quoted: bool,
    },
    Integer(i128),
    Text(String),
    Character(char),
    Symbol(&'static str),
    /// Something the lexer has already reported.
    Bad,
    End,
}

impl TokenKind {
    /// The token in an error message.
    pub(crate) fn describe(&self) -> String {
        match self {
            TokenKind::Name { text, quoted: true } => format!("the name `{text}`"),
            TokenKind::Name { text, .. } => format!("`{text}`"),
            TokenKind::Integer(value) => format!("the number {value}"),
            TokenKind::Text(_) => "a string".to_owned(),
            TokenKind::Character(_) => "a character".to_owned(),
            TokenKind::Symbol(symbol) => format!("`{symbol}`"),
            TokenKind::Bad => "something unreadable".to_owned(),
            TokenKind::End => "the end of the file".to_owned(),
        }
    }
}
