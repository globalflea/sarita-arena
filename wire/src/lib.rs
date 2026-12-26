// Copyright (c) 2026 the Sarita project authors

//! The description language for binary message formats (`.awire` files): a
//! lexer, a parser, validation, and the checked model a codec and the interface read.
//!
//! - [`load`] reads a description and the files it imports from disk; [`parse`] takes one text without imports;
//!   [`load_with`] reads files through the caller.
//! - A [`Protocol`] is complete and valid: every name is resolved, every rule of the language holds.
//! - [`codec`] decodes and encodes messages by it, also off a stream.
//! - A [`Failure`] holds every mistake found in one pass, each with its file, line and column ([`WireError`]).
//!
//! Synchronous and pure: no input or output beyond reading the description's files. Descriptions are untrusted:
//! every size and depth is bounded ([`limits`]), and malformed text is an error, never a panic.

#![deny(unsafe_code)]
#![warn(missing_docs)]

mod check;
pub mod codec;
mod error;
mod files;
mod json;
mod lexer;
pub mod limits;
pub mod model;
mod pairing;
mod parser;
mod ratio;
mod resolve;
mod syntax;

use std::path::Path;

pub use error::{Failure, WireError};
pub use model::Protocol;
pub use pairing::Pairing;
pub use ratio::Ratio;

use error::Issues;
use files::Reader;

/// Reads and checks the description in `file` and everything it imports.
///
/// # Errors
/// [`Failure::Unreadable`] when `file` itself cannot be read; [`Failure::Invalid`] with every mistake otherwise.
pub fn load(file: &Path) -> Result<Protocol, Failure> {
    load_with(file, &mut files::read_from_disk)
}

/// The name in the `protocol` block of the description in `file`, also when the description has mistakes elsewhere;
/// `None` when the file cannot be read or no name can be found in it. Imports are not followed.
pub fn name_of(file: &Path) -> Option<String> {
    let text = files::read_from_disk(file).ok()?;
    if text.len() > limits::FILE_BYTES {
        return None;
    }
    let parsed = parser::parse_file(&text, 0, &mut Issues::default());
    parsed.protocols.into_iter().next().map(|block| block.name)
}

/// Checks one description given as text, called `name` in errors. It cannot import other files.
///
/// # Errors
/// [`Failure::Invalid`] with every mistake.
pub fn parse(name: &str, text: &str) -> Result<Protocol, Failure> {
    let root = Path::new(name).to_owned();
    load_with(&root, &mut |path| {
        if path == root {
            Ok(text.to_owned())
        } else {
            Err("a description given as text cannot import files".to_owned())
        }
    })
}

/// As [`load`], with every file read by `reader` (a path in, its text or the reason it cannot be read out).
///
/// # Errors
/// As [`load`].
pub fn load_with(file: &Path, reader: &mut Reader<'_>) -> Result<Protocol, Failure> {
    let text = reader(file).map_err(|reason| Failure::Unreadable {
        file: file.display().to_string(),
        reason,
    })?;
    let mut issues = Issues::default();
    let (sources, files) = files::read_all(file, text, reader, &mut issues);
    let resolved = resolve::resolve(&files, &sources, &mut issues);
    let protocol = check::check(resolved, &mut issues);
    if issues.is_empty() {
        Ok(protocol)
    } else {
        Err(issues.into_failure(&sources))
    }
}
