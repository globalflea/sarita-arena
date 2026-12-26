// Copyright (c) 2026 the Sarita project authors

//! Numbers, strings, characters and names in backticks.

use super::{Lexer, TokenKind};
use crate::error::Place;

impl Lexer<'_> {
    /// Digits: decimal, `0x…` or `0b…`; `_` may stand between digits.
    pub(super) fn number(&mut self, place: Place) -> TokenKind {
        let written = self.word();
        // `0.5` (but not the range `0..5`): fractions are written as divisions, which are exact.
        if self.peek(0) == Some('.') && self.peek(1).is_some_and(|c| c.is_ascii_digit()) {
            self.bump();
            let fraction = self.word();
            self.issues.add_expecting(
                place,
                format!("decimal fraction {written}.{fraction}"),
                "a whole number, or a division such as `1 / 2`",
            );
            return TokenKind::Bad;
        }
        let digits = written.replace('_', "");
        let (digits, radix) = match digits.split_at_checked(2) {
            Some(("0x", hexadecimal)) => (hexadecimal, 16),
            Some(("0b", binary)) => (binary, 2),
            _ => (digits.as_str(), 10),
        };
        match i128::from_str_radix(digits, radix) {
            Ok(value) => TokenKind::Integer(value),
            Err(_) => {
                self.issues.add_expecting(
                    place,
                    format!("invalid number `{written}`"),
                    "decimal, `0x…` or `0b…` digits; a name that starts with a digit is written in backticks",
                );
                TokenKind::Bad
            }
        }
    }

    /// A name in backticks; a backtick inside is doubled.
    pub(super) fn quoted_name(&mut self, place: Place) -> TokenKind {
        self.bump();
        let mut text = String::new();
        loop {
            match (self.peek(0), self.peek(1)) {
                (Some('`'), Some('`')) => {
                    text.push('`');
                    self.bump();
                    self.bump();
                }
                (Some('`'), _) => {
                    self.bump();
                    break;
                }
                (Some(c), _) if c != '\n' => {
                    text.push(c);
                    self.bump();
                }
                _ => {
                    self.issues.add_expecting(
                        place,
                        "unterminated name",
                        "a closing backtick on the same line",
                    );
                    return TokenKind::Bad;
                }
            }
        }
        if text.is_empty() || text.chars().any(char::is_control) {
            self.issues.add(
                place,
                "a name in backticks may not be empty or hold control characters",
            );
            return TokenKind::Bad;
        }
        TokenKind::Name { text, quoted: true }
    }

    pub(super) fn string(&mut self, place: Place) -> TokenKind {
        self.bump();
        let mut text = String::new();
        loop {
            match self.peek(0) {
                Some('"') => {
                    self.bump();
                    return TokenKind::Text(text);
                }
                Some('\n') | None => {
                    self.issues.add_expecting(
                        place,
                        "unterminated string",
                        "a closing `\"` on the same line",
                    );
                    return TokenKind::Bad;
                }
                Some(_) => match self.escaped() {
                    Some(c) => text.push(c),
                    None => {
                        while !matches!(self.peek(0), Some('"' | '\n') | None) {
                            self.bump();
                        }
                        if self.peek(0) == Some('"') {
                            self.bump();
                        }
                        return TokenKind::Bad;
                    }
                },
            }
        }
    }

    pub(super) fn character(&mut self, place: Place) -> TokenKind {
        self.bump();
        if !matches!(self.peek(0), Some('\'' | '\n') | None) {
            let Some(c) = self.escaped() else {
                return TokenKind::Bad;
            };
            if self.peek(0) == Some('\'') {
                self.bump();
                return TokenKind::Character(c);
            }
        }
        self.issues.add_expecting(
            place,
            "invalid character",
            "one character between single quotes",
        );
        TokenKind::Bad
    }

    /// One character, or an escape: `\\`, `\"`, `\'`, `\n`, `\r`, `\t`, `\0`.
    fn escaped(&mut self) -> Option<char> {
        let place = self.place;
        let c = self.bump()?;
        if c != '\\' {
            return Some(c);
        }
        let plain = match self.peek(0) {
            Some(c @ ('\\' | '"' | '\'')) => Some(c),
            Some('n') => Some('\n'),
            Some('r') => Some('\r'),
            Some('t') => Some('\t'),
            Some('0') => Some('\0'),
            _ => None,
        };
        if plain.is_none() {
            self.issues.add_expecting(
                place,
                "unknown escape",
                r#"`\\`, `\"`, `\'`, `\n`, `\r`, `\t` or `\0`"#,
            );
        } else {
            self.bump();
        }
        plain
    }
}
