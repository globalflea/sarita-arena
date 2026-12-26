// Copyright (c) 2026 the Sarita project authors

//! Environment files.

use std::collections::BTreeMap;

use super::Parser;
use crate::lang::ast::{Component, ComponentKind, Environment, Properties, TlsBlock};
use crate::lang::error::SyntaxError;
use crate::lang::token::{Keyword, TokenKind};
use crate::value::{Object, Value, real_text};

impl Parser<'_> {
    /// `environment "name" { setting | component }`.
    pub(super) fn environment(&mut self) -> Result<Environment, SyntaxError> {
        let documentation = self.documentation();
        if !self.take_word("environment") {
            return Err(self.unexpected("'environment'"));
        }
        let name = self.expect_string("environment name")?;
        self.expect(&TokenKind::LBrace, "'{' opening the environment")?;
        let mut components = Vec::new();
        let mut properties = Properties::new();
        while *self.peek() != TokenKind::RBrace && !self.at_end() {
            let position = self.position();
            if let TokenKind::Identifier(word) = self.peek()
                && ComponentKind::from_word(word).is_none()
                && *self.peek_next() == TokenKind::Colon
            {
                let word = word.clone();
                self.advance();
                self.advance();
                properties.insert(word, self.member_value()?);
                self.eat(&TokenKind::Semicolon);
                continue;
            }
            let component_documentation = self.documentation();
            // `mock` and `real` are keywords of the scenario language (`real` is also a type name after `is`).
            let kind = if self.eat_keyword(Keyword::Mock) {
                ComponentKind::Mock
            } else if self.eat_keyword(Keyword::Real) {
                ComponentKind::Real
            } else if let Some(kind) = match self.peek() {
                TokenKind::Identifier(word) => ComponentKind::from_word(word),
                _ => None,
            } {
                self.advance();
                kind
            } else {
                return Err(
                    self.unexpected("component kind (uut, mock, real, proxy, broker, adapter)")
                );
            };
            let component_name = self.endpoint(&format!("{kind} name"))?;
            self.expect(
                &TokenKind::LBrace,
                &format!("'{{' opening {kind} {component_name}"),
            )?;
            let mut component = Component {
                kind,
                name: component_name,
                properties: Properties::new(),
                places: BTreeMap::new(),
                env: Properties::new(),
                config: None,
                tls: None,
                location: self.location(position),
                documentation: component_documentation,
            };
            self.component_body(&mut component)?;
            self.expect(
                &TokenKind::RBrace,
                &format!("'}}' closing {kind} {}", component.name),
            )?;
            self.eat(&TokenKind::Semicolon);
            components.push(component);
        }
        self.expect(&TokenKind::RBrace, "'}' closing the environment")?;
        Ok(Environment {
            name,
            components,
            properties,
            documentation,
        })
    }

    fn component_body(&mut self, component: &mut Component) -> Result<(), SyntaxError> {
        while *self.peek() != TokenKind::RBrace && !self.at_end() {
            let start = self.position();
            let key = self.member_name()?;
            if key == "tls" && *self.peek() == TokenKind::LBrace {
                self.advance();
                let location = self.location(start);
                let block = component.tls.get_or_insert_with(|| TlsBlock {
                    members: Vec::new(),
                    location,
                });
                while *self.peek() != TokenKind::RBrace && !self.at_end() {
                    let at = self.position();
                    let name = self.member_name()?;
                    self.expect(&TokenKind::Colon, &format!("':' after {name}"))?;
                    let value = self.member_value()?;
                    block.members.push((name, value, self.location(at)));
                    self.eat(&TokenKind::Semicolon);
                }
                self.expect(&TokenKind::RBrace, "'}' closing tls")?;
                self.eat(&TokenKind::Semicolon);
                continue;
            }
            if key == "env" && *self.peek() == TokenKind::LBrace {
                self.advance();
                while *self.peek() != TokenKind::RBrace && !self.at_end() {
                    let variable = self.member_name()?;
                    self.expect(&TokenKind::Colon, &format!("':' after {variable}"))?;
                    component.env.insert(variable, self.member_value()?);
                    self.eat(&TokenKind::Semicolon);
                }
                self.expect(&TokenKind::RBrace, "'}' closing env")?;
                self.eat(&TokenKind::Semicolon);
                continue;
            }
            if key == "config" && *self.peek() == TokenKind::LBrace {
                self.advance();
                let config = component.config.get_or_insert_with(Object::new);
                while *self.peek() != TokenKind::RBrace && !self.at_end() {
                    let name = self.member_name()?;
                    self.expect(&TokenKind::Colon, &format!("':' after {name}"))?;
                    let value = self.config_value()?;
                    config.insert(name, value);
                    self.eat(&TokenKind::Semicolon);
                }
                self.expect(&TokenKind::RBrace, "'}' closing config")?;
                self.eat(&TokenKind::Semicolon);
                continue;
            }
            self.expect(&TokenKind::Colon, &format!("':' after {key}"))?;
            component.places.insert(key.clone(), self.location(start));
            component.properties.insert(key, self.member_value()?);
            self.eat(&TokenKind::Semicolon);
        }
        Ok(())
    }

    /// An identifier or any keyword spelled as a word (`timeout`, `path`).
    fn member_name(&mut self) -> Result<String, SyntaxError> {
        let name = match self.peek() {
            TokenKind::Identifier(name) => name.clone(),
            TokenKind::Keyword(keyword) => keyword.as_str().to_owned(),
            _ => return Err(self.unexpected("member name")),
        };
        self.advance();
        Ok(name)
    }

    /// A `config` value: a string or bare word (text), an integer or real (with an optional `-`), a boolean, or a
    /// duration (its text, `500ms`).
    fn config_value(&mut self) -> Result<Value, SyntaxError> {
        let negative = self.eat(&TokenKind::Minus);
        let value = match (self.peek(), negative) {
            (TokenKind::Integer(i), _) => {
                Value::Integer(if negative { i.saturating_neg() } else { *i })
            }
            (TokenKind::Real(r), _) => Value::Real(if negative { -r } else { *r }),
            (TokenKind::Str(text) | TokenKind::Identifier(text), false) => {
                Value::String(text.clone())
            }
            (TokenKind::Boolean(b), false) => Value::Boolean(*b),
            (TokenKind::Duration(d), false) => Value::String(d.to_string()),
            _ => return Err(self.unexpected("a value (string, number, boolean, duration or word)")),
        };
        self.advance();
        Ok(value)
    }

    /// A string, number, duration (as `<n>us`), boolean or bare word, as text.
    fn member_value(&mut self) -> Result<String, SyntaxError> {
        let text = match self.peek() {
            TokenKind::Str(text) | TokenKind::Identifier(text) => text.clone(),
            TokenKind::Integer(i) => i.to_string(),
            TokenKind::Real(r) => real_text(*r),
            TokenKind::Duration(d) => format!("{}us", d.as_micros()),
            TokenKind::Boolean(b) => b.to_string(),
            _ => return Err(self.unexpected("a value (string, number, duration or word)")),
        };
        self.advance();
        Ok(text)
    }
}
