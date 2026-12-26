// Copyright (c) 2026 the Sarita project authors

//! Roles and mock declarations.

use super::Parser;
use super::properties::{is_literal, literal_text};
use super::topology::{MAX_MOCK_INSTANCES, text_map};
use crate::lang::ast::{Mock, MockRange, Properties, Role};
use crate::lang::error::SyntaxError;
use crate::lang::source_map::SourcePath;
use crate::lang::token::{Keyword, TokenKind};

impl Parser<'_> {
    /// After `role`: `Name[(params)] { attribute: value; signal S at "x"; rule … }`.
    pub(super) fn role(&mut self) -> Result<Role, SyntaxError> {
        let documentation = self.declared_documentation();
        let at = self.location(self.previous_position());
        let name = self.expect_identifier("role identifier")?;
        self.source_map.record(SourcePath::Role(name.clone()), at);
        let parameters = text_map(self.optional_properties(
            TokenKind::LParen,
            TokenKind::RParen,
            "role parameter list",
        )?);
        self.expect(&TokenKind::LBrace, "'{' opening role body")?;
        let mut role = Role {
            name,
            parameters,
            attributes: Properties::new(),
            signals: Properties::new(),
            rules: Vec::new(),
            documentation,
        };
        let enclosing = self.current_role.replace(role.name.clone());
        let body = self.role_body(&mut role);
        self.current_role = enclosing;
        body?;
        self.expect(&TokenKind::RBrace, "'}' closing role")?;
        Ok(role)
    }

    fn role_body(&mut self, role: &mut Role) -> Result<(), SyntaxError> {
        while *self.peek() != TokenKind::RBrace && !self.at_end() {
            if self.eat_keyword(Keyword::Rule) {
                role.rules.push(self.rule()?);
            } else if self.eat_keyword(Keyword::Signal) {
                let signal = self.expect_identifier("signal name")?;
                self.expect_keyword(Keyword::At, "'at' after signal name")?;
                role.signals
                    .insert(signal, self.expect_string("signal source string")?);
                self.eat(&TokenKind::Semicolon);
            } else if let TokenKind::Identifier(key) = self.peek() {
                let key = key.clone();
                self.advance();
                self.expect(&TokenKind::Colon, "':' after attribute key")?;
                if !is_literal(self.peek()) {
                    return Err(self.unexpected(format!("literal value for attribute '{key}'")));
                }
                let value = self.advance();
                role.attributes.insert(key, literal_text(&value));
                self.eat(&TokenKind::Semicolon);
            } else if !self.eat(&TokenKind::Semicolon) {
                return Err(self.unexpected("role member (attribute, signal, rule)"));
            }
        }
        Ok(())
    }

    /// After `mock`: `Name[first..last]: "rules.grl" [properties]`.
    pub(super) fn mock(&mut self) -> Result<Mock, SyntaxError> {
        let documentation = self.declared_documentation();
        let position = self.previous_position();
        let name = self.expect_identifier("mock name")?;
        let mut range = None;
        if self.eat(&TokenKind::LBracket) {
            let first = self.expect_integer("first index of the mock range")?;
            self.expect(&TokenKind::Dot, "'..' in the mock range")?;
            self.expect(&TokenKind::Dot, "'..' in the mock range")?;
            let last = self.expect_integer("last index of the mock range")?;
            self.expect(&TokenKind::RBracket, "']' closing the mock range")?;
            match (u64::try_from(first), u64::try_from(last)) {
                (Ok(first), Ok(last)) if last >= first && last - first < MAX_MOCK_INSTANCES => {
                    range = Some(MockRange { first, last });
                }
                _ => {
                    return Err(self.invalid_property(
                        position,
                        format!("{first}..{last}"),
                        format!("mock {name} range"),
                    ));
                }
            }
        }
        self.expect(&TokenKind::Colon, "':' after mock name")?;
        let source = self.expect_string("mock rules file (a string)")?;
        let mut properties = Vec::new();
        if *self.peek() == TokenKind::LBracket {
            properties = self.properties(
                &TokenKind::LBracket,
                &TokenKind::RBracket,
                "mock property list",
            )?;
            if let Some(unknown) = properties
                .iter()
                .find(|p| !Mock::KNOWN_PROPERTIES.contains(&p.name.as_str()))
            {
                return Err(self.invalid_property(
                    unknown.position,
                    &unknown.name,
                    format!("mock {name}"),
                ));
            }
        }
        self.eat(&TokenKind::Semicolon);
        let location = self.location(position);
        self.source_map
            .record(SourcePath::Mock(name.clone()), location);
        Ok(Mock {
            name,
            range,
            source,
            properties: text_map(properties),
            documentation,
        })
    }

    fn expect_integer(&mut self, what: &str) -> Result<i64, SyntaxError> {
        match *self.peek() {
            TokenKind::Integer(value) => {
                self.advance();
                Ok(value)
            }
            _ => Err(self.unexpected(what)),
        }
    }
}
