// Copyright (c) 2026 the Sarita project authors

//! Filter expressions over trace frames: one language, parsed and evaluated here, used by serve mode (`where=`,
//! `highlight=`) and the command line (`trace --where`, `filter`). Guide: chapter 17, "Filter expressions".
//!
//! ```text
//! expr   := or
//! or     := and ( "or" and )*
//! and    := unary ( "and" unary )*
//! unary  := "not" unary | "(" expr ")" | cond
//! cond   := field op value | field "in" "(" value ( "," value )* ")" | field "exists"
//! ```
//!
//! Keywords are case-insensitive; fields are `n`, `time`, `source`, `type`, `class`, `text`, `payload` and
//! `payload.<path>`. Limits: [`MAX_LENGTH`] bytes, [`MAX_DEPTH`] levels of `not` and parentheses, [`MAX_IN_VALUES`]
//! values in one `in` list, [`REGEX_SIZE_LIMIT`] bytes of compiled pattern. Every mistake is a [`FilterError`] with
//! its position; no input panics. [`Filter`]'s `Display` is the normal form: parsing it gives the same tree.

mod ast;
mod error;
mod eval;
mod fields;
mod json;
mod lexer;
mod parser;
mod regex_lit;
mod words;

use std::collections::BTreeMap;
use std::fmt;

use regex::Regex;

pub use ast::{CompareOp, Condition, Expr, Field, Literal, RegexLiteral, Segment, Test, quoted};
pub use error::FilterError;
pub use json::to_json;
pub use parser::{MAX_DEPTH, MAX_IN_VALUES, MAX_LENGTH};
pub use regex_lit::REGEX_SIZE_LIMIT;

use crate::trace::Frame;

/// A parsed filter expression with its regular expressions compiled (once per expression).
#[derive(Debug, Clone)]
pub struct Filter {
    expr: Expr,
    patterns: BTreeMap<RegexLiteral, Regex>,
}

impl Filter {
    /// Parses and checks `source`.
    ///
    /// # Errors
    /// A [`FilterError`] at the first mistake.
    pub fn parse(source: &str) -> Result<Filter, FilterError> {
        let (expr, patterns) = parser::parse(source)?;
        Ok(Filter { expr, patterns })
    }

    /// A filter from a tree (built by a program, or parsed earlier).
    ///
    /// # Errors
    /// When a regular expression of the tree does not compile; the error's position is that of the pattern in the
    /// tree's normal form.
    pub fn from_expr(expr: Expr) -> Result<Filter, FilterError> {
        Filter::parse(&expr.to_string())
    }

    /// The syntax tree.
    pub fn expr(&self) -> &Expr {
        &self.expr
    }

    /// The tree as JSON (see [`to_json`]).
    pub fn to_json(&self) -> serde_json::Value {
        json::to_json(&self.expr)
    }

    /// Whether `frame` matches.
    pub fn matches(&self, frame: &Frame) -> bool {
        eval::holds(&self.expr, &eval::View::new(frame), &self.patterns)
    }
}

impl PartialEq for Filter {
    fn eq(&self, other: &Filter) -> bool {
        self.expr == other.expr
    }
}

impl Eq for Filter {}

impl fmt::Display for Filter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.expr)
    }
}

/// Wildcard matching as `like` does it (exposed for tests and the interface).
pub fn like(text: &str, pattern: &str) -> bool {
    eval::like(text, pattern)
}
