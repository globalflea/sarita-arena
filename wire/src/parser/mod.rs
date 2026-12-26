// Copyright (c) 2026 the Sarita project authors

//! Tokens to the syntax tree. A mistake is recorded and parsing goes on behind it: at the next item of the list it
//! is in, or at the next declaration.

mod annotations;
mod cursor;
mod declarations;
mod expressions;
mod fields;
mod types;

use crate::error::Issues;
use crate::lexer::tokenize;
use crate::syntax::File;
use cursor::Parser;

/// Parses one file (number `file`). What could be read is returned; every mistake is in `issues`.
pub(crate) fn parse_file(text: &str, file: usize, issues: &mut Issues) -> File {
    let tokens = tokenize(text, file, issues);
    let mut parser = Parser::new(tokens, issues);
    parser.file()
}
