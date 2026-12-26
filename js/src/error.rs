// Copyright (c) 2026 the Sarita project authors

//! The errors of modules and of the schema validator, with Swift's texts.

use thiserror::Error;

/// A module that cannot be loaded or a call that failed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ScriptError {
    /// The file (or the engine for it) could not be set up: `cannot load FILE: WHY`.
    #[error("cannot load {file}: {why}")]
    Load {
        /// The module's path.
        file: String,
        /// What went wrong.
        why: String,
    },
    /// A JavaScript exception (also: out of memory, stack exhausted, instruction budget used up), with the
    /// location of the first frame outside Arena's own code: `Error: jammed (at boom (/x/device.mjs:20:15))`.
    #[error("{0}")]
    Exception(String),
    /// A TypeScript file that esbuild could not bundle (or no esbuild).
    #[error("{0}")]
    Bundling(String),
}

/// A schema validation that could not be done.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ValidatorError {
    /// The schema does not compile (a broken `$ref`, an invalid keyword value).
    #[error("schema cannot be used: {0}")]
    UnusableSchema(String),
    /// The engine failed (Ajv did not load, a limit was reached).
    #[error("schema validator: {0}")]
    Engine(String),
}
