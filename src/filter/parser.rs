// Copyright (c) 2026 the Sarita project authors

//! The recursive-descent parser of filter expressions (grammar in [`super`]), bounded: the expression's length,
//! the nesting depth and the size of `in` lists. Every mistake is a positioned [`FilterError`]; no input panics.

use std::collections::BTreeMap;

use regex::Regex;

use super::ast::{CompareOp, Condition, Expr, Field, Literal, RegexLiteral, Test};
use super::error::FilterError;
use super::lexer::{Kind, Token, next_token};
use super::regex_lit;
use super::words::{compare_op, duration_micros, group, is_number};
use crate::trace::FrameClass;

/// The longest expression, in bytes.
pub const MAX_LENGTH: usize = 8192;
/// The deepest nesting of `not` and parentheses.
pub const MAX_DEPTH: usize = 64;
/// The most values in one `in` list.
pub const MAX_IN_VALUES: usize = 256;

pub(crate) const FIELDS: &str = "n, time, source, type, class, text, payload or payload.<path>";
const OPERATORS: &str = "=, !=, <, <=, >, >=, contains, like, =~, !~, in or exists";
const KEYWORDS: [&str; 7] = ["and", "or", "not", "in", "exists", "contains", "like"];

/// A parsed expression and its compiled patterns, by literal.
pub(crate) type Parsed = (Expr, BTreeMap<RegexLiteral, Regex>);

/// Parses `source`.
pub(crate) fn parse(source: &str) -> Result<Parsed, FilterError> {
    if source.len() > MAX_LENGTH {
        return Err(FilterError::at(
            source,
            MAX_LENGTH,
            format!("the expression is longer than {MAX_LENGTH} bytes"),
        ));
    }
    let mut parser = Parser {
        source,
        pos: 0,
        depth: 0,
        patterns: BTreeMap::new(),
    };
    let expr = parser.or()?;
    let token = parser.peek()?;
    if token.kind != Kind::End {
        let what = if token.kind == Kind::Close {
            "')' without '('".to_owned()
        } else {
            token.kind.describe()
        };
        return Err(parser
            .error(&token, format!("unexpected {what}"))
            .expecting("'and', 'or' or the end"));
    }
    Ok((expr, parser.patterns))
}

/// The parser's state: the expression, the offset reached, the nesting depth, the patterns compiled so far.
pub(crate) struct Parser<'s> {
    pub(crate) source: &'s str,
    pub(crate) pos: usize,
    depth: usize,
    patterns: BTreeMap<RegexLiteral, Regex>,
}

