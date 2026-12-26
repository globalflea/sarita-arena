// Copyright (c) 2026 the Sarita project authors

//! Suite files.

use std::collections::BTreeMap;

use super::Parser;
use crate::lang::ast::{Hook, HookPhase, Suite};
use crate::lang::error::SyntaxError;
use crate::lang::token::{Keyword, TokenKind};

impl Parser<'_> {
    /// `suite "name" { setting | hooks }`.
    pub(super) fn suite(&mut self) -> Result<Suite, SyntaxError> {
        let documentation = self.documentation();
        let position = self.position();
        if !self.take_word("suite") {
            return Err(self.unexpected("'suite'"));
        }
        let mut suite = Suite {
            name: self.expect_string("suite name")?,
            environment: None,
            scenarios: Vec::new(),
            hooks: BTreeMap::new(),
            timeout: None,
            hook_timeout: Suite::DEFAULT_HOOK_TIMEOUT,
            retries: None,
            seed: None,
            location: self.location(position),
            documentation,
        };
        self.expect(&TokenKind::LBrace, "'{' opening the suite")?;
        while *self.peek() != TokenKind::RBrace && !self.at_end() {
            if let Some(phase) = match self.peek() {
                TokenKind::Identifier(word) => HookPhase::from_word(word),
                _ => None,
            } {
                self.advance();
                let hooks = self.hooks(phase)?;
                if !hooks.is_empty() {
                    suite.hooks.entry(phase).or_default().extend(hooks);
                }
                continue;
            }
            let member_position = self.position();
            let key = if self.eat_keyword(Keyword::Timeout) {
                "timeout".to_owned()
            } else {
                self.expect_identifier("suite member")?
            };
            self.expect(&TokenKind::Colon, &format!("':' after {key}"))?;
            match key.as_str() {
                "environment" => suite.environment = Some(self.expect_string("environment file")?),
                "scenarios" => suite.scenarios = self.string_list("scenario file or pattern")?,
                "timeout" => suite.timeout = Some(self.expect_duration("timeout")?),
                "hookTimeout" => suite.hook_timeout = self.expect_duration("hookTimeout")?,
                "retries" => suite.retries = Some(self.bounded_integer("retries", 0, 20)?),
                "seed" => suite.seed = Some(self.bounded_integer("seed", 0, i64::MAX)?),
                _ => return Err(self.invalid_property(member_position, key, "suite")),
            }
            self.eat(&TokenKind::Semicolon);
        }
        self.expect(&TokenKind::RBrace, "'}' closing the suite")?;
        Ok(suite)
    }

    fn hooks(&mut self, phase: HookPhase) -> Result<Vec<Hook>, SyntaxError> {
        self.expect(
            &TokenKind::LBrace,
            &format!("'{{' opening {}", phase.as_str()),
        )?;
        let mut hooks = Vec::new();
        while *self.peek() != TokenKind::RBrace && !self.at_end() {
            let location = self.location(self.position());
            if self.take_word("shell") {
                let command = self.expect_string("shell command")?;
                hooks.push(Hook::Shell { command, location });
            } else if self.take_word("http") {
                let node = self.expect_identifier("node name")?;
                self.expect(&TokenKind::Colon, &format!("':' after {node}"))?;
                let method = self.expect_identifier("HTTP method")?.to_uppercase();
                let path = self.expect_string("request path")?;
                let mut payload = None;
                if self.eat_keyword(Keyword::Payload) {
                    payload = Some(self.expression()?);
                }
                let mut status = None;
                if self.take_word("expect") {
                    status = Some(self.bounded_integer("status", 100, 599)?);
                }
                hooks.push(Hook::Http {
                    node,
                    method,
                    path,
                    payload,
                    status,
                    location,
                });
            } else {
                return Err(self.unexpected("hook ('shell' or 'http')"));
            }
            self.eat(&TokenKind::Semicolon);
        }
        self.expect(
            &TokenKind::RBrace,
            &format!("'}}' closing {}", phase.as_str()),
        )?;
        self.eat(&TokenKind::Semicolon);
        Ok(hooks)
    }

    /// `"a"` or `["a", "b"]`.
    fn string_list(&mut self, what: &str) -> Result<Vec<String>, SyntaxError> {
        if !self.eat(&TokenKind::LBracket) {
            return Ok(vec![self.expect_string(what)?]);
        }
        let mut items = Vec::new();
        while *self.peek() != TokenKind::RBracket && !self.at_end() {
            items.push(self.expect_string(what)?);
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RBracket, "']' closing the list")?;
        Ok(items)
    }

    /// An integer literal in `low..=high`, converted to `T` (the bounds fit `T`).
    fn bounded_integer<T: TryFrom<i64>>(
        &mut self,
        what: &str,
        low: i64,
        high: i64,
    ) -> Result<T, SyntaxError> {
        let value = match *self.peek() {
            TokenKind::Integer(value) if (low..=high).contains(&value) => T::try_from(value).ok(),
            _ => None,
        };
        let Some(value) = value else {
            return Err(self.unexpected(format!("{what} (an integer in {low}...{high})")));
        };
        self.advance();
        Ok(value)
    }
}
