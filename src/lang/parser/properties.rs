// Copyright (c) 2026 the Sarita project authors

//! Name lists and `name: literal` property lists.

use super::Parser;
use crate::lang::error::{Position, SyntaxError};
use crate::lang::token::TokenKind;
use crate::value::real_text;

/// A `name: literal` entry of a property or argument list.
pub(super) struct Property {
    pub(super) name: String,
    pub(super) value: TokenKind,
    pub(super) position: Position,
}

impl Parser<'_> {
    /// `[ A, B, C ]`
    pub(super) fn name_list(&mut self, what: &str) -> Result<Vec<String>, SyntaxError> {
        self.expect(&TokenKind::LBracket, &format!("'[' opening {what}"))?;
        let mut names = Vec::new();
        while *self.peek() != TokenKind::RBracket && !self.at_end() {
            names.push(self.expect_identifier(&format!("identifier in {what}"))?);
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RBracket, &format!("']' closing {what}"))?;
        Ok(names)
    }

    /// `open name: literal (, name: literal)* close`; names may be identifiers or keywords (`latency`).
    pub(super) fn properties(
        &mut self,
        open: &TokenKind,
        close: &TokenKind,
        context: &str,
    ) -> Result<Vec<Property>, SyntaxError> {
        self.expect(open, &format!("opening {context}"))?;
        let mut properties = Vec::new();
        while self.peek() != close && !self.at_end() {
            let position = self.position();
            let name = match self.peek() {
                TokenKind::Identifier(name) => name.clone(),
                TokenKind::Keyword(keyword) => keyword.as_str().to_owned(),
                _ => return Err(self.unexpected(format!("property name in {context}"))),
            };
            self.advance();
            self.expect(&TokenKind::Colon, &format!("':' after property '{name}'"))?;
            if !is_literal(self.peek()) {
                return Err(self.unexpected(format!("literal value for property '{name}'")));
            }
            let value = self.advance();
            properties.push(Property {
                name,
                value,
                position,
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(close, &format!("closing {context}"))?;
        Ok(properties)
    }
}

/// Whether `kind` is a literal accepted as a property value.
pub(super) fn is_literal(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Str(_)
            | TokenKind::Integer(_)
            | TokenKind::Real(_)
            | TokenKind::Duration(_)
            | TokenKind::Boolean(_)
            | TokenKind::Identifier(_)
    )
}

/// A literal property value as text (reals as Swift prints them, durations in canonical form).
pub(super) fn literal_text(kind: &TokenKind) -> String {
    match kind {
        TokenKind::Str(text) | TokenKind::Identifier(text) => text.clone(),
        TokenKind::Integer(i) => i.to_string(),
        TokenKind::Real(r) => real_text(*r),
        TokenKind::Duration(d) => d.to_string(),
        TokenKind::Boolean(b) => b.to_string(),
        _ => String::new(),
    }
}