impl Parser<'_> {
    pub(crate) fn peek(&self) -> Result<Token, FilterError> {
        next_token(self.source, self.pos)
    }

    pub(crate) fn take(&mut self) -> Result<Token, FilterError> {
        let token = self.peek()?;
        self.pos = token.end;
        Ok(token)
    }

    pub(crate) fn error(&self, token: &Token, message: impl Into<String>) -> FilterError {
        FilterError::at(self.source, token.start, message)
    }

    pub(crate) fn expect(&mut self, kind: Kind, expected: &str) -> Result<Token, FilterError> {
        let token = self.take()?;
        if token.kind == kind {
            return Ok(token);
        }
        Err(self
            .error(&token, token.kind.unexpected())
            .expecting(expected))
    }

    fn or(&mut self) -> Result<Expr, FilterError> {
        let mut children = vec![self.and()?];
        while self.peek()?.kind.is_keyword("or") {
            self.take()?;
            children.push(self.and()?);
        }
        Ok(group(children, Expr::Or))
    }

    fn and(&mut self) -> Result<Expr, FilterError> {
        let mut children = vec![self.unary()?];
        while self.peek()?.kind.is_keyword("and") {
            self.take()?;
            children.push(self.unary()?);
        }
        Ok(group(children, Expr::And))
    }

    fn unary(&mut self) -> Result<Expr, FilterError> {
        let token = self.peek()?;
        let nested = token.kind.is_keyword("not") || token.kind == Kind::Open;
        if nested {
            self.depth = self.depth.saturating_add(1);
            if self.depth > MAX_DEPTH {
                return Err(self.error(&token, format!("nesting deeper than {MAX_DEPTH}")));
            }
        }
        let expr = if token.kind.is_keyword("not") {
            self.take()?;
            Expr::Not(Box::new(self.unary()?))
        } else if token.kind == Kind::Open {
            self.take()?;
            let inner = self.or()?;
            self.expect(Kind::Close, "')'")?;
            inner
        } else {
            Expr::Cond(self.condition()?)
        };
        if nested {
            self.depth = self.depth.saturating_sub(1);
        }
        Ok(expr)
    }

    fn condition(&mut self) -> Result<Condition, FilterError> {
        let field = self.field()?;
        let token = self.take()?;
        let test = match &token.kind {
            Kind::Op(op @ ("=~" | "!~")) => {
                let read = regex_lit::read(self.source, self.pos)?;
                let compiled = regex_lit::check(self.source, &read)?;
                self.pos = read.end;
                self.patterns.insert(read.literal.clone(), compiled);
                Test::Match {
                    negated: *op == "!~",
                    regex: read.literal,
                }
            }
            Kind::Op(op) => {
                let op = compare_op(op);
                let checked = matches!(op, CompareOp::Eq | CompareOp::Ne) && field == Field::Class;
                Test::Compare(op, self.value_of(checked)?)
            }
            k if k.is_keyword("contains") => Test::Compare(CompareOp::Contains, self.value()?),
            k if k.is_keyword("like") => Test::Compare(CompareOp::Like, self.value()?),
            k if k.is_keyword("exists") => Test::Exists,
            k if k.is_keyword("in") => Test::In(self.list(field == Field::Class)?),
            other => {
                return Err(self.error(&token, other.unexpected()).expecting(OPERATORS));
            }
        };
        Ok(Condition { field, test })
    }

    /// `(v1, v2, …)`; with `classes`, every value must name a frame class.
    fn list(&mut self, classes: bool) -> Result<Vec<Literal>, FilterError> {
        self.expect(Kind::Open, "'(' and a list of values")?;
        let mut values = Vec::new();
        loop {
            let at = self.peek()?;
            if values.len() >= MAX_IN_VALUES {
                return Err(self.error(
                    &at,
                    format!("more than {MAX_IN_VALUES} values in one 'in' list"),
                ));
            }
            values.push(self.value_of(classes)?);
            let token = self.take()?;
            match &token.kind {
                Kind::Comma => {}
                Kind::Close => return Ok(values),
                other => {
                    return Err(self
                        .error(&token, other.unexpected())
                        .expecting("',' or ')'"));
                }
            }
        }
    }

    /// A value; with `class`, one that names a frame class (`class = fault` is a mistake to report, not a
    /// condition that matches nothing).
    fn value_of(&mut self, class: bool) -> Result<Literal, FilterError> {
        let at = self.peek()?.start;
        let value = self.value()?;
        if !class {
            return Ok(value);
        }
        if let Literal::Text(name) = &value
            && FrameClass::from_name(name).is_some()
        {
            return Ok(value);
        }
        let names: Vec<&str> = FrameClass::ALL.iter().map(|c| c.as_str()).collect();
        Err(
            FilterError::at(self.source, at, format!("{} is not a frame class", value))
                .expecting(format!("one of {}", names.join(", "))),
        )
    }

    fn value(&mut self) -> Result<Literal, FilterError> {
        let token = self.take()?;
        match token.kind {
            Kind::Str(text) => Ok(Literal::Text(text)),
            Kind::Word(word) => {
                let lower = word.to_ascii_lowercase();
                match lower.as_str() {
                    "true" => Ok(Literal::Bool(true)),
                    "false" => Ok(Literal::Bool(false)),
                    "null" => Ok(Literal::Null),
                    k if KEYWORDS.contains(&k) => Err(FilterError::at(
                        self.source,
                        token.start,
                        format!("'{word}' is a keyword, not a value"),
                    )
                    .expecting("a value (quote it: \"…\")")),
                    _ if is_number(&word) => Ok(Literal::Number(word)),
                    _ if duration_micros(&word).is_some() => Ok(Literal::Duration(word)),
                    _ => Ok(Literal::Text(word)),
                }
            }
            other => Err(
                FilterError::at(self.source, token.start, other.unexpected())
                    .expecting("a value: a quoted string, a word, a number, true, false or null"),
            ),
        }
    }
}
