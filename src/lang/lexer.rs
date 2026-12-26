// Copyright (c) 2026 the Sarita project authors

//! The lexer: `.arena` text to tokens.

mod comments;

use super::Duration;
use super::error::{Position, SourceLocation, SyntaxError, SyntaxErrorKind};
use super::token::{Keyword, Token, TokenKind};
pub(crate) use comments::DocComment;

/// Cuts `source` into tokens, ending with [`TokenKind::Eof`]. `file` names the source in error locations.
///
/// Comments (`// …`, `# …`, `/* … */`, and the documentation forms `/// …` and `/** … */`) and whitespace are skipped. Lines end at `\n`; a `\r` before it is
/// ordinary whitespace, so files with Windows line endings get the same line numbers.
pub fn tokenize(source: &str, file: &str) -> Result<Vec<Token>, SyntaxError> {
    lex(source, file).map(|lexed| lexed.tokens)
}

/// What the parser reads: the tokens, and the comments beside them.
pub(crate) struct Lexed {
    pub(crate) tokens: Vec<Token>,
    /// The documentation comments, in order.
    pub(crate) documentation: Vec<DocComment>,
    /// Where the first ordinary comment is.
    pub(crate) ordinary: Option<Position>,
}

/// [`tokenize`], keeping the documentation comments (`/// …`, `/** … */`).
pub(crate) fn lex(source: &str, file: &str) -> Result<Lexed, SyntaxError> {
    Lexer {
        chars: source.chars().collect(),
        index: 0,
        position: Position::START,
        file,
        documentation: Vec::new(),
        ordinary: None,
    }
    .run()
}

/// Whether `source` contains a comment of any form outside string literals, documentation comments included. What
/// printing the parsed file would lose is told by [`first_lost_comment`](super::first_lost_comment).
pub fn contains_comments(source: &str) -> bool {
    let mut chars = source.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            match c {
                '\\' => {
                    chars.next();
                }
                '"' => in_string = false,
                _ => {}
            }
        } else if c == '"' {
            in_string = true;
        } else if c == '#' || (c == '/' && matches!(chars.peek(), Some('/' | '*'))) {
            return true;
        }
    }
    false
}

struct Lexer<'a> {
    chars: Vec<char>,
    index: usize,
    position: Position,
    file: &'a str,
    documentation: Vec<DocComment>,
    ordinary: Option<Position>,
}

