// Copyright (c) 2026 the Sarita project authors

//! Where something is in a source file, and the syntax errors the lexer and parser report.

use std::fmt;

use thiserror::Error;

/// A line and column in a file (both 1-based). Columns count characters (Unicode scalar values).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Position {
    /// 1-based line.
    pub line: usize,
    /// 1-based column.
    pub column: usize,
}

impl Position {
    /// The first character of a file.
    pub const START: Position = Position { line: 1, column: 1 };
}

/// A place in a named source file, shown as `file:line:column` (or `line:column` when the file has no name).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct SourceLocation {
    /// The file, as it was given to the lexer (the resolver gives absolute paths); may be empty.
    pub file: String,
    /// 1-based line.
    pub line: usize,
    /// 1-based column.
    pub column: usize,
}

impl SourceLocation {
    /// `position` in `file`.
    pub fn new(file: &str, position: Position) -> SourceLocation {
        SourceLocation {
            file: file.to_owned(),
            line: position.line,
            column: position.column,
        }
    }
}

impl fmt::Display for SourceLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.file.is_empty() {
            write!(f, "{}:{}", self.line, self.column)
        } else {
            write!(f, "{}:{}:{}", self.file, self.line, self.column)
        }
    }
}

/// A file that could not be read as `.arena` text: where, and what was wrong.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{location}: {kind}")]
pub struct SyntaxError {
    /// Where the problem is.
    pub location: SourceLocation,
    /// What the problem is.
    pub kind: SyntaxErrorKind,
}

/// The kinds of syntax error.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SyntaxErrorKind {
    /// A character that starts no token.
    #[error("unexpected character '{0}'")]
    UnexpectedCharacter(char),
    /// A `"` with no closing `"`.
    #[error("unterminated string")]
    UnterminatedString,
    /// A `/*` with no closing `*/`.
    #[error("unterminated comment")]
    UnterminatedComment,
    /// A number with a unit that is not a valid duration (unknown unit, negative, too large).
    #[error("invalid duration '{0}' (units us, ms, s, m; at most 10000000s)")]
    InvalidDuration(String),
    /// Digits that are not a valid integer or real (too large, or two decimal points).
    #[error("invalid number '{0}'")]
    InvalidNumber(String),
    /// The parser found `found` where it needed `expected`.
    #[error("expected {expected}, found {found}")]
    UnexpectedToken {
        /// A description of the token found.
        found: String,
        /// What the grammar allows here.
        expected: String,
    },
    /// A property or value the declaration does not accept.
    #[error("invalid property '{name}' in {context}")]
    InvalidProperty {
        /// The property (or value) at fault.
        name: String,
        /// The declaration and the rule it breaks.
        context: String,
    },
    /// Syntax that is recognised but not supported.
    #[error("not supported: {0}")]
    Unsupported(String),
    /// Expressions or blocks nested deeper than the parser allows.
    #[error("{what} nested deeper than {limit} levels")]
    TooDeep {
        /// What is nested (`expression`, `block`).
        what: &'static str,
        /// The limit.
        limit: usize,
    },
    /// A path that can never be read, such as `body[""]`.
    #[error(
        "the path '{0}' can never be read (a bracketed key may not be empty or hold unbalanced brackets)"
    )]
    UnreadablePath(String),
}
