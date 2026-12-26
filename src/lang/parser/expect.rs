// Copyright (c) 2026 the Sarita project authors

//! `expect …` and `require …`. The words `expect`, `require`, `no`, `delivery`, `that`, `where`, `times`,
//! `atLeast`, `atMost`, `as`, `else` and `fail` are matched in context, not reserved.

use super::Parser;
use crate::lang::ast::{Action, DeliveryPattern, ExpectCount, Expectation, NodePattern};
use crate::lang::error::SyntaxError;
use crate::lang::token::{Keyword, TokenKind};

impl Parser<'_> {
    /// At `expect` or `require`: the whole expectation, including an optional trailing `;`.
    pub(super) fn expectation(&mut self) -> Result<Action, SyntaxError> {
        let documentation = self.documentation();
        let hard = self.is_word("require");
        self.advance();
        let negated = self.take_word("no");
        let expectation = if self.take_word("delivery") {
            self.delivery(negated)?
        } else if !negated && self.eat_keyword(Keyword::Response) {
            self.response()?
        } else if !negated && self.take_word("that") {
            Expectation::That(self.expression()?)
        } else {
            return Err(self.unexpected(if negated {
                "'delivery' after 'no'"
            } else {
                "'delivery', 'response' or 'that'"
            }));
        };
        let mut label = None;
        if self.take_word("else") {
            if !self.take_word("fail") {
                return Err(self.unexpected("'fail' after 'else'"));
            }
            label = Some(self.expect_string("failure message after 'else fail'")?);
        }
        self.eat(&TokenKind::Semicolon);
        Ok(Action::Expect {
            expectation,
            hard,
            label,
            documentation,
        })
    }

    fn delivery(&mut self, negated: bool) -> Result<Expectation, SyntaxError> {
        let mut patterns = vec![self.delivery_pattern()?];
        while self.eat_keyword(Keyword::Then) {
            patterns.push(self.delivery_pattern()?);
        }
        let mut count = ExpectCount::default();
        let mut within = None;
        let mut name = None;
        loop {
            if self.take_word("as") {
                name = Some(self.expect_identifier("name after 'as'")?);
            } else if self.take_word("times") {
                count = ExpectCount::Exactly(self.count("times")?);
            } else if self.take_word("atLeast") {
                count = ExpectCount::AtLeast(self.count("atLeast")?);
            } else if self.take_word("atMost") {
                count = ExpectCount::AtMost(self.count("atMost")?);
            } else if self.eat_keyword(Keyword::Within) {
                within = Some(self.expect_duration("duration after 'within'")?);
            } else {
                break;
            }
        }
        Ok(Expectation::Delivery {
            patterns,
            count,
            within,
            negated,
            name,
        })
    }

    /// After `response`: `name [within d] { checks }`, or the short form `name.<check>` (one expression rooted at
    /// the exchange name).
    fn response(&mut self) -> Result<Expectation, SyntaxError> {
        let exchange = self.expect_identifier("exchange name (from `emit … as name`)")?;
        if *self.peek() == TokenKind::Dot {
            self.retreat();
            let check = self.expression()?;
            return Ok(Expectation::Response {
                exchange,
                within: None,
                checks: vec![check],
            });
        }
        let mut within = None;
        if self.eat_keyword(Keyword::Within) {
            within = Some(self.expect_duration("duration after 'within'")?);
        }
        self.expect(&TokenKind::LBrace, "'{' opening the response checks")?;
        let mut checks = Vec::new();
        while *self.peek() != TokenKind::RBrace && !self.at_end() {
            checks.push(self.expression()?);
            self.eat(&TokenKind::Semicolon);
        }
        self.expect(&TokenKind::RBrace, "'}' closing the response checks")?;
        Ok(Expectation::Response {
            exchange,
            within,
            checks,
        })
    }

    /// `Src -> Dst[: MESSAGE ["/path/{x}"]] [where expr]`.
    fn delivery_pattern(&mut self) -> Result<DeliveryPattern, SyntaxError> {
        let source = self.pattern_node("delivery source")?;
        self.expect(&TokenKind::Arrow, "'->' in the delivery pattern")?;
        let target = self.pattern_node("delivery target")?;
        let (mut message, mut path) = (None, None);
        if self.eat(&TokenKind::Colon) {
            match self.peek() {
                TokenKind::Str(text) | TokenKind::Identifier(text) => message = Some(text.clone()),
                _ => return Err(self.unexpected("message type or method after ':'")),
            }
            self.advance();
            if let TokenKind::Str(text) = self.peek() {
                path = Some(text.clone());
                self.advance();
            }
        }
        let mut condition = None;
        if self.take_word("where") {
            condition = Some(self.expression()?);
        }
        Ok(DeliveryPattern {
            source,
            target,
            message,
            path,
            condition,
        })
    }

    fn pattern_node(&mut self, what: &str) -> Result<NodePattern, SyntaxError> {
        if self.eat(&TokenKind::Star) {
            return Ok(NodePattern::Any);
        }
        self.endpoint(what).map(NodePattern::Endpoint)
    }

    /// A count from 0 to `i32::MAX`.
    fn count(&mut self, word: &str) -> Result<u32, SyntaxError> {
        let count = match *self.peek() {
            TokenKind::Integer(n) => i32::try_from(n).ok().and_then(|n| u32::try_from(n).ok()),
            _ => None,
        };
        let Some(count) = count else {
            return Err(self.unexpected(format!("a count after '{word}'")));
        };
        self.advance();
        Ok(count)
    }
}
