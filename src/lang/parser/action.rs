// Copyright (c) 2026 the Sarita project authors

//! The statements of a rule's `then` block.

use std::collections::BTreeMap;

use super::Parser;
use crate::lang::ast::{Action, Emit, Expr, Literal, ShareTarget};
use crate::lang::error::SyntaxError;
use crate::lang::source_map::SourcePath;
use crate::lang::token::{Keyword, TokenKind};

impl Parser<'_> {
    /// One action; `path` is its source-map path.
    pub(super) fn action(&mut self, path: SourcePath) -> Result<Action, SyntaxError> {
        let location = self.location(self.position());
        self.source_map.record(path.clone(), location);
        let action = if self.eat_keyword(Keyword::Scene) || self.eat_keyword(Keyword::Phase) {
            Action::Scene(self.expect_string("scene name string")?)
        } else if self.eat_keyword(Keyword::Emit) {
            Action::Emit(self.emit()?)
        } else if self.eat_keyword(Keyword::Share) {
            self.share()?
        } else if self.eat_keyword(Keyword::Arrive) {
            let actor = self.expect_identifier("actor name")?;
            self.expect_keyword(Keyword::At, "'at' keyword")?;
            let barrier = self.expect_string("barrier name string")?;
            Action::Arrive { actor, barrier }
        } else if self.eat_keyword(Keyword::Assert) {
            let documentation = self.declared_documentation();
            self.expect(&TokenKind::LParen, "'(' opening assert")?;
            let condition = self.expression()?;
            let mut message = None;
            if self.eat(&TokenKind::Comma) {
                message = Some(self.expect_string("assert message string")?);
            }
            self.expect(&TokenKind::RParen, "')' closing assert")?;
            Action::Assert {
                condition,
                message,
                documentation,
            }
        } else if self.eat_keyword(Keyword::Chaos) {
            Action::Chaos(self.chaos_fault()?)
        } else if self.eat_keyword(Keyword::After) {
            let delay = self.expect_duration("duration after 'after'")?;
            self.expect(&TokenKind::LBrace, "'{' opening after block")?;
            let actions = self.in_block(|parser| parser.after_block(&path))?;
            self.expect(&TokenKind::RBrace, "'}' closing after block")?;
            Action::After { delay, actions }
        } else if self.is_word("expect") || self.is_word("require") {
            // An expectation consumes its own trailing semicolon.
            return self.expectation();
        } else if self.take_word("log") {
            Action::Log(self.expect_string("log message string")?)
        } else if self.take_word("shell") {
            Action::Shell(self.shell_action()?)
        } else if self.take_word("http") {
            Action::Http(self.http_action()?)
        } else {
            return Err(self.unexpected(
                "action (scene, emit, share, arrive, assert, chaos, after, log, expect, require, shell, http)",
            ));
        };
        self.eat(&TokenKind::Semicolon);
        Ok(action)
    }

    fn after_block(&mut self, parent: &SourcePath) -> Result<Vec<Action>, SyntaxError> {
        let mut actions = Vec::new();
        while *self.peek() != TokenKind::RBrace && !self.at_end() {
            actions.push(self.action(nested_path(parent, actions.len()))?);
        }
        Ok(actions)
    }

    /// After `emit`: `Src -> Dst: "MESSAGE" [path "/x"] [headers { "k": "v" }] [payload expr] [as name]`.
    fn emit(&mut self) -> Result<Emit, SyntaxError> {
        let source = self.expect_identifier("emit source")?;
        self.expect(&TokenKind::Arrow, "'->' between emit source and target")?;
        let target = self.expect_identifier("emit target")?;
        self.expect(&TokenKind::Colon, "':' after emit target")?;
        let message = self.expect_string("emit action string")?;
        let mut path = None;
        if self.eat_keyword(Keyword::Path) {
            path = Some(self.expect_string("path string")?);
        }
        let mut headers = None;
        if self.eat_keyword(Keyword::Headers) {
            headers = Some(self.headers()?);
        }
        let mut payload = None;
        if self.eat_keyword(Keyword::Payload) {
            payload = Some(self.expression()?);
        }
        let mut exchange = None;
        if self.take_word("as") {
            exchange = Some(self.expect_identifier("exchange name after 'as'")?);
        }
        Ok(Emit {
            source,
            target,
            message,
            path,
            headers,
            payload,
            exchange,
        })
    }

    /// `{ "key": "value", … }`: an object literal whose values are all strings.
    pub(super) fn headers(&mut self) -> Result<BTreeMap<String, String>, SyntaxError> {
        let position = self.position();
        let Expr::Object(fields) = self.expression()? else {
            return Err(self.invalid_property(
                position,
                "headers",
                "emit (expected a { \"key\": \"value\" } literal)",
            ));
        };
        fields
            .into_iter()
            .map(|(key, value)| match value {
                Expr::Literal(Literal::String(text)) => Ok((key, text)),
                _ => Err(self.invalid_property(
                    position,
                    key,
                    "emit headers (values must be strings)",
                )),
            })
            .collect()
    }

    /// After `share`: `expr to [A, *]`.
    fn share(&mut self) -> Result<Action, SyntaxError> {
        let payload = self.expression()?;
        self.expect_keyword(Keyword::To, "'to' keyword after share payload")?;
        self.expect(&TokenKind::LBracket, "'[' opening share destination list")?;
        let mut destinations = Vec::new();
        while *self.peek() != TokenKind::RBracket && !self.at_end() {
            if self.eat(&TokenKind::Star) {
                destinations.push(ShareTarget::All);
            } else {
                destinations.push(ShareTarget::Node(
                    self.expect_identifier("share destination (node name or '*')")?,
                ));
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RBracket, "']' closing share destination list")?;
        Ok(Action::Share {
            payload,
            destinations,
        })
    }
}

/// The path of the action at `index` in the `after` block at `parent`.
fn nested_path(parent: &SourcePath, index: usize) -> SourcePath {
    match parent {
        SourcePath::Action {
            role,
            rule,
            indexes,
        } => {
            let mut indexes = indexes.clone();
            indexes.push(index);
            SourcePath::Action {
                role: role.clone(),
                rule: rule.clone(),
                indexes,
            }
        }
        other => other.clone(),
    }
}
