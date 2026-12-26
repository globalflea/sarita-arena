// Copyright (c) 2026 the Sarita project authors

//! Text to tokens. The lexer never stops: a mistake is recorded and leaves a [`TokenKind::Bad`] token, which the
//! parser passes over without a second error.

mod comments;
mod literals;
mod token;

pub(crate) use token::{Token, TokenKind};

use crate::error::{Issues, Place};
use comments::Documentation;

/// The symbols, longest first.
const SYMBOLS: [&str; 20] = [
    "..=", "..", "=>", "{", "}", "(", ")", "[", "]", ",", ";", ":", "=", "@", "+", "-", "*", "/",
    "^", ".",
];

/// The tokens of `text` (file number `file`), ending with [`TokenKind::End`].
pub(crate) fn tokenize(text: &str, file: usize, issues: &mut Issues) -> Vec<Token> {
    let mut lexer = Lexer {
        chars: text.chars().collect(),
        index: 0,
        place: Place {
            file,
            line: 1,
            column: 1,
        },
        documentation: None,
        issues,
    };
    let mut tokens = Vec::new();
    loop {
        let token = lexer.next_token();
        let end = token.kind == TokenKind::End;
        tokens.push(token);
        if end {
            return tokens;
        }
    }
}

struct Lexer<'a> {
    chars: Vec<char>,
    index: usize,
    place: Place,
    /// The documentation comment waiting for its token.
    documentation: Option<Documentation>,
    issues: &'a mut Issues,
}

impl Lexer<'_> {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.index.saturating_add(ahead)).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek(0)?;
        self.index = self.index.saturating_add(1);
        if c == '\n' {
            self.place.line = self.place.line.saturating_add(1);
            self.place.column = 1;
        } else {
            self.place.column = self.place.column.saturating_add(1);
        }
        Some(c)
    }

    fn starts_with(&self, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(i, c)| self.peek(i) == Some(c))
    }

    fn next_token(&mut self) -> Token {
        self.skip_space_and_comments();
        let place = self.place;
        let kind = self.kind(place);
        Token {
            kind,
            place,
            documentation: self.documentation.take().map(|d| d.text),
        }
    }

    fn kind(&mut self, place: Place) -> TokenKind {
        let Some(first) = self.peek(0) else {
            return TokenKind::End;
        };
        match first {
            '`' => return self.quoted_name(place),
            '"' => return self.string(place),
            '\'' => return self.character(place),
            c if c.is_ascii_digit() => return self.number(place),
            c if is_name_character(c) => {
                return TokenKind::Name {
                    text: self.word(),
                    quoted: false,
                };
            }
            _ => {}
        }
        if let Some(symbol) = SYMBOLS.into_iter().find(|s| self.starts_with(s)) {
            for _ in symbol.chars() {
                self.bump();
            }
            return TokenKind::Symbol(symbol);
        }
        self.bump();
        let shown = first.escape_debug();
        if first.is_alphabetic() {
            self.issues.add_expecting(
                place,
                format!("'{shown}' cannot be part of a bare name"),
                "a name in backticks",
            );
        } else {
            self.issues
                .add(place, format!("unexpected character '{shown}'"));
        }
        TokenKind::Bad
    }

    /// The run of name characters here.
    fn word(&mut self) -> String {
        let mut text = String::new();
        while let Some(c) = self.peek(0).filter(|c| is_name_character(*c)) {
            text.push(c);
            self.bump();
        }
        text
    }
}

fn is_name_character(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}
