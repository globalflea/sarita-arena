// Copyright (c) 2026 the Sarita project authors

//! Tokens: what the lexer cuts a file into.

use std::fmt;

use super::Duration;
use super::error::Position;

macro_rules! keywords {
    ($($(#[$doc:meta])* $variant:ident => $text:literal,)*) => {
        /// A reserved word of the language. A keyword cannot be a name, and cannot follow a `.` in a path
        /// (`body.at` is a syntax error; write `body["at"]`).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Keyword {
            $($(#[$doc])* #[doc = concat!("`", $text, "`")] $variant,)*
        }

        impl Keyword {
            /// Every keyword.
            pub const ALL: &'static [Keyword] = &[$(Keyword::$variant,)*];

            /// The keyword as written in source.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Keyword::$variant => $text,)*
                }
            }

            /// The keyword spelled `text`, if it is one.
            pub fn from_text(text: &str) -> Option<Keyword> {
                match text {
                    $($text => Some(Keyword::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

keywords! {
    After => "after", Agenda => "agenda", All => "all", Always => "always", Array => "array",
    Arrive => "arrive", Assert => "assert", At => "at", Barrier => "barrier", Boolean => "boolean",
    Cast => "cast", Chaos => "chaos", Crash => "crash", Delay => "delay", Description => "description",
    Drop => "drop", Emit => "emit", Entails => "entails", Eventually => "eventually", Every => "every",
    For => "for", From => "from", Heal => "heal", Headers => "headers", Import => "import",
    Include => "include", Integer => "integer", Invariants => "invariants", Is => "is", Latency => "latency",
    Link => "link", Mesh => "mesh", Mock => "mock", Node => "node", Not => "not", Number => "number",
    Object => "object", On => "on", Partition => "partition", Path => "path", Payload => "payload",
    Phase => "phase", Plays => "plays", Rate => "rate", Real => "real", Requires => "requires",
    Response => "response", Restart => "restart", Role => "role", Rule => "rule", Salience => "salience",
    Scenario => "scenario", Scene => "scene", Scoped => "scoped", Share => "share", Signal => "signal",
    Storyline => "storyline", String => "string", Tempo => "tempo", Then => "then", Timeline => "timeline",
    Timeout => "timeout", To => "to", Topology => "topology", Trigger => "trigger", Validate => "validate",
    When => "when", Within => "within",
}

/// What a token is.
#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    /// A reserved word.
    Keyword(Keyword),
    /// A name: a letter or `_`, then letters, digits, `_` and `-`.
    Identifier(String),
    /// A string literal, escapes resolved.
    Str(String),
    /// Digits without a decimal point.
    Integer(i64),
    /// Digits with a decimal point.
    Real(f64),
    /// A number with a unit (`us`, `ms`, `s`, `m`).
    Duration(Duration),
    /// `true` or `false`.
    Boolean(bool),
    /// `->`
    Arrow,
    /// `<->`
    BidirectionalLink,
    /// `.`
    Dot,
    /// `,`
    Comma,
    /// `:`
    Colon,
    /// `;`
    Semicolon,
    /// `+`
    Plus,
    /// `-`
    Minus,
    /// `*`
    Star,
    /// `/`
    Slash,
    /// `%`
    Percent,
    /// `!`
    Bang,
    /// `&&`
    AndAnd,
    /// `||`
    OrOr,
    /// `==`
    EqualEqual,
    /// `!=`
    NotEqual,
    /// `<`
    Less,
    /// `<=`
    LessEqual,
    /// `>`
    Greater,
    /// `>=`
    GreaterEqual,
    /// `(`
    LParen,
    /// `)`
    RParen,
    /// `{`
    LBrace,
    /// `}`
    RBrace,
    /// `[`
    LBracket,
    /// `]`
    RBracket,
    /// The end of the file.
    Eof,
}

impl TokenKind {
    /// The symbol of a punctuation token, or `None` for words, literals and the end of the file.
    pub fn symbol(&self) -> Option<&'static str> {
        Some(match self {
            TokenKind::Arrow => "->",
            TokenKind::BidirectionalLink => "<->",
            TokenKind::Dot => ".",
            TokenKind::Comma => ",",
            TokenKind::Colon => ":",
            TokenKind::Semicolon => ";",
            TokenKind::Plus => "+",
            TokenKind::Minus => "-",
            TokenKind::Star => "*",
            TokenKind::Slash => "/",
            TokenKind::Percent => "%",
            TokenKind::Bang => "!",
            TokenKind::AndAnd => "&&",
            TokenKind::OrOr => "||",
            TokenKind::EqualEqual => "==",
            TokenKind::NotEqual => "!=",
            TokenKind::Less => "<",
            TokenKind::LessEqual => "<=",
            TokenKind::Greater => ">",
            TokenKind::GreaterEqual => ">=",
            TokenKind::LParen => "(",
            TokenKind::RParen => ")",
            TokenKind::LBrace => "{",
            TokenKind::RBrace => "}",
            TokenKind::LBracket => "[",
            TokenKind::RBracket => "]",
            _ => return None,
        })
    }
}

impl fmt::Display for TokenKind {
    /// A description for error messages: `keyword 'at'`, `identifier 'Hub'`, `'->'`, `end of file`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TokenKind::Keyword(k) => write!(f, "keyword '{}'", k.as_str()),
            TokenKind::Identifier(name) => write!(f, "identifier '{name}'"),
            TokenKind::Str(text) => write!(f, "string {text:?}"),
            TokenKind::Integer(i) => write!(f, "integer {i}"),
            TokenKind::Real(r) => write!(f, "real {r}"),
            TokenKind::Duration(d) => write!(f, "duration {d}"),
            TokenKind::Boolean(b) => write!(f, "boolean {b}"),
            TokenKind::Eof => f.write_str("end of file"),
            other => write!(f, "'{}'", other.symbol().unwrap_or("?")),
        }
    }
}

/// A token and where it starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    /// What the token is.
    pub kind: TokenKind,
    /// Where its first character is.
    pub position: Position,
}
