// Copyright (c) 2026 the Sarita project authors

//! The parser: tokens to syntax trees.
//!
//! The parser is strict: a token it does not understand is an error, never skipped. Every error carries the file,
//! line and column of the offending token and says what was expected there.
//!
//! **Limits.** Input files are untrusted, so nesting is bounded: an expression tree may be at most
//! [`MAX_EXPRESSION_DEPTH`] levels deep, parentheses, prefix operators, arrays, objects and call arguments may
//! nest at most [`MAX_EXPRESSION_NESTING`] levels, and `after` blocks and `scoped` invariants at most
//! [`MAX_BLOCK_DEPTH`]. Printing a tree within these limits always gives text within them, so `fmt` output parses.

mod action;
mod chaos;
mod cursor;
mod documentation;
mod environment;
mod expect;
mod expr;
mod outside;
mod properties;
mod role;
mod scenario;
mod suite;
mod topology;

use super::ast::{Environment, Expr, Scenario, Suite};
use super::error::SyntaxError;
use super::lexer::lex;
use super::token::TokenKind;

pub(crate) use cursor::Parser;
pub use documentation::{LostComment, LostCommentKind, first_lost_comment};

/// The deepest expression tree accepted (each operator, call, array or object adds a level).
pub const MAX_EXPRESSION_DEPTH: usize = 64;
/// The deepest nesting of parentheses, prefix operators, arrays, objects and calls accepted while parsing.
pub const MAX_EXPRESSION_NESTING: usize = 2 * MAX_EXPRESSION_DEPTH;
/// The deepest nesting of `after` blocks (and of `scoped` invariants) accepted.
pub const MAX_BLOCK_DEPTH: usize = 32;

/// Any `.arena` file.
#[derive(Debug, Clone, PartialEq)]
pub enum ArenaFile {
    /// A scenario, or a fragment meant to be imported ([`Scenario::is_fragment`]).
    Scenario(Scenario),
    /// An environment file.
    Environment(Environment),
    /// A suite file.
    Suite(Suite),
}

/// Parses a scenario file (or a fragment). `file` names it in errors and source locations.
pub fn parse_scenario(source: &str, file: &str) -> Result<Scenario, SyntaxError> {
    Parser::new(lex(source, file)?, file).scenario_file()
}

/// Parses an environment file: one `environment` block and nothing after it.
pub fn parse_environment(source: &str, file: &str) -> Result<Environment, SyntaxError> {
    let mut parser = Parser::new(lex(source, file)?, file);
    let environment = parser.environment()?;
    parser.expect_end("end of file after the environment")?;
    Ok(environment)
}

/// Parses a suite file: one `suite` block and nothing after it.
pub fn parse_suite(source: &str, file: &str) -> Result<Suite, SyntaxError> {
    let mut parser = Parser::new(lex(source, file)?, file);
    let suite = parser.suite()?;
    parser.expect_end("end of file after the suite")?;
    Ok(suite)
}

/// Parses any `.arena` file, telling the kind from its first word: `environment` and `suite` files start with
/// those words; anything else is a scenario or fragment.
pub fn parse_file(source: &str, file: &str) -> Result<ArenaFile, SyntaxError> {
    parse_any(source, file).map(|(parsed, _)| parsed)
}

/// [`parse_file`], with the first comment that is not part of the parsed form.
fn parse_any(source: &str, file: &str) -> Result<(ArenaFile, Option<LostComment>), SyntaxError> {
    let lexed = lex(source, file)?;
    let first_word = match lexed.tokens.first().map(|token| &token.kind) {
        Some(TokenKind::Identifier(word)) => word.clone(),
        _ => String::new(),
    };
    let mut parser = Parser::new(lexed, file);
    let parsed = match first_word.as_str() {
        "environment" => ArenaFile::Environment(parser.environment()?),
        "suite" => ArenaFile::Suite(parser.suite()?),
        _ => ArenaFile::Scenario(parser.scenario_file()?),
    };
    parser.expect_end("end of file")?;
    Ok((parsed, parser.lost_comment()))
}

/// Parses one expression filling the whole of `source` (for tools and tests).
pub fn parse_expression(source: &str, file: &str) -> Result<Expr, SyntaxError> {
    let mut parser = Parser::new(lex(source, file)?, file);
    let expr = parser.expression()?;
    parser.expect_end("end of the expression")?;
    Ok(expr)
}
