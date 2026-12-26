// Copyright (c) 2026 the Sarita project authors

//! Why a contract cannot be read.

use thiserror::Error;

/// A contract file that cannot be used, with the file (and reference) at fault.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ContractError {
    /// The file cannot be read or parsed: `cannot read FILE: WHY` (a YAML error carries its line and column).
    #[error("cannot read {file}: {why}")]
    Unreadable {
        /// The file.
        file: String,
        /// Why.
        why: String,
    },
    /// The file holds no document.
    #[error("{0} is not a JSON or YAML document")]
    NotADocument(String),
    /// Neither OpenAPI nor AsyncAPI.
    #[error("{0} has no 'openapi', 'swagger' or 'asyncapi' version")]
    UnknownFormat(String),
    /// A `$ref` to a file that cannot be read (Swift left such a reference unresolved, silently).
    #[error("{file}: $ref '{reference}': {why}")]
    Reference {
        /// The file holding the reference.
        file: String,
        /// The reference.
        reference: String,
        /// Why it cannot be followed.
        why: String,
    },
    /// Its operations, with every `$ref` expanded, hold more values than allowed (a document built to blow up, or
    /// one too large to check).
    #[error("{file}: more than {limit} values in its operations once $refs are expanded")]
    TooLarge {
        /// The contract file.
        file: String,
        /// The bound.
        limit: usize,
    },
}