impl Lexer<'_> {
    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.index + offset).copied()
    }

    /// Consumes one character, keeping the line and column up to date.
    fn bump(&mut self) -> Option<char> {
        let c = self.peek_at(0)?;
        self.index += 1;
        if c == '\n' {
            self.position.line += 1;
            self.position.column = 1;
        } else {
            self.position.column += 1;
        }
        Some(c)
    }

    fn error(&self, at: Position, kind: SyntaxErrorKind) -> SyntaxError {
        SyntaxError {
            location: SourceLocation::new(self.file, at),
            kind,
        }
    }

    fn run(mut self) -> Result<Lexed, SyntaxError> {
        let mut tokens = Vec::new();
        while let Some(c) = self.peek_at(0) {
            if c.is_whitespace() {
                self.bump();
                continue;
            }
            let next = self.peek_at(1);
            if c == '#' || (c == '/' && next == Some('/')) {
                self.line_comment(tokens.len());
                continue;
            }
            let start = self.position;
            if c == '/' && next == Some('*') {
                self.block_comment(tokens.len())?;
                continue;
            }
            let kind = if c == '"' {
                self.string(start)?
            } else if c.is_numeric() {
                self.number(start)?
            } else if c.is_alphabetic() || c == '_' {
                self.word()
            } else if let Some(kind) = self.operator() {
                kind
            } else {
                return Err(self.error(start, SyntaxErrorKind::UnexpectedCharacter(c)));
            };
            tokens.push(Token {
                kind,
                position: start,
            });
        }
        tokens.push(Token {
            kind: TokenKind::Eof,
            position: self.position,
        });
        Ok(Lexed {
            tokens,
            documentation: self.documentation,
            ordinary: self.ordinary,
        })
    }

    /// `"…"` with the escapes `\n`, `\t`, `\"`, `\\`; any other escaped character stands for itself.
    fn string(&mut self, start: Position) -> Result<TokenKind, SyntaxError> {
        self.bump();
        let mut text = String::new();
        while let Some(c) = self.bump() {
            match c {
                '"' => return Ok(TokenKind::Str(text)),
                '\\' => match self.bump() {
                    Some('n') => text.push('\n'),
                    Some('t') => text.push('\t'),
                    Some(other) => text.push(other),
                    None => text.push('\\'),
                },
                other => text.push(other),
            }
        }
        Err(self.error(start, SyntaxErrorKind::UnterminatedString))
    }

    /// Digits with at most one run of `.digits`, then an optional unit making it a duration.
    fn number(&mut self, start: Position) -> Result<TokenKind, SyntaxError> {
        let mut digits = String::new();
        let mut is_real = false;
        while let Some(c) = self.peek_at(0) {
            let fraction = c == '.' && self.peek_at(1).is_some_and(char::is_numeric);
            if !(c.is_numeric() || fraction) {
                break;
            }
            is_real |= c == '.';
            digits.push(c);
            self.bump();
        }
        let mut unit = String::new();
        while let Some(c) = self.peek_at(0).filter(|c| c.is_alphabetic() || *c == '%') {
            unit.push(c);
            self.bump();
        }
        if !unit.is_empty() {
            return duration(&digits, &unit)
                .map(TokenKind::Duration)
                .ok_or_else(|| {
                    self.error(
                        start,
                        SyntaxErrorKind::InvalidDuration(format!("{digits}{unit}")),
                    )
                });
        }
        let parsed = if is_real {
            digits
                .parse::<f64>()
                .ok()
                .filter(|r| r.is_finite())
                .map(TokenKind::Real)
        } else {
            digits.parse::<i64>().ok().map(TokenKind::Integer)
        };
        parsed.ok_or_else(|| self.error(start, SyntaxErrorKind::InvalidNumber(digits)))
    }

    fn word(&mut self) -> TokenKind {
        let mut word = String::new();
        while let Some(c) = self
            .peek_at(0)
            .filter(|c| c.is_alphabetic() || c.is_numeric() || *c == '_' || *c == '-')
        {
            word.push(c);
            self.bump();
        }
        match word.as_str() {
            "true" => TokenKind::Boolean(true),
            "false" => TokenKind::Boolean(false),
            text => {
                Keyword::from_text(text).map_or(TokenKind::Identifier(word), TokenKind::Keyword)
            }
        }
    }

    fn operator(&mut self) -> Option<TokenKind> {
        let c = self.peek_at(0)?;
        let next = self.peek_at(1);
        let (kind, length) = match (c, next) {
            ('<', Some('-')) if self.peek_at(2) == Some('>') => (TokenKind::BidirectionalLink, 3),
            ('-', Some('>')) => (TokenKind::Arrow, 2),
            ('=', Some('=')) => (TokenKind::EqualEqual, 2),
            ('!', Some('=')) => (TokenKind::NotEqual, 2),
            ('<', Some('=')) => (TokenKind::LessEqual, 2),
            ('>', Some('=')) => (TokenKind::GreaterEqual, 2),
            ('&', Some('&')) => (TokenKind::AndAnd, 2),
            ('|', Some('|')) => (TokenKind::OrOr, 2),
            _ => (single(c)?, 1),
        };
        for _ in 0..length {
            self.bump();
        }
        Some(kind)
    }
}

fn single(c: char) -> Option<TokenKind> {
    Some(match c {
        '.' => TokenKind::Dot,
        ',' => TokenKind::Comma,
        ':' => TokenKind::Colon,
        ';' => TokenKind::Semicolon,
        '+' => TokenKind::Plus,
        '-' => TokenKind::Minus,
        '*' => TokenKind::Star,
        '/' => TokenKind::Slash,
        '%' => TokenKind::Percent,
        '!' => TokenKind::Bang,
        '<' => TokenKind::Less,
        '>' => TokenKind::Greater,
        '(' => TokenKind::LParen,
        ')' => TokenKind::RParen,
        '{' => TokenKind::LBrace,
        '}' => TokenKind::RBrace,
        '[' => TokenKind::LBracket,
        ']' => TokenKind::RBracket,
        _ => return None,
    })
}

/// `digits` in `unit` (case-insensitive `us`, `ms`, `s`, `m`), rounded to whole microseconds and bounded.
fn duration(digits: &str, unit: &str) -> Option<Duration> {
    let number: f64 = digits.parse().ok()?;
    let scale = match unit.to_lowercase().as_str() {
        "us" => 1.0,
        "ms" => 1_000.0,
        "s" => 1_000_000.0,
        "m" => 60_000_000.0,
        _ => return None,
    };
    Duration::from_micros_f64(number * scale)
}
